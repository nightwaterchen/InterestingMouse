use super::*;
use serde::{Deserialize, Serialize};
use std::{
    sync::{atomic::AtomicU8, mpsc},
    thread,
    time::{Duration, Instant},
};

const INTERVAL: Duration = Duration::from_secs(60);
static REASON: AtomicU8 = AtomicU8::new(0);
pub fn set_exit_reason(reason: u8) {
    REASON.store(reason, Ordering::Relaxed);
}
pub fn exit_reason() -> &'static str {
    match REASON.load(Ordering::Relaxed) {
        1 => "tray_exit",
        2 => "window_close",
        3 => "session_end",
        4 => "smoke_complete",
        _ => "command_or_message_loop_complete",
    }
}
pub(super) enum Message {
    Line(String, String),
    Finish(String, mpsc::SyncSender<()>),
}
#[derive(Serialize, Deserialize)]
struct Marker {
    pid: u32,
    created: u64,
    role: String,
    started: String,
    last_alive: String,
    executable: String,
}
#[link(name = "kernel32")]
extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
    fn GetProcessTimes(
        process: isize,
        created: *mut u64,
        exited: *mut u64,
        kernel: *mut u64,
        user: *mut u64,
    ) -> i32;
}
fn process_times(process: isize) -> Option<(u64, u64, u64)> {
    let (mut created, mut exited, mut kernel, mut user) = (0, 0, 0, 0);
    (unsafe { GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) } != 0)
        .then_some((created, exited, kernel.saturating_add(user)))
}
pub(super) fn cpu_time(process: isize) -> Option<u64> {
    process_times(process).map(|(_, _, cpu)| cpu)
}
pub(crate) fn exit_unix_ms(process: isize) -> Option<u64> {
    process_times(process)
        .and_then(|(_, end, _)| end.checked_sub(116444736000000000))
        .map(|v| v / 10000)
}
fn still_running(marker: &Marker) -> bool {
    let handle = unsafe { OpenProcess(0x101000, 0, marker.pid) };
    if handle == 0 {
        // Access denied is not proof of an ended process.
        return std::io::Error::last_os_error().raw_os_error() != Some(87);
    }
    let active = unsafe { WaitForSingleObject(handle, 0) } == 258
        && process_times(handle).is_none_or(|(created, _, _)| created == marker.created);
    unsafe {
        CloseHandle(handle);
    }
    active
}
fn recover(directory: &Path) -> std::io::Result<()> {
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        if path.extension().is_none_or(|v| v != "json") {
            continue;
        }
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        let Ok(marker) = serde_json::from_slice::<Marker>(&bytes) else {
            continue;
        };
        if !still_running(&marker) {
            // Only retire evidence after the recovery report was actually saved.
            direct(&format!("PREVIOUS_UNCLEAN pid={} role={} started={} last_alive={} detected={} reason=unknown_no_completed_exit executable={}",
                marker.pid, marker.role, marker.started, marker.last_alive, timestamp(), marker.executable))?;
            match fs::remove_file(path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
    }
    Ok(())
}
fn save_marker(path: &Path, marker: &Marker) -> std::io::Result<()> {
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, serde_json::to_vec(marker)?)?;
    crate::platform::replace_file(&temporary, path).map_err(std::io::Error::other)
}
pub struct Session {
    sender: SyncSender<Message>,
}
impl Session {
    pub fn start(data: &Path, role: &str) -> Result<Self, String> {
        let directory = data.join("diagnostic-sessions");
        fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
        recover(&directory).map_err(|e| e.to_string())?;
        let now = timestamp();
        let marker = Marker {
            pid: std::process::id(),
            created: process_times(unsafe { GetCurrentProcess() }).map_or(0, |v| v.0),
            role: role.into(),
            started: now.clone(),
            last_alive: now,
            executable: std::env::current_exe()
                .unwrap_or_default()
                .display()
                .to_string(),
        };
        let path = directory.join(format!("{}-{}.json", marker.pid, marker.created));
        save_marker(&path, &marker).map_err(|e| e.to_string())?;
        direct(&format!(
            "SESSION_START role={role} version={} executable={} heartbeat_seconds=60",
            env!("CARGO_PKG_VERSION"),
            marker.executable
        ))
        .map_err(|e| e.to_string())?;
        let (sender, receiver) = mpsc::sync_channel(256);
        LOGGER
            .set(sender.clone())
            .map_err(|_| "diagnostics already initialized")?;
        thread::Builder::new()
            .name("diagnostic-log".into())
            .spawn(move || worker(receiver, path, marker))
            .map_err(|e| e.to_string())?;
        Ok(Self { sender })
    }
    pub fn finish(self, result: &Result<(), String>) {
        let end = match result {
            Ok(()) => format!("EXIT code=0 reason={}", exit_reason()),
            Err(error) => format!("EXIT code=1 reason=runtime_error error={error}"),
        };
        let (tx, rx) = mpsc::sync_channel(1);
        // This is after UI/presenter shutdown. Bound the entire drain, including
        // enqueueing into a full queue when a slow disk has stalled the writer.
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut message = Message::Finish(end, tx);
        loop {
            match self.sender.try_send(message) {
                Ok(()) => {
                    let _ = rx.recv_timeout(deadline.saturating_duration_since(Instant::now()));
                    break;
                }
                Err(mpsc::TrySendError::Full(pending)) if Instant::now() < deadline => {
                    message = pending;
                    thread::sleep(Duration::from_millis(10));
                }
                _ => break, // Marker remains for the next launch.
            }
        }
    }
}
fn worker(receiver: mpsc::Receiver<Message>, path: PathBuf, mut marker: Marker) {
    let started = Instant::now();
    let mut performance = (marker.role != "watchdog").then(performance::Reporter::new);
    let mut next = started + INTERVAL;
    let mut failures = 0u64;
    loop {
        match receiver.recv_timeout(next.saturating_duration_since(Instant::now())) {
            Ok(Message::Line(at, text)) => {
                if write_line(&at, &text).is_err() {
                    failures += 1;
                }
            }
            Ok(Message::Finish(end, done)) => {
                // Keep the unfinished marker if logging fails.
                if direct(&format!(
                    "{end} uptime_seconds={} write_failures={failures} dropped={}",
                    started.elapsed().as_secs(),
                    DROPPED.load(Ordering::Relaxed)
                ))
                .is_ok()
                {
                    let _ = fs::remove_file(&path);
                }
                let _ = done.send(());
                return;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        if Instant::now() >= next {
            marker.last_alive = timestamp();
            if direct(&format!(
                "HEARTBEAT role={} uptime_seconds={} write_failures={failures} dropped={}",
                marker.role,
                started.elapsed().as_secs(),
                DROPPED.load(Ordering::Relaxed)
            ))
            .is_err()
            {
                failures += 1;
            }
            if save_marker(&path, &marker).is_err() {
                failures += 1;
            }
            if let Some(reporter) = &mut performance {
                if direct(&reporter.snapshot()).is_err() {
                    failures += 1;
                }
            }
            next = Instant::now() + INTERVAL;
        }
    }
}
