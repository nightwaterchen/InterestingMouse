use std::{env, fs, path::PathBuf, process::Command};
mod build_assets;

fn main() {
    let output_dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    build_assets::compile(&output_dir);
    println!("cargo:rerun-if-changed=resources/app.rc");
    println!("cargo:rerun-if-changed=resources/lite.rc");
    println!("cargo:rerun-if-changed=resources/app.manifest");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let kits = PathBuf::from(
        env::var("ProgramFiles(x86)").unwrap_or_else(|_| "C:/Program Files (x86)".into()),
    )
    .join("Windows Kits/10/bin");
    let mut versions: Vec<_> = fs::read_dir(&kits)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .collect();
    versions.sort();
    let rc = versions
        .into_iter()
        .rev()
        .map(|p| p.join("x64/rc.exe"))
        .find(|p| p.is_file())
        .expect("Windows SDK rc.exe is required");
    for (bin, rc_file, res_name) in [
        ("InterestingMouse-Rust", "resources/app.rc", "interestingmouse.res"),
        ("InterestingMouse-Lite", "resources/lite.rc", "interestingmouse_lite.res"),
    ] {
        let output = output_dir.join(res_name);
        let status = Command::new(&rc)
            .args(["/nologo", "/fo"])
            .arg(&output)
            .arg(rc_file)
            .status()
            .expect("run rc.exe");
        assert!(status.success(), "Windows resources failed to compile: {rc_file}");
        println!("cargo:rustc-link-arg-bin={bin}={}", output.display());
    }
}
