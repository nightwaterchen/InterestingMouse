//! Native faults: Windows WER. Rust panic: a separate process snapshots the target.
use super::*;
use std::{
    ffi::c_void,
    os::windows::{io::AsRawHandle, process::CommandExt},
    process::Command,
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

#[link(name = "advapi32")]
extern "system" {
    fn RegCreateKeyExW(
        key: isize,
        name: *const u16,
        reserved: u32,
        class: *mut u16,
        options: u32,
        access: u32,
        attributes: *const c_void,
        result: *mut isize,
        disposition: *mut u32,
    ) -> i32;
    fn RegSetValueExW(
        key: isize,
        name: *const u16,
        reserved: u32,
        kind: u32,
        data: *const u8,
        size: u32,
    ) -> i32;
    fn RegCloseKey(key: isize) -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
    fn GetErrorMode() -> u32;
    fn SetErrorMode(mode: u32) -> u32;
    fn WerSetFlags(flags: u32) -> i32;
}
pub(super) fn prepare_native_reporting() {
    unsafe {
        // A launcher can pass SEM_NOGPFAULTERRORBOX to children; it suppresses WER,
        // not just its UI. Clear that process-local bit and suppress UI via WER.
        SetErrorMode(GetErrorMode() & !2);
        WerSetFlags(32); // WER_FAULT_REPORTING_NO_UI
    }
}
#[link(name = "dbghelp")]
extern "system" {
    fn MiniDumpWriteDump(
        process: isize,
        pid: u32,
        file: isize,
        kind: u32,
        exception: *const c_void,
        streams: *const c_void,
        callback: *const c_void,
    ) -> i32;
}
/// Application-specific only; needs the product's existing administrator token.
pub fn configure_native_dumps(data: &Path) -> Result<Option<PathBuf>, String> {
    let executable = std::env::current_exe().map_err(|e| e.to_string())?;
    let name = executable
        .file_name()
        .ok_or("missing executable name")?
        .to_string_lossy();
    let directory = data.join("crash-dumps").join("native");
    fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
    let directory = fs::canonicalize(directory).map_err(|e| e.to_string())?;
    let key_name = crate::platform::wide(&format!(
        "SOFTWARE\\Microsoft\\Windows\\Windows Error Reporting\\LocalDumps\\{name}"
    ));
    let mut key = 0;
    let mut disposition = 0;
    let code = unsafe {
        RegCreateKeyExW(
            -2147483646isize,
            key_name.as_ptr(),
            0,
            std::ptr::null_mut(),
            0,
            0x102,
            std::ptr::null(),
            &mut key,
            &mut disposition,
        )
    };
    if code != 0 {
        return Err(format!("WER registry error={code}"));
    }
    // An existing WER key may belong to the user or an administrator.
    if disposition != 1 {
        // REG_CREATED_NEW_KEY
        unsafe { RegCloseKey(key) };
        return Ok(None);
    }
    let folder = crate::platform::wide(&directory.display().to_string());
    let count = 5u32;
    let kind = 1u32; // Mini dump, never a full heap dump.
    let result = unsafe {
        let values = [
            (
                "DumpFolder",
                2,
                folder.as_ptr() as *const u8,
                (folder.len() * 2) as u32,
            ),
            ("DumpCount", 4, &count as *const u32 as *const u8, 4),
            ("DumpType", 4, &kind as *const u32 as *const u8, 4),
            (
                "InterestingMouseCreated",
                4,
                &disposition as *const u32 as *const u8,
                4,
            ),
        ];
        let mut result = Ok(());
        for (name, kind, bytes, size) in values {
            let code = RegSetValueExW(
                key,
                crate::platform::wide(name).as_ptr(),
                0,
                kind,
                bytes,
                size,
            );
            if code != 0 {
                result = Err(format!("WER {name} error={code}"));
                break;
            }
        }
        RegCloseKey(key);
        result
    };
    result.map(|_| Some(directory))
}
pub fn dump_command(args: &[String]) -> Option<Result<(), String>> {
    if args.first().is_none_or(|v| v != "--diagnostic-dump") {
        return None;
    }
    Some((|| {
        if args.len() != 3 {
            return Err("Expected --diagnostic-dump PID PATH".into());
        }
        let pid = args[1].parse().map_err(|_| "Invalid dump PID")?;
        write_dump(pid, Path::new(&args[2])).map_err(|e| e.to_string())
    })())
}
fn write_dump(pid: u32, path: &Path) -> std::io::Result<()> {
    let process = unsafe { OpenProcess(0x410, 0, pid) };
    if process == 0 {
        return Err(std::io::Error::last_os_error());
    }
    let result = (|| {
        let file = OpenOptions::new().create_new(true).write(true).open(path)?;
        let ok = unsafe {
            MiniDumpWriteDump(
                process,
                pid,
                file.as_raw_handle() as isize,
                0x1000,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
            )
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error());
        }
        file.sync_all()
    })();
    unsafe {
        CloseHandle(process);
    }
    result
}
pub(super) fn panic_dump(text: &str) {
    static BUSY: AtomicBool = AtomicBool::new(false);
    if BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    let result = (|| -> Result<PathBuf, String> {
        let directory = DIRECTORY
            .get()
            .ok_or("diagnostics unavailable")?
            .join("crash-dumps")
            .join("panic");
        fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
        prune(&directory).map_err(|e| e.to_string())?;
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path = directory.join(format!("panic-{}-{unique}.dmp", std::process::id()));
        fs::write(
            path.with_extension("txt"),
            format!("{} pid={}\n{text}", timestamp(), std::process::id()),
        )
        .map_err(|e| e.to_string())?;
        let mut child = Command::new(std::env::current_exe().map_err(|e| e.to_string())?)
            .arg("--diagnostic-dump")
            .arg(std::process::id().to_string())
            .arg(&path)
            .creation_flags(0x08000000)
            .spawn()
            .map_err(|e| e.to_string())?;
        let started = Instant::now();
        loop {
            match child.try_wait().map_err(|e| e.to_string())? {
                Some(status) if status.success() => return Ok(path),
                Some(status) => return Err(format!("dump helper {status}")),
                None if started.elapsed() >= Duration::from_secs(20) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("dump helper timed out after 20s".into());
                }
                None => std::thread::sleep(Duration::from_millis(50)),
            }
        }
    })();
    match result {
        Ok(path) => {
            let _ = direct(&format!("CRASH_DUMP kind=panic path={}", path.display()));
        }
        Err(error) => {
            let _ = direct(&format!("CRASH_DUMP_FAILED {error}"));
        }
    }
    BUSY.store(false, Ordering::SeqCst);
}
fn prune(directory: &Path) -> std::io::Result<()> {
    let mut dumps: Vec<_> = fs::read_dir(directory)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|v| v == "txt"))
        .collect();
    dumps.sort_by_key(|p| fs::metadata(p).and_then(|m| m.modified()).ok());
    let remove = dumps.len().saturating_sub(4);
    for path in dumps.into_iter().take(remove) {
        let _ = fs::remove_file(path.with_extension("dmp"));
        fs::remove_file(path)?;
    }
    Ok(())
}
