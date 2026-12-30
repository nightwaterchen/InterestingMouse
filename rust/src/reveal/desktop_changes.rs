//! Desktop changes invalidate pixels; notifications never run a capture themselves.
use super::native::{self, Handle};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex, OnceLock, Weak,
    },
    thread,
    time::Duration,
};
struct Watch {
    desktop: Handle,
    changed: Weak<AtomicU64>,
}
fn hooks() -> &'static Mutex<HashMap<Handle, Watch>> {
    static HOOKS: OnceLock<Mutex<HashMap<Handle, Watch>>> = OnceLock::new();
    HOOKS.get_or_init(|| Mutex::new(HashMap::new()))
}
#[link(name = "user32")]
unsafe extern "system" {
    fn SetWinEventHook(
        min: u32,
        max: u32,
        module: Handle,
        callback: Option<unsafe extern "system" fn(Handle, u32, Handle, i32, i32, u32, u32)>,
        process: u32,
        thread: u32,
        flags: u32,
    ) -> Handle;
    fn UnhookWinEvent(hook: Handle) -> i32;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn FindFirstChangeNotificationW(path: *const u16, subtree: i32, filter: u32) -> Handle;
    fn FindNextChangeNotification(handle: Handle) -> i32;
    fn FindCloseChangeNotification(handle: Handle) -> i32;
    fn WaitForSingleObject(handle: Handle, milliseconds: u32) -> u32;
}
unsafe extern "system" fn event(
    hook: Handle,
    change: u32,
    window: Handle,
    object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    if window == 0
        || !matches!(object, 0 | -4)
        || !matches!(
            change,
            0x8000 | 0x8001 | 0x8002 | 0x8003 | 0x8004 | 0x800b | 0x800c
        )
    {
        return;
    }
    if let Ok(map) = hooks().try_lock() {
        if let Some(watch) = map.get(&hook) {
            if window == watch.desktop || unsafe { native::GetAncestor(window, 2) } == watch.desktop
            {
                if let Some(changed) = watch.changed.upgrade() {
                    changed.store(native::tick(), Ordering::Release);
                }
            }
        }
    }
}
pub struct DesktopChanges {
    pub desktop: Handle,
    pub providers: Vec<u32>,
    hooks: Vec<Handle>,
    changed: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
}
impl DesktopChanges {
    pub fn new(desktop: Handle) -> Self {
        Self::with_providers(desktop, &[])
    }
    pub fn with_providers(desktop: Handle, providers: &[u32]) -> Self {
        let changed = Arc::new(AtomicU64::new(0));
        let desktop_pid = native::process_id(desktop);
        let mut watched_pids = Vec::with_capacity(1 + providers.len());
        if desktop_pid != 0 {
            watched_pids.push(desktop_pid);
        }
        for &pid in providers {
            if pid != 0 && !watched_pids.contains(&pid) {
                watched_pids.push(pid);
            }
        }
        let mut installed = Vec::new();
        for pid in watched_pids {
            let hook = unsafe { SetWinEventHook(0x8000, 0x800c, 0, Some(event), pid, 0, 0) };
            if hook != 0 {
                if let Ok(mut registry) = hooks().lock() {
                    registry.insert(
                        hook,
                        Watch {
                            desktop,
                            changed: Arc::downgrade(&changed),
                        },
                    );
                }
                installed.push(hook);
            }
        }
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let signal = changed.clone();
        let _ = thread::Builder::new()
            .name("Rust desktop file notifications".into())
            .spawn(move || {
                let mut handles = Vec::new();
                use windows::Win32::{
                    System::Com::CoTaskMemFree,
                    UI::Shell::{
                        FOLDERID_Desktop, FOLDERID_PublicDesktop, SHGetKnownFolderPath,
                        KF_FLAG_DEFAULT,
                    },
                };
                for folder in [&FOLDERID_Desktop, &FOLDERID_PublicDesktop] {
                    unsafe {
                        if let Ok(path) = SHGetKnownFolderPath(folder, KF_FLAG_DEFAULT, None) {
                            let handle = FindFirstChangeNotificationW(path.0, 0, 1 | 2 | 0x10);
                            CoTaskMemFree(Some(path.0.cast()));
                            if handle != 0 && handle != -1 && !handles.contains(&handle) {
                                handles.push(handle);
                            }
                        }
                    }
                }
                while !stopped.load(Ordering::Acquire) {
                    for &handle in &handles {
                        unsafe {
                            if WaitForSingleObject(handle, 0) == 0 {
                                signal.store(native::tick(), Ordering::Release);
                                FindNextChangeNotification(handle);
                            }
                        }
                    }
                    thread::sleep(Duration::from_millis(100));
                }
                for handle in handles {
                    unsafe {
                        FindCloseChangeNotification(handle);
                    }
                }
            });
        Self {
            desktop,
            providers: providers.to_vec(),
            hooks: installed,
            changed,
            stop,
        }
    }
    pub fn is_due(&self, now: u64) -> bool {
        self.is_due_after(now, 120)
    }
    pub fn changed(&self) {
        self.changed.store(native::tick(), Ordering::Release);
    }
    pub fn is_due_after(&self, now: u64, quiet_ms: u64) -> bool {
        let at = self.changed.load(Ordering::Acquire);
        at != 0 && now.saturating_sub(at) >= quiet_ms
    }
    pub fn acknowledge(&self) {
        self.changed.store(0, Ordering::Release);
    }
}
impl Drop for DesktopChanges {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        for &hook in &self.hooks {
            unsafe {
                UnhookWinEvent(hook);
            }
            if let Ok(mut map) = hooks().lock() {
                map.remove(&hook);
            }
        }
    }
}
