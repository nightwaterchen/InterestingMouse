use super::{
    interaction::WindowEntry,
    native::{self, Handle},
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const LEDGER_FILE: &str = "rust-desktop-hold-ledger.json";

struct Held {
    window: Handle,
    pid: u32,
    class: String,
    above: Handle,
    above_pid: u32,
    order: usize,
    minimized: bool,
    topmost: bool,
    widget: bool,
}
pub struct HoldToFront {
    ledger: PathBuf,
    previous: Handle,
    held: Vec<Held>,
    next: u64,
}
impl HoldToFront {
    pub fn new(data_dir: &Path) -> Self {
        let ledger = data_dir.join(LEDGER_FILE);
        let _ = recover(&ledger);
        Self {
            ledger,
            previous: 0,
            held: Vec::new(),
            next: 0,
        }
    }
    pub fn begin(&mut self, windows: &[WindowEntry]) {
        if !self.held.is_empty() {
            return;
        }
        self.previous = unsafe { native::GetForegroundWindow() };
        let order = native::windows();
        for w in windows {
            if native::is_desktop(w.handle) {
                continue;
            }
            let above = visible_above(w.handle);
            self.held.push(Held {
                window: w.handle,
                pid: w.pid,
                class: native::class(w.handle),
                above,
                above_pid: native::process_id(above),
                order: order
                    .iter()
                    .position(|&h| h == w.handle)
                    .unwrap_or(usize::MAX),
                minimized: unsafe { native::IsIconic(w.handle) != 0 },
                topmost: unsafe { native::GetWindowLongW(w.handle, -20) & 8 != 0 },
                widget: w.widget,
            });
        }
        if let Err(error) = self.flush_ledger() {
            crate::diagnostics::line(&format!("Desktop hold journal write failed: {error}"));
            self.held.clear();
            self.previous = 0;
            return;
        }
        self.raise();
        self.next = native::tick() + 250;
    }
    fn flush_ledger(&self) -> Result<(), String> {
        let entries: Vec<_> = self
            .held
            .iter()
            .filter(|h| !h.widget)
            .map(|h| {
                json!({
                    "window": h.window,
                    "pid": h.pid,
                    "class": h.class,
                    "above": h.above,
                    "abovePid": h.above_pid,
                    "order": h.order,
                    "minimized": h.minimized,
                    "topmost": h.topmost,
                })
            })
            .collect();
        if entries.is_empty() {
            return remove_ledger(&self.ledger);
        }
        if let Some(parent) = self.ledger.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let pid = unsafe { native::GetCurrentProcessId() };
        let doc = json!({
            "owner": pid,
            "start": native::process_start(pid),
            "previous": self.previous,
            "entries": entries,
        });
        let temp = self
            .ledger
            .with_extension(format!("json.{}.tmp", std::process::id()));
        std::fs::write(&temp, serde_json::to_vec(&doc).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        let res = crate::platform::replace_file(&temp, &self.ledger);
        if res.is_err() {
            let _ = std::fs::remove_file(&temp);
        }
        res
    }
    fn raise(&self) {
        for h in self.held.iter().rev() {
            if native::process_id(h.window) != h.pid {
                continue;
            }
            unsafe {
                if h.minimized {
                    native::ShowWindow(h.window, 9);
                }
            }
            self.lift(h);
        }
        if let Some(h) = self.held.iter().find(|h| !h.widget) {
            native::activate_window(h.window);
        }
        for h in self.held.iter().filter(|h| h.widget).rev() {
            self.lift(h);
        }
    }
    fn lift(&self, h: &Held) {
        if native::process_id(h.window) != h.pid {
            return;
        }
        unsafe {
            native::SetWindowPos(h.window, -1, 0, 0, 0, 0, 0x13 | 0x40 | 0x4000);
            if h.widget {
                if native::GetWindowLongW(h.window, -20) & 8 == 0 {
                    let style = native::GetWindowLongW(h.window, -20);
                    native::SetWindowLongPtrW(h.window, -20, (style | 8) as isize);
                    native::SetWindowPos(h.window, -1, 0, 0, 0, 0, 0x13 | 0x40 | 0x20 | 0x4000);
                }
            } else if !h.topmost {
                // Foreign windows leave the topmost band in the same ordered request pair.
                // Always enqueue the first removal, even when ASYNCWINDOWPOS has not applied yet.
                for attempt in 0..3 {
                    if attempt > 0 && native::GetWindowLongW(h.window, -20) & 8 == 0 {
                        break;
                    }
                    native::SetWindowPos(h.window, -2, 0, 0, 0, 0, 0x13 | 0x4000);
                }
            }
        }
    }
    pub fn tick(&mut self) {
        for h in self.held.iter().filter(|h| h.widget) {
            if unsafe {
                native::IsWindowVisible(h.window) != 0
                    && native::GetWindowLongW(h.window, -20) & 8 == 0
            } {
                self.lift(h);
            }
        }
        let now = native::tick();
        if now < self.next || self.held.is_empty() {
            return;
        }
        self.next = now + 250;
        let foreground = unsafe { native::GetForegroundWindow() };
        if foreground != 0
            && native::process_id(foreground) != unsafe { native::GetCurrentProcessId() }
            && !self.held.iter().any(|h| h.window == foreground)
        {
            // Preserve a held application's current Z order and focus after user clicks.
            for window in native::windows().into_iter().rev() {
                if let Some(h) = self.held.iter().find(|h| h.window == window) {
                    if unsafe { native::IsIconic(window) == 0 } {
                        self.lift(h);
                    }
                }
            }
        }
    }
    pub fn active(&self) -> bool {
        !self.held.is_empty()
    }
    pub fn end(&mut self) {
        if self.previous != 0
            && !self.held.is_empty()
            && !self.held.iter().any(|h| h.window == self.previous)
            && unsafe {
                native::IsWindowVisible(self.previous) != 0 && native::IsIconic(self.previous) == 0
            }
        {
            native::activate_window(self.previous);
        }
        restore_order(&self.held, self.previous);
        self.held.clear();
        self.previous = 0;
        let _ = remove_ledger(&self.ledger);
    }
}
impl Drop for HoldToFront {
    fn drop(&mut self) {
        self.end();
    }
}
fn restore_order(entries: &[Held], previous: Handle) -> usize {
    // Restore the original anchor before any held windows that depended on
    // it. The lift order is based on interaction priority, not the old Z order.
    let mut ordered: Vec<_> = entries.iter().collect();
    ordered.sort_by_key(|h| h.order);
    ordered
        .into_iter()
        .filter(|h| restore_entry(h, previous))
        .count()
}
fn restore_entry(h: &Held, previous: Handle) -> bool {
    if unsafe { native::IsWindow(h.window) == 0 } || native::process_id(h.window) != h.pid {
        return false;
    }
    if !h.widget && !h.class.is_empty() && native::class(h.window) != h.class {
        return false;
    }
    let valid_anchor = h.above != h.window
        && h.above != 0
        && unsafe { native::IsWindow(h.above) != 0 && native::IsWindowVisible(h.above) != 0 }
        && (h.above_pid == 0 || native::process_id(h.above) == h.above_pid);
    if h.topmost {
        let mut restored = false;
        if h.minimized && unsafe { native::IsIconic(h.window) == 0 } {
            unsafe { native::ShowWindow(h.window, 7) }; // SW_SHOWMINNOACTIVE
            restored = true;
        }
        // Both windows must still belong to the original topmost band.
        // Moving behind a normal window would demote the held window.
        if valid_anchor
            && unsafe {
                native::GetWindowLongW(h.above, -20) & 8 != 0
                    && native::GetWindowLongW(h.window, -20) & 8 != 0
            }
        {
            restored |= unsafe {
                native::SetWindowPos(h.window, h.above, 0, 0, 0, 0, 0x13 | 0x0200 | 0x4000) != 0
            };
        }
        return restored;
    }
    let mut anchor = if valid_anchor {
        h.above
    } else {
        if unsafe { native::IsWindow(previous) != 0 } {
            previous
        } else {
            0
        }
    };
    if anchor == h.window || unsafe { native::GetWindowLongW(anchor, -20) & 8 != 0 } {
        anchor = 0;
    }
    unsafe {
        native::SetWindowPos(h.window, -2, 0, 0, 0, 0, 0x13 | 0x0200 | 0x4000);
        if h.minimized {
            native::ShowWindow(h.window, 6);
        } else {
            native::SetWindowPos(h.window, anchor, 0, 0, 0, 0, 0x13 | 0x0200 | 0x4000);
        }
    }
    true
}
fn remove_ledger(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}
pub fn recover(path: &Path) -> usize {
    recover_for(path, None)
}

pub(super) fn recover_for(path: &Path, hung_owner: Option<(u32, u64)>) -> usize {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) => {
            if e.kind() != std::io::ErrorKind::NotFound {
                crate::diagnostics::line(&format!("Desktop hold journal read failed: {e}"));
            }
            return 0;
        }
    };
    let Ok(doc) = serde_json::from_slice::<Value>(&bytes) else {
        if hung_owner.is_none() {
            let _ = remove_ledger(path);
        }
        return 0;
    };
    if let Some(owner) = hung_owner {
        if !super::matches_hung_owner(&doc, owner) {
            return 0;
        }
    } else if let Some(pid) = doc["owner"].as_u64().and_then(|p| u32::try_from(p).ok()) {
        if pid != 0 && native::journal_owner_may_be_running(pid, doc["start"].as_u64()) {
            return 0;
        }
    }
    let previous = doc["previous"].as_i64().unwrap_or(0) as Handle;
    let mut held_entries = Vec::new();
    if let Some(entries) = doc["entries"].as_array() {
        for (index, item) in entries.iter().enumerate() {
            let held = Held {
                window: item["window"].as_i64().unwrap_or(0) as Handle,
                pid: item["pid"].as_u64().unwrap_or(0) as u32,
                class: item["class"].as_str().unwrap_or_default().to_owned(),
                above: item["above"].as_i64().unwrap_or(0) as Handle,
                above_pid: item["abovePid"].as_u64().unwrap_or(0) as u32,
                order: item["order"].as_u64().unwrap_or(index as u64) as usize,
                minimized: item["minimized"].as_bool().unwrap_or(false),
                topmost: item["topmost"].as_bool().unwrap_or(false),
                widget: false,
            };
            if held.window != 0 {
                held_entries.push(held);
            }
        }
    }
    let restored = restore_order(&held_entries, previous);
    if hung_owner.is_none() {
        let _ = remove_ledger(path);
    }
    restored
}
fn visible_above(window: Handle) -> Handle {
    let mut above = unsafe { native::GetWindow(window, 3) };
    for _ in 0..10000 {
        if above == 0 || unsafe { native::IsWindowVisible(above) != 0 } {
            return above;
        }
        above = unsafe { native::GetWindow(above, 3) };
    }
    0
}

#[cfg(test)]
#[test]
#[ignore = "test-owned windows on a private Windows desktop"]
fn hold_restores_minimized_windows_in_both_z_bands() {
    use crate::platform::LayeredWindow;
    let _desktop = super::desktop_scene::private_test_desktop();
    let _dpi = native::DpiContext::physical();
    let dir = std::env::temp_dir().join(format!("im-hold-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();

    for (top, watchdog) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut window = LayeredWindow::new("IM.Test.HoldToFront", false).unwrap();
        window
            .present(&vec![255; 160 * 120 * 4], 160, 120, 60, 120, 255)
            .unwrap();
        let h = window.hwnd;
        unsafe {
            native::SetWindowPos(h, if top { -1 } else { -2 }, 0, 0, 0, 0, 0x13);
            native::ShowWindow(h, 6);
        }
        let state = || unsafe {
            (
                native::IsIconic(h) != 0,
                native::GetWindowLongW(h, -20) & 8 != 0,
            )
        };
        let before = state();
        let mut hold = HoldToFront::new(&dir);
        let bounds = native::raw_bounds(h);
        let entry = WindowEntry {
            handle: h,
            pid: std::process::id(),
            name: "example".into(),
            bounds: bounds.unwrap(),
            activated: 0,
            first_seen: 0,
            widget: false,
            ready: false,
        };
        hold.begin(&[entry]);
        let on = state();
        assert_eq!(hold.held.len(), 1);
        if watchdog {
            assert_eq!(super::restore_hung_windows(&dir, std::process::id()), 1);
            assert_eq!(state(), before);
            assert!(dir.join(LEDGER_FILE).is_file());
        }
        hold.end();
        let after = state();
        assert_eq!(before, (true, top));
        assert_eq!(on, (false, top));
        assert_eq!(after, before);
        assert!(!dir.join(LEDGER_FILE).exists());
    }
    std::fs::remove_dir(dir).unwrap();
}

#[cfg(test)]
#[test]
#[ignore = "test-owned windows on a private Windows desktop"]
fn hold_restores_topmost_anchor_chain_on_end_and_watchdog() {
    use crate::platform::LayeredWindow;
    let _desktop = super::desktop_scene::private_test_desktop();
    let _dpi = native::DpiContext::physical();
    let dir = std::env::temp_dir().join(format!("im-hold-order-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for watchdog in [false, true] {
        let mut a = LayeredWindow::new("IM.Test.HoldA", false).unwrap();
        let mut b = LayeredWindow::new("IM.Test.HoldB", false).unwrap();
        let mut c = LayeredWindow::new("IM.Test.HoldC", false).unwrap();
        for w in [&mut a, &mut b, &mut c] {
            w.present(&vec![255; 160 * 120 * 4], 160, 120, 60, 120, 255)
                .unwrap();
            unsafe { native::SetWindowPos(w.hwnd, -1, 0, 0, 0, 0, 0x13) };
        }
        let entry = |handle| WindowEntry {
            handle,
            pid: std::process::id(),
            name: "example".into(),
            bounds: native::raw_bounds(handle).unwrap(),
            activated: 0,
            first_seen: 0,
            widget: false,
            ready: false,
        };
        let check = || {
            assert_eq!(visible_above(a.hwnd), b.hwnd);
            assert_eq!(visible_above(b.hwnd), c.hwnd);
            for h in [a.hwnd, b.hwnd, c.hwnd] {
                assert_ne!(unsafe { native::GetWindowLongW(h, -20) & 8 }, 0);
            }
        };
        check();
        let mut hold = HoldToFront::new(&dir);
        // The hold priority reverses the original topmost order.
        hold.begin(&[entry(a.hwnd), entry(b.hwnd)]);
        assert_eq!(visible_above(c.hwnd), b.hwnd);
        if watchdog {
            assert_eq!(super::restore_hung_windows(&dir, std::process::id()), 2);
            check();
        }
        hold.end();
        check();
        assert!(!dir.join(LEDGER_FILE).exists());
    }
    std::fs::remove_dir(dir).unwrap();
}
