//! Unprivileged test driver: --render-previews and --media-probe never capture the pointer.
fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let report = args
        .windows(2)
        .find(|pair| pair[0] == "--smoke-report")
        .map(|pair| pair[1].clone());
    if report.is_some()
        && (!args.iter().any(|arg| arg == "--smoke")
            || !args.iter().any(|arg| arg == "--no-pointer"))
    {
        eprintln!("--smoke-report requires --smoke and --no-pointer");
        std::process::exit(2);
    }
    let started = std::time::Instant::now();
    let result = interestingmouse_rs::runtime::entry(args);
    if let Some(path) = report {
        let data = serde_json::json!({
            "schema": 1,
            "probe": "smoke",
            "passed": result.is_ok(),
            "elapsed_ms": started.elapsed().as_secs_f64() * 1000.0
        });
        if let Err(error) = std::fs::write(path, data.to_string()) {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
    if let Err(error) = result {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
