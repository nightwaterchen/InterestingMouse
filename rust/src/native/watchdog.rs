//! The original 4s presenter/UI watchdog, isolated in its own process.
use super::*;
#[link(name = "user32")]
extern "system" {
    fn IsWindow(window: Handle) -> i32;
    fn SendMessageTimeoutW(
        window: Handle,
        message: u32,
        wparam: usize,
        lparam: isize,
        flags: u32,
        timeout: u32,
        result: *mut usize,
    ) -> isize;
}
#[link(name = "kernel32")]
extern "system" {
    fn CreateEventW(
        attributes: *const c_void,
        manual: i32,
        initial: i32,
        name: *const u16,
    ) -> Handle;
    fn OpenEventW(access: u32, inherit: i32, name: *const u16) -> Handle;
    fn SetEvent(handle: Handle) -> i32;
    fn GetExitCodeProcess(handle: Handle, code: *mut u32) -> i32;
    fn OpenMutexW(access: u32, inherit: i32, name: *const u16) -> Handle;
}
fn signal_name(pid: u32) -> Vec<u16> {
    wide(&format!(
        "Local\\InterestingMouse.Rust.CursorRestored.{pid}"
    ))
}
pub fn take_cursor_restored() -> bool {
    static EVENT: OnceLock<Handle> = OnceLock::new();
    let event = *EVENT.get_or_init(|| unsafe {
        CreateEventW(null(), 0, 0, signal_name(std::process::id()).as_ptr())
    });
    event != 0 && unsafe { WaitForSingleObject(event, 0) } == 0
}
fn signal(pid: u32) {
    notify_event(&signal_name(pid));
}
fn pointer_perf_event_name(pid: u32) -> Vec<u16> {
    wide(&format!(
        "Local\\InterestingMouse.Rust.PointerPerfAlert.{pid}"
    ))
}
pub(crate) fn signal_pointer_perf_alert(pid: u32) {
    notify_event(&pointer_perf_event_name(pid));
}
fn notify_event(name: &[u16]) {
    unsafe {
        let event = OpenEventW(2, 0, name.as_ptr());
        if event != 0 {
            SetEvent(event);
            CloseHandle(event);
        }
    }
}
#[derive(Default)]
struct HandleTrend {
    previous: u32,
    rising_minutes: u32,
}
impl HandleTrend {
    fn observe(&mut self, count: u32) -> bool {
        if self.previous != 0 && count > self.previous {
            self.rising_minutes = self.rising_minutes.saturating_add(1);
        } else {
            self.rising_minutes = 0;
        }
        self.previous = count;
        self.rising_minutes == 10
    }
}

#[derive(Default)]
struct ResourceAlerts {
    gdi: HandleTrend,
    user: HandleTrend,
    working_set_baseline: Option<usize>,
    above_baseline: bool,
}
impl ResourceAlerts {
    fn sample(&mut self, parent: u32, process: Handle) {
        let (gdi, user) = crate::diagnostics::gui_handles(process);
        for (kind, trend, count) in [("gdi", &mut self.gdi, gdi), ("user", &mut self.user, user)] {
            if trend.observe(count) {
                crate::diagnostics::line(&format!(
                    "PERF_ALERT parent={parent} metric={kind}_handles rising_minutes=10 count={count}"
                ));
            }
        }
        if let Some((working_set, _)) = crate::diagnostics::process_memory(process) {
            let baseline = *self.working_set_baseline.get_or_insert(working_set);
            let above = working_set > baseline.saturating_mul(2);
            if above && !self.above_baseline {
                crate::diagnostics::line(&format!(
                    "PERF_ALERT parent={parent} metric=working_set_bytes baseline={baseline} value={working_set}"
                ));
            }
            self.above_baseline = above;
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Change {
    None,
    Hung,
    Recovered,
}
struct Hang {
    last: u64,
    hung: bool,
    duration: u64,
}
impl Hang {
    fn new(now: u64) -> Self {
        Self {
            last: now,
            hung: false,
            duration: 0,
        }
    }
    fn observe(&mut self, responsive: bool, now: u64) -> Change {
        if responsive {
            let was = self.hung;
            if was {
                self.duration = now.saturating_sub(self.last);
            }
            self.last = now;
            self.hung = false;
            if was {
                Change::Recovered
            } else {
                Change::None
            }
        } else if !self.hung && now.saturating_sub(self.last) >= 4000 {
            self.hung = true;
            Change::Hung
        } else {
            Change::None
        }
    }
}
fn responsive(window: Handle) -> bool {
    unsafe {
        let mut result = 0;
        window == 0
            || IsWindow(window) == 0
            || SendMessageTimeoutW(window, 0, 0, 0, 2, 1000, &mut result) != 0
    }
}
fn visible(window: Handle) -> bool {
    window != 0 && unsafe { IsWindow(window) != 0 && IsWindowVisible(window) != 0 }
}
fn owns_lease(parent: u32, data: &Path) -> bool {
    for attempt in 0..3 {
        match std::fs::read(data.join("rust-cursor-lease.json")) {
            Ok(bytes) => {
                if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                    return v["pid"].as_u64() == Some(parent as u64);
                }
            }
            Err(_) => return false,
        }
        if attempt < 2 {
            thread::sleep(Duration::from_millis(5));
        }
    }
    false
}
#[derive(Clone, Copy, PartialEq)]
enum Recovery {
    Unresponsive,
    ParentExited,
}
fn recover_cursor(
    recovery: Recovery,
    show: impl FnOnce() -> bool,
    reset_scheme: impl FnOnce() -> bool,
) -> bool {
    let shown = show();
    if recovery == Recovery::ParentExited {
        let reset = reset_scheme();
        shown && reset
    } else {
        // SPI_SETCURSORS can block inside USER/GDI and stall other drawing.
        // A live presenter still owns its slot cache: only reveal the native cursor.
        shown
    }
}
fn restore(parent: u32, data: &Path, recovery: Recovery) -> bool {
    if !owns_lease(parent, data) {
        return false;
    }
    let started = now_ms();
    crate::diagnostics::line(&format!(
        "CURSOR_RECOVERY begin mode={}",
        if recovery == Recovery::ParentExited {
            "exit_full_reset"
        } else {
            "show_only"
        }
    ));
    unsafe {
        if MagInitialize() == 0 {
            crate::diagnostics::line("CURSOR_RECOVERY failed=MagInitialize");
            return false;
        }
        let restored = recover_cursor(
            recovery,
            || MagShowSystemCursor(1) != 0,
            || SystemParametersInfoW(0x57, 0, null_mut(), 0) != 0,
        );
        if restored && recovery == Recovery::Unresponsive {
            signal(parent);
        }
        MagUninitialize();
        crate::diagnostics::line(&format!(
            "CURSOR_RECOVERY end success={restored} elapsed_ms={}",
            now_ms().saturating_sub(started)
        ));
        restored
    }
}
fn another_main() -> bool {
    unsafe {
        let mutex = OpenMutexW(
            0x100000,
            0,
            wide("Local\\InterestingMouse.Rust.SingleInstance").as_ptr(),
        );
        if mutex == 0 {
            false
        } else {
            CloseHandle(mutex);
            true
        }
    }
}
fn ready_name(parent: u32) -> Vec<u16> {
    wide(&format!(
        "Local\\InterestingMouse.Rust.WatchdogReady.{parent}"
    ))
}

/// A successful spawn alone does not mean the watchdog can observe our process.
pub(crate) struct Guard(std::process::Child);
impl Guard {
    pub(crate) fn start(data: &Path, presenter: Handle, ui: Handle) -> Result<Self, String> {
        let mut command =
            std::process::Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
        command
            .arg("--watchdog")
            .arg(std::process::id().to_string())
            .arg("--data-dir")
            .arg(data)
            .arg("--watchdog-presenter")
            .arg(presenter.to_string())
            .arg("--watchdog-ui")
            .arg(ui.to_string());
        Self::launch(command)
    }

    fn launch(mut command: std::process::Command) -> Result<Self, String> {
        use std::os::windows::io::AsRawHandle;
        #[link(name = "kernel32")]
        extern "system" {
            fn WaitForMultipleObjects(
                count: u32,
                handles: *const Handle,
                all: i32,
                timeout: u32,
            ) -> u32;
        }
        let ready = unsafe { CreateEventW(null(), 0, 0, ready_name(std::process::id()).as_ptr()) };
        if ready == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let result = command
            .creation_flags(0x08000000)
            .spawn()
            .map_err(|e| format!("无法启动恢复进程。{e}"))
            .and_then(|child| {
                let handles = [child.as_raw_handle() as Handle, ready];
                if unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, 5000) } != 1 {
                    return Err("恢复进程未就绪，已取消接管鼠标。".into());
                }
                Ok(Self(child))
            });
        unsafe {
            CloseHandle(ready);
        }
        result
    }

    pub(crate) fn check(&mut self) -> Result<(), String> {
        match self.0.try_wait() {
            Ok(None) => Ok(()),
            _ => Err("恢复进程已停止，正在退出并还原桌面。".into()),
        }
    }
}

pub fn watchdog(parent: u32, data: &Path, presenter: Handle, ui: Handle) {
    let process = unsafe { OpenProcess(0x00101000, 0, parent) };
    if process == 0 {
        crate::diagnostics::line(&format!(
            "WATCHDOG_ERROR parent={parent} open_process={}",
            std::io::Error::last_os_error()
        ));
        return;
    }
    let (mut display, mut main) = (Hang::new(now_ms()), Hang::new(now_ms()));
    let pointer_perf_event =
        unsafe { CreateEventW(null(), 0, 0, pointer_perf_event_name(parent).as_ptr()) };
    notify_event(&ready_name(parent));
    let mut resources = ResourceAlerts::default();
    let mut next_resource_sample = now_ms().saturating_add(60_000);
    let mut ui_covered = false;
    loop {
        let result = unsafe { WaitForSingleObject(process, 1000) };
        if result == 0 {
            break;
        }
        if result == u32::MAX {
            let mut code = 259;
            let read = unsafe { GetExitCodeProcess(process, &mut code) } != 0;
            if read && code != 259 {
                break;
            }
            thread::sleep(Duration::from_secs(1));
        }
        if pointer_perf_event != 0 && unsafe { WaitForSingleObject(pointer_perf_event, 0) } == 0 {
            crate::diagnostics::line(&format!(
                "PERF_ALERT parent={parent} metric=pointer_p99_ms threshold_exceeded=50"
            ));
        }
        if now_ms() >= next_resource_sample {
            resources.sample(parent, process);
            next_resource_sample = now_ms().saturating_add(60_000);
        }
        if presenter != 0 {
            match display.observe(responsive(presenter), now_ms()) {
                Change::Hung => {
                    crate::diagnostics::line(
                        "EVENT watchdog presenter hung >=4000ms recovery=show_only",
                    );
                    let restored = restore(parent, data, Recovery::Unresponsive);
                    crate::diagnostics::line(&format!(
                        "EVENT watchdog presenter cursor_shown={restored}"
                    ));
                }
                Change::Recovered => crate::diagnostics::line(&format!(
                    "EVENT watchdog presenter recovered after {}ms",
                    display.duration
                )),
                Change::None => {}
            }
        }
        if ui != 0 && ui != presenter {
            match main.observe(responsive(ui), now_ms()) {
                Change::Hung => {
                    crate::diagnostics::line("EVENT watchdog UI hung >=4000ms");
                    let mut owner = 0;
                    unsafe { GetWindowThreadProcessId(ui, &mut owner) };
                    if owner == parent {
                        // Discard stale gestures as soon as the window pumps messages again.
                        unsafe { platform::PostMessageW(ui, CANCEL_HUNG_REVEAL, 0, 0) };
                        let restored = crate::reveal::restore_hung_windows(data, parent);
                        crate::diagnostics::line(&format!(
                            "EVENT watchdog UI hung windows_restored={restored}"
                        ));
                    }
                    ui_covered = display.hung;
                    if !display.hung && !visible(presenter) {
                        ui_covered = true;
                        restore(parent, data, Recovery::Unresponsive);
                    }
                    crate::diagnostics::line(&format!(
                        "EVENT watchdog UI pointer_visible={} recovery_attempted={ui_covered}",
                        visible(presenter)
                    ));
                }
                Change::Recovered => {
                    ui_covered = false;
                    crate::diagnostics::line(&format!(
                        "EVENT watchdog UI recovered after {}ms",
                        main.duration
                    ));
                }
                Change::None
                    if main.hung && !ui_covered && !display.hung && !visible(presenter) =>
                {
                    ui_covered = true;
                    let shown = restore(parent, data, Recovery::Unresponsive);
                    crate::diagnostics::line(&format!(
                        "EVENT watchdog UI still hung and overlay disappeared; cursor_shown={shown}"
                    ));
                }
                _ => {}
            }
            if display.hung && main.hung {
                ui_covered = true;
            }
        }
    }
    let mut code = u32::MAX;
    let exited_at = crate::diagnostics::exit_unix_ms(process);
    unsafe {
        GetExitCodeProcess(process, &mut code);
        CloseHandle(process);
        if pointer_perf_event != 0 {
            CloseHandle(pointer_perf_event);
        }
    }
    // Persist independently of cursor ownership and restoration success.
    crate::diagnostics::line(&format!(
        "PARENT_EXIT parent={parent} code=0x{code:08x} ended_at_unix_ms={exited_at:?} reason={}",
        exit_kind(code)
    ));
    // A newer Rust instance may already own the same desktop. Never reset its slots.
    for _ in 0..40 {
        if !another_main() {
            if owns_lease(parent, data) {
                let restored = restore(parent, data, Recovery::ParentExited);
                if restored {
                    let _ = std::fs::remove_file(data.join("rust-cursor-lease.json"));
                }
                crate::diagnostics::line(&format!(
                    "EVENT watchdog parent exited code=0x{code:08x} cursor_restored={restored}"
                ));
            }
            crate::reveal::restore_orphaned_windows(data);
            return;
        }
        thread::sleep(Duration::from_millis(50));
    }
    crate::diagnostics::line("WATCHDOG_RESTORE skipped=new_instance_owns_desktop");
}
fn exit_kind(code: u32) -> &'static str {
    match code {
        0 => "zero_exit_check_parent_EXIT_record",
        1 => "error_or_external_termination",
        0xc0000005 => "access_violation",
        0xc00000fd => "stack_overflow",
        0xc0000374 => "heap_corruption",
        0xc0000409 => "fail_fast",
        0x40010004 => "debugger_or_external_termination",
        0xc000013a => "control_c_or_session_end",
        _ => "unknown_exit_code",
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn handle_growth_alert_requires_ten_consecutive_increases() {
        let mut trend = HandleTrend::default();
        for count in 20..=29 {
            assert!(!trend.observe(count));
        }
        assert!(trend.observe(30));
        assert!(!trend.observe(31));
        assert!(!trend.observe(31));
        for count in 32..=40 {
            assert!(!trend.observe(count));
        }
        assert!(trend.observe(41));
    }

    #[test]
    fn pointer_performance_alert_reaches_watchdog_once() {
        let pid = std::process::id();
        let name = pointer_perf_event_name(pid);
        let event = unsafe { CreateEventW(null(), 0, 0, name.as_ptr()) };
        assert_ne!(event, 0);
        assert_eq!(unsafe { WaitForSingleObject(event, 0) }, 258);
        signal_pointer_perf_alert(pid);
        assert_eq!(unsafe { WaitForSingleObject(event, 0) }, 0);
        assert_eq!(unsafe { WaitForSingleObject(event, 0) }, 258);
        unsafe { CloseHandle(event) };
    }

    #[test]
    fn hung_presenter_restoration_never_enters_blocking_scheme_reload() {
        assert!(recover_cursor(
            Recovery::Unresponsive,
            || true,
            || panic!("live hang must not reload system cursors")
        ));
        assert!(!recover_cursor(
            Recovery::Unresponsive,
            || false,
            || panic!("show failure must not escalate to global reload")
        ));
    }
    #[test]
    fn ended_process_still_restores_slots_even_when_show_fails() {
        let reset = std::cell::Cell::new(false);
        assert!(!recover_cursor(
            Recovery::ParentExited,
            || false,
            || {
                reset.set(true);
                true
            }
        ));
        assert!(reset.get());
        assert!(recover_cursor(Recovery::ParentExited, || true, || true));
        assert!(!recover_cursor(Recovery::ParentExited, || true, || false));
    }
    #[test]
    fn source_hang_threshold_reports_once_and_recovers() {
        let mut h = Hang::new(100);
        assert_eq!(h.observe(false, 4099), Change::None);
        assert_eq!(h.observe(false, 4100), Change::Hung);
        assert_eq!(h.observe(false, 5100), Change::None);
        assert_eq!(h.observe(true, 6100), Change::Recovered);
        assert_eq!(h.duration, 6000);
        assert_eq!(h.observe(false, 10099), Change::None);
        assert_eq!(h.observe(false, 10100), Change::Hung);
    }
    #[test]
    fn source_lease_is_pid_scoped_and_named_signal_is_auto_reset() {
        assert!(!take_cursor_restored());
        signal(std::process::id());
        assert!(take_cursor_restored());
        assert!(!take_cursor_restored());
    }
}

#[cfg(test)]
mod guard_tests {
    use super::*;
    #[test]
    #[ignore = "spawned by readiness_and_exit_are_checked"]
    fn ready_fixture() {
        let Ok(parent) = std::env::var("IM_GUARD_TEST_PARENT") else {
            return;
        };
        notify_event(&ready_name(parent.parse().unwrap()));
        let mut signal = [0u8];
        let _ = std::io::Read::read_exact(&mut std::io::stdin(), &mut signal);
    }
    #[test]
    fn readiness_and_exit_are_checked() {
        use std::process::{Command, Stdio};
        let fixture = || {
            let mut c = Command::new(std::env::current_exe().unwrap());
            c.args([
                "--exact",
                "native::watchdog::guard_tests::ready_fixture",
                "--ignored",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .env_remove("IM_GUARD_TEST_PARENT");
            c
        };
        assert!(Guard::launch(Command::new(
            std::env::temp_dir().join("absent-watchdog-test/none.exe")
        ))
        .is_err());
        assert!(Guard::launch(fixture()).is_err());
        let mut cmd = fixture();
        cmd.env("IM_GUARD_TEST_PARENT", std::process::id().to_string());
        let mut guard = Guard::launch(cmd).unwrap();
        guard.check().unwrap();
        drop(guard.0.stdin.take());
        guard.0.wait().unwrap();
        assert!(guard.check().is_err());
    }
}
