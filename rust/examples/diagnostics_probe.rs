//! Isolated diagnostic fault injection: no windows, pointer hooks or user settings.
use interestingmouse_rs::diagnostics;
use std::{path::PathBuf, time::Duration};
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(result) = diagnostics::dump_command(&args) {
        std::process::exit(if result.is_ok() { 0 } else { 1 });
    }
    if args.first().is_some_and(|v| v == "--watchdog") {
        let result = interestingmouse_rs::runtime::entry(args);
        std::process::exit(if result.is_ok() { 0 } else { 1 });
    }
    let mode = args.first().expect("mode");
    let data = PathBuf::from(args.get(1).expect("isolated data directory"));
    if mode == "baseline" {
        std::thread::sleep(Duration::from_secs(65));
        return;
    }
    if mode == "configure-dumps" {
        if let Some(folder) = diagnostics::configure_native_dumps(&data).unwrap() {
            println!("{}", folder.display());
        } else {
            println!("Existing WER configuration preserved");
        }
        return;
    }
    diagnostics::init(&data);
    let session = diagnostics::Session::start(&data, "diagnostic_probe").unwrap();
    diagnostics::line(&format!("PROBE_READY mode={mode}"));
    // Flush the ready notification through normal shutdown only; harness waits for it.
    match mode.as_str() {
        "normal" => {
            diagnostics::set_exit_reason(1);
            session.finish(&Ok(()));
        }
        "error" => {
            session.finish(&Err("injected settings failure".into()));
            std::process::exit(1);
        }
        "panic" => {
            std::thread::sleep(Duration::from_secs(2));
            panic!("injected diagnostic panic");
        }
        "native" => unsafe {
            std::thread::sleep(Duration::from_secs(2));
            #[link(name = "kernel32")]
            extern "system" {
                fn RaiseException(code: u32, flags: u32, count: u32, args: *const usize);
            }
            RaiseException(0xc0000005, 1, 0, std::ptr::null());
        },
        "wait" | "heartbeat" => {
            std::thread::sleep(Duration::from_secs(65));
            session.finish(&Ok(()));
        }
        "burst" => {
            let started = std::time::Instant::now();
            for _ in 0..10000 {
                diagnostics::line("PROBE_BURST bounded queue latency");
            }
            let milliseconds = started.elapsed().as_secs_f64() * 1000.0;
            std::fs::write(data.join("enqueue-ms.txt"), milliseconds.to_string()).unwrap();
            session.finish(&Ok(()));
        }
        _ => panic!("unknown probe mode"),
    }
}
