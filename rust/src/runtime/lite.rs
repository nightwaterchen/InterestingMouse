//! Ultra-lightweight Reveal-only runtime (`InterestingMouse-Lite.exe`).
use super::{
    argument, assets_directory, begin_switch, configure_dumps, finish_first_run, finish_switch,
    first_launch, settings_save::RuntimeSettings, ComApartment,
};
use crate::{
    diagnostics::{Metric, Timing},
    native,
    platform::{
        self,
        scheduling::{FrameWait, Target, IDLE_PERIOD},
        LayeredWindow,
    },
    reveal::RevealEngine,
    settings::Settings,
    ui::lite::{LiteAction, LiteTrayUi},
};
use serde_json::json;
use std::{sync::atomic::Ordering, time::Instant};

pub fn entry_lite(args: Vec<String>) -> Result<(), String> {
    super::dispatch(args, super::Edition::Lite)
}

pub(super) fn entry_lite_inner(
    args: Vec<String>,
    data: std::path::PathBuf,
    switching: &mut bool,
) -> Result<(), String> {
    let settings = Settings::load(data)?;
    let duration = argument(&args, "--smoke")
        .map(|v| v.parse::<f64>().map_err(|_| "Invalid smoke duration"))
        .transpose()?;
    if native::legacy_running() {
        return Err("旧版 InterestingMouse 正在运行。请先从旧版托盘正常退出后再运行轻量版。\nThe original application is running; exit it first.".into());
    }
    let first_run = first_launch(&settings, &args);
    run_lite(settings, duration, switching, first_run)
}

fn run_lite(
    settings: Settings,
    duration: Option<f64>,
    switching: &mut bool,
    mut first_run: bool,
) -> Result<(), String> {
    native::set_responsive_thread_priority("ui-lite");
    let _com = ComApartment::new();
    let mut wait = FrameWait::new(Target::Ui);
    let mut _instance = native::SingleInstance::acquire()?;
    _instance.reserve_legacy_slot()?;
    configure_dumps(&settings.directory);
    let assets = assets_directory();
    let data_dir = settings.directory.clone();
    let controller = LayeredWindow::with_proc(
        "InterestingMouse.Rust.Controller",
        true,
        native::controller_proc,
    )?;
    let _session_notifications = native::SessionNotifications::new(controller.hwnd);
    let mut tray = native::TrayIcon::with_tip(
        controller.hwnd,
        &assets.join("app-icon.ico"),
        "更有趣的鼠标 · 轻量版",
    )?;
    let mut reveal_stage = platform::RevealStage::new()?;
    let mut reveal = RevealEngine::new(&data_dir)?;
    reveal.set_force_ring(true);
    let mut guard = native::Guard::start(&data_dir, 0, controller.hwnd)?;
    let input = Some(native::InputThread::start(reveal.input_handle())?);

    let mut ui = LiteTrayUi::new(&assets)?;
    let started = Instant::now();
    let mut previous = started;
    let settings = RuntimeSettings::new(settings, started);
    let _session_save = settings.register_session_save(controller.hwnd);

    let result = (|| -> Result<(), String> {
        while platform::pump_messages() {
            wait.clear_input();
            guard.check()?;
            if duration.is_some_and(|seconds| started.elapsed().as_secs_f64() >= seconds) {
                crate::diagnostics::set_exit_reason(4);
                break;
            }
            let frame_started = Instant::now();
            let now = Instant::now();
            let elapsed = now.duration_since(previous).as_secs_f64();
            let dt = elapsed.clamp(0.0001, 0.05);
            previous = now;
            let point = platform::cursor_position();
            let period = wait.refresh_period(point);
            let mut timing = Some(Timing::with_period(Metric::Ui, period));
            let dpi = wait.dpi();
            let left = platform::key_down(1);

            tray.handle_shell_events(native::TRAY_EVENTS.swap(0, Ordering::AcqRel));
            if native::DESKTOP_CHANGED.swap(false, Ordering::AcqRel) {
                native::invalidate_desktop_host();
                reveal.invalidate_desktop();
                ui.invalidate();
            }
            if native::TRAY_REQUEST.swap(false, Ordering::AcqRel) {
                match native::startup_enabled() {
                    Ok(enabled) => ui.set_startup(enabled),
                    Err(error) => crate::diagnostics::line(&error),
                }
                let scale = (dpi.max(96) as f32) / 96.0;
                ui.open(
                    &settings.read(),
                    point.0 - (220.0 * scale) as i32,
                    point.1 - (150.0 * scale) as i32,
                    dpi,
                )?;
            }

            if let Some(action) = ui.tick(&settings.read(), dpi)? {
                match action {
                    LiteAction::SwitchToFull => {
                        ui.close();
                        timing.take();
                        if let Err(error) = begin_switch(&settings, "InterestingMouse-Rust.exe") {
                            native::error_dialog(&format!(
                                "无法切换，当前版本继续运行。\n\n{error}"
                            ));
                            previous = Instant::now();
                            continue;
                        }
                        crate::diagnostics::set_exit_reason(1);
                        crate::diagnostics::line("EXIT_REQUEST source=switch_to_full");
                        break;
                    }
                    LiteAction::Startup => {
                        if let Err(error) = native::toggle_startup(&settings.read().directory) {
                            crate::diagnostics::line(&format!(
                                "NOTE lite startup setting failed: {error}"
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
                    }
                    LiteAction::Exit => {
                        crate::diagnostics::set_exit_reason(1);
                        crate::diagnostics::line("EXIT_REQUEST source=tray_lite");
                        break;
                    }
                }
            }

            let mut settings_changed = false;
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

            if settings_changed {
                ui.invalidate();
            }
            if ui.is_open() {
                ui.raise();
            }
            settings.flush(&tray, false, left);
            drop(timing);
            if std::mem::take(switching) {
                finish_switch(&settings.read().directory);
                previous = Instant::now();
            } else if std::mem::take(&mut first_run) {
                finish_first_run(&settings.read(), &tray);
                previous = Instant::now();
            }
            let active = ui.is_open() || reveal.is_active() || reveal.is_presented();
            let sleep_period = if active {
                period
            } else {
                IDLE_PERIOD
            };
            let delay = if active || settings.is_dirty() || duration.is_some() {
                Some(sleep_period.saturating_sub(frame_started.elapsed()))
            } else {
                None
            };
            wait.wait(delay, !active);
        }
        Ok(())
    })();

    let final_save = settings.flush_on_exit(result.is_ok());
    reveal.shutdown();
    reveal_stage.hide();
    drop(ui);
    drop(input);
    drop(_session_save);
    drop(_session_notifications);
    drop(tray);
    drop(controller);
    drop(_instance);

    result.and(final_save)
}
