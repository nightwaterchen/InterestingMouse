use super::*;

#[test]
#[ignore = "serial hidden menu, real key routing, no desktop input or settings writes"]
fn confirmation_needs_a_selected_item_and_a_fresh_press() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let settings = Settings::load(root.join("artifacts/menu-review-confirm")).unwrap();
    let mut pointer = PointerEngine::new(&root.join("assets")).unwrap();
    let mut ui = TrayUi::new(&root.join("assets")).unwrap();
    ui.offscreen = true;
    let tick =
        |ui: &mut TrayUi, pointer: &mut PointerEngine| ui.tick(&settings, pointer, 192).unwrap();
    for key in [0x1b, 0xd, 0x20] {
        ui.open(&settings, &mut pointer, 0, 0, 192).unwrap();
        // At 200% the tray opens under the pointer on a separator.
        let origin = (ui.menus[0].x, ui.menus[0].y);
        ui.test_input = Some(((origin.0 + 300, origin.1 + 430), false, false));
        assert!(tick(&mut ui, &mut pointer).is_empty());
        assert_eq!(ui.menus[0].hover, None);
        assert!(route_key(key, true, || false));
        assert!(route_key(key, false, || false));
        let actions = tick(&mut ui, &mut pointer);
        assert!(
            actions.is_empty(),
            "unselected key {key:#x} fired {actions:?}"
        );
        if key == 0x1b {
            assert!(!ui.is_open());
            continue;
        }
        assert!(route_key(0x24, true, || false));
        assert!(route_key(0x24, false, || false));
        assert!(tick(&mut ui, &mut pointer).is_empty());
        assert_eq!(ui.menus[0].hover, Some(0));
        assert!(route_key(key, true, || false));
        assert!(route_key(key, true, || false));
        let actions = tick(&mut ui, &mut pointer);
        assert!(matches!(&actions[..], [Action::Toggle(k)] if k == "animatedCursorEnabled"));
        assert!(route_key(key, true, || false));
        assert!(tick(&mut ui, &mut pointer).is_empty());
        assert!(route_key(key, false, || false));
        assert!(route_key(key, true, || false));
        assert!(route_key(key, false, || false));
        assert!(route_key(0x1b, true, || false));
        assert!(route_key(0x1b, false, || false));
        assert!(tick(&mut ui, &mut pointer).is_empty());
        assert!(!ui.is_open());
    }
    ui.open(&settings, &mut pointer, 0, 0, 192).unwrap();
    ui.test_input = Some(((-200, -200), false, false));
    assert!(tick(&mut ui, &mut pointer).is_empty());
    ui.keyboard_owned = true;
    ui.menus[0].hover = Some(0);
    for page in [
        Page::Widgets,
        Page::AudioLook(4),
        Page::TrailColor,
        Page::Gallery,
    ] {
        ui.push(page, &settings, &mut pointer, 620, 0, 1.0).unwrap();
        assert!(route_key(0x20, true, || false));
        assert!(route_key(0x20, false, || false));
        assert!(tick(&mut ui, &mut pointer).is_empty());
        assert_eq!(ui.menus[1].hover, None);
        // Escape dismisses the child. A queued confirmation must not
        // toggle the highlighted row in the parent during that tick.
        for key in [0x1b, 0x0d] {
            assert!(route_key(key, true, || false));
            assert!(route_key(key, false, || false));
        }
        assert!(tick(&mut ui, &mut pointer).is_empty());
        assert_eq!(ui.menus.len(), 1);
        assert_eq!(ui.menus[0].hover, Some(0));
    }
    ui.close();
}

#[test]
fn opening_menu_offers_four_openings_and_hold_to_front_in_both_languages() {
    let mut settings =
        Settings::load(std::env::temp_dir().join("interesting-opening-menu-defaults")).unwrap();
    for english in [false, true] {
        settings.english = english;
        let menu = rows(&Page::Opening, &settings, false);
        let actions: Vec<_> = menu
            .iter()
            .filter(|r| !matches!(r.action, Action::None))
            .collect();
        assert_eq!(actions.len(), 5);
        for row in &actions[..4] {
            assert!(matches!(&row.action, Action::Set(key, _) if key == "desktopRevealOpening"));
        }
        assert!(
            matches!(&actions[4].action, Action::Toggle(key) if key == "desktopRevealHoldToFront")
        );
    }
}

#[test]
fn widgets_menu_renders_and_toggles_mouse_dodge_in_both_languages() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let home = std::env::temp_dir().join(format!(
        "interesting-widgets-dodge-menu-test-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let mut settings = Settings::load(home.clone()).unwrap();
    assert!(!settings.boolean("desktopWidgetMouseDodge", true));

    let mut pointer = PointerEngine::new(&assets).unwrap();
    let mut ui = TrayUi::new(&assets).unwrap();
    ui.offscreen = true;
    ui.work = Some(platform::Rect {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    });
    ui.test_input = Some(((-100, -100), false, false));

    for english in [false, true] {
        settings.english = english;
        ui.close();
        ui.offscreen = true;
        ui.work = Some(platform::Rect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        });
        ui.push(Page::Widgets, &settings, &mut pointer, 100, 100, 1.0)
            .unwrap();
        assert_eq!(ui.menus[0].height, 406.0);
        let row_pixels = |ui: &TrayUi| -> Vec<u8> {
            let c = &ui.menus[0].canvas;
            let stride = c.width as usize * 4;
            c.pixels[340 * stride..388 * stride].to_vec()
        };
        let idle = row_pixels(&ui);

        let dodge_pt = (100 + 180, 100 + 362);
        ui.test_input = Some((dodge_pt, false, false));
        ui.tick(&settings, &mut pointer, 96).unwrap();
        assert_eq!(ui.menus[0].hover, Some(5));
        let hovered = row_pixels(&ui);
        assert_ne!(idle, hovered, "hovering mouse dodge row must draw paper shading");

        ui.test_input = Some((dodge_pt, true, false));
        let actions = ui.tick(&settings, &mut pointer, 96).unwrap();
        assert!(actions
            .iter()
            .any(|a| matches!(a, Action::Toggle(k) if k == "desktopWidgetMouseDodge")));
        ui.test_input = Some((dodge_pt, false, false));
        ui.tick(&settings, &mut pointer, 96).unwrap();
    }

    ui.close();
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn astra_background_menu_removes_credit_disables_missing_photo_and_prevents_duplicate_submenus() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let home = std::env::temp_dir().join(format!(
        "interesting-astra-bg-menu-test-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let mut settings = Settings::load(home.clone()).unwrap();
    settings.data["cursorTheme"] = json!(4);
    settings.data["astraBackground"] = json!(1);
    settings.data["astraPhotoPath"] = json!("");

    for (english, expected_missing) in [(false, "尚未导入照片"), (true, "No photo imported")]
    {
        settings.english = english;
        let bg_rows = rows(&Page::Background, &settings, false);
        assert!(
            !bg_rows
                .iter()
                .any(|r| r.label.contains("来源") || r.label.to_lowercase().contains("credit")),
            "deep-space credit row must be removed"
        );
        assert_eq!(bg_rows.len(), 5);
        assert_eq!(bg_rows[0].checked, Some(true));
        assert!(bg_rows[2].disabled);
        assert_eq!(bg_rows[2].label, expected_missing);
        assert_eq!(bg_rows[2].checked, Some(false));
    }

    let photo_path = home.join("custom-sky.png");
    let mut photo_canvas = Canvas::new(32, 32).unwrap();
    photo_canvas.clear(0xff224488);
    photo_canvas.save_png(&photo_path).unwrap();
    settings.english = false;
    settings.data["astraPhotoPath"] = json!(photo_path.to_string_lossy().to_string());
    let bg_rows = rows(&Page::Background, &settings, false);
    assert!(!bg_rows[2].disabled);
    assert_eq!(bg_rows[2].label, "我的照片");
    assert_eq!(bg_rows[2].checked, Some(true));

    settings.data["astraPhotoPath"] = json!("");
    settings.data["astraBackground"] = json!(0);
    let mut pointer = PointerEngine::new(&assets).unwrap();
    let mut ui = TrayUi::new(&assets).unwrap();
    ui.offscreen = true;
    ui.work = Some(platform::Rect {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    });
    ui.test_input = Some(((-100, -100), false, false));
    ui.push(Page::Main, &settings, &mut pointer, 1400, 200, 1.0)
        .unwrap();
    let gx = ui.child_x(0, &Page::Gallery);
    ui.push(Page::Gallery, &settings, &mut pointer, gx, 200, 1.0)
        .unwrap();
    ui.tick(&settings, &mut pointer, 96).unwrap();
    let count_row_pixels = |ui: &TrayUi| -> Vec<u8> {
        let c = &ui.menus[1].canvas;
        let stride = c.width as usize * 4;
        c.pixels[485 * stride..519 * stride].to_vec()
    };
    let unhovered_row = count_row_pixels(&ui);

    // Move onto the "群星背景" row: hand-drawn hatch shading must appear immediately.
    let bg_row_pt = (gx + 140, 200 + 500);
    ui.test_input = Some((bg_row_pt, false, false));
    ui.tick(&settings, &mut pointer, 96).unwrap();
    assert_eq!(ui.menus[1].hover, Some(GALLERY_ASTRA_BG_HOVER));
    let hovered_row = count_row_pixels(&ui);
    assert_ne!(
        unhovered_row, hovered_row,
        "hovering Astra background must draw hand-drawn hatch shading"
    );

    // First click opens exactly one tertiary Background menu beside Gallery.
    ui.test_input = Some((bg_row_pt, true, false));
    let actions = ui.tick(&settings, &mut pointer, 96).unwrap();
    assert!(actions.is_empty());
    assert_eq!(ui.menus.len(), 3);
    assert_eq!(ui.menus[2].page, Page::Background);
    assert!(
        ui.menus[2].x + (ui.menus[2].width as i32) <= ui.menus[1].x,
        "tertiary Background menu must be placed beside Gallery, not overlapping it"
    );
    ui.test_input = Some((bg_row_pt, false, false));
    ui.tick(&settings, &mut pointer, 96).unwrap();

    // Clicking "群星背景" again while tertiary menu is open must NOT open a second tertiary menu.
    let first_hwnd = ui.menus[2].window.hwnd;
    for _ in 0..3 {
        ui.test_input = Some((bg_row_pt, true, false));
        let actions = ui.tick(&settings, &mut pointer, 96).unwrap();
        assert!(actions.is_empty());
        assert_eq!(ui.menus.len(), 3);
        assert_eq!(ui.menus[2].window.hwnd, first_hwnd);
        ui.test_input = Some((bg_row_pt, false, false));
        ui.tick(&settings, &mut pointer, 96).unwrap();
    }

    // Hovering and clicking the disabled "尚未导入照片" row (row index 2) must not emit an action.
    let disabled_photo_pt = (ui.menus[2].x + 80, ui.menus[2].y + 16 + 38 * 2 + 19);
    ui.test_input = Some((disabled_photo_pt, true, false));
    let actions = ui.tick(&settings, &mut pointer, 96).unwrap();
    assert!(
        actions.is_empty(),
        "clicking disabled photo row must not select missing photo"
    );
    assert_eq!(ui.menus[2].hover, None);

    ui.close();
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn trail_soft_line_opens_tertiary_color_menu_and_picks_colors() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let home = std::env::temp_dir().join(format!(
        "interesting-trail-color-menu-test-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let mut settings = Settings::load(home.clone()).unwrap();
    settings.data[STYLE_KEY] = json!("Sketch");
    let trails = rows(&Page::Trail, &settings, false);
    assert_eq!(trails.len(), 5);
    assert_eq!(trails[4].checked, Some(true));
    assert!(matches!(&trails[4].action, Action::Set(k, v) if k == STYLE_KEY && v == "Sparks"));
    settings.data[STYLE_KEY] = json!("Circuit");

    let mut pointer = PointerEngine::new(&assets).unwrap();
    let mut ui = TrayUi::new(&assets).unwrap();
    ui.offscreen = true;
    ui.work = Some(platform::Rect {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    });
    ui.test_input = Some(((-100, -100), false, false));
    ui.push(Page::Main, &settings, &mut pointer, 1200, 200, 1.0)
        .unwrap();
    let tx = ui.child_x(0, &Page::Trail);
    ui.push(Page::Trail, &settings, &mut pointer, tx, 200, 1.0)
        .unwrap();

    // Row 0: Enable trail (38), Row 1: sep (12), Row 2: Soft line (y = 16 + 50 .. 16 + 88).
    let soft_line_pt = (tx + 90, 200 + 82);
    ui.test_input = Some((soft_line_pt, true, false));
    let actions = ui.tick(&settings, &mut pointer, 96).unwrap();
    assert!(actions
        .iter()
        .any(|a| matches!(a, Action::Set(k, v) if k == STYLE_KEY && v == "Line")));
    assert_eq!(ui.menus.len(), 3);
    assert_eq!(ui.menus[2].page, Page::TrailColor);
    ui.test_input = Some((soft_line_pt, false, false));
    ui.tick(&settings, &mut pointer, 96).unwrap();

    // Clicking Soft line again keeps a single tertiary color menu open.
    let color_hwnd = ui.menus[2].window.hwnd;
    ui.test_input = Some((soft_line_pt, true, false));
    ui.tick(&settings, &mut pointer, 96).unwrap();
    assert_eq!(ui.menus.len(), 3);
    assert_eq!(ui.menus[2].window.hwnd, color_hwnd);
    ui.test_input = Some((soft_line_pt, false, false));
    ui.tick(&settings, &mut pointer, 96).unwrap();

    // Click swatch index 6 (Violet) on tertiary TrailColor menu.
    let violet_x = ui.menus[2].x + (music::circle_x(6, TrailLineColor::ALL.len()) + 12.0) as i32;
    let violet_y = ui.menus[2].y + 102;
    ui.test_input = Some(((violet_x, violet_y), true, false));
    let actions = ui.tick(&settings, &mut pointer, 96).unwrap();
    assert!(actions
        .iter()
        .any(|a| matches!(a, Action::SetTrailColor(c) if c == "Violet")));

    ui.close();
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
#[ignore = "live visible Win32 menu screenshot verification on desktop"]
fn live_desktop_astra_background_menu_screenshot() {
    unsafe {
        let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        );
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let out_dir = root.join("artifacts/stellar-bg-review");
    std::fs::create_dir_all(&out_dir).unwrap();
    let data_dir = out_dir.join("data");
    let _ = std::fs::remove_dir_all(&data_dir);
    std::fs::create_dir_all(&data_dir).unwrap();

    let assets = root.join("assets");
    let mut settings = Settings::load(data_dir.clone()).unwrap();
    settings.data["cursorTheme"] = json!(4);
    settings.data["astraBackground"] = json!(0);
    settings.data["astraPhotoPath"] = json!("");

    let mut pointer = PointerEngine::new(&assets).unwrap();
    let mut ui = TrayUi::new(&assets).unwrap();
    // Real live visible Win32 LayeredWindow instances (offscreen = false).
    let work = platform::work_area((200, 200));
    let dpi = platform::dpi_at((work.left + 200, work.top + 200));
    let scale = dpi as f32 / 96.0;
    let main_x = work.right - (360.0 * scale) as i32;
    let main_y = work.top + (120.0 * scale) as i32;

    ui.test_input = Some(((main_x + (100.0 * scale) as i32, main_y + (65.0 * scale) as i32), false, false));
    ui.open(&settings, &mut pointer, main_x, main_y, dpi).unwrap();
    // Click "切换鼠标" on Main to open Gallery.
    ui.test_input = Some(((main_x + (100.0 * scale) as i32, main_y + (65.0 * scale) as i32), true, false));
    ui.tick(&settings, &mut pointer, dpi).unwrap();
    ui.test_input = Some(((main_x + (100.0 * scale) as i32, main_y + (65.0 * scale) as i32), false, false));
    ui.tick(&settings, &mut pointer, dpi).unwrap();
    assert_eq!(ui.menus.len(), 2);

    // Move onto "群星背景" in Gallery and click twice to verify hatch + single tertiary menu.
    let bg_pt = (
        ui.menus[1].x + (160.0 * scale) as i32,
        ui.menus[1].y + (502.0 * scale) as i32,
    );
    for _ in 0..2 {
        ui.test_input = Some((bg_pt, true, false));
        ui.tick(&settings, &mut pointer, dpi).unwrap();
        ui.test_input = Some((bg_pt, false, false));
        ui.tick(&settings, &mut pointer, dpi).unwrap();
    }
    assert_eq!(ui.menus.len(), 3);
    // Hover "桌面透视" on tertiary menu while keeping "群星背景" shaded on Gallery.
    let hover_desktop_pt = (
        ui.menus[2].x + (80.0 * scale) as i32,
        ui.menus[2].y + (72.0 * scale) as i32,
    );
    ui.test_input = Some((hover_desktop_pt, false, false));
    for _ in 0..45 {
        std::thread::sleep(Duration::from_millis(12));
        platform::pump_messages();
        ui.tick(&settings, &mut pointer, dpi).unwrap();
    }
    ui.raise();
    std::thread::sleep(Duration::from_millis(80));

    let capture_bounds = |ui: &TrayUi, path: &Path| {
        let left = ui.menus.iter().map(|m| m.x).min().unwrap() - 20;
        let top = ui.menus.iter().map(|m| m.y).min().unwrap() - 20;
        let right = ui
            .menus
            .iter()
            .map(|m| m.x + m.canvas.width as i32)
            .max()
            .unwrap()
            + 20;
        let bottom = ui
            .menus
            .iter()
            .map(|m| m.y + m.canvas.height as i32)
            .max()
            .unwrap()
            + 20;
        let w = (right - left).max(1);
        let h = (bottom - top).max(1);
        let script = format!(
            "Add-Type -AssemblyName System.Drawing; $b = New-Object System.Drawing.Bitmap({w}, {h}); $g = [System.Drawing.Graphics]::FromImage($b); $g.CopyFromScreen({left}, {top}, 0, 0, $b.Size); $g.Dispose(); $b.Save('{}', [System.Drawing.Imaging.ImageFormat]::Png); $b.Dispose()",
            path.to_string_lossy().replace('\'', "''")
        );
        let status = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-Command", &script])
            .status()
            .unwrap();
        assert!(status.success());
    };
    capture_bounds(&ui, &out_dir.join("live-menu-no-photo.png"));

    // Now simulate an imported photo and verify "我的照片" activates & thumbnails/detail update.
    settings.data["astraPhotoPath"] = json!(assets.join("astra/deep-sky.jpg").to_string_lossy().to_string());
    settings.data["astraBackground"] = json!(1);
    ui.invalidate();
    ui.test_input = Some((bg_pt, false, false));
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(12));
        platform::pump_messages();
        ui.tick(&settings, &mut pointer, dpi).unwrap();
    }
    ui.raise();
    std::thread::sleep(Duration::from_millis(60));
    capture_bounds(&ui, &out_dir.join("live-menu-with-photo.png"));

    ui.close();
}

#[test]
#[ignore = "offscreen Gallery raster parity and timing; run serially"]
fn gallery_cached_chrome_matches_inline() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let assets = root.join("assets");
    let mut settings = Settings::load(root.join("artifacts/gallery-chrome-review/data")).unwrap();
    let mut pointer = PointerEngine::new(&assets).unwrap();
    let mut ui = TrayUi::new(&assets).unwrap();
    ui.offscreen = true;

    for english in [false, true] {
        settings.english = english;
        for scale in [1.0, 1.25, 1.5, 2.0] {
            for theme in 0..5 {
                settings.data["cursorTheme"] = json!(theme);
                ui.close();
                ui.gallery_chrome_inline = true;
                ui.push(Page::Gallery, &settings, &mut pointer, 0, 0, scale)
                    .unwrap();
                let reference = ui.menus[0].canvas.pixels.clone();
                ui.gallery_chrome_inline = false;
                ui.render(0, &settings, &mut pointer).unwrap();
                assert!(
                    ui.menus[0].canvas.pixels == reference,
                    "cached Gallery changed pixels at scale {scale}, theme {theme}, English {english}"
                );
            }
        }
    }

    settings.data["cursorTheme"] = json!(1);
    let mut open = [Vec::new(), Vec::new(), Vec::new()];
    let mut repaint = [Vec::new(), Vec::new()];
    for block in 0..5 {
        for phase in 0..2 {
            let mode = (block + phase) % 2;
            ui.close();
            ui.gallery_paper = None;
            ui.gallery_chrome_inline = mode == 0;
            let start = Instant::now();
            ui.push(Page::Gallery, &settings, &mut pointer, 0, 0, 2.0)
                .unwrap();
            open[mode].push(start.elapsed().as_secs_f64() * 1000.0);
            for _ in 0..5 {
                ui.menus[0].canvas.force_repaint();
                let start = Instant::now();
                ui.render(0, &settings, &mut pointer).unwrap();
                repaint[mode].push(start.elapsed().as_secs_f64() * 1000.0);
            }
            if mode == 1 {
                ui.close();
                let start = Instant::now();
                ui.push(Page::Gallery, &settings, &mut pointer, 0, 0, 2.0)
                    .unwrap();
                open[2].push(start.elapsed().as_secs_f64() * 1000.0);
            }
        }
    }
    let median = |mut values: Vec<f64>| {
        values.sort_by(f64::total_cmp);
        values[values.len() / 2]
    };
    let open = open.map(median);
    let repaint = repaint.map(median);
    println!(
        "{}",
        json!({
            "parity_scenes": 40,
            "theme": theme_number(&settings),
            "scale": 2,
            "inline_open_ms": open[0],
            "first_cached_open_ms": open[1],
            "reopen_with_cache_ms": open[2],
            "inline_full_repaint_ms": repaint[0],
            "cached_full_repaint_ms": repaint[1],
        })
    );
}

#[test]
#[ignore = "hidden menu rendering/input regression; run serially"]
fn menu_rendering_and_refresh_regressions() {
    let home =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("artifacts/menu-review-20261102/regressions");
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let mut settings = Settings::load(home.clone()).unwrap();
    let mut pointer = PointerEngine::new(&assets).unwrap();
    let mut ui = TrayUi::new(&assets).unwrap();
    ui.offscreen = true;
    ui.test_input = Some(((-100, -100), false, false));
    for scale in [1.0, 2.0] {
        ui.close();
        ui.push(Page::AudioLook(4), &settings, &mut pointer, 0, 0, scale)
            .unwrap();
        let c = &ui.menus[0].canvas;
        let dark = (30..240)
            .filter(|x| {
                (103..106).any(|y| {
                    c.pixels[(((y as f32 * scale) as u32 * c.width + (*x as f32 * scale) as u32)
                        * 4) as usize]
                        < 170
                })
            })
            .count();
        assert!(dark > 190, "missing plate track at {scale}x: {dark}");
        // The real keyboard queue changes the discrete shape and the setting survives a save.
        MENU.lock().unwrap().full.pending.extend([0x9, 0x23]);
        let actions = ui
            .tick(&settings, &mut pointer, (scale * 96.0) as u32)
            .unwrap();
        assert!(actions
            .iter()
            .any(|a| matches!(a, Action::Set(k,v) if k == "/musicLooks/chladniSides" && v == 0)));
        for action in actions {
            if let Action::Set(key, value) = action {
                crate::runtime::apply_setting_for_test(&mut settings.data, &key, value);
            }
        }
        settings.save().unwrap();
        assert_eq!(
            Settings::load(home.clone())
                .unwrap()
                .number("/musicLooks/chladniSides", 24.0),
            0.0
        );
    }
    for id in 0..4 {
        ui.close();
        ui.push(Page::AudioLook(id), &settings, &mut pointer, 0, 0, 1.0)
            .unwrap();
        MENU.lock().unwrap().full.pending.extend([0x28, 0xd]);
        assert!(ui.tick(&settings, &mut pointer, 96).unwrap().iter().any(
            |a| matches!(a, Action::Set(k,_) if k.starts_with("/musicLooks/"))
                || matches!(a, Action::ToggleBurstColor(1) if id == 2)
        ));
    }
    ui.close();
    ui.push(Page::Main, &settings, &mut pointer, 0, 0, 1.0)
        .unwrap();
    assert!(!ui.widgets_page_open());
    ui.push(Page::Widgets, &settings, &mut pointer, 0, 0, 1.0)
        .unwrap();
    assert!(ui.widgets_page_open());
    let previews = || {
        (
            Canvas::new(168, 168).unwrap(),
            Canvas::new(168, 168).unwrap(),
            Canvas::new(168, 168).unwrap(),
        )
    };
    ui.set_widget_previews(previews());
    assert_eq!(
        ui.menus[0].revision, ui.revision,
        "preview dirtied the parent menu"
    );
    ui.render(1, &settings, &mut pointer).unwrap();
    ui.set_widget_previews(previews());
    assert_eq!(
        ui.menus[1].revision, ui.revision,
        "unchanged preview requested another redraw"
    );
    let c = &ui.menus[1].canvas;
    let bottom = (60..190)
        .filter(|x| (248..255).any(|y| c.pixels[(y * c.width as usize + x) * 4] < 200))
        .count();
    assert!(
        bottom > 110,
        "card border must sit below the status label: {bottom}"
    );
    ui.close();
}

// Render the real menu code without showing windows or injecting desktop input.
#[test]
#[ignore = "hidden HWND input and menu rendering; run serially"]
fn burst_clicks_between_frames_keep_the_selected_colors_visible() {
    use windows::Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        UI::WindowsAndMessaging::{SendMessageW, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP},
    };
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let mut s = Settings::load(std::env::temp_dir().join("interesting-burst-menu-test")).unwrap();
    s.data["musicLooks"]["burstColors"] = json!(34); // blue and orange
    let mut pointer = PointerEngine::new(&assets).unwrap();
    let mut ui = TrayUi::new(&assets).unwrap();
    ui.offscreen = true;
    let scale = 1.5;
    ui.push(Page::AudioLook(2), &s, &mut pointer, 0, 0, scale)
        .unwrap();
    let menu = &ui.menus[0];
    let hwnd = HWND(menu.window.hwnd as _);
    let (left, top) = (menu.x, menu.y);
    let y = (102.0 * scale) as i32;
    let x = |index| ((music::circle_x(index, 8) + 12.0) * scale).round() as i32;
    let click = |index, message| unsafe {
        let point = LPARAM(((y << 16) | x(index)) as isize);
        SendMessageW(hwnd, message, Some(WPARAM(1)), Some(point));
        SendMessageW(hwnd, WM_LBUTTONUP, None, Some(point));
    };
    ui.test_input = Some(((left + x(1), top + y), false, false));
    for (events, expected) in [
        (vec![(1, WM_LBUTTONDOWN)], 32),
        (vec![(5, WM_LBUTTONDOWN)], 32),
        (vec![(1, WM_LBUTTONDOWN), (7, WM_LBUTTONDOWN)], 162),
        (vec![(7, WM_LBUTTONDBLCLK)], 34),
    ] {
        for (index, message) in events {
            click(index, message);
        }
        for action in ui.tick(&s, &mut pointer, 144).unwrap() {
            let Action::ToggleBurstColor(flag) = action else {
                panic!("unexpected action")
            };
            crate::settings::toggle_burst_color(&mut s.data, flag);
        }
        assert_eq!(s.data["musicLooks"]["burstColors"], expected);
        ui.invalidate();
    }
    ui.tick(&s, &mut pointer, 144).unwrap();
    let caption = |ui: &TrayUi| {
        let canvas = &ui.menus[0].canvas;
        let stride = canvas.width as usize * 4;
        canvas.pixels[(120.0 * scale) as usize * stride..(150.0 * scale) as usize * stride].to_vec()
    };
    let hovered = caption(&ui);
    ui.test_input = Some(((left + 5, top + y), false, false));
    ui.tick(&s, &mut pointer, 144).unwrap();
    assert!(hovered == caption(&ui), "hover hid the selection summary");
}

#[test]
fn tall_dropdown_matches_the_full_shadow_and_preserves_the_cache() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let kit = PaperKit::load(&assets).unwrap();
    for (width, height, scale) in [
        (167.0_f32, 2144.0_f32, 1.0_f32),
        (167.0, 1712.0, 1.25),
        (167.0, 1424.0, 1.5),
        (167.0, 1064.0, 2.0),
        (198.0, 464.0, 1.75),
    ] {
        let key = (scale.to_bits(), ink());
        let mut cache = kit.cached_shadow.borrow_mut();
        *cache = Some((key.0, key.1, Canvas::new(400, 256).unwrap()));
        drop(cache);
        let actual = kit.sheet("drop", width, height, scale).unwrap();
        assert_eq!(kit.cached_shadow.borrow().as_ref().unwrap().2.height, 256);
        let mut full = Canvas::new(
            ((width + 8.0) * scale).ceil() as u32,
            ((height + 8.0).min(1640.0) * scale).ceil() as u32,
        )
        .unwrap();
        kit.shape(&mut full, "shadow", 0.0, 0.0, scale);
        full.flush();
        *kit.cached_shadow.borrow_mut() = Some((key.0, key.1, full));
        let expected = kit.sheet("drop", width, height, scale).unwrap();
        assert!(
            actual.pixels == expected.pixels,
            "scale {scale} height {height}"
        );
    }
}

#[test]
#[ignore = "offscreen menu review and timings; run serially"]
fn all_menu_pages_review() {
    let home = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("artifacts/menu-review-20261102")
        .join(std::env::var("MENU_REVIEW_PHASE").unwrap_or_else(|_| "after".into()));
    std::fs::create_dir_all(&home).unwrap();
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let mut settings = Settings::load(home.join("data")).unwrap();
    settings.data["astraMusicEnabled"] = json!(true);
    settings.data["desktopCoverCluster"]["enabled"] = json!(true);
    settings.data["cursorScalePercent"] = json!(100);
    settings.data["desktopRevealWhitelist"] = json!(["example"]);
    settings.data["desktopRevealProcessKeys"] = json!([{"processName":"example","key":65}]);
    let mut pointer = PointerEngine::new(&assets).unwrap();
    let mut ui = TrayUi::new(&assets).unwrap();
    ui.offscreen = true;
    ui.work = Some(platform::Rect {
        left: 0,
        top: 0,
        right: 3840,
        bottom: 2160,
    });
    ui.test_input = Some(((-100, -100), false, false));
    let pages = [
        ("main", Page::Main),
        ("gallery", Page::Gallery),
        ("whitelist", Page::Whitelist),
        ("opening", Page::Opening),
        ("audio", Page::Audio),
        ("audio-effects", Page::AudioEffects),
        ("contour", Page::AudioLook(0)),
        ("disc", Page::AudioLook(1)),
        ("burst", Page::AudioLook(2)),
        ("rings", Page::AudioLook(3)),
        ("chladni", Page::AudioLook(4)),
        ("widgets", Page::Widgets),
        ("background", Page::Background),
        ("language", Page::Language),
        ("processes", Page::ProcessKeys),
        ("process-key", Page::ProcessKey("example".into())),
        ("activation", Page::ActivationKey(None)),
        (
            "process-activation",
            Page::ActivationKey(Some("example".into())),
        ),
        ("trigger", Page::TriggerButton),
    ];
    let mut report = vec![];
    for english in [false, true] {
        settings.english = english;
        for scale_percent in [100, 125, 150, 200] {
            let scale = scale_percent as f32 / 100.0;
            for (name, page) in &pages {
                ui.close();
                // close clears the cached work area; keep the review reproducible.
                ui.work = Some(platform::Rect {
                    left: 0,
                    top: 0,
                    right: 3840,
                    bottom: 2160,
                });
                let started = Instant::now();
                ui.push(page.clone(), &settings, &mut pointer, 0, 0, scale)
                    .unwrap();
                let open_ms = started.elapsed().as_secs_f64() * 1000.0;
                let file = format!(
                    "{name}-{}-{scale_percent}pct.png",
                    if english { "en" } else { "zh" },
                );
                ui.menus[0].canvas.save_png(&home.join(&file)).unwrap();
                let mut render_ms = vec![];
                for _ in 0..12 {
                    let start = Instant::now();
                    ui.render(0, &settings, &mut pointer).unwrap();
                    render_ms.push(start.elapsed().as_secs_f64() * 1000.0);
                }
                render_ms.sort_by(f64::total_cmp);
                let mut full_repaint_ms = vec![];
                for _ in 0..12 {
                    ui.menus[0].canvas.force_repaint();
                    let start = Instant::now();
                    ui.render(0, &settings, &mut pointer).unwrap();
                    full_repaint_ms.push(start.elapsed().as_secs_f64() * 1000.0);
                }
                full_repaint_ms.sort_by(f64::total_cmp);
                let start = Instant::now();
                for _ in 0..120 {
                    ui.tick(&settings, &mut pointer, (scale * 96.0) as u32)
                        .unwrap();
                }
                report.push(json!({"file":file,"scale_percent":scale_percent,"open_ms":open_ms,
                    "stable_scene_median_ms":render_ms[6],"stable_scene_max_ms":render_ms[11],
                    "full_repaint_median_ms":full_repaint_ms[6],"full_repaint_max_ms":full_repaint_ms[11],
                    "idle_120_ticks_ms":start.elapsed().as_secs_f64()*1000.0,
                    "text_width_candidates": ui.menus[0].canvas.text_width_candidates(),
                    "actions":ui.menus[0].rows.iter().map(|r|format!("{:?}",r.action)).collect::<Vec<_>>() }));
            }
        }
    }
    ui.close();
    std::fs::write(
        home.join("report.json"),
        serde_json::to_vec_pretty(&report).unwrap(),
    )
    .unwrap();
    println!("Menu review: {}", home.display());
}

#[test]
#[ignore = "real Win32 LayeredWindow interaction, screen BitBlt capture, and process CPU/frame probe; run serially"]
fn real_layered_window_ui_and_widget_benchmark() {
    use windows::Win32::{
        Foundation::{FILETIME, HWND, RECT},
        Graphics::Gdi::{
            BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
            SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, SRCCOPY,
        },
        System::{
            ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
            Threading::{GetCurrentProcess, GetProcessTimes},
        },
        UI::HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
        UI::WindowsAndMessaging::GetWindowRect,
    };
    unsafe {
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    fn process_cpu_ms() -> f64 {
        unsafe {
            let (mut creation, mut exit, mut kernel, mut user) = (
                FILETIME::default(),
                FILETIME::default(),
                FILETIME::default(),
                FILETIME::default(),
            );
            let _ = GetProcessTimes(
                GetCurrentProcess(),
                &mut creation,
                &mut exit,
                &mut kernel,
                &mut user,
            );
            let k = ((kernel.dwHighDateTime as u64) << 32) | kernel.dwLowDateTime as u64;
            let u = ((user.dwHighDateTime as u64) << 32) | user.dwLowDateTime as u64;
            (k + u) as f64 / 10_000.0
        }
    }
    fn process_working_set_mb() -> (f64, f64) {
        unsafe {
            let mut pmc = PROCESS_MEMORY_COUNTERS::default();
            pmc.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
            let _ = K32GetProcessMemoryInfo(GetCurrentProcess(), &mut pmc, pmc.cb);
            (
                pmc.WorkingSetSize as f64 / (1024.0 * 1024.0),
                pmc.PagefileUsage as f64 / (1024.0 * 1024.0),
            )
        }
    }
    fn capture_screen_hwnd(hwnd: isize, pad: i32, save_to: &Path) {
        unsafe {
            let mut r = RECT::default();
            if GetWindowRect(HWND(hwnd as *mut _), &mut r).is_err() {
                return;
            }
            let x = (r.left - pad).max(0);
            let y = (r.top - pad).max(0);
            let w = ((r.right - r.left) + pad * 2).max(16);
            let h = ((r.bottom - r.top) + pad * 2).max(16);
            let screen_dc = GetDC(None);
            let mem_dc = CreateCompatibleDC(Some(screen_dc));
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            let dib = CreateDIBSection(Some(screen_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
                .unwrap();
            let old = SelectObject(mem_dc, dib.into());
            let _ = BitBlt(mem_dc, 0, 0, w, h, Some(screen_dc), x, y, SRCCOPY);
            let slice = std::slice::from_raw_parts(bits.cast::<u8>(), (w * h * 4) as usize);
            let mut canvas = Canvas::new(w as u32, h as u32).unwrap();
            for (dst, src) in canvas.pixels.chunks_exact_mut(4).zip(slice.chunks_exact(4)) {
                dst.copy_from_slice(&[src[0], src[1], src[2], 255]);
            }
            canvas.save_png(save_to).unwrap();
            SelectObject(mem_dc, old);
            let _ = DeleteObject(dib.into());
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(None, screen_dc);
        }
    }
    fn stats(mut samples: Vec<f64>) -> serde_json::Value {
        samples.sort_by(f64::total_cmp);
        let mean = samples.iter().sum::<f64>() / samples.len().max(1) as f64;
        let med = samples[samples.len() / 2];
        let p95 = samples[((samples.len() - 1) as f64 * 0.95).ceil() as usize];
        json!({
            "frames": samples.len(),
            "wall_mean_ms": mean,
            "wall_p50_ms": med,
            "wall_p95_ms": p95,
        })
    }

    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let out = root.join("artifacts/native-candidate/real-hwnd-probe");
    let shots = root.join("artifacts/native-candidate/real-desktop-shots");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::create_dir_all(&shots).unwrap();
    let assets = root.join("assets");
    let mut settings = Settings::load(out.join("data")).unwrap();
    settings.data["astraMusicEnabled"] = json!(true);
    settings.data["desktopCoverCluster"]["enabled"] = json!(true);

    let mut pointer = PointerEngine::new(&assets).unwrap();
    let mut ui = TrayUi::new(&assets).unwrap();
    ui.offscreen = false; // Real visible Win32 LayeredWindow + UpdateLayeredWindowIndirect!

    // Warm Gallery cursor thumbnail cache once (cold open recorded separately), then capture real desktop screenshots.
    let t_cold = Instant::now();
    ui.open(&settings, &mut pointer, 90, 90, 96).unwrap();
    std::thread::sleep(Duration::from_millis(40));
    capture_screen_hwnd(
        ui.menus[0].window.hwnd,
        16,
        &shots.join("desktop-live-menu-main.png"),
    );
    ui.push(Page::Trail, &settings, &mut pointer, 400, 120, 1.0)
        .unwrap();
    ui.menus[1].fade = (1.0, 0.0);
    ui.menus[1].revision = u64::MAX;
    ui.render(1, &settings, &mut pointer).unwrap();
    std::thread::sleep(Duration::from_millis(40));
    capture_screen_hwnd(
        ui.menus[1].window.hwnd,
        16,
        &shots.join("desktop-live-menu-trail.png"),
    );
    ui.menus.pop();
    ui.push(Page::Gallery, &settings, &mut pointer, 400, 90, 1.0)
        .unwrap();
    ui.menus[1].fade = (1.0, 0.0);
    ui.menus[1].revision = u64::MAX;
    ui.render(1, &settings, &mut pointer).unwrap();
    let cold_gallery_open_ms = t_cold.elapsed().as_secs_f64() * 1000.0;
    std::thread::sleep(Duration::from_millis(40));
    capture_screen_hwnd(
        ui.menus[1].window.hwnd,
        16,
        &shots.join("desktop-live-menu-gallery.png"),
    );
    ui.close();

    let mut menu_frames = Vec::new();
    let cpu_before_menu = process_cpu_ms();
    for &dpi in &[96u32, 120, 144, 192] {
        let scale = dpi as f32 / 96.0;
        let t_open = Instant::now();
        ui.open(&settings, &mut pointer, 120, 120, dpi).unwrap();
        menu_frames.push(t_open.elapsed().as_secs_f64() * 1000.0);
        assert!(ui.menus[0].window.visible);
        for page in [
            Page::Gallery,
            Page::Trail,
            Page::Opening,
            Page::Audio,
            Page::AudioLook(2),
            Page::Widgets,
        ] {
            let t0 = Instant::now();
            ui.push(page, &settings, &mut pointer, 220, 160, scale)
                .unwrap();
            menu_frames.push(t0.elapsed().as_secs_f64() * 1000.0);
            for hover in [0usize, 1, 2, 1] {
                let t1 = Instant::now();
                if let Some(top) = ui.menus.last_mut() {
                    top.hover = Some(hover);
                    top.revision = u64::MAX;
                }
                let idx = ui.menus.len() - 1;
                ui.render(idx, &settings, &mut pointer).unwrap();
                menu_frames.push(t1.elapsed().as_secs_f64() * 1000.0);
            }
            ui.menus.pop();
        }
        for pct in (60..=140).step_by(10) {
            let t1 = Instant::now();
            settings.data["cursorScalePercent"] = json!(pct);
            ui.invalidate();
            ui.render(0, &settings, &mut pointer).unwrap();
            menu_frames.push(t1.elapsed().as_secs_f64() * 1000.0);
        }
        ui.close();
    }
    let menu_cpu_ms = process_cpu_ms() - cpu_before_menu;

    // Real visible Win32 LayeredWindow widget drag, resize (192 -> 394 -> 568), and cover transitions.
    let mut widget_win =
        LayeredWindow::new("InterestingMouse.Rust.RealProbe.Widget", false).unwrap();
    widget_win.set_topmost(true);
    let mut widgets = crate::media::Widgets::new(&out.join("widget-data"), &settings.data);
    let mut media = crate::media::MediaSnapshot::default();
    media.state.nothing = false;
    media.state.title = "真机分层窗口实测".into();
    media.state.artist = "Native Win32 + GDI+".into();
    media.state.playing = true;
    media.state.can_toggle = true;
    media.state.can_previous = true;
    media.state.can_next = true;
    media.artwork = Some(std::sync::Arc::new(crate::media::Artwork {
        width: 256,
        height: 256,
        rgba: [48u8, 112, 176, 255].repeat(256 * 256),
    }));
    media.artwork_trusted = true;
    media.artwork_revision = 1;
    let audio = crate::audio::AudioSnapshot::default();

    // Establish an exact frame as the resize preview anchor before the real HWND loop.
    widgets.set_placement(crate::media::WidgetKind::CoverCluster, 180, 180, 192);
    let _ = widgets.tick(&media, &audio, 1.0 / 60.0);
    let mut widget_frames = Vec::new();
    let cpu_before_widget = process_cpu_ms();
    for &size in &[192u32, 394, 568] {
        widgets.set_resizing(crate::media::WidgetKind::CoverCluster, true);
        widgets.set_placement(crate::media::WidgetKind::CoverCluster, 180, 180, size);
        for step in 0..24 {
            let t0 = Instant::now();
            media.artwork_revision = (size as u64) * 100 + (step / 12) as u64;
            let frames = widgets.tick(&media, &audio, 1.0 / 60.0);
            if let Some(f) = frames
                .iter()
                .find(|f| f.kind == crate::media::WidgetKind::CoverCluster)
            {
                widget_win
                    .present(
                        &f.pixels,
                        f.width,
                        f.height,
                        180 + step * 4,
                        180 + step * 2,
                        255,
                    )
                    .unwrap();
            }
            widget_frames.push(t0.elapsed().as_secs_f64() * 1000.0);
            if size == 320 || (size == 394 && step == 23) {
                std::thread::sleep(Duration::from_millis(30));
                capture_screen_hwnd(
                    widget_win.hwnd,
                    16,
                    &shots.join("desktop-live-widget-cluster.png"),
                );
            }
        }
        widgets.set_resizing(crate::media::WidgetKind::CoverCluster, false);
        let t0 = Instant::now();
        let frames = widgets.tick(&media, &audio, 1.0 / 60.0);
        if let Some(f) = frames
            .iter()
            .find(|f| f.kind == crate::media::WidgetKind::CoverCluster)
        {
            widget_win
                .present(&f.pixels, f.width, f.height, 180, 180, 255)
                .unwrap();
        }
        widget_frames.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    let widget_cpu_ms = process_cpu_ms() - cpu_before_widget;

    // 2.0-second real-HWND stationary convergence check (open menu + visible widget at 60 Hz).
    ui.open(&settings, &mut pointer, 120, 120, 96).unwrap();
    for _ in 0..10 {
        let _ = ui.tick(&settings, &mut pointer, 96).unwrap();
        let _ = widgets.tick(&media, &audio, 1.0 / 60.0);
    }
    let idle_cpu0 = process_cpu_ms();
    let idle_wall0 = Instant::now();
    for _ in 0..120 {
        let _ = ui.tick(&settings, &mut pointer, 96).unwrap();
        let _ = widgets.tick(&media, &audio, 1.0 / 60.0);
        std::thread::sleep(Duration::from_millis(16));
    }
    let idle_wall_ms = idle_wall0.elapsed().as_secs_f64() * 1000.0;
    let idle_cpu_ms = process_cpu_ms() - idle_cpu0;
    let (ws_mb, priv_mb) = process_working_set_mb();
    ui.close();
    drop(widget_win);

    let mut menu_stat = stats(menu_frames.clone());
    menu_stat["process_cpu_total_ms"] = json!(menu_cpu_ms);
    menu_stat["process_cpu_per_frame_ms"] = json!(menu_cpu_ms / menu_frames.len() as f64);
    menu_stat["cold_first_open_with_gallery_thumbs_ms"] = json!(cold_gallery_open_ms);

    let mut wid_stat = stats(widget_frames.clone());
    wid_stat["process_cpu_total_ms"] = json!(widget_cpu_ms);
    wid_stat["process_cpu_per_frame_ms"] = json!(widget_cpu_ms / widget_frames.len() as f64);

    let summary = json!({
        "menu_interactive_real_hwnd": menu_stat,
        "widget_real_hwnd": wid_stat,
        "stationary_60hz_2s": {
            "wall_ms": idle_wall_ms,
            "process_cpu_ms": idle_cpu_ms,
            "cpu_percent_of_one_core": (idle_cpu_ms / idle_wall_ms) * 100.0,
            "working_set_mb": ws_mb,
            "private_bytes_mb": priv_mb,
        }
    });
    std::fs::write(
        out.join("real-hwnd-metrics.json"),
        serde_json::to_vec_pretty(&summary).unwrap(),
    )
    .unwrap();
    println!("{}", serde_json::to_string_pretty(&summary).unwrap());
}
