//! CursorScaleMenu and TrayValueSliderControl's authored tracks and original input rules.
use super::*;
use crate::frontend::Canvas;
/// Preserve the settings schema at every slider input boundary. Rounded f64
/// coordinates are still JSON floats unless explicitly encoded as integers.
pub(crate) fn setting_action(page: &Page, value: f64) -> Action {
    let (key, min, max, _) = slider_values(page);
    let value = value.clamp(min, max);
    let value = if *page == Page::AudioSize {
        50.0 + ((value - 50.0) / 10.0).round_ties_even() * 10.0
    } else {
        value.round_ties_even()
    };
    Action::Set(
        key.into(),
        if *page == Page::AudioDelay {
            json!(value)
        } else {
            json!(value as i64)
        },
    )
}
pub(super) fn value(page: &Page, s: &Settings) -> f64 {
    let (key, min, max, default) = slider_values(page);
    let default = if *page == Page::AudioSize {
        s.number("cursorScalePercent", 70.0)
    } else {
        default
    };
    let v = s.number(key, default).clamp(min, max);
    if *page == Page::AudioSize {
        50.0 + ((v - 50.0) / 10.0).round_ties_even() * 10.0
    } else {
        v.round_ties_even()
    }
}
pub(super) fn enabled(page: &Page, s: &Settings) -> bool {
    match page {
        Page::AudioDelay => s.boolean("astraMusicEnabled", false),
        Page::AudioSize => {
            s.boolean("astraMusicEnabled", false) || s.boolean("/standaloneMusic/enabled", false)
        }
        _ => true,
    }
}
pub(super) fn control(page: &Page, x: f32, y: f32, width: f32) -> (f32, f32, f32) {
    let inset = if *page == Page::Scale { 42.0 } else { 10.0 };
    (x + inset, y + 27.0, width - inset - 10.0)
}
// Verified against real 96-DPI WinForms TrackBar (26 high, TickStyle.None): channel [8,width-8], thumb 11 wide.
pub(super) fn center(page: &Page, value: f64, width: f32) -> f32 {
    let (_, min, max, _) = slider_values(page);
    13.5 + ((width - 27.0) as f64 * (value - min) / (max - min)).round_ties_even() as f32
}
pub(crate) fn value_at(page: &Page, x: f32, width: f32) -> f64 {
    let (_, min, max, _) = slider_values(page);
    let fraction = ((x - 13.5) / (width - 27.0).max(1.0)).clamp(0.0, 1.0) as f64;
    let units = if *page == Page::AudioSize {
        15.0
    } else {
        max - min
    };
    let stop = (fraction * units).round_ties_even();
    min + stop * (max - min) / units
}
#[derive(Clone)]
pub(super) struct Motion {
    pub menu: usize,
    pub page: Page,
    pub from: f64,
    pub target: f64,
    pub elapsed: f64,
}
impl Motion {
    pub fn step(&mut self, dt: f64) -> f64 {
        self.elapsed = (self.elapsed + dt).min(0.18);
        let t = self.elapsed / 0.18;
        let v = self.from + (self.target - self.from) * (1.0 - (1.0 - t).powi(3));
        if self.page == Page::AudioSize {
            50.0 + ((v - 50.0) / 10.0).round_ties_even() * 10.0
        } else {
            v.round_ties_even()
        }
    }
}
#[derive(Clone)]
pub(super) struct Drag {
    pub menu: usize,
    pub page: Page,
    pub control_x: f32,
    pub width: f32,
    pub offset: f32,
    pub last: (i32, i32),
}
pub(super) fn paint(
    c: &mut Canvas,
    kit: &PaperKit,
    page: &Page,
    settings: &Settings,
    x: f32,
    y: f32,
    width: f32,
    s: f32,
) {
    let value = value(page, settings);
    let enabled = enabled(page, settings);
    let ink = if enabled { ink() } else { palette::muted() };
    let inset = if *page == Page::Scale { 42.0 } else { 10.0 };
    let label = match page {
        Page::AudioDelay => settings.label("触发时长", "Trigger delay"),
        Page::AudioSize => settings.label("响应大小", "Response size"),
        Page::ClusterCount => settings.label("周边封面数量", "Floating covers"),
        _ => settings.label("鼠标大小", "Cursor size"),
    };
    let value_label = if *page == Page::AudioDelay {
        if value <= 0.0 {
            settings.label("立即", "Immediately").into()
        } else {
            format!("{value:.0} {}", settings.label("秒", "s"))
        }
    } else if *page == Page::ClusterCount {
        format!("{value:.0} {}", settings.label("张", "covers"))
    } else {
        format!("{value:.0}%")
    };
    let value_width = if *page == Page::ClusterCount {
        64.0
    } else {
        80.0
    };
    c.text(
        (x + inset) * s,
        (y + 6.0) * s,
        (width - inset - value_width - 10.0) * s,
        21.0 * s,
        label,
        14.0 * s,
        ink,
        false,
    );
    c.text_aligned(
        (x + width - value_width - 10.0) * s,
        (y + 6.0) * s,
        value_width * s,
        21.0 * s,
        &value_label,
        14.0 * s,
        ink,
        true,
        2,
    );
    let (cx, cy, cw) = control(page, x, y, width);
    let knob = cx + center(page, value, cw);
    let track = (cx + 5.5, cy + 2.0, cw - 11.0, 22.0);
    if enabled {
        c.clip_rect(
            (track.0 - 8.0) * s,
            (track.1 - 8.0) * s,
            (knob - track.0 + 8.0) * s,
            38.0 * s,
        );
        kit.shape(
            c,
            &format!("slider.hl.{}", track.2.round() as u32),
            track.0 * s,
            track.1 * s,
            s,
        );
        c.reset_clip();
    }
    kit.shape(
        c,
        &format!(
            "{}.{}",
            if enabled { "slider" } else { "slider.dim" },
            track.2.round() as u32
        ),
        track.0 * s,
        track.1 * s,
        s,
    );
    kit.shape(c, "knob", (knob - 8.5) * s, (cy + 4.5) * s, s);
    if *page == Page::AudioDelay {
        c.text(
            (x + 10.0) * s,
            (y + 53.0) * s,
            (width - 20.0) * s,
            16.0 * s,
            settings.label(
                "鼠标将会在选中时间的静止后开始响应",
                "Starts once the pointer has rested this long",
            ),
            12.0 * s,
            palette::muted(),
            false,
        );
    } else if *page == Page::ClusterCount {
        c.text(
            (x + 10.0) * s,
            (y + 53.0) * s,
            (width - 20.0) * s,
            16.0 * s,
            settings.label("0–24 张 · 默认 8 张", "0–24 · Default 8"),
            12.0 * s,
            palette::muted(),
            false,
        );
    } else if *page == Page::Scale {
        c.text(
            (x + 42.0) * s,
            (y + 53.0) * s,
            (width - 132.0) * s,
            16.0 * s,
            settings.label("滚轮调节 · 50–200%", "Scroll to resize · 50–200%"),
            12.0 * s,
            palette::muted(),
            false,
        );
        let label = settings.label("恢复默认", "Reset");
        let on = value != 70.0;
        c.text_aligned(
            (x + width - 90.0) * s,
            (y + 53.0) * s,
            80.0 * s,
            16.0 * s,
            label,
            12.0 * s,
            if on { ink } else { palette::muted() },
            false,
            2,
        );
        if on {
            let w = c.measure_text(label, 12.0 * s, false) / s;
            let right = x + width - 10.0;
            let wave: Vec<_> = (0..=w.ceil() as u32)
                .map(|i| {
                    let px = right - w + i as f32;
                    (px * s, (y + 68.0 + ((px - right) / 2.2).sin() * 1.3) * s)
                })
                .collect();
            c.polyline(&wave, palette::muted(), s, false);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn apply_and_save(settings: &mut Settings, actions: Vec<Action>) -> usize {
        let mut count = 0;
        for action in actions {
            if let Action::Set(key, value) = action {
                if !matches!(
                    key.as_str(),
                    "cursorScalePercent"
                        | "musicScalePercent"
                        | "astraMusicIdleSeconds"
                        | "/desktopCoverCluster/floatingCount"
                ) {
                    continue;
                }
                if key == "astraMusicIdleSeconds" {
                    assert!(value.is_f64());
                } else {
                    assert!(value.as_i64().is_some(), "{key}: {value}");
                }
                crate::runtime::apply_setting_for_test(&mut settings.data, &key, value.clone());
                settings.save().unwrap();
                let reopened = Settings::load(settings.directory.clone()).unwrap();
                assert_eq!(reopened.value(&key), Some(&value));
                count += 1;
            }
        }
        count
    }
    #[test]
    fn slider_schema_actions_save_all_permitted_values_and_reproduce_old_float_failure() {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("artifacts/audio-size-fix-review/schema-test");
        let mut settings = Settings::load(directory).unwrap();
        settings.data["musicScalePercent"] = json!(70);
        settings.save().unwrap();
        let before = std::fs::read(settings.directory.join("settings.json")).unwrap();
        crate::runtime::apply_setting_for_test(
            &mut settings.data,
            "musicScalePercent",
            json!(70.0),
        );
        assert_eq!(
            settings.save().unwrap_err(),
            "Invalid settings value at musicScalePercent"
        );
        assert_eq!(
            std::fs::read(settings.directory.join("settings.json")).unwrap(),
            before
        );
        settings.data["musicScalePercent"] = json!(70);
        for page in [
            Page::Scale,
            Page::AudioSize,
            Page::AudioDelay,
            Page::ClusterCount,
        ] {
            let (_, min, max, _) = slider_values(&page);
            for n in min as i64..=max as i64 {
                assert_eq!(
                    apply_and_save(&mut settings, vec![setting_action(&page, n as f64)]),
                    1
                );
                let v = value_at(&page, center(&page, n as f64, 252.), 252.);
                assert_eq!(
                    apply_and_save(&mut settings, vec![setting_action(&page, v)]),
                    1
                );
            }
        }
    }
    #[test]
    #[ignore = "offscreen production drag/wheel/keyboard persistence regression; run serially"]
    fn slider_native_inputs_save_integer_fields() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("artifacts/audio-size-fix-review/input-test");
        let mut settings = Settings::load(directory).unwrap();
        settings.data["astraMusicEnabled"] = json!(true);
        let mut pointer = PointerEngine::new(&assets).unwrap();
        let mut ui = TrayUi::new(&assets).unwrap();
        ui.offscreen = true;
        for (page, parent) in [
            (Page::Scale, Page::Main),
            (Page::AudioSize, Page::Audio),
            (Page::AudioDelay, Page::Audio),
            (Page::ClusterCount, Page::Widgets),
        ] {
            ui.close();
            ui.test_input = None;
            ui.left = false;
            ui.push(parent.clone(), &settings, &mut pointer, 0, 0, 1.)
                .unwrap();
            let index = ui.menus[0]
                .rows
                .iter()
                .position(|r| row_slider(&parent, r) == Some(page.clone()))
                .unwrap();
            let top = row_start(&parent)
                + ui.menus[0]
                    .rows
                    .iter()
                    .take(index)
                    .map(|r| row_height(&parent, r))
                    .sum::<f32>();
            let pad = if parent == Page::Main {
                14.
            } else if parent == Page::Widgets {
                233.
            } else {
                16.
            };
            let width = if parent == Page::Widgets {
                197.
            } else {
                ui.menus[0].width - 2. * pad
            };
            let (cx, cy, cw) = control(&page, pad, top, width);
            let menu = &ui.menus[0];
            let origin = (menu.x, menu.y);
            let start = (
                origin.0 + (cx + center(&page, value(&page, &settings), cw)).round() as i32,
                origin.1 + (cy + 13.) as i32,
            );
            let (_, min, _, _) = slider_values(&page);
            let end = (
                origin.0 + (cx + center(&page, min, cw)).round() as i32,
                start.1,
            );
            let mut writes = 0;
            for (point, left) in [(start, true), (end, true), (end, false)] {
                ui.test_input = Some((point, left, false));
                let actions = ui.tick(&settings, &mut pointer, 96).unwrap();
                writes += apply_and_save(&mut settings, actions);
            }
            assert!(writes > 0, "drag {page:?}");
            WHEELS.lock().unwrap().push((end, 120));
            let actions = ui.tick(&settings, &mut pointer, 96).unwrap();
            assert!(apply_and_save(&mut settings, actions) > 0, "wheel {page:?}");
            ui.menus[0].hover = Some(if parent == Page::Widgets { 2 } else { index });
            ui.keyboard_owned = true;
            MENU.lock()
                .unwrap()
                .full
                .pending
                .push(if parent == Page::Widgets { 0x27 } else { 0x26 });
            let actions = ui.tick(&settings, &mut pointer, 96).unwrap();
            assert!(
                apply_and_save(&mut settings, actions) > 0,
                "keyboard {page:?}"
            );
        }
        ui.close();
    }
    #[test]
    fn dragging_only_cluster_slider_then_closing_and_reopening_keeps_the_value() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target/probes/cluster-slider-drag")
            .join(std::process::id().to_string());
        let mut settings = Settings::load(directory.clone()).unwrap();
        let mut pointer = PointerEngine::new(&assets).unwrap();
        let mut ui = TrayUi::new(&assets).unwrap();
        ui.offscreen = true;
        for count in [0, 16, 24] {
            settings.data["desktopCoverCluster"]["floatingCount"] = json!(8);
            ui.open(&settings, &mut pointer, 0, 0, 96).unwrap();
            ui.push(Page::Widgets, &settings, &mut pointer, 0, 0, 1.0)
                .unwrap();
            let (x, y, width) = control(&Page::ClusterCount, 233.0, 262.0, 197.0);
            let start = (
                (x + center(&Page::ClusterCount, 8.0, width)).round() as i32,
                (y + 13.0) as i32,
            );
            let end = (
                (x + center(&Page::ClusterCount, count as f64, width)).round() as i32,
                start.1,
            );
            for (point, left) in [
                (start, true),
                (end, true),
                (end, false),
                ((-20, -20), true),
                ((-20, -20), false),
            ] {
                ui.test_input = Some((point, left, false));
                let actions = ui.tick(&settings, &mut pointer, 96).unwrap();
                for action in actions {
                    if let Action::Set(key, value) = action {
                        crate::runtime::apply_setting_for_test(&mut settings.data, &key, value);
                        ui.invalidate();
                    }
                }
            }
            assert!(!ui.is_open());
            assert_eq!(value(&Page::ClusterCount, &settings), count as f64);
            settings.save().unwrap();
            ui.open(&settings, &mut pointer, 0, 0, 96).unwrap();
            ui.push(Page::Widgets, &settings, &mut pointer, 0, 0, 1.0)
                .unwrap();
            assert_eq!(value(&Page::ClusterCount, &settings), count as f64);
            let reloaded = Settings::load(directory.clone()).unwrap();
            assert_eq!(value(&Page::ClusterCount, &reloaded), count as f64);
            ui.close();
        }
    }

    #[test]
    fn cluster_count_survives_placement_and_menu_reload() {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target/probes/cluster-slider-persistence")
            .join(std::process::id().to_string());
        let mut settings = Settings::load(directory.clone()).unwrap();
        for count in [0, 16, 24] {
            settings.data["desktopCoverCluster"]["floatingCount"] = json!(count);
            let mut widgets = crate::media::Widgets::new(&directory, &settings.data);
            for resize in [false, true] {
                let size = if resize { 394 } else { widgets.cluster.size };
                let (key, placement) =
                    widgets.set_placement(crate::media::WidgetKind::CoverCluster, 500, 600, size);
                settings.data[key] = placement;
                assert_eq!(value(&Page::ClusterCount, &settings), count as f64);
                settings.save().unwrap();
                let reopened = Settings::load(directory.clone()).unwrap();
                assert_eq!(value(&Page::ClusterCount, &reopened), count as f64);
                assert_eq!(
                    center(
                        &Page::ClusterCount,
                        value(&Page::ClusterCount, &reopened),
                        187.0
                    ),
                    center(&Page::ClusterCount, count as f64, 187.0),
                );
            }
            let (key, placement) =
                widgets.cycle_display_mode(crate::media::WidgetKind::CoverCluster);
            settings.data[key] = placement;
            settings.save().unwrap();
            assert_eq!(
                value(
                    &Page::ClusterCount,
                    &Settings::load(directory.clone()).unwrap()
                ),
                count as f64
            );
        }
    }

    #[test]
    fn native_travel_and_discrete_audio_stops() {
        assert_eq!(center(&Page::Scale, 70.0, 220.0), 39.5);
        assert_eq!(value_at(&Page::Scale, 13.5, 220.0), 50.0);
        assert_eq!(value_at(&Page::Scale, 206.5, 220.0), 200.0);
        assert_eq!(value_at(&Page::AudioSize, 44.0, 252.0), 70.0);
        assert_eq!(value_at(&Page::ClusterCount, 13.5, 187.0), 0.0);
        assert_eq!(value_at(&Page::ClusterCount, 173.5, 187.0), 24.0);
        assert_eq!(
            value_at(
                &Page::ClusterCount,
                center(&Page::ClusterCount, 8.0, 187.0),
                187.0
            ),
            8.0
        );
    }
    #[test]
    fn track_click_keeps_source_180ms_cubic_timing() {
        let mut m = Motion {
            menu: 0,
            page: Page::Scale,
            from: 50.0,
            target: 200.0,
            elapsed: 0.0,
        };
        assert_eq!(m.step(0.09), 181.0);
        assert_eq!(m.step(0.09), 200.0);
    }
}
