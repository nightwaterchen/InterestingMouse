//! A single background capture worker; never queue unbounded foreign-window work.
use super::{
    native::{self, Handle},
    wgc::{WgcApartment, WgcCapture},
    Rect,
};
use crate::diagnostics::TraceSpan;
use std::{
    collections::HashMap,
    sync::{
        mpsc::{self, Receiver, Sender},
        Arc, Mutex,
    },
    thread,
};
#[derive(Clone)]
pub struct Captured {
    pub window: Handle,
    pub pid: u32,
    pub bounds: Rect,
    pub pixels: Arc<Vec<u8>>,
    pub revision: u64,
    pub failure: Option<String>,
    pub premultiplied: bool,
}
#[derive(Clone)]
pub struct Request {
    pub desktop: Handle,
    pub desktop_bounds: Rect,
    pub windows: Vec<(Handle, u32, Rect)>,
    pub generation: u64,
    pub capture_desktop: bool,
    pub requested_at: u64,
    pub desktop_update: Option<Rect>,
}
struct PendingRequest {
    request: Request,
    desktop_requested_at: u64,
    trace: TraceSpan,
}
pub struct DesktopResponse {
    pub window: Handle,
    pub bounds: Rect,
    pub requested_at: u64,
    pub is_patch: bool,
    pub capture: Option<Captured>,
}
pub struct Response {
    pub desktop: Option<DesktopResponse>,
    pub windows: Vec<Captured>,
    pub generation: u64,
}
enum Command {
    Wake,
    ReleaseWhitelist,
    ReleaseAll,
    Stop,
}
pub struct CaptureWorker {
    tx: Sender<Command>,
    pending: Arc<Mutex<Option<PendingRequest>>>,
    rx: Receiver<Response>,
}
struct Capturer<'a> {
    surfaces: HashMap<Handle, native::Dib>,
    gpu: HashMap<Handle, Result<WgcCapture<'a>, String>>,
    apartment: &'a windows::core::Result<WgcApartment>,
    old: HashMap<Handle, Captured>,
    revision: u64,
    desktop_patch_surface: Option<native::Dib>,
}
impl Capturer<'_> {
    fn desktop_patch(&mut self, window: Handle, desktop: Rect, update: Rect) -> Option<Captured> {
        let update = update.intersect(desktop);
        if update.is_empty() {
            return None;
        }
        let width = (update.right - desktop.left) as u32;
        let height = (update.bottom - desktop.top) as u32;
        if self.desktop_patch_surface.as_ref().is_none_or(|s| {
            s.width < width
                || s.height < height
                || s.width > desktop.width() as u32
                || s.height > desktop.height() as u32
        }) {
            let w = width
                .div_ceil(128)
                .saturating_mul(128)
                .max(self.desktop_patch_surface.as_ref().map_or(0, |s| s.width))
                .min(desktop.width() as u32);
            let h = height
                .div_ceil(128)
                .saturating_mul(128)
                .max(self.desktop_patch_surface.as_ref().map_or(0, |s| s.height))
                .min(desktop.height() as u32);
            self.desktop_patch_surface = Some(native::Dib::new(w, h).ok()?);
        }
        let surface = self.desktop_patch_surface.as_mut()?;
        if !surface.capture_clipped(window, width, height) {
            return None;
        }
        let source = surface.bytes();
        let stride = surface.width as usize * 4;
        let mut pixels = Vec::with_capacity(update.width() as usize * update.height() as usize * 4);
        for y in update.top..update.bottom {
            let start =
                (y - desktop.top) as usize * stride + (update.left - desktop.left) as usize * 4;
            pixels.extend_from_slice(&source[start..start + update.width() as usize * 4]);
        }
        self.revision = self.revision.wrapping_add(1);
        Some(Captured {
            window,
            pid: native::process_id(window),
            bounds: update,
            pixels: Arc::new(pixels),
            revision: self.revision,
            failure: None,
            premultiplied: false,
        })
    }
    fn capture(&mut self, window: Handle, pid: u32, bounds: Rect, desktop: bool) -> Captured {
        let premultiplied = !desktop && pid != unsafe { native::GetCurrentProcessId() };
        let mut failure = Some("Capturing window…".to_string());
        let mut pixels = None;
        let mut captured_bounds = bounds;
        if premultiplied {
            let freshly_created = !self.gpu.contains_key(&window);
            if freshly_created {
                self.gpu.insert(
                    window,
                    self.apartment
                        .as_ref()
                        .map_err(Clone::clone)
                        .and_then(|apartment| WgcCapture::new(apartment, window))
                        .map_err(|error| {
                            format!("Window capture unavailable ({:08X})", error.code().0)
                        }),
                );
            }
            let has_cached = self
                .old
                .get(&window)
                .is_some_and(|p| p.pid == pid && p.failure.is_none() && !p.pixels.is_empty());
            if let Some(capture) = self.gpu.get_mut(&window) {
                match capture {
                    Ok(capture) => {
                        let attempts = if freshly_created || !has_cached {
                            17
                        } else {
                            1
                        };
                        for attempt in 0..attempts {
                            match capture.read() {
                                Ok(Some((w, h, p))) => {
                                    if w > 0 && h > 0 && p.len() == w as usize * h as usize * 4 {
                                        captured_bounds = Rect {
                                            left: bounds.left,
                                            top: bounds.top,
                                            right: bounds.left + w,
                                            bottom: bounds.top + h,
                                        };
                                        pixels = Some(p);
                                        failure = None;
                                    }
                                    break;
                                }
                                Ok(None) => {
                                    if attempt + 1 < attempts {
                                        thread::sleep(std::time::Duration::from_millis(4));
                                    }
                                }
                                Err(e) => {
                                    failure = Some(format!(
                                        "Window image unavailable ({:08X})",
                                        e.code().0
                                    ));
                                    break;
                                }
                            }
                        }
                    }
                    Err(error) => failure = Some(error.clone()),
                }
            }
        } else {
            let needs = self.surfaces.get(&window).is_none_or(|s| {
                s.width != bounds.width() as u32 || s.height != bounds.height() as u32
            });
            if needs {
                self.surfaces.remove(&window);
                if let Ok(surface) = native::Dib::new(bounds.width() as u32, bounds.height() as u32)
                {
                    self.surfaces.insert(window, surface);
                }
            }
            if let Some(surface) = self.surfaces.get_mut(&window) {
                if native::process_id(window) == pid && surface.capture(window) {
                    failure = None;
                    pixels = Some(surface.bytes().to_vec());
                }
            }
        }
        let previous = self.old.get(&window).filter(|p| {
            p.pid == pid
                && if premultiplied {
                    p.failure.is_none() && !p.pixels.is_empty()
                } else {
                    p.bounds == bounds
                }
        });
        if pixels.is_none() && failure.as_deref() == Some("Capturing window…") {
            if let Some(previous) = previous.filter(|p| p.failure.is_none()) {
                let mut retained = previous.clone();
                if premultiplied {
                    let w = previous.bounds.width();
                    let h = previous.bounds.height();
                    retained.bounds = Rect {
                        left: bounds.left,
                        top: bounds.top,
                        right: bounds.left + w,
                        bottom: bounds.top + h,
                    };
                } else {
                    retained.bounds = bounds;
                }
                self.old.insert(window, retained.clone());
                return retained;
            }
        }
        let pixels = match pixels {
            Some(p) => {
                if let Some(old) = previous.filter(|o| {
                    o.bounds.width() == captured_bounds.width()
                        && o.bounds.height() == captured_bounds.height()
                        && o.pixels.as_slice() == p.as_slice()
                }) {
                    old.pixels.clone()
                } else {
                    self.revision = self.revision.wrapping_add(1);
                    Arc::new(p)
                }
            }
            None => Arc::new(Vec::new()),
        };
        let frame = Captured {
            window,
            pid,
            bounds: captured_bounds,
            pixels,
            revision: self.revision,
            failure,
            premultiplied,
        };
        self.old.insert(window, frame.clone());
        frame
    }
}
impl CaptureWorker {
    pub fn new() -> Result<Self, String> {
        Self::start().map(|(worker, _)| worker)
    }

    fn start() -> Result<(Self, thread::JoinHandle<()>), String> {
        let (tx, commands) = mpsc::channel();
        let (response, rx) = mpsc::channel();
        let pending: Arc<Mutex<Option<PendingRequest>>> = Arc::new(Mutex::new(None));
        let requests = pending.clone();
        let thread = thread::Builder::new()
            .name("Rust desktop capture".into())
            .spawn(move || {
                let apartment = WgcApartment::new();
                let mut capture = Capturer {
                    surfaces: HashMap::new(),
                    gpu: HashMap::new(),
                    apartment: &apartment,
                    old: HashMap::new(),
                    revision: 0,
                    desktop_patch_surface: None,
                };
                while let Ok(command) = commands.recv() {
                    if matches!(command, Command::Stop) {
                        break;
                    }
                    if matches!(command, Command::ReleaseWhitelist | Command::ReleaseAll) {
                        capture.gpu.clear();
                        if matches!(command, Command::ReleaseAll) {
                            capture.surfaces.clear();
                            capture.old.clear();
                            capture.desktop_patch_surface = None;
                        } else {
                            let desktop = unsafe { native::GetShellWindow() };
                            capture.surfaces.retain(|w, _| *w == desktop);
                            capture.old.retain(|w, _| *w == desktop);
                        }
                        continue;
                    }
                    let request = requests.lock().ok().and_then(|mut r| r.take());
                    let Some(PendingRequest {
                        request,
                        desktop_requested_at,
                        trace,
                    }) = request
                    else {
                        continue;
                    };
                    let desktop = if request.capture_desktop {
                        let capture = if let Some(update) = request.desktop_update {
                            capture.desktop_patch(request.desktop, request.desktop_bounds, update)
                        } else {
                            Some(capture.capture(
                                request.desktop,
                                native::process_id(request.desktop),
                                request.desktop_bounds,
                                true,
                            ))
                        };
                        Some(DesktopResponse {
                            window: request.desktop,
                            bounds: request.desktop_bounds,
                            requested_at: desktop_requested_at,
                            is_patch: request.desktop_update.is_some(),
                            capture,
                        })
                    } else {
                        None
                    };
                    let windows = request
                        .windows
                        .iter()
                        .map(|&(w, p, b)| capture.capture(w, p, b, false))
                        .collect();
                    let mut live: Vec<_> = request.windows.iter().map(|x| x.0).collect();
                    live.push(request.desktop);
                    capture.surfaces.retain(|w, _| live.contains(w));
                    capture.gpu.retain(|w, _| live.contains(w));
                    capture.old.retain(|w, _| live.contains(w));
                    crate::diagnostics::Metric::CaptureLatency.record(
                        std::time::Duration::from_millis(
                            native::tick().saturating_sub(request.requested_at),
                        ),
                    );
                    let sent = response
                        .send(Response {
                            desktop,
                            windows,
                            generation: request.generation,
                        })
                        .is_ok();
                    trace.finish(if sent { "completed" } else { "receiver_closed" });
                    if !sent {
                        break;
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok((Self { tx, pending, rx }, thread))
    }
    pub fn request(&self, mut request: Request) {
        if let Ok(mut p) = self.pending.lock() {
            let wake = p.is_none();
            let mut desktop_requested_at = request.requested_at;
            if let Some(previous) = p
                .as_ref()
                .filter(|p| p.request.generation == request.generation && p.request.capture_desktop)
            {
                let old = &previous.request;
                if old.desktop != request.desktop || old.desktop_bounds != request.desktop_bounds {
                    // A pending refresh of an obsolete surface cannot serve
                    // the new desktop. Its replacement needs a full image.
                    request.capture_desktop = true;
                    request.desktop_update = None;
                } else if !request.capture_desktop {
                    request.capture_desktop = true;
                    request.desktop_update = old.desktop_update;
                    desktop_requested_at = previous.desktop_requested_at;
                } else {
                    // A full capture covers every patch. If both requests
                    // are patches, preserve both regions in the latest capture.
                    request.desktop_update = match (old.desktop_update, request.desktop_update) {
                        (Some(a), Some(b)) => Some(a.union(b)),
                        _ => None,
                    };
                }
            }
            let queued = PendingRequest {
                request,
                desktop_requested_at,
                trace: TraceSpan::capture_request(),
            };
            if let Some(replaced) = p.replace(queued) {
                replaced.trace.finish("superseded");
            }
            if wake {
                let _ = self.tx.send(Command::Wake);
            }
        }
    }
    pub fn next_response(&self) -> Option<Response> {
        // A patch may depend on the preceding full capture, and a window-only
        // response does not supersede a desktop refresh. Consume in order.
        self.rx.try_recv().ok()
    }
    pub fn release_windows(&self) {
        if let Ok(mut p) = self.pending.lock() {
            if let Some(p) = p.as_mut() {
                p.request.windows.clear();
            }
        }
        let _ = self.tx.send(Command::ReleaseWhitelist);
    }
    pub fn release_all(&self) {
        if let Ok(mut p) = self.pending.lock() {
            *p = None;
        }
        let _ = self.tx.send(Command::ReleaseAll);
    }
}
impl Drop for CaptureWorker {
    fn drop(&mut self) {
        if let Ok(mut p) = self.pending.lock() {
            *p = None;
        }
        let _ = self.tx.send(Command::Stop);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{self, LayeredWindow};
    use std::{
        io::{BufRead, BufReader, Read, Write},
        os::windows::process::CommandExt,
        process::{Command as ProcessCommand, Stdio},
        time::{Duration, Instant},
    };

    #[test]
    fn pending_desktop_refresh_survives_window_updates_and_patch_merging() {
        let (tx, commands) = mpsc::channel();
        let (_send, rx) = mpsc::channel();
        let worker = CaptureWorker {
            tx,
            rx,
            pending: Arc::new(Mutex::new(None)),
        };
        let bounds = Rect::from_center(super::super::Point::default(), 8, 8);
        let a = Rect::from_center(super::super::Point { x: -2, y: 0 }, 2, 2);
        let b = Rect::from_center(super::super::Point { x: 3, y: 0 }, 2, 2);
        let request = |generation, capture_desktop, desktop_update, requested_at| Request {
            desktop: 1,
            desktop_bounds: bounds,
            windows: vec![(requested_at as Handle, 2, bounds)],
            generation,
            requested_at,
            capture_desktop,
            desktop_update,
        };
        worker.request(request(7, true, None, 100));
        worker.request(request(7, false, Some(b), 225));
        assert!(matches!(commands.try_recv(), Ok(Command::Wake)));
        assert!(commands.try_recv().is_err());
        {
            let pending = worker.pending.lock().unwrap();
            let pending = pending.as_ref().unwrap();
            assert!(pending.request.capture_desktop);
            assert_eq!(pending.request.desktop_update, None);
            assert_eq!(pending.desktop_requested_at, 100);
            assert_eq!(pending.request.windows[0].0, 225);
        }
        worker.request(request(7, true, Some(a), 250));
        assert_eq!(
            worker
                .pending
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .request
                .desktop_update,
            None
        );
        // New generation discards all old work.
        worker.request(request(8, false, None, 275));
        assert!(
            !worker
                .pending
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .request
                .capture_desktop
        );
        worker.request(request(8, true, Some(a), 300));
        worker.request(request(8, true, Some(b), 325));
        assert_eq!(
            worker
                .pending
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .request
                .desktop_update,
            Some(a.union(b))
        );
        let mut replacement = request(8, false, None, 350);
        replacement.desktop = 2;
        worker.request(replacement);
        let pending = worker.pending.lock().unwrap();
        let pending = pending.as_ref().unwrap();
        assert!(pending.request.capture_desktop);
        assert_eq!(pending.request.desktop_update, None);
        assert_eq!(pending.request.desktop, 2);
        assert_eq!(pending.desktop_requested_at, 350);
    }

    #[test]
    fn completed_desktop_work_remains_ordered_across_later_window_and_patch_responses() {
        let (tx, _commands) = mpsc::channel();
        let (send, rx) = mpsc::channel();
        let worker = CaptureWorker {
            tx,
            rx,
            pending: Arc::new(Mutex::new(None)),
        };
        let bounds = Rect::from_center(super::super::Point::default(), 8, 8);
        let full = DesktopResponse {
            window: 1,
            bounds,
            requested_at: 100,
            is_patch: false,
            capture: Some(Captured {
                window: 1,
                pid: 1,
                bounds,
                pixels: Arc::new(vec![10; 16 * 16 * 4]),
                revision: 9,
                failure: None,
                premultiplied: false,
            }),
        };
        let patch = DesktopResponse {
            window: 1,
            bounds,
            requested_at: 250,
            is_patch: true,
            capture: None,
        };
        for (generation, desktop) in [(7, Some(full)), (7, None), (7, Some(patch)), (8, None)] {
            send.send(Response {
                generation,
                desktop,
                windows: Vec::new(),
            })
            .unwrap();
        }
        let first = worker.next_response().unwrap().desktop.unwrap();
        assert_eq!(first.requested_at, 100);
        assert!(!first.is_patch);
        assert!(worker.next_response().unwrap().desktop.is_none());
        let third = worker.next_response().unwrap().desktop.unwrap();
        assert!(third.is_patch);
        assert!(third.capture.is_none());
        assert_eq!(worker.next_response().unwrap().generation, 8);
        assert!(worker.next_response().is_none());
    }

    #[test]
    #[ignore = "captures a window belonging to a dedicated test subprocess"]
    fn worker_releases_and_reopens_owned_wgc_target() {
        let mut child = ProcessCommand::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "reveal::capture::tests::wgc_target_fixture",
                "--ignored",
                "--nocapture",
            ])
            .env("INTERESTING_MOUSE_WGC_TARGET_FIXTURE", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .creation_flags(0x08000000)
            .spawn()
            .unwrap();
        let (ready, window) = mpsc::channel();
        let stdout = child.stdout.take().unwrap();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Some(handle) = line.split("WGC_TEST_HWND=").nth(1) {
                    let _ = ready.send(handle.trim().parse::<Handle>().unwrap());
                }
            }
        });
        let hwnd = window
            .recv_timeout(Duration::from_secs(5))
            .expect("fixture HWND");
        assert_eq!(native::process_id(hwnd), child.id());
        assert_eq!(
            native::class(hwnd),
            format!("InterestingMouse.Test.WgcWorker.{}", child.id())
        );
        let _dpi = native::DpiContext::physical();
        let bounds = native::bounds(hwnd).expect("fixture bounds");
        let (worker, worker_thread) = CaptureWorker::start().unwrap();
        let fetch = |generation| {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                worker.request(Request {
                    desktop: 0,
                    desktop_bounds: Rect::default(),
                    windows: vec![(hwnd, child.id(), bounds)],
                    generation,
                    capture_desktop: false,
                    requested_at: native::tick(),
                    desktop_update: None,
                });
                let remaining = deadline.saturating_duration_since(Instant::now());
                let response = worker
                    .rx
                    .recv_timeout(remaining)
                    .expect("capture worker response");
                assert_eq!(response.generation, generation);
                let captured = &response.windows[0];
                assert!(captured.premultiplied, "child window must use WGC");
                if captured.failure.is_none() {
                    assert_eq!(captured.window, hwnd);
                    assert_eq!(captured.pid, child.id());
                    assert!(captured
                        .pixels
                        .chunks_exact(4)
                        .any(|pixel| pixel[2] > pixel[0] && pixel[3] == 255));
                    return captured.pixels.clone();
                }
                assert!(Instant::now() < deadline, "{:?}", captured.failure);
                thread::sleep(Duration::from_millis(20));
            }
        };
        let first = fetch(1);
        eprintln!("capture worker: first frame received");
        worker.release_windows();
        let second = fetch(2);
        assert!(
            !Arc::ptr_eq(&first, &second),
            "ReleaseWhitelist clears the old frame"
        );
        eprintln!("capture worker: ReleaseWhitelist and recapture complete");
        worker.release_all();
        let third = fetch(3);
        assert!(
            !Arc::ptr_eq(&second, &third),
            "ReleaseAll clears the old frame"
        );
        eprintln!("capture worker: ReleaseAll and recapture complete");
        drop(worker);
        worker_thread
            .join()
            .expect("capture worker stops with an active session");
        eprintln!("capture worker: stopped and joined");
        child.stdin.take().unwrap().write_all(b"x").unwrap();
        assert!(child.wait().unwrap().success());
    }

    #[test]
    #[ignore = "subprocess fixture for the WGC capture worker regression"]
    fn wgc_target_fixture() {
        if std::env::var_os("INTERESTING_MOUSE_WGC_TARGET_FIXTURE").is_none() {
            return;
        }
        let _dpi = native::DpiContext::physical();
        let area = platform::work_area((0, 0));
        let class = format!("InterestingMouse.Test.WgcWorker.{}", std::process::id());
        let mut window = LayeredWindow::new(&class, true).unwrap();
        window
            .present(
                &[30, 70, 200, 255].repeat(128 * 96),
                128,
                96,
                area.left + 24,
                area.top + 64,
                255,
            )
            .unwrap();
        println!("WGC_TEST_HWND={}", window.hwnd);
        std::io::stdout().flush().unwrap();
        let (finish, done) = mpsc::channel();
        thread::spawn(move || {
            let _ = std::io::stdin().read_exact(&mut [0u8]);
            let _ = finish.send(());
        });
        let deadline = Instant::now() + Duration::from_secs(30);
        while done.try_recv().is_err() {
            assert!(Instant::now() < deadline, "fixture parent did not finish");
            assert!(platform::pump_messages());
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    #[ignore = "Explicit read-only desktop lens capture"]
    fn desktop_lens_capture_readback() {
        let _dpi = native::DpiContext::physical();
        let window = unsafe { native::GetShellWindow() };
        let desktop = native::raw_bounds(window).expect("desktop bounds");
        let point = super::super::Point {
            x: (desktop.left + desktop.right) / 2,
            y: (desktop.top + desktop.bottom) / 2,
        };
        let update = Rect::from_center(point, 80, 64).intersect(desktop);
        let apartment = WgcApartment::new();
        let mut capture = Capturer {
            surfaces: HashMap::new(),
            gpu: HashMap::new(),
            apartment: &apartment,
            old: HashMap::new(),
            revision: 0,
            desktop_patch_surface: None,
        };
        let patch = capture
            .desktop_patch(window, desktop, update)
            .expect("clipped desktop PrintWindow");
        assert_eq!(patch.bounds, update);
        assert_eq!(
            patch.pixels.len(),
            update.width() as usize * update.height() as usize * 4
        );
        assert!(!patch.premultiplied);
        assert!(patch.pixels.chunks_exact(4).any(|p| p[..3] != [0; 3]));
        println!(
            "Lens readback: {}×{} bytes={}, full desktop {}×{}; original capture origin retained",
            update.width(),
            update.height(),
            patch.pixels.len(),
            desktop.width(),
            desktop.height()
        );
    }
}
