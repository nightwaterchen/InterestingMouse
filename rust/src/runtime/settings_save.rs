use super::{photo, set_path};
use crate::{native, platform::Handle, settings::Settings};
use serde_json::Value;
use std::{
    cell::{Cell, Ref, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

const SAVE_INTERVAL: Duration = Duration::from_millis(350);
const NOTIFY_AFTER_FAILURES: u32 = 3;
const EXIT_RETRY_DELAYS: [Duration; 3] = [
    Duration::from_millis(50),
    Duration::from_millis(100),
    Duration::from_millis(200),
];

pub(super) struct RuntimeSettings {
    settings: RefCell<Settings>,
    pending: RefCell<PendingSettings>,
    session_end_confirmed: Cell<bool>,
}

impl RuntimeSettings {
    pub(super) fn new(settings: Settings, now: Instant) -> Rc<Self> {
        Rc::new(Self {
            settings: RefCell::new(settings),
            pending: RefCell::new(PendingSettings::new(now)),
            session_end_confirmed: Cell::new(false),
        })
    }

    pub(super) fn register_session_save(self: &Rc<Self>, window: Handle) -> Rc<dyn Fn(bool)> {
        let settings = Rc::clone(self);
        native::register_session_save(window, move |confirmed| {
            if confirmed {
                settings.session_end_confirmed.set(true);
            }
            // The window procedure must finish writing before returning. Reads may
            // be shared with menu code running in a nested Win32 message loop.
            let (Ok(data), Ok(mut pending)) = (
                settings.settings.try_borrow(),
                settings.pending.try_borrow_mut(),
            ) else {
                crate::diagnostics::line("SETTINGS_SESSION_SAVE_BUSY");
                return;
            };
            if let Some(Err(error)) = pending.try_save(&data, Instant::now(), true, false) {
                crate::diagnostics::line(&format!("SETTINGS_SESSION_SAVE_FAILED error={error}"));
            }
        })
    }

    pub(super) fn read(&self) -> Ref<'_, Settings> {
        self.settings.borrow()
    }

    /// Apply a pure in-memory edit and record it before a subsequent window call.
    pub(super) fn edit(&self, change: impl FnOnce(&mut Value) -> bool) -> bool {
        let changed = change(&mut self.settings.borrow_mut().data);
        if changed {
            self.mark_dirty();
        }
        changed
    }

    pub(super) fn set(&self, key: &str, value: Value) -> bool {
        self.edit(|data| set_path(data, key, value))
    }

    pub(super) fn set_language(&self, english: bool) -> bool {
        let mut settings = self.settings.borrow_mut();
        if settings.english == english {
            return false;
        }
        settings.english = english;
        self.pending.borrow_mut().language_dirty = true;
        true
    }

    pub(super) fn mark_dirty(&self) {
        self.pending.borrow_mut().dirty = true;
    }

    pub(super) fn retire_photo_after_save(&self, previous: String) {
        self.pending.borrow_mut().retired_photos.push(previous);
    }

    pub(super) fn is_dirty(&self) -> bool {
        self.pending.borrow().is_dirty()
    }

    pub(super) fn flush(&self, tray: &native::TrayIcon, force: bool, left_button_down: bool) {
        let warn = self
            .pending
            .borrow_mut()
            .flush(&self.read(), force, left_button_down);
        if warn {
            let settings = self.read();
            tray.warn(
                settings.label("设置尚未保存", "Settings not saved"),
                settings.label(
                    "暂时无法写入设置，程序将自动重试。",
                    "Settings could not be written. The app will retry.",
                ),
            );
        }
    }

    pub(super) fn flush_on_exit(&self, retry: bool) -> Result<(), String> {
        let session_end = self.session_end_confirmed.get();
        let settings = self.read();
        // A confirmed callback can fail or leave later edits pending. If the
        // loop reaches cleanup, try once without delaying Windows shutdown.
        let delays = if retry && !session_end {
            EXIT_RETRY_DELAYS.as_slice()
        } else {
            &[]
        };
        let saved = self
            .pending
            .borrow_mut()
            .finish(&settings, delays, std::thread::sleep);
        if let Err(error) = saved {
            crate::diagnostics::line(&format!(
                "SETTINGS_EXIT_SAVE_FAILED session_end={session_end} error={error}"
            ));
            if !session_end {
                return Err(format!(
                    "{}\n\n{error}",
                    settings.label(
                        "退出前仍有设置未能保存。",
                        "Some settings could not be saved before exit.",
                    )
                ));
            }
        }
        Ok(())
    }
}

struct PendingSettings {
    dirty: bool,
    language_dirty: bool,
    retired_photos: Vec<String>,
    next_attempt: Instant,
    failures: u32,
}

impl PendingSettings {
    fn new(now: Instant) -> Self {
        Self {
            dirty: false,
            language_dirty: false,
            retired_photos: Vec::new(),
            next_attempt: now + SAVE_INTERVAL,
            failures: 0,
        }
    }

    fn is_dirty(&self) -> bool {
        self.dirty || self.language_dirty
    }

    fn flush(&mut self, settings: &Settings, force: bool, left_button_down: bool) -> bool {
        let recovering = self.failures != 0;
        match self.try_save(settings, Instant::now(), force, left_button_down) {
            Some(Ok(())) if recovering => {
                crate::diagnostics::line("SETTINGS_SAVE_RECOVERED");
            }
            Some(Err(error)) => {
                crate::diagnostics::line(&format!(
                    "SETTINGS_SAVE_FAILED attempts={} error={error}",
                    self.failures
                ));
                return self.failures == NOTIFY_AFTER_FAILURES;
            }
            _ => {}
        }
        false
    }

    fn try_save(
        &mut self,
        settings: &Settings,
        now: Instant,
        force: bool,
        left_button_down: bool,
    ) -> Option<Result<(), String>> {
        if !self.is_dirty() || (!force && (left_button_down || now < self.next_attempt)) {
            return None;
        }
        let result = self.persist(settings);
        if result.is_ok() {
            self.failures = 0;
            self.next_attempt = now + SAVE_INTERVAL;
        } else {
            self.failures = self.failures.saturating_add(1);
            let seconds = (1_u64 << (self.failures - 1).min(5)).min(30);
            self.next_attempt = now + Duration::from_secs(seconds);
        }
        Some(result)
    }

    fn persist(&mut self, settings: &Settings) -> Result<(), String> {
        if self.dirty {
            settings.save()?;
            self.dirty = false;
            let active = settings.text("astraPhotoPath", "");
            for path in self.retired_photos.drain(..) {
                if path != active {
                    photo::retire(&path, &settings.directory);
                }
            }
        }
        if self.language_dirty {
            settings.save_language()?;
            self.language_dirty = false;
        }
        Ok(())
    }

    fn finish(
        &mut self,
        settings: &Settings,
        retry_delays: &[Duration],
        mut wait: impl FnMut(Duration),
    ) -> Result<(), String> {
        let mut result = self.persist(settings);
        for &delay in retry_delays {
            if result.is_ok() {
                break;
            }
            wait(delay);
            result = self.persist(settings);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{fs, os::windows::fs::OpenOptionsExt};

    #[test]
    fn edition_switch_requires_a_saved_config_and_a_runnable_target() {
        let directory = std::env::temp_dir().join(format!("im-switch-{}", std::process::id()));
        let file = directory.join("settings.json");
        let invalid = directory.join("invalid.exe");
        let initial = Settings::load(directory.clone()).unwrap();
        initial.save().unwrap();
        let original = fs::read(&file).unwrap();
        let settings = RuntimeSettings::new(initial, Instant::now());
        assert!(settings.set("desktopRevealRadius", json!(307)));
        let name = invalid.to_str().unwrap();
        assert!(super::super::begin_switch(&settings, name).is_err());
        assert!(settings.is_dirty());
        fs::write(&invalid, b"not executable").unwrap();
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&file)
            .unwrap();
        assert!(super::super::begin_switch(&settings, name).is_err());
        assert!(settings.is_dirty());
        assert_eq!(fs::read(&file).unwrap(), original);
        drop(lock);
        assert!(super::super::begin_switch(&settings, name).is_err());
        assert!(!settings.is_dirty());
        assert_eq!(
            Settings::load(directory.clone()).unwrap().data["desktopRevealRadius"],
            307
        );
        fs::remove_file(invalid).unwrap();
        fs::remove_file(file).unwrap();
        fs::remove_file(directory.join("settings.json.last-good")).unwrap();
        fs::remove_dir(directory).unwrap();
    }

    #[test]
    fn relative_data_directory_is_fixed_before_switch_and_startup() {
        let path =
            super::super::data_directory(&["--data-dir".into(), "my settings".into()]).unwrap();
        assert_eq!(path, std::env::current_dir().unwrap().join("my settings"));
        let xml = native::startup::document(&std::env::current_exe().unwrap(), &path, "S-1-5-21-1");
        let escaped = path.display().to_string().replace('&', "&amp;");
        assert!(xml.contains(&format!("--data-dir &quot;{escaped}&quot;")));
        assert!(native::wait_for_process_exit(std::process::id(), 1).is_err());
    }

    #[test]
    fn locked_settings_are_preserved_and_latest_edit_is_retried() {
        let directory =
            std::env::temp_dir().join(format!("interesting-settings-retry-{}", std::process::id()));
        let path = directory.join("settings.json");
        let mut settings = Settings::load(directory.clone()).unwrap();
        settings.save().unwrap();
        let original = fs::read(&path).unwrap();
        let handle = fs::OpenOptions::new()
            .read(true)
            .share_mode(1) // FILE_SHARE_READ, deliberately omit FILE_SHARE_DELETE.
            .open(&path)
            .unwrap();
        let now = Instant::now();
        let mut pending = PendingSettings::new(now);
        settings.set("desktopRevealRadius", json!(240));
        pending.dirty = true;
        let first_attempt = now + Duration::from_millis(350);
        assert!(pending
            .try_save(&settings, first_attempt, false, false)
            .unwrap()
            .is_err());
        assert_eq!(fs::read(&path).unwrap(), original);
        assert!(!directory.join("settings.json.tmp").exists());
        drop(handle);

        settings.set("desktopRevealRadius", json!(320));
        assert!(pending
            .try_save(
                &settings,
                first_attempt + Duration::from_millis(999),
                false,
                false
            )
            .is_none());
        pending
            .try_save(
                &settings,
                first_attempt + Duration::from_secs(1),
                false,
                false,
            )
            .unwrap()
            .unwrap();
        assert!(!pending.is_dirty());
        let reopened = Settings::load(directory.clone()).unwrap();
        assert_eq!(reopened.number("desktopRevealRadius", 0.0), 320.0);
        fs::remove_file(path).unwrap();
        fs::remove_file(directory.join("settings.json.last-good")).unwrap();
        fs::remove_dir(directory).unwrap();
    }

    #[test]
    fn exit_save_retries_a_temporary_lock_and_reports_a_persistent_one() {
        let directory =
            std::env::temp_dir().join(format!("interesting-settings-exit-{}", std::process::id()));
        let path = directory.join("settings.json");
        let mut settings = Settings::load(directory.clone()).unwrap();
        settings.save().unwrap();
        let original = fs::read(&path).unwrap();
        let mut lock = Some(
            fs::OpenOptions::new()
                .read(true)
                .share_mode(1)
                .open(&path)
                .unwrap(),
        );
        let mut pending = PendingSettings::new(Instant::now());
        pending.dirty = true;
        settings.set("desktopRevealRadius", json!(325));

        let mut waits = Vec::new();
        assert!(pending
            .finish(&settings, &EXIT_RETRY_DELAYS, |delay| waits.push(delay))
            .is_err());
        assert_eq!(waits, [50, 100, 200].map(Duration::from_millis));
        assert!(pending.is_dirty());
        assert_eq!(fs::read(&path).unwrap(), original);

        waits.clear();
        pending
            .finish(&settings, &EXIT_RETRY_DELAYS, |delay| {
                waits.push(delay);
                drop(lock.take());
            })
            .unwrap();
        assert_eq!(waits, [Duration::from_millis(50)]);
        assert!(!pending.is_dirty());
        let reopened = Settings::load(directory.clone()).unwrap();
        assert_eq!(reopened.number("desktopRevealRadius", 0.0), 325.0);
        fs::remove_file(path).unwrap();
        fs::remove_file(directory.join("settings.json.last-good")).unwrap();
        fs::remove_dir(directory).unwrap();
    }

    #[test]
    fn session_flush_writes_without_waiting_for_button_release() {
        use windows::Win32::UI::WindowsAndMessaging::{WM_ENDSESSION, WM_QUERYENDSESSION};

        let directory = std::env::temp_dir().join(format!(
            "interesting-settings-session-order-{}",
            std::process::id()
        ));
        let settings =
            RuntimeSettings::new(Settings::load(directory.clone()).unwrap(), Instant::now());
        let _registration = settings.register_session_save(0);
        settings.set("desktopRevealRadius", json!(290));
        settings.set_language(true);
        assert!(!directory.join("settings.json").exists());

        // Invoke our callback only, holding the shared read that a menu may keep.
        let menu_settings = settings.read();
        let allow_session_end =
            unsafe { crate::native::controller_proc(0, WM_QUERYENDSESSION, 0, 0) };
        drop(menu_settings);
        assert_eq!(allow_session_end, 1);
        let query = Settings::load(directory.clone()).unwrap();
        assert_eq!(query.number("desktopRevealRadius", 0.0), 290.0);
        assert!(query.english);
        assert!(!settings.is_dirty());

        // Save new edits at ENDSESSION even when another frame has not run.
        settings.set("desktopRevealRadius", json!(350));
        unsafe { crate::native::controller_proc(0, WM_ENDSESSION, 0, 0) };
        assert!(!settings.session_end_confirmed.get());
        assert!(settings.is_dirty());
        let cancelled = Settings::load(directory.clone()).unwrap();
        assert_eq!(cancelled.number("desktopRevealRadius", 0.0), 290.0);
        unsafe { crate::native::controller_proc(0, WM_ENDSESSION, 1, 0) };
        assert!(settings.session_end_confirmed.get());
        let ended = Settings::load(directory.clone()).unwrap();
        assert_eq!(ended.number("desktopRevealRadius", 0.0), 350.0);
        assert!(!settings.is_dirty());

        settings.set("desktopRevealRadius", json!(390));
        settings.flush_on_exit(true).unwrap();
        assert!(
            !settings.is_dirty(),
            "edits after confirmation must still be saved"
        );
        let final_settings = Settings::load(directory.clone()).unwrap();
        assert_eq!(final_settings.number("desktopRevealRadius", 0.0), 390.0);
        fs::remove_file(directory.join("settings.json")).unwrap();
        fs::remove_file(directory.join("language.txt")).unwrap();
        fs::remove_file(directory.join("settings.json.last-good")).unwrap();
        fs::remove_dir(directory).unwrap();
    }

    #[test]
    fn session_flush_recovers_at_exit_after_a_file_lock() {
        use windows::Win32::UI::WindowsAndMessaging::WM_ENDSESSION;

        let directory = std::env::temp_dir().join(format!(
            "interesting-settings-session-lock-{}",
            std::process::id()
        ));
        let path = directory.join("settings.json");
        let initial = Settings::load(directory.clone()).unwrap();
        initial.save().unwrap();
        let original = fs::read(&path).unwrap();
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        let settings = RuntimeSettings::new(initial, Instant::now());
        let _registration = settings.register_session_save(0);
        settings.set("desktopRevealRadius", json!(315));

        unsafe { crate::native::controller_proc(0, WM_ENDSESSION, 1, 0) };
        assert!(settings.session_end_confirmed.get());
        assert!(settings.is_dirty());
        assert_eq!(fs::read(&path).unwrap(), original);
        // During shutdown a remaining lock leaves pending data but no dialog.
        settings.flush_on_exit(true).unwrap();
        assert!(settings.is_dirty());
        assert_eq!(fs::read(&path).unwrap(), original);
        drop(lock);

        settings.flush_on_exit(true).unwrap();
        assert!(
            !settings.is_dirty(),
            "the failed confirmed save must be retried at exit"
        );
        let saved = Settings::load(directory.clone()).unwrap();
        assert_eq!(saved.number("desktopRevealRadius", 0.0), 315.0);
        fs::remove_file(path).unwrap();
        fs::remove_file(directory.join("settings.json.last-good")).unwrap();
        fs::remove_dir(directory).unwrap();
    }

    #[test]
    fn session_flush_recovers_at_exit_after_a_busy_callback() {
        use windows::Win32::UI::WindowsAndMessaging::WM_ENDSESSION;

        let directory = std::env::temp_dir().join(format!(
            "interesting-settings-session-busy-{}",
            std::process::id()
        ));
        let settings =
            RuntimeSettings::new(Settings::load(directory.clone()).unwrap(), Instant::now());
        let _registration = settings.register_session_save(0);
        settings.set("desktopRevealRadius", json!(330));
        let busy = settings.settings.borrow_mut();
        unsafe { crate::native::controller_proc(0, WM_ENDSESSION, 1, 0) };
        drop(busy);
        assert!(settings.session_end_confirmed.get());
        assert!(settings.is_dirty());
        assert!(!directory.join("settings.json").exists());

        settings.flush_on_exit(true).unwrap();
        assert!(
            !settings.is_dirty(),
            "a busy confirmed callback must not discard pending edits"
        );
        let saved = Settings::load(directory.clone()).unwrap();
        assert_eq!(saved.number("desktopRevealRadius", 0.0), 330.0);
        fs::remove_file(directory.join("settings.json")).unwrap();
        fs::remove_file(directory.join("settings.json.last-good")).unwrap();
        fs::remove_dir(directory).unwrap();
    }
}
