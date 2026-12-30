#![windows_subsystem = "windows"]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(result) = interestingmouse_rs::diagnostics::dump_command(&args) {
        std::process::exit(if result.is_ok() { 0 } else { 1 });
    }
    let exit_requested = args.iter().any(|arg| arg == "--exit");
    let outcome = std::panic::catch_unwind(|| interestingmouse_rs::runtime::entry_lite(args));
    match outcome {
        Ok(Ok(())) => {}
        Ok(Err(error)) => {
            if exit_requested {
                eprintln!("{error}");
            } else {
                interestingmouse_rs::native::error_dialog(&error);
            }
            std::process::exit(1);
        }
        Err(_) => {
            interestingmouse_rs::native::error_dialog(
                "InterestingMouse Lite stopped unexpectedly; the watchdog restores window regions.",
            );
            std::process::exit(1);
        }
    }
}
