//! Compatibility holes are changed on one worker and journalled before mutation.
use super::{
    native::{self, Handle},
    Point, Rect,
};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::Path,
    sync::{
        mpsc::{self, Sender},
        Arc, Mutex,
    },
    thread,
};
#[derive(Clone)]
struct Request {
    desktop_surface: Handle,
    scene: Arc<super::desktop_scene::DesktopScene>,
    rects: Vec<Rect>,
    protected: Vec<Handle>,
}
#[derive(Default)]
struct Pending {
    generation: u64,
    request: Option<Request>,
}
enum Command {
    Wake(u64),
    Clear(Option<Sender<()>>),
    Stop,
}
struct Saved {
    pid: u32,
    class: String,
    data: Vec<u8>,
    has_region: bool,
}
impl Saved {
    fn matches(&self, w: Handle) -> bool {
        (unsafe { native::IsWindow(w) != 0 })
            && native::process_id(w) == self.pid
            && native::class(w) == self.class
    }
}
pub struct Passthrough {
    tx: Sender<Command>,
    pending: Arc<Mutex<Pending>>,
}
fn region_data(region: Handle) -> Vec<u8> {
    unsafe {
        let n = native::GetRegionData(region, 0, std::ptr::null_mut());
        let mut bytes = vec![0; n as usize];
        if n != 0 && native::GetRegionData(region, n, bytes.as_mut_ptr()) == n {
            bytes
        } else {
            Vec::new()
        }
    }
}
fn from_data(bytes: &[u8]) -> Handle {
    if bytes.is_empty() {
        return 0;
    }
    unsafe { native::ExtCreateRegion(std::ptr::null(), bytes.len() as u32, bytes.as_ptr()) }
}
fn encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}
fn decode(s: &str) -> Option<Vec<u8>> {
    if !s.is_ascii() || s.len() % 2 != 0 || s.len() > 32 * 1024 * 1024 {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}
fn flush(path: &Path, saved: &HashMap<Handle, Saved>) -> Result<(), String> {
    if saved.is_empty() {
        match std::fs::remove_file(path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.to_string()),
        }
        return Ok(());
    }
    let pid = unsafe { native::GetCurrentProcessId() };
    let entries:Vec<_>=saved.iter().map(|(w,s)|json!({"window":*w,"pid":s.pid,"class":s.class,"region":encode(&s.data),"hadRegion":s.has_region,"added":0})).collect();
    let document = json!({"owner":pid,"start":native::process_start(pid),"entries":entries});
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    write_document(path, &document)
}
fn write_document(path: &Path, document: &Value) -> Result<(), String> {
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(
        &temp,
        serde_json::to_vec(document).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    std::fs::rename(&temp, path).map_err(|e| e.to_string())
}
/// Startup and exit recovery never touch a live owner.
pub fn recover(path: &Path) -> usize {
    recover_for(path, None)
}

pub(super) fn recover_for(path: &Path, hung_owner: Option<(u32, u64)>) -> usize {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) => {
            if e.kind() != std::io::ErrorKind::NotFound {
                crate::diagnostics::line(&format!("Desktop passthrough journal read failed: {e}"));
            }
            return 0;
        }
    };
    let document = serde_json::from_slice::<Value>(&bytes).ok();
    if let Some(owner) = hung_owner {
        if !document
            .as_ref()
            .is_some_and(|doc| doc["entries"].is_array() && super::matches_hung_owner(doc, owner))
        {
            return 0;
        }
    } else if let Some(doc) = &document {
        if let Some(pid) = doc["owner"].as_u64().and_then(|p| u32::try_from(p).ok()) {
            if pid != 0 && native::journal_owner_may_be_running(pid, doc["start"].as_u64()) {
                return 0;
            }
        }
    }
    let Some(doc) = document.filter(|doc| doc["entries"].is_array()) else {
        // Keep the original bytes for inspection. Never reuse an earlier backup name.
        for suffix in 0u32.. {
            let archive = path.with_extension(format!(
                "corrupt-{}-{}-{suffix}",
                std::process::id(),
                native::tick()
            ));
            match archive.try_exists() {
                Ok(true) => continue,
                Ok(false) => match std::fs::rename(path, &archive) {
                    Ok(()) => crate::diagnostics::line(&format!(
                        "Archived unreadable desktop passthrough journal at {}",
                        archive.display()
                    )),
                    Err(e) => crate::diagnostics::line(&format!(
                        "Desktop passthrough journal archive failed: {e}"
                    )),
                },
                Err(e) => crate::diagnostics::line(&format!(
                    "Desktop passthrough journal archive unavailable: {e}"
                )),
            }
            break;
        }
        return 0;
    };
    let mut restored = 0;
    let mut remaining = Vec::new();
    for e in doc["entries"].as_array().into_iter().flatten() {
        let w = e["window"].as_i64().unwrap_or(0) as Handle;
        let pid = e["pid"].as_u64().unwrap_or(0) as u32;
        let class = e["class"].as_str().unwrap_or("");
        if unsafe { native::IsWindow(w) == 0 }
            || native::process_id(w) != pid
            || native::class(w) != class
        {
            continue;
        }
        let mut ok = true;
        let added = e["added"].as_i64().unwrap_or(0) as i32;
        if added != 0 {
            unsafe {
                native::SetWindowLongPtrW(
                    w,
                    -20,
                    (native::GetWindowLongW(w, -20) & !added) as isize,
                );
                native::RedrawWindow(w, std::ptr::null(), 0, 0x185);
            }
        }
        let had = e["hadRegion"].as_bool().unwrap_or(false);
        let bytes = decode(e["region"].as_str().unwrap_or("")).unwrap_or_default();
        let region = from_data(&bytes);
        if had && region == 0 {
            ok = false
        } else if unsafe { native::SetWindowRgn(w, region, 1) } == 0 {
            if region != 0 {
                unsafe { native::DeleteObject(region) };
            }
            ok = false;
        }
        if ok {
            restored += 1;
        } else {
            remaining.push(e.clone());
        }
    }
    // The live worker still owns its journal and will clear it on cancellation.
    if hung_owner.is_some() {
        return restored;
    }
    if remaining.is_empty() {
        let _ = std::fs::remove_file(path);
    } else if remaining.len() != doc["entries"].as_array().unwrap().len() {
        let mut doc = doc;
        doc["entries"] = Value::Array(remaining);
        if let Err(e) = write_document(path, &doc) {
            crate::diagnostics::line(&format!("Desktop passthrough journal update failed: {e}"));
        }
    }
    restored
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::LayeredWindow;
    use std::fs;
    use std::{os::windows::process::CommandExt, process::Command};
    use windows::Win32::UI::WindowsAndMessaging::{GWL_EXSTYLE, WS_EX_LAYERED, WS_EX_TRANSPARENT};

    #[test]
    fn corrupt_journal_is_preserved_and_worker_keeps_serving_requests() {
        let dir = std::env::temp_dir().join(format!(
            "passthrough-corrupt-{}-{}",
            std::process::id(),
            native::tick()
        ));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("rust-desktop-passthrough-ledger.json");
        fs::write(&path, b"{").unwrap();
        let worker = Passthrough::new(&dir).unwrap();
        for _ in 0..2 {
            let (tx, rx) = mpsc::channel();
            worker.request_clear(Some(tx));
            rx.recv_timeout(std::time::Duration::from_secs(3)).unwrap();
        }
        assert!(!path.exists());
        let archives: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|f| f.unwrap().path())
            .collect();
        assert_eq!(archives.len(), 1);
        assert_eq!(fs::read(&archives[0]).unwrap(), b"{");
        drop(worker);
        fs::remove_file(&archives[0]).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    fn rectangle_data(right: i32, bottom: i32) -> Vec<u8> {
        unsafe {
            let region = native::CreateRectRgn(0, 0, right, bottom);
            assert_ne!(region, 0);
            let data = region_data(region);
            native::DeleteObject(region);
            assert!(!data.is_empty());
            data
        }
    }

    fn read_window_region(window: Handle) -> Option<Vec<u8>> {
        unsafe {
            let region = native::CreateRectRgn(0, 0, 0, 0);
            assert_ne!(region, 0);
            let kind = native::GetWindowRgn(window, region);
            let data = (kind != 0).then(|| region_data(region));
            native::DeleteObject(region);
            data
        }
    }

    fn window_region(window: Handle) -> Vec<u8> {
        read_window_region(window).expect("window has an explicit region")
    }

    #[test]
    #[ignore = "creates only test-owned hidden HWNDs and changes their regions"]
    fn recovers_stale_regions_on_matching_test_windows_only() {
        let pid = std::process::id();
        let class = format!("InterestingMouse.RegionRecovery.Test.{pid}");
        let window = LayeredWindow::new(&class, false).unwrap();
        let wrong_pid = LayeredWindow::new(&class, false).unwrap();
        let wrong_class = LayeredWindow::new(&class, false).unwrap();
        let originally_unclipped = LayeredWindow::new(&class, false).unwrap();
        let styled = LayeredWindow::new(&class, false).unwrap();
        assert_eq!(read_window_region(originally_unclipped.hwnd), None);
        let changed = rectangle_data(8, 9);
        let original = rectangle_data(17, 19);
        for w in [
            &window,
            &wrong_pid,
            &wrong_class,
            &originally_unclipped,
            &styled,
        ] {
            assert_eq!(native::process_id(w.hwnd), pid);
            assert_eq!(native::class(w.hwnd), class);
            unsafe {
                let region = from_data(&changed);
                assert_ne!(region, 0);
                if native::SetWindowRgn(w.hwnd, region, 0) == 0 {
                    native::DeleteObject(region);
                    panic!("test window region could not be set");
                }
            }
        }
        let extended_style = |hwnd| unsafe { native::GetWindowLongW(hwnd, GWL_EXSTYLE.0) };
        let original_style = extended_style(styled.hwnd);
        // LayeredWindow starts layered, so compatibility would only add transparency.
        let added = WS_EX_TRANSPARENT.0 as i32;
        assert_ne!(original_style & WS_EX_LAYERED.0 as i32, 0);
        assert_eq!(original_style & added, 0);
        unsafe {
            native::SetWindowLongPtrW(
                styled.hwnd,
                GWL_EXSTYLE.0,
                (original_style | added) as isize,
            );
        }
        assert_eq!(extended_style(styled.hwnd), original_style | added);
        let path = std::env::temp_dir().join(format!("interesting-region-recovery-{pid}.json"));
        let entry = |hwnd: Handle, expected_pid: u32, expected_class: &str| {
            json!({
                "window": hwnd, "pid": expected_pid, "class": expected_class,
                "region": encode(&original), "hadRegion": true, "added": 0
            })
        };
        let mut unclipped_entry = entry(originally_unclipped.hwnd, pid, &class);
        unclipped_entry["hadRegion"] = json!(false);
        unclipped_entry["region"] = json!("");
        let mut styled_entry = entry(styled.hwnd, pid, &class);
        styled_entry["added"] = json!(added);
        let mut journal = json!({
            "owner": pid, "start": native::process_start(pid).unwrap(),
            "entries": [
                entry(window.hwnd, pid, &class),
                entry(wrong_pid.hwnd, 0, &class),
                entry(wrong_class.hwnd, pid, "Nonmatching.Test.Class"),
                unclipped_entry,
                styled_entry,
            ]
        });
        fs::write(&path, serde_json::to_vec(&journal).unwrap()).unwrap();
        assert_eq!(recover(&path), 0);
        assert!(path.exists());
        assert_eq!(recover_for(&path, Some((pid, 0))), 0);
        assert_eq!(
            recover_for(&path, Some((pid + 1, native::process_start(pid).unwrap()))),
            0
        );
        assert_eq!(window_region(window.hwnd), changed);
        assert_eq!(window_region(originally_unclipped.hwnd), changed);
        assert_eq!(extended_style(styled.hwnd), original_style | added);

        // Keep all HWNDs in this test process. A different creation time
        // models a stale journal owner without terminating any process.
        journal["start"] = json!(0);
        fs::write(&path, serde_json::to_vec(&journal).unwrap()).unwrap();
        assert_eq!(recover(&path), 3);
        assert!(!path.exists());
        assert_eq!(window_region(window.hwnd), original);
        assert_eq!(window_region(wrong_pid.hwnd), changed);
        assert_eq!(window_region(wrong_class.hwnd), changed);
        assert_eq!(read_window_region(originally_unclipped.hwnd), None);
        assert_eq!(window_region(styled.hwnd), original);
        assert_eq!(extended_style(styled.hwnd), original_style);
    }

    #[test]
    #[ignore = "uses a test child process and a test-owned hidden HWND"]
    fn recovers_regions_after_owner_exit_while_process_handle_is_retained() {
        use std::{io::Write, process::Stdio};

        let pid = std::process::id();
        let class = format!("InterestingMouse.RegionRecovery.OwnerExit.{pid}");
        let window = LayeredWindow::new(&class, false).unwrap();
        assert_eq!(native::process_id(window.hwnd), pid);
        assert_eq!(native::class(window.hwnd), class);
        let changed = rectangle_data(8, 9);
        let original = rectangle_data(17, 19);
        unsafe {
            let region = from_data(&changed);
            assert_ne!(region, 0);
            if native::SetWindowRgn(window.hwnd, region, 0) == 0 {
                native::DeleteObject(region);
                panic!("test window region could not be set");
            }
        }
        // Use an owned child with a pipe so it stays alive until told to exit.
        let command = std::env::current_exe().unwrap();
        let mut owner = Command::new(command)
            .args([
                "--exact",
                "reveal::passthrough::tests::journal_owner_fixture",
                "--ignored",
            ])
            .env("INTERESTING_MOUSE_REGION_OWNER_FIXTURE", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(0x08000000)
            .spawn()
            .unwrap();
        let owner_pid = owner.id();
        let owner_start = native::process_start(owner_pid).unwrap();
        let path = std::env::temp_dir().join(format!("interesting-region-owner-exit-{pid}.json"));
        let journal = json!({
            "owner": owner_pid, "start": owner_start,
            "entries": [{
                "window": window.hwnd, "pid": pid, "class": class,
                "region": encode(&original), "hadRegion": true, "added": 0
            }]
        });
        fs::write(&path, serde_json::to_vec(&journal).unwrap()).unwrap();
        assert_eq!(recover(&path), 0);
        assert!(path.exists());
        assert_eq!(window_region(window.hwnd), changed);

        owner.stdin.take().unwrap().write_all(b"x").unwrap();
        assert!(owner.wait().unwrap().success());
        // Keep the child handle until after recovery. Creation time still
        // identifies the same process object, which is now signaled.
        assert_eq!(native::process_start(owner_pid), Some(owner_start));
        assert_eq!(recover(&path), 1);
        assert!(!path.exists());
        assert_eq!(window_region(window.hwnd), original);
        drop(owner);
    }

    #[test]
    #[ignore = "child of the retained process handle regression"]
    fn journal_owner_fixture() {
        use std::io::Read;

        if std::env::var_os("INTERESTING_MOUSE_REGION_OWNER_FIXTURE").is_some() {
            let mut exit = [0u8];
            std::io::stdin().read_exact(&mut exit).unwrap();
            assert_eq!(exit, *b"x");
        }
    }
}

fn restore_all(path: &Path, saved: &mut HashMap<Handle, Saved>, write_ledger: bool) {
    saved.retain(|w, s| {
        if !s.matches(*w) {
            return false;
        }
        unsafe {
            let region = from_data(&s.data);
            if s.has_region && region == 0 {
                return true;
            }
            if native::SetWindowRgn(*w, region, 1) == 0 {
                if region != 0 {
                    native::DeleteObject(region);
                }
                return true;
            }
            false
        }
    });
    if write_ledger {
        let _ = flush(path, saved);
    }
}
impl Passthrough {
    pub fn new(data_dir: &Path) -> Result<Self, String> {
        let path = data_dir.join("rust-desktop-passthrough-ledger.json");
        let (tx, rx) = mpsc::channel();
        let pending: Arc<Mutex<Pending>> = Arc::new(Mutex::new(Pending::default()));
        let requests = pending.clone();
        thread::Builder::new()
            .name("Rust desktop compatibility".into())
            .spawn(move || {
                recover(&path);
                // A live owner or an incomplete recovery still owns this ledger.
                let mut blocked = path.try_exists().unwrap_or(true);
                let mut last_recovery = std::time::Instant::now();
                let mut saved = HashMap::<Handle, Saved>::new();
                while let Ok(c) = rx.recv() {
                    if blocked && last_recovery.elapsed() >= std::time::Duration::from_secs(1) {
                        recover(&path);
                        blocked = path.try_exists().unwrap_or(true);
                        last_recovery = std::time::Instant::now();
                    }
                    match c {
                        Command::Clear(done) => {
                            if !blocked {
                                restore_all(&path, &mut saved, true);
                            }
                            if let Some(done) = done {
                                let _ = done.send(());
                            }
                        }
                        Command::Stop => {
                            if !blocked {
                                restore_all(&path, &mut saved, true);
                            }
                            break;
                        }
                        Command::Wake(generation) => {
                            let Some(request) = requests.lock().ok().and_then(|mut p| {
                                if p.generation == generation {
                                    p.request.take()
                                } else {
                                    None
                                }
                            }) else {
                                continue;
                            };
                            if blocked {
                                continue;
                            }
                            if request.rects.is_empty() {
                                restore_all(&path, &mut saved, true);
                                continue;
                            }
                            let bounds = request
                                .rects
                                .iter()
                                .copied()
                                .reduce(Rect::union)
                                .unwrap_or_default();
                            let desktop_root =
                                unsafe { native::GetAncestor(request.desktop_surface, 2) };
                            let z_order = native::windows();
                            let above =
                                z_order.iter().position(|w| *w == desktop_root).unwrap_or(0);
                            let candidates: Vec<_> = z_order[..above]
                                .iter()
                                .copied()
                                .filter(|w| {
                                    native::process_id(*w)
                                        != unsafe { native::GetCurrentProcessId() }
                                        && !request.protected.contains(w)
                                        && !request.scene.owns_panel(*w)
                                        && !native::is_desktop(*w)
                                        && native::bounds(*w).is_some_and(|r| {
                                            r.intersects(bounds)
                                                && request
                                                    .rects
                                                    .iter()
                                                    .any(|hole| r.intersects(*hole))
                                        })
                                        && native::allows_window(*w)
                                })
                                .collect();
                            let old: Vec<_> = saved
                                .keys()
                                .copied()
                                .filter(|w| !candidates.contains(w))
                                .collect();
                            let had_old = !old.is_empty();
                            for w in old {
                                let mut one = HashMap::new();
                                if let Some(s) = saved.remove(&w) {
                                    one.insert(w, s);
                                }
                                restore_all(&path, &mut one, false);
                                saved.extend(one);
                            }
                            if had_old {
                                let _ = flush(&path, &saved);
                            }
                            for w in candidates {
                                let Some(rect) = native::raw_bounds(w) else {
                                    continue;
                                };
                                let first_cut = !saved.contains_key(&w);
                                if first_cut {
                                    let region = unsafe { native::CreateRectRgn(0, 0, 0, 0) };
                                    if region == 0 {
                                        continue;
                                    }
                                    let has = unsafe { native::GetWindowRgn(w, region) } != 0;
                                    let data = if has { region_data(region) } else { Vec::new() };
                                    unsafe { native::DeleteObject(region) };
                                    if has && data.is_empty() {
                                        continue;
                                    }
                                    saved.insert(
                                        w,
                                        Saved {
                                            pid: native::process_id(w),
                                            class: native::class(w),
                                            data,
                                            has_region: has,
                                        },
                                    );
                                    if flush(&path, &saved).is_err() {
                                        saved.remove(&w);
                                        continue;
                                    }
                                }
                                let Some(s) = saved.get(&w) else { continue };
                                if !s.matches(w) {
                                    continue;
                                }
                                let base = if s.has_region {
                                    from_data(&s.data)
                                } else {
                                    unsafe {
                                        native::CreateRectRgn(0, 0, rect.width(), rect.height())
                                    }
                                };
                                if base == 0 {
                                    continue;
                                }
                                for hole in &request.rects {
                                    let r = hole.intersect(rect);
                                    if r.is_empty() {
                                        continue;
                                    }
                                    unsafe {
                                        let cut = native::CreateRectRgn(
                                            r.left - rect.left,
                                            r.top - rect.top,
                                            r.right - rect.left,
                                            r.bottom - rect.top,
                                        );
                                        native::CombineRgn(base, base, cut, 4);
                                        native::DeleteObject(cut);
                                    }
                                }
                                let current = unsafe { native::CreateRectRgn(0, 0, 0, 0) };
                                let unchanged = current != 0
                                    && unsafe {
                                        native::GetWindowRgn(w, current) != 0
                                            && native::EqualRgn(current, base) != 0
                                    };
                                if current != 0 {
                                    unsafe { native::DeleteObject(current) };
                                }
                                if unchanged || unsafe { native::SetWindowRgn(w, base, 1) } == 0 {
                                    unsafe { native::DeleteObject(base) };
                                    if first_cut {
                                        saved.remove(&w);
                                        let _ = flush(&path, &saved);
                                    }
                                }
                            }
                        }
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self { tx, pending })
    }
    pub fn update(
        &self,
        desktop_surface: Handle,
        scene: Arc<super::desktop_scene::DesktopScene>,
        rects: Vec<Rect>,
        protected: Vec<Handle>,
    ) {
        if let Ok(mut p) = self.pending.lock() {
            let wake = p.request.is_none();
            p.request = Some(Request {
                desktop_surface,
                scene,
                rects,
                protected,
            });
            if wake {
                let _ = self.tx.send(Command::Wake(p.generation));
            }
        }
    }
    fn request_clear(&self, done: Option<Sender<()>>) {
        if let Ok(mut pending) = self.pending.lock() {
            pending.generation = pending.generation.wrapping_add(1);
            pending.request = None;
            let _ = self.tx.send(Command::Clear(done));
        }
    }
    pub fn clear(&self) {
        self.request_clear(None);
    }
    pub fn clear_wait(&self, milliseconds: u64) {
        let (tx, rx) = mpsc::channel();
        self.request_clear(Some(tx));
        let _ = rx.recv_timeout(std::time::Duration::from_millis(milliseconds));
    }
}
impl Drop for Passthrough {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Stop);
    }
}

/// The source uses a six-pixel square erosion, including every intermediate pixel.
fn opaque_spans(pixels: &[u8], area: Rect, monitor: Rect) -> Vec<Rect> {
    let (w, h) = (area.width() as usize, area.height() as usize);
    const MARGIN: usize = 6;
    // Only erode against pixels on this monitor. Pixels above the physical top
    // edge cannot cover an app, but a translucent pixel on the edge still can.
    let left = if area.left == monitor.left { 0 } else { MARGIN };
    let top = if area.top == monitor.top { 0 } else { MARGIN };
    let right = if area.right == monitor.right {
        w
    } else {
        w.saturating_sub(MARGIN)
    };
    let bottom = if area.bottom == monitor.bottom {
        h
    } else {
        h.saturating_sub(MARGIN)
    };
    if left >= right || top >= bottom || pixels.len() != w * h * 4 {
        return Vec::new();
    }
    let stride = w + 1;
    let mut integral = vec![0u32; (w + 1) * (h + 1)];
    for y in 0..h {
        let mut row = 0u32;
        for x in 0..w {
            row += u32::from(pixels[(y * w + x) * 4 + 3] != 255);
            integral[(y + 1) * stride + x + 1] = integral[y * stride + x + 1] + row;
        }
    }
    let mut output = Vec::<Rect>::new();
    let mut previous = HashMap::<(i32, i32), usize>::new();
    for y in top..bottom {
        let mut current = HashMap::new();
        let mut x = left;
        while x < right {
            let opaque = |x: usize| -> bool {
                let l = x.saturating_sub(MARGIN);
                let r = (x + MARGIN + 1).min(w);
                let t = y.saturating_sub(MARGIN);
                let b = (y + MARGIN + 1).min(h);
                integral[b * stride + r] + integral[t * stride + l]
                    == integral[t * stride + r] + integral[b * stride + l]
            };
            if !opaque(x) {
                x += 1;
                continue;
            }
            let start = x;
            x += 1;
            while x < right && opaque(x) {
                x += 1;
            }
            let l = area.left + start as i32;
            let r = area.left + x as i32;
            let key = (l, r);
            let index = if let Some(&i) = previous.get(&key) {
                output[i].bottom = area.top + y as i32 + 1;
                i
            } else {
                output.push(Rect {
                    left: l,
                    top: area.top + y as i32,
                    right: r,
                    bottom: area.top + y as i32 + 1,
                });
                output.len() - 1
            };
            current.insert(key, index);
        }
        previous = current;
    }
    output
}
/// Limit hole work to the original 160-pixel pointer neighborhood.
pub fn opaque_near(frame: &super::RevealFrame, pointer: Point, monitor: Rect) -> Vec<Rect> {
    let area = frame
        .bounds()
        .intersect(Rect::from_center(pointer, 160, 160))
        .intersect(monitor);
    if area.is_empty() {
        return Vec::new();
    }
    let mut crop = Vec::with_capacity(area.width() as usize * area.height() as usize * 4);
    for y in area.top..area.bottom {
        let start =
            (((y - frame.y) as u32 * frame.width + (area.left - frame.x) as u32) * 4) as usize;
        crop.extend_from_slice(&frame.pixels[start..start + area.width() as usize * 4]);
    }
    opaque_spans(&crop, area, monitor)
}

#[cfg(test)]
mod hang_tests {
    use super::*;
    use crate::platform::{pump_messages, LayeredWindow};
    use std::{
        fs,
        io::{Read, Write},
        os::windows::process::CommandExt,
        process::{Command, Stdio},
        time::{Duration, Instant},
    };
    #[test]
    #[ignore = "subprocess for the unresponsive UI test"]
    fn child() {
        let Some(path) = std::env::var_os("IM_AUDIT_SELF_HWND") else {
            return;
        };
        let window = LayeredWindow::new("IM.Review.Child.Waiting", false).unwrap();
        fs::write(path, window.hwnd.to_string()).unwrap();
        let mut signal = [0u8];
        let _ = std::io::stdin().read(&mut signal);
        drop(window);
    }
    #[test]
    #[ignore = "uses a blocked test child and a hidden region on our own window"]
    fn watchdog_restores_region_while_ui_is_hung() {
        let pid = std::process::id();
        let data = std::env::temp_dir().join(format!("im-hang-{pid}-{}", native::tick()));
        fs::create_dir_all(&data).unwrap();
        let class = format!("IM.Review.Region.{pid}");
        let window = LayeredWindow::new(&class, false).unwrap();
        let path = data.join("rust-desktop-passthrough-ledger.json");
        let ready = data.join("handle.txt");
        let mut owner = Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "reveal::passthrough::hang_tests::child",
            ])
            .env("IM_AUDIT_SELF_HWND", &ready)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .creation_flags(0x08000000)
            .spawn()
            .unwrap();
        let id = owner.id();
        let now = Instant::now();
        let ui = loop {
            if let Some(h) = fs::read_to_string(&ready)
                .ok()
                .and_then(|s| s.parse::<isize>().ok())
            {
                break h;
            }
            assert!(now.elapsed().as_secs() < 5);
            thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(native::process_id(ui), id);
        let has_region = || unsafe {
            let r = native::CreateRectRgn(0, 0, 0, 0);
            let n = native::GetWindowRgn(window.hwnd, r);
            native::DeleteObject(r);
            n != 0
        };
        assert!(!has_region());
        let doc = json!({
            "owner":id, "start":native::process_start(id).unwrap(),
            "entries":[{
                "window":window.hwnd, "pid":pid, "class":class,
                "hadRegion":false, "region":"", "added":0
            }]
        });
        fs::write(&path, serde_json::to_vec(&doc).unwrap()).unwrap();
        unsafe {
            assert_ne!(
                native::SetWindowRgn(window.hwnd, native::CreateRectRgn(0, 0, 8, 9), 0),
                0
            );
        }
        assert!(has_region());
        let dir = data.clone();
        let watchdog = thread::spawn(move || {
            crate::native::watchdog(id, &dir, 0, ui);
        });
        let started = Instant::now();
        while started.elapsed() < Duration::from_millis(7300) {
            pump_messages();
            thread::sleep(Duration::from_millis(10));
        }
        let still_cut = has_region();
        let alive = owner.try_wait().unwrap().is_none();
        let retained = path.exists();
        let while_live = recover(&path);
        owner.stdin.take().unwrap().write_all(b"x").unwrap();
        owner.wait().unwrap();
        while !watchdog.is_finished() && started.elapsed().as_secs() < 13 {
            pump_messages();
            thread::sleep(Duration::from_millis(12));
        }
        watchdog.join().unwrap();
        recover(&path);
        assert!(alive && retained);
        assert_eq!(while_live, 0);
        assert!(
            !still_cut,
            "the hung owner was still alive but its window should be restored"
        );
        assert!(!has_region());
        fs::remove_file(ready).unwrap();
        fs::remove_dir(data).unwrap();
    }
}
