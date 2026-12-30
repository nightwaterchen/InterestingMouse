//! Bounded asynchronous log; minute heartbeat and unfinished-session recovery.
mod dumps;
mod export;
mod performance;
mod session;
mod trace;
pub use dumps::configure_native_dumps;
pub use dumps::dump_command;
#[cfg(feature = "full")]
pub(crate) use export::export;
pub(crate) use performance::{gui_handles, process_memory, Metric, Timing};
pub(crate) use session::exit_unix_ms;
pub use session::{set_exit_reason, Session};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::SyncSender,
        OnceLock,
    },
};
#[cfg(feature = "full")]
pub(crate) use trace::pointer_move;
pub(crate) use trace::TraceSpan;
static DIRECTORY: OnceLock<PathBuf> = OnceLock::new();
static LOGGER: OnceLock<SyncSender<session::Message>> = OnceLock::new();
static DROPPED: AtomicU64 = AtomicU64::new(0);

/// Only changing cover-layout frames submitted to the window are counted.
#[derive(Default)]
pub struct AnimationFrames {
    last: Option<std::time::Instant>,
    intervals: Vec<f64>,
}
impl AnimationFrames {
    pub fn active(&self) -> bool {
        self.last.is_some()
    }
    pub fn submitted(&mut self, now: std::time::Instant) {
        if self.intervals.len() == 256 {
            return;
        }
        if let Some(last) = self.last {
            self.intervals
                .push(now.duration_since(last).as_secs_f64() * 1000.0);
        }
        self.last = Some(now);
    }
    pub fn finish(&mut self) -> Option<String> {
        self.last = None;
        if self.intervals.is_empty() {
            return None;
        }
        let duration: f64 = self.intervals.iter().sum();
        self.intervals.sort_by(f64::total_cmp);
        let p95 = self.intervals[((self.intervals.len() - 1) as f64 * 0.95).ceil() as usize];
        let text = format!("MEDIA_FRAMES fps={:.2} intervals={} durationMs={duration:.2} p95IntervalMs={p95:.2} maxIntervalMs={:.2}",self.intervals.len()as f64*1000.0/duration,self.intervals.len(),self.intervals.last().unwrap());
        self.intervals.clear();
        Some(text)
    }
}
#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcess() -> isize;
    fn GetProcessHandleCount(process: isize, count: *mut u32) -> i32;
    fn CreateMutexW(attributes: *const std::ffi::c_void, owned: i32, name: *const u16) -> isize;
    fn WaitForSingleObject(handle: isize, time: u32) -> u32;
    fn ReleaseMutex(handle: isize) -> i32;
    fn CloseHandle(handle: isize) -> i32;
}
#[link(name = "user32")]
extern "system" {
    fn GetGuiResources(process: isize, kind: u32) -> u32;
}
pub fn init(data: &Path) {
    let _ = DIRECTORY.set(data.to_owned());
    dumps::prepare_native_reporting();
    static HOOK: OnceLock<()> = OnceLock::new();
    HOOK.get_or_init(|| {
        trace::register();
        std::panic::set_hook(Box::new(|info| {
            // Fatal path only: persist before unwinding, independently of the queue.
            let text = format!(
                "CRASH kind=rust_panic thread={:?} {info}\n{}",
                std::thread::current().name(),
                std::backtrace::Backtrace::force_capture()
            );
            let _ = direct(&text);
            dumps::panic_dump(&text);
        }))
    });
}
pub fn line(text: &str) {
    if let Some(sender) = LOGGER.get() {
        if sender
            .try_send(session::Message::Line(timestamp(), text.to_owned()))
            .is_err()
        {
            DROPPED.fetch_add(1, Ordering::Relaxed);
        }
    } else {
        let _ = direct(text);
    }
}
fn timestamp() -> String {
    let (year, month, day, hour, minute, second, millis) = crate::platform::local_time();
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}.{millis:03}")
}
fn direct(text: &str) -> std::io::Result<()> {
    write_line(&timestamp(), text)
}
fn write_line(at: &str, text: &str) -> std::io::Result<()> {
    let Some(directory) = DIRECTORY.get() else {
        return Ok(());
    };
    let mut handles = 0;
    let (gdi, user) = unsafe {
        let process = GetCurrentProcess();
        GetProcessHandleCount(process, &mut handles);
        gui_handles(process)
    };
    let text = format!(
        "{at} pid={} gdi={gdi} user={user} handles={handles} {text}\r\n",
        std::process::id()
    );
    append(&directory.join("crash.log"), &text)
}
fn append(path: &Path, text: &str) -> std::io::Result<()> {
    struct MutexGuard {
        handle: isize,
        owned: bool,
    }
    impl Drop for MutexGuard {
        fn drop(&mut self) {
            unsafe {
                if self.owned {
                    ReleaseMutex(self.handle);
                }
                if self.handle != 0 {
                    CloseHandle(self.handle);
                }
            }
        }
    }
    let handle = unsafe {
        CreateMutexW(
            std::ptr::null(),
            0,
            crate::platform::wide("Local\\InterestingMouse.Rust.CrashLog").as_ptr(),
        )
    };
    let owned = handle != 0 && matches!(unsafe { WaitForSingleObject(handle, 1000) }, 0 | 0x80);
    let _guard = MutexGuard { handle, owned };
    if !owned {
        return Err(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "crash log mutex",
        ));
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    if fs::metadata(path).is_ok_and(|m| m.len() > 512 * 1024) {
        crate::platform::replace_file(path, &path.with_extension("1.log"))
            .map_err(std::io::Error::other)?;
    }
    OpenOptions::new()
        .append(true)
        .create(true)
        .open(path)?
        .write_all(text.as_bytes())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn animation_rate_uses_submission_intervals_and_resets_between_transitions() {
        let mut frames = AnimationFrames::default();
        let now = std::time::Instant::now();
        frames.submitted(now);
        frames.submitted(now + std::time::Duration::from_millis(10));
        frames.submitted(now + std::time::Duration::from_millis(40));
        assert_eq!(frames.finish().unwrap(), "MEDIA_FRAMES fps=50.00 intervals=2 durationMs=40.00 p95IntervalMs=30.00 maxIntervalMs=30.00");
        assert!(!frames.active());
        frames.submitted(now + std::time::Duration::from_secs(20));
        assert!(frames.finish().is_none());
    }
    #[test]
    fn log_rotation_retains_exact_previous_run() {
        let directory =
            std::env::temp_dir().join(format!("interesting-rust-log-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("crash.log");
        let old = vec![b'x'; 512 * 1024 + 1];
        fs::write(&path, &old).unwrap();
        append(&path, "new\n").unwrap();
        assert_eq!(fs::read(path.with_extension("1.log")).unwrap(), old);
        assert_eq!(fs::read(&path).unwrap(), b"new\n");
        fs::remove_file(&path).unwrap();
        fs::remove_file(path.with_extension("1.log")).unwrap();
        fs::remove_dir(directory).unwrap();
    }
}
