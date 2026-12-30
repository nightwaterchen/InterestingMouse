#[cfg(feature = "full")]
mod dodge;
mod lite;
mod photo;
mod settings_save;
#[cfg(feature = "full")]
mod widget_input;
#[cfg(feature = "full")]
pub(crate) use dodge::should_wake_ui_on_move;
#[cfg(not(feature = "full"))]
pub(crate) fn should_wake_ui_on_move(_point: (i32, i32)) -> bool {
    false
}
#[cfg(feature = "full")]
use crate::{
    audio::AudioService,
    diagnostics::{Metric, Timing},
    media::{MediaCommand, MediaService, WidgetAction, WidgetKind, Widgets},
    native,
    platform::{
        self,
        scheduling::{FrameWait, Target, IDLE_PERIOD},
        LayeredWindow,
    },
    pointer::{trail, CursorKind, PointerEngine, PointerPresenter, PointerSettings},
    reveal::RevealEngine,
    settings::Settings,
    ui::{Action, Page, TrayUi},
};
pub use lite::entry_lite;
use serde_json::{json, Value};
#[cfg(feature = "full")]
use settings_save::RuntimeSettings;
use std::path::{Path, PathBuf};
#[cfg(feature = "full")]
use std::{
    collections::HashMap,
    sync::{atomic::Ordering, Arc},
    thread,
    time::{Duration, Instant},
};

fn argument(args: &[String], key: &str) -> Option<String> {
    args.iter()
        .position(|a| a == key)
        .and_then(|i| args.get(i + 1))
        .cloned()
}
fn data_directory(args: &[String]) -> Result<PathBuf, String> {
    let path = argument(args, "--data-dir")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_else(|| ".".into()))
                .join("InterestingMouseRust")
        });
    std::path::absolute(path).map_err(|e| e.to_string())
}

fn configure_dumps(data: &Path) {
    let Some(exe) = std::env::current_exe().ok() else {
        return;
    };
    if !matches!(
        exe.file_name().and_then(|v| v.to_str()),
        Some("InterestingMouse-Rust.exe" | "InterestingMouse-Lite.exe")
    ) {
        return;
    }
    match crate::diagnostics::configure_native_dumps(data) {
        Ok(Some(path)) => crate::diagnostics::line(&format!(
            "NATIVE_DUMPS enabled=true path={} count=5 type=mini",
            path.display()
        )),
        Ok(None) => crate::diagnostics::line("NATIVE_DUMPS existing_configuration_preserved"),
        Err(error) => {
            crate::diagnostics::line(&format!("NATIVE_DUMPS enabled=false error={error}"))
        }
    }
}

// The old instance remains usable until all edits are durable and CreateProcess
// succeeds. The new process waits for the old one before taking any desktop state.
fn begin_switch(settings: &settings_save::RuntimeSettings, name: &str) -> Result<(), String> {
    let target = crate::native::sibling_edition_path(name)
        .ok_or_else(|| format!("同目录下未找到 {name}。"))?;
    settings.flush_on_exit(true)?;
    crate::native::spawn_sibling_edition(&target, &settings.read().directory, true)
}

// Only an ordinary, interactive launch owns the user's logon task. In
// particular, isolated --data-dir runs and edition handovers must not claim it.
fn first_launch(settings: &crate::settings::Settings, args: &[String]) -> bool {
    settings.new_profile && args.is_empty()
}

fn register_first_startup(
    settings: &crate::settings::Settings,
    state: Result<Option<bool>, String>,
    create: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    // Persist the profile before touching Task Scheduler. Even if the user
    // deletes the task later, the next launch will see an existing profile.
    settings.save()?;
    if state?.is_none() {
        create(&settings.directory)?;
    }
    Ok(())
}

fn finish_first_run(settings: &crate::settings::Settings, tray: &crate::native::TrayIcon) {
    let result = register_first_startup(settings, crate::native::startup_state(), |data| {
        crate::native::set_startup(true, data)
    });
    if let Err(error) = result {
        crate::diagnostics::line(&format!("NOTE first startup setup failed: {error}"));
        tray.warn(
            settings.label("未能设置开机启动", "Startup setup failed"),
            settings.label(
                "程序将继续运行。可在托盘菜单中手动开启开机启动。",
                "The app will keep running. You can enable startup in the tray menu.",
            ),
        );
    }
}

// Only a working target may change the logon task. Do not redirect it during
// launch preparation, or when rolling back a failed launch.
fn finish_switch(data: &Path) {
    // Re-read at the moment of handover. A disabled task or a failed query
    // must never result in an implicitly enabled replacement.
    let update = crate::native::startup_enabled().and_then(|enabled| {
        if enabled {
            crate::native::set_startup(true, data)
        } else {
            Ok(())
        }
    });
    if let Err(error) = update {
        crate::diagnostics::line(&format!("NOTE switch startup update failed: {error}"));
        crate::native::error_dialog(&format!(
            "版本已切换，但开机启动未能同步。请在菜单中重新设置开机启动。\n\n{error}"
        ));
    }
}

fn rollback_switch(data: &Path, previous: &str, switching: bool, error: String) -> String {
    if !switching {
        return error;
    }
    if let Some(target) = crate::native::sibling_edition_path(previous) {
        if crate::native::spawn_sibling_edition(&target, data, false).is_ok() {
            return format!("新版本初始化失败，正在重新启动原版本。\n\n{error}");
        }
    }
    format!("新版本初始化失败，请手动启动 {previous}。\n\n{error}")
}

fn assets_directory() -> PathBuf {
    let executable = std::env::current_exe().unwrap_or_default();
    let beside = executable.parent().unwrap_or(Path::new(".")).join("assets");
    if beside.join("pointer/reference.json").is_file() {
        return beside;
    }
    #[cfg(any(debug_assertions, test))]
    {
        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets");
        if manifest.join("pointer/reference.json").is_file() {
            return manifest;
        }
    }
    let cwd = PathBuf::from("assets");
    if cwd.join("pointer/reference.json").is_file() {
        return cwd;
    }
    beside
}
#[cfg(feature = "full")]
pub fn entry(args: Vec<String>) -> Result<(), String> {
    dispatch(args, Edition::Full)
}

enum Edition {
    #[cfg(feature = "full")]
    Full,
    Lite,
}

fn dispatch(args: Vec<String>, edition: Edition) -> Result<(), String> {
    if let Some(result) = crate::diagnostics::dump_command(&args) {
        return result;
    }
    // Process control must work without opening a data directory, starting
    // the logger or loading settings. Both binaries use this same entry path.
    if args.iter().any(|s| s == "--help") {
        let version = env!("CARGO_PKG_VERSION");
        match edition {
            #[cfg(feature = "full")]
            Edition::Full => println!("InterestingMouse Rust {version}\n--data-dir PATH  --import-legacy PATH  --render-previews PATH\n--smoke SECONDS --no-pointer  --media-probe PATH  --exit\n--startup  --startup-control on|off|status  --watchdog PID"),
            Edition::Lite => println!("InterestingMouse Lite {version}\n--data-dir PATH  --smoke SECONDS  --exit\n--startup  --startup-control on|off|status  --watchdog PID"),
        }
        return Ok(());
    }
    let watchdog = argument(&args, "--watchdog");
    if watchdog.is_none() && args.iter().any(|s| s == "--exit") {
        return crate::native::request_exit();
    }
    let data = data_directory(&args)?;
    if watchdog.is_none() {
        if let Some(mode) = argument(&args, "--startup-control") {
            let _com = ComApartment::new();
            match mode.as_str() {
                "on" => crate::native::set_startup(true, &data)?,
                "off" => crate::native::set_startup(false, &data)?,
                "status" => {}
                _ => return Err("Expected --startup-control on, off, or status".into()),
            }
            let enabled = crate::native::startup_enabled()?;
            println!(
                "{}",
                json!({"enabled":enabled,"task":crate::native::startup_name()?})
            );
            return Ok(());
        }
    }
    ensure_normal_scheduling();
    unsafe {
        windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        )
        .ok();
    }
    crate::diagnostics::init(&data);
    if let Some(pid) = watchdog {
        let pid = pid.parse().map_err(|_| "Invalid watchdog PID")?;
        // Window recovery must still run if the log volume is unavailable.
        let session = crate::diagnostics::Session::start(&data, "watchdog").ok();
        crate::native::watchdog(
            pid,
            &data,
            argument(&args, "--watchdog-presenter")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0),
            argument(&args, "--watchdog-ui")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0),
        );
        if let Some(session) = session {
            session.finish(&Ok(()));
        }
        return Ok(());
    }

    let role = match edition {
        #[cfg(feature = "full")]
        Edition::Full => "main_or_command",
        Edition::Lite => "main_or_command_lite",
    };
    // Wait before reading shared state. From this point until the target's first
    // successful frame, every startup error follows the same rollback path.
    let wait_pid = argument(&args, "--wait-exit")
        .map(|s| s.parse::<u32>().map_err(|_| "Invalid predecessor PID"))
        .transpose()?;
    if let Some(pid) = wait_pid {
        crate::native::wait_for_process_exit(pid, 15000)?;
    }
    let mut switching = wait_pid.is_some() && args.iter().any(|s| s == "--switch-edition");
    let previous = match edition {
        #[cfg(feature = "full")]
        Edition::Full => "InterestingMouse-Lite.exe",
        Edition::Lite => "InterestingMouse-Rust.exe",
    };
    // A standalone import validates both directory trees before writing anything,
    // including diagnostic sessions. Edition changes never import legacy files.
    #[cfg(feature = "full")]
    if matches!(edition, Edition::Full) && !switching {
        if let Some(source) = argument(&args, "--import-legacy") {
            let _instance = native::SingleInstance::acquire()?;
            let count = Settings::import_from(Path::new(&source), &data)?;
            println!("Imported {count} files into {}", data.display());
            if args.len() <= 5 {
                return Ok(());
            }
        }
    }
    // Diagnostics are optional for both the target and its recovery process.
    let session = crate::diagnostics::Session::start(&data, role).ok();
    let result = match edition {
        #[cfg(feature = "full")]
        Edition::Full => {
            crate::diagnostics::line(&format!("started args={args:?}"));
            entry_inner(args, data.clone(), &mut switching)
        }
        Edition::Lite => {
            crate::diagnostics::line(&format!("started edition=lite args={args:?}"));
            lite::entry_lite_inner(args, data.clone(), &mut switching)
        }
    };
    if let Some(session) = session {
        session.finish(&result);
    }
    result.map_err(|error| rollback_switch(&data, previous, switching, error))
}

#[test]
fn first_startup_only_creates_a_missing_task_on_first_normal_launch() {
    use crate::settings::Settings;
    let base = std::env::temp_dir().join(format!("im-first-startup-{}", std::process::id()));
    std::fs::create_dir(&base).unwrap();
    for (case, state) in [
        Ok(None),
        Ok(Some(false)),
        Ok(Some(true)),
        Err("query".into()),
    ]
    .into_iter()
    .enumerate()
    {
        let path = base.join(case.to_string());
        let profile = Settings::load(path.clone()).unwrap();
        assert!(first_launch(&profile, &[]));
        for arg in [
            "--smoke",
            "--data-dir",
            "--switch-edition",
            "--startup",
            "--no-pointer",
        ] {
            assert!(!first_launch(&profile, &[arg.into()]));
        }
        let mut calls = 0;
        let missing = state == Ok(None);
        let failed = state.is_err();
        let result = register_first_startup(&profile, state, |dir| {
            assert_eq!(dir, path);
            assert!(dir.join("settings.json").is_file());
            calls += 1;
            Ok(())
        });
        assert_eq!(result.is_err(), failed);
        assert_eq!(calls, usize::from(missing));
        // A user may delete the task. Eligibility must not depend on it existing.
        let next = Settings::load(path).unwrap();
        assert!(!first_launch(&next, &[]));
    }
    std::fs::remove_dir_all(base).unwrap();
}

#[test]
#[ignore = "isolated process for the global diagnostics hook"]
fn startup_survives_unwritable_diagnostics() {
    let data = std::env::temp_dir().join(format!("im-start-diagnostics-{}", std::process::id()));
    std::fs::create_dir(&data).unwrap();
    std::fs::write(data.join("diagnostic-sessions"), b"blocked").unwrap();
    let args = || {
        vec![
            "--data-dir".into(),
            data.display().to_string(),
            "--smoke".into(),
            "bad-duration".into(),
        ]
    };
    // Reaching argument validation proves that optional logging did not
    // pre-empt the real startup result. No windows or hooks are installed.
    assert_eq!(entry_lite(args()).unwrap_err(), "Invalid smoke duration");
    #[cfg(feature = "full")]
    assert_eq!(entry(args()).unwrap_err(), "Invalid smoke duration");
    std::fs::remove_dir_all(data).unwrap();
}

fn ensure_normal_scheduling() {
    unsafe {
        use windows::Win32::System::Threading::{
            GetCurrentProcess, GetPriorityClass, ProcessPowerThrottling, SetPriorityClass,
            SetProcessInformation, BELOW_NORMAL_PRIORITY_CLASS, IDLE_PRIORITY_CLASS,
            NORMAL_PRIORITY_CLASS, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
        };
        let process = GetCurrentProcess();
        let current = GetPriorityClass(process);
        if current == BELOW_NORMAL_PRIORITY_CLASS.0 || current == IDLE_PRIORITY_CLASS.0 {
            let _ = SetPriorityClass(process, NORMAL_PRIORITY_CLASS);
        }
        let throttling = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            StateMask: 0,
        };
        let _ = SetProcessInformation(
            process,
            ProcessPowerThrottling,
            (&throttling as *const PROCESS_POWER_THROTTLING_STATE).cast(),
            std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        );
    }
}

#[cfg(feature = "full")]
fn entry_inner(args: Vec<String>, data: PathBuf, switching: &mut bool) -> Result<(), String> {
    let settings = Settings::load(data.clone())?;
    if let Some(output) = argument(&args, "--render-previews") {
        return render_previews(settings, Path::new(&output));
    }
    if let Some(output) = argument(&args, "--media-probe") {
        return media_probe(&data, Path::new(&output));
    }
    let no_pointer = args.iter().any(|a| a == "--no-pointer");
    let duration = argument(&args, "--smoke")
        .map(|v| v.parse::<f64>().map_err(|_| "Invalid smoke duration"))
        .transpose()?;
    if !no_pointer && native::legacy_running() {
        return Err("旧版 InterestingMouse 正在运行。请先从旧版托盘正常退出并恢复系统光标，再运行 Rust 版。\nThe original application is running; exit it before enabling the Rust pointer.".into());
    }
    let first_run = first_launch(&settings, &args);
    run(settings, no_pointer, duration, switching, first_run)
}

#[cfg(feature = "full")]
fn render_previews(mut settings: Settings, output: &Path) -> Result<(), String> {
    std::fs::create_dir_all(output).map_err(|e| e.to_string())?;
    let assets = assets_directory();
    let mut pointer = PointerEngine::new(&assets)?;
    let mut ui = TrayUi::new(&assets)?;
    for (name, page) in [
        ("main", Page::Main),
        ("gallery", Page::Gallery),
        ("trail", Page::Trail),
        ("trail-line-colours", Page::TrailColor),
        ("opening", Page::Opening),
        ("audio", Page::Audio),
        ("widgets", Page::Widgets),
        ("disc-colours", Page::AudioLook(1)),
        ("burst-colours", Page::AudioLook(2)),
        ("ring-colours", Page::AudioLook(3)),
        ("chladni-shape", Page::AudioLook(4)),
        ("contour-background", Page::AudioLook(0)),
        ("background", Page::Background),
    ] {
        ui.snapshot(
            page,
            &settings,
            &mut pointer,
            &output.join(format!("menu-{name}.png")),
        )?;
    }
    for (name, id) in [("standard", 0), ("black", 1), ("astra", 4), ("toon", 2)] {
        settings.data["cursorTheme"] = json!(id);
        ui.invalidate();
        ui.snapshot(
            Page::Gallery,
            &settings,
            &mut pointer,
            &output.join(format!("gallery-{name}.png")),
        )?;
        let mut sheet = platform::Canvas::new(720, 520)?;
        sheet.clear(0xfffbf9f4);
        for index in 1..33 {
            let frame =
                pointer.preview(&settings.data, CursorKind::from_index(index).unwrap(), 96)?;
            let x = ((index - 1) % 8) as i32 * 90;
            let y = ((index - 1) / 8) as i32 * 130;
            let mut c = platform::Canvas::new(frame.width, frame.height)?;
            c.pixels.copy_from_slice(&frame.pixels);
            sheet.blit(
                &c,
                x + 45 - frame.hotspot_x,
                y + 55 - frame.hotspot_y,
                frame.width,
                frame.height,
                255,
            );
            sheet.text(
                x as f32,
                y as f32 + 94.0,
                88.0,
                30.0,
                CursorKind::from_index(index).unwrap().name(),
                10.0,
                0xff1e1e1e,
                false,
            );
        }
        sheet.save_png(&output.join(format!("pointer-{name}.png")))?;
    }
    let mut widget_settings = settings.data.clone();
    widget_settings["desktopMusicWidget"]["enabled"] = json!(true);
    widget_settings["desktopCoverCluster"]["enabled"] = json!(true);
    widget_settings["desktopNote"]["enabled"] = json!(true);
    widget_settings["desktopNote"]["text"] = json!(settings.label(
        "周末清单\n\n带上相机和备用电池\n下午三点，到书店取书",
        "Weekend list\n\nPack the camera and a spare battery\nPick up the books at three",
    ));
    let mut widgets = Widgets::new(&settings.directory, &widget_settings);
    widgets.set_note_language(settings.english);
    widgets.set_assets_directory(&assets);
    let mut snapshot = crate::media::MediaSnapshot::default();
    snapshot.state.title = "Rust 联调示例".into();
    snapshot.state.artist = "本地测试画面".into();
    snapshot.state.nothing = false;
    snapshot.state.playing = true;
    snapshot.state.can_toggle = true;
    snapshot.state.can_previous = true;
    snapshot.state.can_next = true;
    let mut image = image::RgbaImage::new(640, 640);
    for (x, y, p) in image.enumerate_pixels_mut() {
        *p = image::Rgba([
            ((x * 170 / 640) + 30) as u8,
            ((y * 140 / 640) + 40) as u8,
            ((x + y) * 90 / 1280 + 70) as u8,
            255,
        ]);
    }
    snapshot.artwork = Some(Arc::new(crate::media::Artwork {
        width: 640,
        height: 640,
        rgba: image.into_raw(),
    }));
    widgets.set_hover(WidgetKind::MusicPlayer, Some((150.0, 150.0)));
    widgets.set_hover(WidgetKind::CoverCluster, Some((150.0, 150.0)));
    ui.set_widget_previews(widgets.menu_previews(&snapshot)?);
    ui.snapshot(
        Page::Widgets,
        &settings,
        &mut pointer,
        &output.join("menu-widgets-live-fixture.png"),
    )?;
    let audio = crate::audio::AudioSnapshot::default();
    for frame in widgets.tick(&snapshot, &audio, 0.2) {
        let mut canvas = platform::Canvas::new(frame.width, frame.height)?;
        canvas.pixels.copy_from_slice(&frame.pixels);
        canvas.save_png(&output.join(format!("widget-{:?}.png", frame.kind)))?;
    }
    crate::reveal::write_opening_previews(&output.join("openings"))?;
    trail::write_previews(&output.join("trails"))?;
    println!("Rendered native previews into {}", output.display());
    Ok(())
}
#[cfg(feature = "full")]
fn media_probe(data: &Path, output: &Path) -> Result<(), String> {
    let media = MediaService::start(data);
    let audio = AudioService::start();
    audio.listen(true);
    thread::sleep(Duration::from_secs(3));
    let s = media.snapshot();
    let a = audio.snapshot();
    let result = json!({
        "title": s.state.title, "artist": s.state.artist, "source": s.state.source,
        "playing": s.state.playing, "waiting": s.state.waiting, "error": s.state.error,
        "timingSource": s.timing_source, "position": s.lyrics.position_seconds,
        "lyricsLines": s.lyrics.lines.len(), "favoriteAvailable": s.favorite.is_some(),
        "artwork": s.artwork.as_ref().map(|p| json!({"width": p.width, "height": p.height})),
        "audio": {"frames": a.frames, "device": a.device.as_ref(), "audible": a.audible,
                  "peak": a.peak, "rms": a.rms}
    });
    std::fs::write(output, serde_json::to_vec_pretty(&result).unwrap())
        .map_err(|e| e.to_string())?;
    println!("Read-only media probe saved to {}", output.display());
    Ok(())
}

#[cfg(feature = "full")]
#[derive(Clone, Copy, PartialEq, Eq)]
enum DragMode {
    Move,
    Resize,
    ResizeHeight,
    ResizeWidth,
    SelectText,
}

#[cfg(feature = "full")]
#[derive(Clone, Copy)]
struct WidgetDrag {
    kind: WidgetKind,
    start: (i32, i32),
    position: (i32, i32),
    size: u32,
    height: u32,
    mode: DragMode,
    moved: bool,
}
#[cfg(feature = "full")]
fn run(
    settings: Settings,
    no_pointer: bool,
    duration: Option<f64>,
    switching: &mut bool,
    mut first_run: bool,
) -> Result<(), String> {
    native::set_responsive_thread_priority("ui");
    let _com = ComApartment::new();
    let mut wait = FrameWait::new(Target::Ui);
    let mut _instance = native::SingleInstance::acquire()?;
    if !no_pointer {
        _instance.reserve_legacy_slot()?;
    }
    configure_dumps(&settings.directory);
    let assets = assets_directory();
    let controller = LayeredWindow::with_proc(
        "InterestingMouse.Rust.Controller",
        true,
        native::controller_proc,
    )?;
    let _session_notifications = native::SessionNotifications::new(controller.hwnd);
    let mut tray = native::TrayIcon::new(controller.hwnd, &assets.join("app-icon.ico"))?;
    let mut preview_pointer = PointerEngine::new(&assets)?;
    let mut reveal_stage = platform::RevealStage::new()?;
    let mut reveal = RevealEngine::new(&settings.directory)?;
    let mut media = None;
    let empty_media = crate::media::MediaSnapshot::default();
    let audio = Arc::new(AudioService::start());
    let pointer_settings = Arc::new(PointerSettings::new(&settings.data));
    let mut widgets = Widgets::new(&settings.directory, &settings.data);
    widgets.set_note_language(settings.english);
    widgets.set_assets_directory(&assets);
    MediaService::sync_widgets(&mut media, &widgets, &settings.directory);
    let mut windows: HashMap<WidgetKind, LayeredWindow> = HashMap::new();
    let mut widget_surfaces: HashMap<WidgetKind, (Arc<Vec<u8>>, u64)> = HashMap::new();
    let mut widget_desktop_placed: HashMap<WidgetKind, (Instant, bool)> = HashMap::new();
    let mut ui = TrayUi::new(&assets)?;
    let started = Instant::now();
    let mut previous = started;
    let mut last_preview = Instant::now() - Duration::from_secs(2);
    let mut cluster_frames = crate::diagnostics::AnimationFrames::default();
    let mut interaction = widget_input::Interaction::default();
    let mut dodge = dodge::DodgeController::default();
    let mut cover_layers = dodge::CoverLayers::default();
    let mut raw_frames: Vec<crate::media::WidgetFrame> = Vec::new();
    let mut pending_focus_note = false;
    let mut last_ime_caret: Option<(i32, i32, i32)> = None;
    let mut last_note_zones: Option<crate::media::NoteActivatableZones> = None;
    let mut presenter = if no_pointer {
        None
    } else {
        Some(PointerPresenter::start(
            assets.clone(),
            settings.directory.clone(),
            pointer_settings.clone(),
            audio.clone(),
        )?)
    };
    let mut guard = presenter
        .as_ref()
        .map(|presenter| {
            native::Guard::start(
                &settings.directory,
                presenter.window_handle(),
                controller.hwnd,
            )
        })
        .transpose()?;
    let input = if let Some(presenter) = &presenter {
        let input = native::InputThread::start(reveal.input_handle())?;
        presenter.enable();
        Some(input)
    } else {
        None
    };
    let settings = RuntimeSettings::new(settings, started);
    let _session_save = settings.register_session_save(controller.hwnd);
    let mut settings_changed = false;
    #[cfg(any(debug_assertions, test))]
    let mut previous_settings = (settings.read().data.clone(), settings.read().english);
    let result = (|| -> Result<(), String> {
        loop {
            let running = platform::pump_messages();
            wait.clear_input();
            let now = Instant::now();
            settings_changed |= interaction.dispatch(
                &mut widgets,
                &settings,
                &windows,
                &raw_frames,
                media.as_ref(),
                ui.is_open(),
                running,
                now,
            );
            if !running {
                break;
            }
            if let Some(guard) = guard.as_mut() {
                guard.check()?;
            }
            if duration.is_some_and(|seconds| started.elapsed().as_secs_f64() >= seconds) {
                crate::diagnostics::set_exit_reason(4);
                break;
            }
            let frame_started = Instant::now();
            let mut save_photo = false;
            let elapsed = now.duration_since(previous).as_secs_f64();
            let dt = elapsed.clamp(0.0001, 0.05);
            previous = now;
            let point = platform::cursor_position();
            let period = wait.refresh_period(point);
            let mut timing = Some(Timing::with_period(Metric::Ui, period));
            let dpi = wait.dpi();
            let left = platform::key_down(1);
            tray.handle_shell_events(native::TRAY_EVENTS.swap(0, Ordering::AcqRel));
            let desktop_changed = native::DESKTOP_CHANGED.swap(false, Ordering::AcqRel);
            if desktop_changed {
                native::invalidate_desktop_host();
                widget_desktop_placed.clear();
                reveal.invalidate_desktop();
                ui.invalidate();
            }
            if native::TRAY_REQUEST.swap(false, Ordering::AcqRel) {
                match native::startup_enabled() {
                    Ok(enabled) => ui.set_startup(enabled),
                    Err(error) => crate::diagnostics::line(&error),
                }
                ui.open(
                    &settings.read(),
                    &mut preview_pointer,
                    point.0 - 300,
                    point.1 - 430,
                    dpi,
                )?;
            }
            let actions = ui.tick(&settings.read(), &mut preview_pointer, dpi)?;
            let mut quitting = false;
            for action in actions {
                match action {
                    Action::EditNote => {
                        ui.close();
                        if !settings.read().boolean("/desktopNote/enabled", false) {
                            settings_changed |= settings.set("/desktopNote/enabled", json!(true));
                        }
                        pending_focus_note = true;
                    }
                    Action::Exit => {
                        crate::diagnostics::set_exit_reason(1);
                        crate::diagnostics::line("EXIT_REQUEST source=tray");
                        quitting = true;
                        break;
                    }
                    Action::Toggle(key) => {
                        let value = !settings.read().boolean(&key, false);
                        settings_changed |= settings.set(&key, json!(value));
                    }
                    Action::ToggleBurstColor(flag) => {
                        settings_changed |=
                            settings.edit(|data| crate::settings::toggle_burst_color(data, flag));
                    }
                    Action::Set(key, value) => {
                        if key == "removeWhitelist" || key == "toggleWhitelist" {
                            settings_changed |= settings.edit(|data| {
                                let Some(list) = data["desktopRevealWhitelist"].as_array_mut()
                                else {
                                    return false;
                                };
                                let old_len = list.len();
                                list.retain(|v| {
                                    !v.as_str().zip(value.as_str()).is_some_and(|(a, b)| {
                                        crate::reveal::normalize_name(a)
                                            == crate::reveal::normalize_name(b)
                                    })
                                });
                                if key == "toggleWhitelist" && list.len() == old_len {
                                    list.push(value);
                                }
                                list.len() != old_len
                            });
                        } else if key == "globalLeftControl" {
                            settings_changed |= settings.set("desktopRevealCustomKey", json!(0));
                            settings_changed |=
                                settings.set("desktopRevealActivationKey", json!("LeftControl"));
                        } else {
                            settings_changed |= settings.set(&key, value);
                        }
                    }
                    Action::Language(english) => {
                        if settings.set_language(english) {
                            settings_changed = true;
                            widgets.set_note_language(english);
                            // Reopen with the new labels and language-specific menu width.
                            ui.close();
                        }
                    }
                    Action::SwitchToLite => {
                        ui.close();
                        timing.take();
                        if let Err(error) = begin_switch(&settings, "InterestingMouse-Lite.exe") {
                            native::error_dialog(&format!(
                                "无法切换，当前版本继续运行。\n\n{error}"
                            ));
                            previous = Instant::now();
                            break;
                        }
                        crate::diagnostics::set_exit_reason(1);
                        crate::diagnostics::line("EXIT_REQUEST source=switch_to_lite");
                        quitting = true;
                        break;
                    }
                    Action::Startup => {
                        if let Err(error) = native::toggle_startup(&settings.read().directory) {
                            crate::diagnostics::line(&format!(
                                "NOTE startup setting failed: {error}"
                            ));
                            ui.close();
                            timing.take();
                            native::error_dialog(&format!(
                                "无法更新开机启动，程序继续运行。\n\n{error}"
                            ));
                            previous = Instant::now();
                        }
                        if let Ok(enabled) = native::startup_enabled() {
                            ui.set_startup(enabled);
                        }
                        ui.invalidate();
                    }
                    Action::ExportDiagnostics => {
                        ui.close();
                        let export_result = crate::diagnostics::export(
                            &settings.read().directory,
                            &settings.read().data,
                        );
                        timing.take();
                        match export_result {
                            Ok(path) => native::info_dialog(&format!(
                                "{}\n{}",
                                settings.read().label("诊断包已保存", "Diagnostics saved"),
                                path.display()
                            )),
                            Err(error) => native::error_dialog(&error),
                        }
                        previous = Instant::now();
                    }
                    Action::SetProcessKey(name, key) => {
                        settings_changed |=
                            settings.edit(|data| set_process_key(data, &name, Some(key)));
                    }
                    Action::Shortcut(_) => {}
                    Action::SelectPhoto => {
                        let owner = ui.top_window();
                        let english = settings.read().english;
                        timing.take();
                        let picked = native::open_file(owner, true, english);
                        previous = Instant::now();
                        ui.sync_buttons();
                        if let Some(path) = picked {
                            let imported = photo::import(&path, &settings.read().directory);
                            match imported {
                                Ok(path) => {
                                    let previous = settings.read().text("astraPhotoPath", "");
                                    settings_changed |= settings.set("astraPhotoPath", json!(path));
                                    settings_changed |= settings.set("astraBackground", json!(1));
                                    settings.retire_photo_after_save(previous);
                                    save_photo = true;
                                }
                                Err(error) => {
                                    let title =
                                        settings.read().label("群星背景", "Astra background");
                                    let prefix = settings.read().label(
                                        "无法读取这张图片，请选择有效的 JPG、PNG 或其他支持的图片。",
                                        "Could not read this image. Choose a valid JPG, PNG or another supported image.",
                                    );
                                    native::error_dialog_owned(
                                        owner,
                                        title,
                                        &format!("{prefix}\n\n{error}"),
                                    );
                                    previous = Instant::now();
                                    ui.sync_buttons();
                                }
                            }
                        }
                    }
                    Action::SelectProgram => {
                        let owner = ui.top_window();
                        let english = settings.read().english;
                        timing.take();
                        let picked = native::open_file(owner, false, english);
                        previous = Instant::now();
                        ui.sync_buttons();
                        if let Some(path) = picked {
                            ui.remember_process_icon(&path);
                            if let Some(os_name) = path.file_name() {
                                let name = os_name.to_string_lossy().to_string();
                                settings_changed |= settings.edit(|data| {
                                    if !data["desktopRevealWhitelist"].is_array() {
                                        data["desktopRevealWhitelist"] = json!([]);
                                    }
                                    let Some(list) = data["desktopRevealWhitelist"].as_array_mut()
                                    else {
                                        return false;
                                    };
                                    if list.iter().any(|v| {
                                        v.as_str().is_some_and(|s| s.eq_ignore_ascii_case(&name))
                                    }) {
                                        return false;
                                    }
                                    list.push(json!(name));
                                    true
                                });
                            }
                        }
                    }
                    Action::RemoveProcessKey(name) => {
                        settings_changed |=
                            settings.edit(|data| set_process_key(data, &name, None));
                    }
                    Action::SelectProcess => {
                        let owner = ui.top_window();
                        let english = settings.read().english;
                        timing.take();
                        let picked = native::open_file(owner, false, english);
                        previous = Instant::now();
                        ui.sync_buttons();
                        if let Some(path) = picked {
                            ui.remember_process_icon(&path);
                            if let Some(stem) = path.file_stem() {
                                let name = stem.to_string_lossy().to_string();
                                ui.open_page(
                                    Page::ProcessKey(name),
                                    &settings.read(),
                                    &mut preview_pointer,
                                    dpi,
                                )?;
                            }
                        }
                    }
                    Action::Effect(id) => {
                        settings_changed |= settings.set("musicEffect", json!(id));
                        ui.open_page(
                            Page::AudioLook(id),
                            &settings.read(),
                            &mut preview_pointer,
                            dpi,
                        )?;
                    }
                    Action::TrailLine => {
                        settings_changed |= settings.set(
                            crate::pointer::trail::STYLE_KEY,
                            json!(crate::pointer::trail::TrailStyle::Line.name()),
                        );
                        ui.open_page(
                            Page::TrailColor,
                            &settings.read(),
                            &mut preview_pointer,
                            dpi,
                        )?;
                    }
                    Action::SetTrailColor(color) => {
                        settings_changed |=
                            settings.set(crate::pointer::trail::LINE_COLOR_KEY, json!(color));
                        settings_changed |= settings.set(
                            crate::pointer::trail::STYLE_KEY,
                            json!(crate::pointer::trail::TrailStyle::Line.name()),
                        );
                    }
                    Action::Open(page) => {
                        ui.open_page(page, &settings.read(), &mut preview_pointer, dpi)?;
                    }
                    Action::CustomStyle(slot, style) => {
                        settings_changed |=
                            settings.edit(|data| set_slot(data, "customCursorStyles", slot, style));
                        settings_changed |=
                            settings.edit(|data| set_slot(data, "customCursorShapes", slot, '-'));
                        settings_changed |= settings.set("cursorTheme", json!(3));
                    }
                    Action::CustomShape(slot, source) => {
                        if slot == source
                            || slot == 0
                            || slot >= 33
                            || source == 0
                            || source >= 33
                            || (20..=28).contains(&slot)
                        {
                            continue;
                        }
                        let style = settings
                            .read()
                            .text("customCursorStyles", "")
                            .chars()
                            .nth(source)
                            .filter(|c| matches!(c, '0' | '1' | '2' | '4'))
                            .unwrap_or('0');
                        let actual = settings
                            .read()
                            .text("customCursorShapes", "")
                            .chars()
                            .nth(source)
                            .filter(|c| *c >= 'B' && *c <= 'a')
                            .unwrap_or((b'A' + source as u8) as char);
                        if (20..=28).contains(&((actual as u8 - b'A') as usize)) {
                            continue;
                        }
                        settings_changed |= settings.edit(|data| {
                            set_slot(
                                data,
                                "customCursorShapes",
                                slot,
                                if actual == (b'A' + slot as u8) as char {
                                    '-'
                                } else {
                                    actual
                                },
                            )
                        });
                        settings_changed |=
                            settings.edit(|data| set_slot(data, "customCursorStyles", slot, style));
                        settings_changed |= settings.set("cursorTheme", json!(3));
                    }
                    Action::None => {}
                }
            }
            if quitting {
                break;
            }
            if settings_changed {
                ui.invalidate();
                widgets.update_settings(&settings.read().data);
                MediaService::sync_widgets(&mut media, &widgets, &settings.read().directory);
            }
            let reveal_timing = Timing::with_period(Metric::Reveal, period);
            reveal.set_suspended(native::session_locked());
            reveal.update(&settings.read().data, point, dt)?;
            if let Some(radius) = reveal.take_radius_change() {
                settings_changed |= settings.set("desktopRevealRadius", json!(radius));
            }
            if let Some(frame) = reveal.render() {
                reveal_stage.present_revision(frame, reveal.frame_revision())?;
            } else {
                reveal_stage.hide();
            }
            drop(reveal_timing);
            if let Some(presenter) = &presenter {
                presenter.set_reveal_active(reveal.is_active());
                if let Some(error) = presenter.failure() {
                    return Err(error);
                }
            }
            let unseen = native::widgets_unseen();
            widgets.set_unseen(unseen);
            let media_snapshot = if let Some(service) = &media {
                service.set_unseen(unseen);
                service.snapshot()
            } else {
                empty_media.clone()
            };
            if ui.widgets_page_open() && last_preview.elapsed() > Duration::from_secs(1) {
                if let Ok(previews) = widgets.menu_previews(&media_snapshot) {
                    ui.set_widget_previews(previews);
                }
                last_preview = Instant::now();
            }
            let audio_wanted = presenter
                .as_ref()
                .is_some_and(PointerPresenter::wants_audio)
                || settings.read().boolean("/standaloneMusic/enabled", false)
                || settings
                    .read()
                    .boolean("/desktopMusicWidget/enabled", false)
                || (settings
                    .read()
                    .boolean("/desktopCoverCluster/enabled", false)
                    && settings
                        .read()
                        .boolean("/desktopCoverCluster/spectrumEnabled", true)
                    && (!settings
                        .read()
                        .boolean("/desktopCoverCluster/lyricsEnabled", true)
                        || media_snapshot.lyrics.lines.is_empty()));
            audio.listen(audio_wanted && !unseen);
            let spectrum = audio.snapshot();
            widgets.set_reveal_active(reveal.is_presented() || reveal.is_holding_windows());
            // Cover tweens follow elapsed time even after a slow frame. Clamping
            // their clock makes an overloaded transition run in slow motion.
            raw_frames = widgets.tick(&media_snapshot, &spectrum, elapsed);
            let dodge_enabled = !unseen && settings.read().boolean(dodge::SETTING_KEY, false);
            let dodge_paused = ui.is_open()
                || interaction.drag.is_some()
                || interaction.pending_track.is_some()
                || reveal.is_active()
                || reveal.is_presented()
                || reveal.is_holding_windows()
                || reveal.is_trigger_key_down();
            let mut frames = raw_frames.clone();
            dodge.step(
                &mut frames,
                &widgets.cluster_tiles,
                point,
                dodge_enabled && !dodge_paused,
                platform::animations_enabled(),
                dt,
                platform::work_area,
            );
            let scattered = cover_layers.show(&dodge, &widgets.cluster_tiles, widgets.cluster.size)?;
            let cluster_transitioning = widgets.cluster_transitioning();
            let mut hover_window = None;
            for frame in &frames {
                let mut created = false;
                let window = if let Some(window) = windows.get_mut(&frame.kind) {
                    window
                } else {
                    created = true;
                    let w = LayeredWindow::with_proc(
                        &format!("InterestingMouse.Rust.Widget.{:?}", frame.kind),
                        false,
                        native::widget_proc,
                    )?;
                    if frame.kind == WidgetKind::Note {
                        // Allow native OS click activation on editable regions via WM_MOUSEACTIVATE.
                        w.set_activatable(true);
                        native::set_note_window(w.hwnd);
                    }
                    windows.insert(frame.kind, w);
                    windows.get_mut(&frame.kind).unwrap()
                };
                let was_visible = window.visible;
                let cached = widget_surfaces
                    .entry(frame.kind)
                    .or_insert_with(|| (frame.pixels.clone(), 0));
                let same_pixels = Arc::ptr_eq(&cached.0, &frame.pixels)
                    || cached.0.as_slice() == frame.pixels.as_slice();
                if !same_pixels {
                    cached.1 = cached.1.wrapping_add(1);
                }
                cached.0 = frame.pixels.clone();
                let same = was_visible
                    && window.dimensions() == (frame.width, frame.height)
                    && same_pixels;
                if same {
                    if window.x != frame.x || window.y != frame.y {
                        window.move_to(frame.x, frame.y);
                    }
                } else {
                    window.present(
                        &frame.pixels,
                        frame.width,
                        frame.height,
                        frame.x,
                        frame.y,
                        255,
                    )?;
                    if frame.kind == WidgetKind::CoverCluster
                        && (cluster_transitioning || cluster_frames.active())
                    {
                        cluster_frames.submitted(Instant::now());
                    }
                }
                let through = dodge.through(frame.kind);
                let above = frame.topmost || reveal.is_holding_windows();
                window.set_click_through(through);
                window.set_topmost(above);
                window.set_cloaked((frame.reveal_only && !reveal.is_holding_windows())
                    || (frame.kind == WidgetKind::CoverCluster && scattered))?;
                let note_editing_now = frame.kind == WidgetKind::Note && widgets.is_note_editing();
                if !above && !reveal.is_presented() && !note_editing_now {
                    let should_place = created
                        || !was_visible
                        || desktop_changed
                        || widget_desktop_placed.get(&frame.kind).is_none_or(
                            |(last_at, last_above)| {
                                *last_above != above
                                    || now.duration_since(*last_at) >= Duration::from_millis(500)
                            },
                        );
                    if should_place {
                        native::place_widget_on_desktop(window.hwnd);
                        widget_desktop_placed.insert(frame.kind, (now, above));
                    }
                } else {
                    widget_desktop_placed.insert(frame.kind, (now, above));
                }
                let over = !through
                    && point.0 >= frame.x
                    && point.1 >= frame.y
                    && point.0 < frame.x + frame.width as i32
                    && point.1 < frame.y + frame.height as i32
                    // Reveal composites desktop widgets, including cloaked ones.
                    // On the desktop only the actual input target may react.
                    && (reveal.is_presented()
                        || *hover_window.get_or_insert_with(|| native::window_at(point))
                            == window.hwnd);
                widgets.set_hover(
                    frame.kind,
                    over.then_some(((point.0 - frame.x) as f32, (point.1 - frame.y) as f32)),
                );
                if over {
                    let resource = match widgets.hit_test(
                        frame.kind,
                        (point.0 - frame.x) as f32,
                        (point.1 - frame.y) as f32,
                    ) {
                        WidgetAction::EditNote => 32513,
                        WidgetAction::Resize => 32642,
                        WidgetAction::ResizeWidth => 32644,
                        WidgetAction::ResizeHeight => 32645,
                        WidgetAction::Drag => 32646,
                        WidgetAction::None => 32512,
                        _ => 32649,
                    };
                    window.set_cursor(resource);
                }
            }
            if std::mem::take(&mut pending_focus_note) {
                if let Some(note_window) = windows.get(&WidgetKind::Note) {
                    if note_window.visible {
                        widgets.focus_note_inline();
                        note_window.focus();
                    }
                }
            }
            if frames.iter().any(|f| f.kind == WidgetKind::Note) {
                let zones = widgets.note_activatable_zones();
                if last_note_zones.as_ref() != Some(&zones) {
                    native::set_note_activatable_zones(zones.clone());
                    last_note_zones = Some(zones);
                }
            } else if last_note_zones.is_some() {
                native::set_note_activatable_zones(Default::default());
                last_note_zones = None;
            }
            if widgets.is_note_editing() {
                if let (Some(note_window), Some((cx, cy, ch))) =
                    (windows.get(&WidgetKind::Note), widgets.note_caret_pixel())
                {
                    let caret_i = (cx.round() as i32, cy.round() as i32, ch.round() as i32);
                    if last_ime_caret != Some(caret_i) {
                        native::set_note_ime_caret(caret_i.0, caret_i.1, caret_i.2);
                        platform::ime_set_caret(note_window.hwnd, caret_i.0, caret_i.1, caret_i.2);
                        last_ime_caret = Some(caret_i);
                    }
                }
            } else {
                last_ime_caret = None;
            }
            reveal_stage.stack_with_widgets(
                cover_layers.visible().chain(
                    frames
                        .iter()
                        .rev()
                        .filter(|frame| frame.topmost || reveal.is_holding_windows())
                        .filter_map(|frame| windows.get(&frame.kind)),
                ),
                ui.bottom_window(),
            );
            if !cluster_transitioning {
                if let Some(report) = cluster_frames.finish() {
                    crate::diagnostics::line(&report);
                }
            }
            for (kind, window) in &mut windows {
                if !frames.iter().any(|f| f.kind == *kind) {
                    if *kind == WidgetKind::Note && widgets.end_note_edit() {
                        window.blur();
                    }
                    window.set_click_through(false);
                    window.hide();
                    widget_desktop_placed.remove(kind);
                }
            }
            let note_wheel_hwnd = frames
                .iter()
                .find(|f| {
                    f.kind == WidgetKind::Note && (!f.reveal_only || reveal.is_holding_windows())
                })
                .and_then(|_| windows.get(&WidgetKind::Note))
                .map(|w| w.hwnd)
                .unwrap_or(0);
            native::set_note_wheel_target(note_wheel_hwnd);
            let mut surfaces = vec![];
            for frame in &frames {
                if let Some(window) = windows.get(&frame.kind) {
                    let (pixels, revision) = &widget_surfaces[&frame.kind];
                    surfaces.push(crate::reveal::WidgetSurface {
                        handle: window.hwnd,
                        width: frame.width,
                        height: frame.height,
                        pixels: pixels.clone(),
                        x: frame.x,
                        y: frame.y,
                        above_reveal: frame.topmost || reveal.is_holding_windows(),
                        revision: *revision,
                    });
                }
            }
            reveal.set_widget_surfaces(surfaces);
            if !ui.is_open() {
                if let Some(d) = &mut interaction.drag {
                    if d.mode == DragMode::SelectText {
                        if !d.moved
                            && (point.0 - d.start.0).abs() + (point.1 - d.start.1).abs() >= 3
                        {
                            d.moved = true;
                        }
                        if d.moved {
                            let p = widgets.placement(WidgetKind::Note);
                            widgets.drag_note_select_to(
                                (point.0 - p.x) as f32,
                                (point.1 - p.y) as f32,
                            );
                        }
                    } else {
                        let (dx, dy) = (point.0 - d.start.0, point.1 - d.start.1);
                        let (key, value) = if d.kind == WidgetKind::Note {
                            let (min_w, max_w, min_h, max_h) = widgets.note_bounds(point);
                            let (x, y, width, height) = match d.mode {
                                DragMode::Move => {
                                    (d.position.0 + dx, d.position.1 + dy, d.size, d.height)
                                }
                                DragMode::Resize => (
                                    d.position.0,
                                    d.position.1,
                                    (d.size as i32 + dx).clamp(min_w as i32, max_w as i32) as u32,
                                    (d.height as i32 + dy).clamp(min_h as i32, max_h as i32) as u32,
                                ),
                                DragMode::ResizeHeight => (
                                    d.position.0,
                                    d.position.1,
                                    d.size,
                                    (d.height as i32 + dy).clamp(min_h as i32, max_h as i32) as u32,
                                ),
                                DragMode::ResizeWidth => (
                                    d.position.0,
                                    d.position.1,
                                    (d.size as i32 + dx).clamp(min_w as i32, max_w as i32) as u32,
                                    d.height,
                                ),
                                DragMode::SelectText => {
                                    (d.position.0, d.position.1, d.size, d.height)
                                }
                            };
                            widgets.set_note_placement(x, y, width, height)
                        } else {
                            let (x, y, size) = if d.mode == DragMode::Resize {
                                (
                                    d.position.0,
                                    d.position.1,
                                    (d.size as i32 + (dx + dy) / 2).clamp(
                                        if matches!(
                                            d.kind,
                                            WidgetKind::MusicPlayer | WidgetKind::Note
                                        ) {
                                            192
                                        } else {
                                            128
                                        },
                                        568.min({
                                            let area = platform::work_area(point);
                                            area.width().min(area.height())
                                        })
                                        .max(
                                            if matches!(
                                                d.kind,
                                                WidgetKind::MusicPlayer | WidgetKind::Note
                                            ) {
                                                192
                                            } else {
                                                128
                                            },
                                        ),
                                    ) as u32,
                                )
                            } else {
                                (d.position.0 + dx, d.position.1 + dy, d.size)
                            };
                            widgets.set_placement(d.kind, x, y, size)
                        };
                        settings_changed |= settings.set(key, value);
                    }
                    if !left && !reveal.is_active() {
                        if matches!(
                            d.mode,
                            DragMode::Resize | DragMode::ResizeHeight | DragMode::ResizeWidth
                        ) {
                            widgets.set_resizing(d.kind, false);
                        }
                        interaction.drag = None;
                    }
                }
            } else {
                interaction.pending_track = None;
                if let Some(d) = &interaction.drag {
                    if matches!(
                        d.mode,
                        DragMode::Resize | DragMode::ResizeHeight | DragMode::ResizeWidth
                    ) {
                        widgets.set_resizing(d.kind, false);
                    }
                }
                interaction.drag = None;
                if widgets.end_note_edit() {
                    if let Some(w) = windows.get(&WidgetKind::Note) {
                        w.blur();
                    }
                }
                for kind in windows.keys() {
                    widgets.set_pressed(*kind, None);
                }
            }
            if settings_changed {
                if presenter.is_some() && pointer_settings.publish(&settings.read().data) {
                    Target::Pointer.notify();
                }
            }
            if ui.is_open() {
                ui.raise();
            }
            #[cfg(any(debug_assertions, test))]
            {
                let current_state = (&settings.read().data, settings.read().english);
                assert_settings_change_marked(
                    (&previous_settings.0, previous_settings.1),
                    current_state,
                    settings_changed,
                );
                if settings_changed {
                    previous_settings.0.clone_from(current_state.0);
                    previous_settings.1 = current_state.1;
                }
            }
            settings.flush(&tray, save_photo, left);
            settings_changed = false;
            drop(timing);
            if std::mem::take(switching) {
                finish_switch(&settings.read().directory);
                previous = Instant::now();
            } else if std::mem::take(&mut first_run) {
                finish_first_run(&settings.read(), &tray);
                previous = Instant::now();
            }
            let ui_active = !unseen
                && (ui.is_animating()
                    || reveal.is_active()
                    || reveal.is_presented()
                    || interaction.drag.is_some()
                    || dodge.is_animating());
            let widget_period = if unseen {
                None
            } else {
                widgets.active_period(&media_snapshot, &spectrum)
            };
            let fast = ui_active || widget_period.is_some();
            let sleep_period = if ui_active {
                period
            } else if let Some(wp) = widget_period {
                wp.max(period)
            } else {
                IDLE_PERIOD
            };
            let delay = (!(unseen && !settings.is_dirty() && duration.is_none()))
                .then(|| sleep_period.saturating_sub(frame_started.elapsed()));
            wait.wait(delay, !fast && !unseen);
        }
        Ok(())
    })();
    // Retain edits made earlier in a frame even if a later operation failed.
    #[cfg(any(debug_assertions, test))]
    assert_settings_change_marked(
        (&previous_settings.0, previous_settings.1),
        (&settings.read().data, settings.read().english),
        settings_changed,
    );
    let final_save = settings.flush_on_exit(result.is_ok());
    dodge.clear();
    reveal.shutdown();
    if let Some(presenter) = &mut presenter {
        presenter.stop();
    }
    drop(presenter);
    drop(ui);
    drop(windows);
    drop(widgets);
    drop(media);
    drop(audio);
    reveal_stage.hide();
    drop(input);
    drop(_session_save);
    drop(_session_notifications);
    drop(tray);
    drop(controller);
    drop(_instance);
    result.and(final_save)
}

#[cfg(any(debug_assertions, test))]
fn assert_settings_change_marked(previous: (&Value, bool), current: (&Value, bool), changed: bool) {
    assert!(
        changed || (previous.0 == current.0 && previous.1 == current.1),
        "settings changed without being marked dirty"
    );
}

#[cfg(test)]
mod settings_change_tests {
    use super::*;

    #[test]
    fn no_change_and_marked_change_pass_frame_check() {
        let before = json!({"desktopCoverCluster":{"x":10}});
        assert_settings_change_marked((&before, false), (&before, false), false);
        let after = json!({"desktopCoverCluster":{"x":20}});
        assert_settings_change_marked((&before, false), (&after, false), true);
        assert_settings_change_marked((&before, false), (&before, true), true);
    }

    #[test]
    #[should_panic(expected = "settings changed without being marked dirty")]
    fn missing_marker_for_nested_setting_change_is_detected() {
        let before = json!({"desktopCoverCluster":{"x":10}});
        let after = json!({"desktopCoverCluster":{"x":20}});
        assert_settings_change_marked((&before, false), (&after, false), false);
    }

    #[test]
    #[should_panic(expected = "settings changed without being marked dirty")]
    fn missing_marker_for_language_change_is_detected() {
        let data = json!({"desktopCoverCluster":{"x":10}});
        assert_settings_change_marked((&data, false), (&data, true), false);
    }

    #[test]
    fn ensure_normal_scheduling_restores_below_normal_priority() {
        unsafe {
            use windows::Win32::System::Threading::{
                GetCurrentProcess, GetPriorityClass, SetPriorityClass, BELOW_NORMAL_PRIORITY_CLASS,
                NORMAL_PRIORITY_CLASS, PROCESS_CREATION_FLAGS,
            };
            let process = GetCurrentProcess();
            let original = GetPriorityClass(process);
            SetPriorityClass(process, BELOW_NORMAL_PRIORITY_CLASS).unwrap();
            assert_eq!(GetPriorityClass(process), BELOW_NORMAL_PRIORITY_CLASS.0);
            ensure_normal_scheduling();
            assert_eq!(GetPriorityClass(process), NORMAL_PRIORITY_CLASS.0);
            let _ = SetPriorityClass(process, PROCESS_CREATION_FLAGS(original));
        }
    }
}

#[cfg(feature = "full")]
fn keep_widget_on_screen(
    widgets: &mut Widgets,
    kind: WidgetKind,
    frames: &[crate::media::WidgetFrame],
    data: &mut Value,
) -> bool {
    let p = widgets.placement(kind).clone();
    let Some(frame) = frames.iter().find(|f| f.kind == kind) else {
        return false;
    };
    let width = if kind == WidgetKind::MusicPlayer {
        p.size as i32
    } else {
        frame.width as i32
    };
    let height = if kind == WidgetKind::MusicPlayer {
        p.size as i32
    } else {
        frame.height as i32
    };
    let offset = (p.x - frame.x, p.y - frame.y);
    let area = platform::work_area((frame.x + width / 2, frame.y + height / 2));
    let margin = if kind == WidgetKind::CoverCluster {
        (28.0 * p.size as f64 / 192.0).ceil() as i32
    } else {
        0
    };
    let x = frame.x.clamp(
        area.left - margin,
        (area.right - width + margin).max(area.left - margin),
    );
    let y = frame.y.clamp(
        area.top - margin,
        (area.bottom - height + margin).max(area.top - margin),
    );
    let (key, value) = if kind == WidgetKind::Note {
        widgets.set_note_placement(x + offset.0, y + offset.1, p.size, frame.height)
    } else {
        widgets.set_placement(kind, x + offset.0, y + offset.1, p.size)
    };
    set_path(data, key, value)
}
fn set_path(data: &mut Value, key: &str, value: Value) -> bool {
    if key == "/desktopCoverCluster/floatingCount" {
        let value = json!(value
            .as_f64()
            .unwrap_or(crate::settings::DEFAULT_CLUSTER_COVERS as f64)
            .round()
            .clamp(0.0, crate::settings::MAX_CLUSTER_COVERS as f64)
            as i64);
        return replace_setting(&mut data["desktopCoverCluster"]["floatingCount"], value);
    }
    if key.starts_with('/') {
        data.pointer_mut(key)
            .is_some_and(|target| replace_setting(target, value))
    } else if data.get(key) == Some(&value) {
        false
    } else {
        data[key] = value;
        true
    }
}
fn replace_setting(target: &mut Value, value: Value) -> bool {
    if *target == value {
        return false;
    }
    *target = value;
    true
}
#[cfg(test)]
pub(crate) fn apply_setting_for_test(data: &mut Value, key: &str, value: Value) {
    set_path(data, key, value);
}
#[cfg(feature = "full")]
fn set_slot(data: &mut Value, key: &str, slot: usize, code: char) -> bool {
    let mut chars: Vec<char> = data[key].as_str().unwrap_or_default().chars().collect();
    chars.resize(33, '-');
    if slot < chars.len() {
        chars[slot] = code;
    }
    set_path(data, key, json!(chars.into_iter().collect::<String>()))
}

#[cfg(test)]
#[test]
fn cluster_slider_actions_store_integer_settings() {
    let mut data = crate::settings::defaults();
    for (value, expected) in [(0.0, 0), (8.0, 8), (24.0, 24), (25.0, 24)] {
        set_path(
            &mut data,
            "/desktopCoverCluster/floatingCount",
            json!(value),
        );
        assert_eq!(
            data["desktopCoverCluster"]["floatingCount"].as_i64(),
            Some(expected)
        );
    }
}
#[cfg(feature = "full")]
fn set_process_key(data: &mut Value, name: &str, key: Option<u32>) -> bool {
    let name = crate::reveal::normalize_name(name);
    let mut values = data["desktopRevealProcessKeys"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    values.retain(|v| {
        v["processName"]
            .as_str()
            .is_none_or(|s| crate::reveal::normalize_name(s) != name)
    });
    if let Some(key) = key {
        if crate::reveal::valid_key(key) && !name.is_empty() {
            values.push(json!({"processName":name,"key":key}));
        }
    }
    set_path(data, "desktopRevealProcessKeys", json!(values))
}
pub(crate) struct ComApartment(bool);
impl ComApartment {
    pub(crate) fn new() -> Self {
        Self(
            unsafe {
                windows::Win32::System::Com::CoInitializeEx(
                    None,
                    windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
                )
            }
            .is_ok(),
        )
    }
}
impl Drop for ComApartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                windows::Win32::System::Com::CoUninitialize();
            }
        }
    }
}
