use super::*;
#[test]
fn widget_band_change_invalidates_stationary_composition_without_pixel_change() {
    use std::sync::Arc;
    let directory = std::env::temp_dir().join(format!(
        "interesting-rust-widget-composition-{}-{}",
        std::process::id(),
        native::tick()
    ));
    std::fs::create_dir_all(&directory).unwrap();
    {
        let mut engine = RevealEngine::new(&directory).unwrap();
        let bounds = Rect {
            left: 0,
            top: 0,
            right: 2,
            bottom: 2,
        };
        engine.desktop = Some(Captured {
            window: 0,
            pid: 0,
            bounds,
            pixels: Arc::new([20, 40, 60, 255].repeat(4)),
            revision: 1,
            failure: None,
            premultiplied: false,
        });
        engine.windows.push(WindowEntry {
            handle: 7,
            pid: 0,
            name: "test-widget".into(),
            bounds,
            activated: 0,
            first_seen: 0,
            widget: true,
            ready: true,
        });
        let mut surface = WidgetSurface {
            handle: 7,
            width: 2,
            height: 2,
            pixels: Arc::new([50, 0, 0, 128].repeat(4)),
            x: 0,
            y: 0,
            above_reveal: false,
            revision: 9,
        };
        engine.set_widget_surfaces(vec![surface.clone()]);
        let behind = engine.scene_revision();
        engine.compose_frame(bounds, 1000);
        assert_eq!(
            &engine.frame.as_ref().unwrap().pixels[..4],
            &[60, 20, 30, 255]
        );
        surface.above_reveal = true;
        engine.set_widget_surfaces(vec![surface.clone()]);
        assert_ne!(engine.scene_revision(), behind);
        engine.compose_frame(bounds, 1000);
        assert_eq!(
            &engine.frame.as_ref().unwrap().pixels[..4],
            &[20, 40, 60, 255]
        );
        surface.above_reveal = false;
        engine.set_widget_surfaces(vec![surface]);
        assert_eq!(engine.scene_revision(), behind);
    }
    std::fs::remove_dir_all(directory).unwrap();
}

fn frame(bounds: Rect) -> RevealFrame {
    let w = bounds.width() as u32;
    let h = bounds.height() as u32;
    let mut f = RevealFrame {
        width: w,
        height: h,
        pixels: vec![0; w as usize * h as usize * 4],
        x: bounds.left,
        y: bounds.top,
        active_bounds: None,
    };
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            let v = if (x / 32 + y / 32) % 2 == 0 { 110 } else { 180 };
            f.pixels[i..i + 4].copy_from_slice(&[v, 170, 220, 255]);
        }
    }
    f
}
fn assert_premultiplied(f: &RevealFrame) {
    for p in f.pixels.chunks_exact(4) {
        assert!(p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]);
    }
}
#[test]
fn desktop_patch_updates_only_its_rows_and_full_resize_replaces_snapshot() {
    use std::sync::Arc;
    let image = |bounds: Rect, value: u8| Captured {
        window: 12,
        pid: 5,
        bounds,
        pixels: Arc::new(vec![
            value;
            bounds.width() as usize * bounds.height() as usize * 4
        ]),
        revision: 0,
        failure: None,
        premultiplied: false,
    };
    let bounds = Rect {
        left: -5,
        top: -3,
        right: 1,
        bottom: 1,
    };
    let mut snapshot = None;
    assert!(publish_desktop(&mut snapshot, image(bounds, 10), false));
    let patch = Rect {
        left: -3,
        top: -2,
        right: 0,
        bottom: -1,
    };
    assert!(publish_desktop(&mut snapshot, image(patch, 90), true));
    assert_eq!(snapshot.as_ref().unwrap().revision, 2);
    for y in bounds.top..bounds.bottom {
        for x in bounds.left..bounds.right {
            let at = ((y - bounds.top) * bounds.width() + x - bounds.left) as usize * 4;
            assert_eq!(
                snapshot.as_ref().unwrap().pixels[at],
                if patch.contains(Point { x, y }) {
                    90
                } else {
                    10
                }
            );
        }
    }
    assert!(!publish_desktop(&mut snapshot, image(patch, 90), true));
    assert_eq!(snapshot.as_ref().unwrap().revision, 2);
    assert!(publish_desktop(&mut snapshot, image(patch, 25), false));
    assert_eq!(snapshot.as_ref().unwrap().bounds, patch);
    assert_eq!(snapshot.as_ref().unwrap().pixels.len(), 12);
}
#[test]
#[ignore = "engine fixture on a private Windows desktop; synthetic responses only"]
fn desktop_refresh_publication_respects_generation_and_preserves_full_retry() {
    use std::sync::Arc;
    let _desktop = desktop_scene::private_test_desktop();
    let path = std::env::temp_dir().join(format!(
        "interesting-capture-publication-{}-{}",
        std::process::id(),
        native::tick()
    ));
    let mut engine = RevealEngine::new(&path).unwrap();
    engine.generation = 7;
    let mut scene = desktop_scene::DesktopScene::default();
    scene.capture_host = 12;
    engine.desktop_scene = Arc::new(scene);
    let bounds = Rect::from_center(Point::default(), 2, 2);
    let patch_bounds = Rect::from_center(Point::default(), 1, 1);
    let frame = |bounds: Rect, value| Captured {
        window: 12,
        pid: 3,
        bounds,
        pixels: Arc::new(vec![
            value;
            bounds.width() as usize * bounds.height() as usize * 4
        ]),
        revision: 0,
        failure: None,
        premultiplied: false,
    };
    let response = |generation, is_patch, capture| Response {
        desktop: Some(DesktopResponse {
            window: 12,
            bounds,
            requested_at: 100,
            is_patch,
            capture,
        }),
        windows: Vec::new(),
        generation,
    };
    engine.desktop_dirty = false;
    engine.accept_capture_response(
        response(7, false, Some(frame(bounds, 10))),
        Some(bounds),
        false,
    );
    engine.accept_capture_response(
        response(7, true, Some(frame(patch_bounds, 20))),
        Some(bounds),
        false,
    );
    // A result for an earlier gesture must not override pixels or error state.
    engine.accept_capture_response(response(6, false, None), Some(bounds), false);
    assert!(!engine.desktop_dirty);
    assert!(!engine.desktop_retry_full);
    assert!(engine.last_failure.is_none());
    assert_eq!(engine.desktop.as_ref().unwrap().pixels[0], 10);
    assert!(engine.desktop.as_ref().unwrap().pixels.contains(&20));

    // The next full image fails but a local patch succeeds. A later full
    // capture is still required, and the good pixels are retained.
    engine.accept_capture_response(response(7, false, None), Some(bounds), false);
    engine.accept_capture_response(
        response(7, true, Some(frame(patch_bounds, 30))),
        Some(bounds),
        false,
    );
    assert!(engine.desktop_dirty && engine.desktop_retry_full);
    assert_eq!(engine.desktop.as_ref().unwrap().pixels[0], 10);
    assert!(engine.desktop.as_ref().unwrap().pixels.contains(&30));

    engine.accept_capture_response(
        response(7, false, Some(frame(bounds, 40))),
        Some(bounds),
        false,
    );
    assert!(!engine.desktop_retry_full);
    assert!(engine.last_failure.is_none());
    assert!(engine
        .desktop
        .as_ref()
        .unwrap()
        .pixels
        .iter()
        .all(|v| *v == 40));

    // A desktop resize invalidates an otherwise successful old response.
    let resized = Rect::from_center(Point::default(), 4, 4);
    engine.accept_capture_response(
        response(7, false, Some(frame(bounds, 50))),
        Some(resized),
        false,
    );
    assert!(engine.desktop_retry_full);
    assert!(engine
        .desktop
        .as_ref()
        .unwrap()
        .pixels
        .iter()
        .all(|v| *v == 40));
}
#[test]
fn active_pixel_lens_surface_matches_full_surface_without_outer_stale_pixels() {
    let start = Point { x: 160, y: 200 };
    let mut lens = pixel_lens::PixelLens::new(start, 72, 0.0, 777);
    let mut point = start;
    for n in 1..=45 {
        point = Point {
            x: start.x + n,
            y: start.y + n / 2,
        };
        lens.update(point, 72, n as f64 * 16.67, 16.67, true);
    }
    let bounds = pixel_lens::PixelLens::bounds(point, 72);
    let mut full = frame(bounds);
    let mut active = frame(bounds);
    lens.apply(&mut full);
    let area = lens.active_bounds(bounds);
    assert!(!area.is_empty());
    let source = active.pixels.clone();
    clear_frame_rect(&mut active, bounds);
    for y in area.top..area.bottom {
        for x in area.left..area.right {
            let at = ((y - bounds.top) * bounds.width() + x - bounds.left) as usize * 4;
            active.pixels[at..at + 4].copy_from_slice(&source[at..at + 4]);
        }
    }
    active.active_bounds = Some(crate::platform::Rect {
        left: area.left,
        top: area.top,
        right: area.right,
        bottom: area.bottom,
    });
    lens.apply(&mut active);
    assert_eq!(full.pixels, active.pixels);
    assert_premultiplied(&full);
}
#[test]
#[ignore = "Explicit synthetic image export"]
fn export_opening_previews() {
    let path = std::env::var_os("INTERESTING_MOUSE_RUST_REVEAL_PREVIEW_DIR")
        .expect("preview output directory");
    let report =
        preview::write_opening_previews(std::path::Path::new(&path)).expect("opening previews");
    println!("{report}");
}
#[test]
#[ignore = "Live desktop/WGC readback is run explicitly"]
fn native_capture_readback() {
    let _dpi = native::DpiContext::physical();
    let desktop = unsafe { native::GetShellWindow() };
    let bounds = native::raw_bounds(desktop).expect("desktop-window");
    let mut surface = native::Dib::new(bounds.width() as u32, bounds.height() as u32).unwrap();
    assert!(
        surface.capture(desktop),
        "PrintWindow desktop capture failed"
    );
    let desktop_nonzero = surface
        .bytes()
        .chunks_exact(4)
        .filter(|p| p[..3].iter().any(|&v| v != 0))
        .count();
    let foreground = unsafe { native::GetForegroundWindow() };
    let target = if native::bounds(foreground).is_some_and(|b| b.width() > 300 && b.height() > 200)
        && !native::is_desktop(foreground)
    {
        foreground
    } else {
        native::windows()
            .into_iter()
            .find(|w| {
                !native::is_desktop(*w)
                    && native::bounds(*w).is_some_and(|b| b.width() > 300 && b.height() > 200)
            })
            .expect("No visible capture target")
    };
    let expected = native::bounds(target).unwrap_or_default();
    let apartment = wgc::WgcApartment::new().expect("WGC initialize");
    let mut capture = wgc::WgcCapture::new(&apartment, target).expect("WGC create");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    let result = loop {
        if let Some((w, h, pixels)) = capture.read().expect("WGC read") {
            let nonzero = pixels.chunks_exact(4).filter(|p| p[3] > 0).count();
            assert!(nonzero > 0, "WGC supplied a fully transparent frame");
            break serde_json::json!({
                "desktop": {"width": bounds.width(), "height": bounds.height(), "nonblackPixels": desktop_nonzero},
                "wgc": {"class": native::class(target), "width": w, "height": h, "bytes": pixels.len(), "opaqueOrTranslucentPixels": nonzero, "dwmWidth": expected.width(), "dwmHeight": expected.height(), "boundsMatch": w == expected.width() && h == expected.height()}
            });
        }
        assert!(
            std::time::Instant::now() < deadline,
            "WGC produced no frame within 3 seconds"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    println!("{result}");
    assert!(result["wgc"]["boundsMatch"].as_bool().unwrap_or(false));
}
#[test]
fn feather_preserves_absent_desktop_pixels() {
    let mut f = frame(Rect::from_center(Point::default(), 80, 80));
    f.pixels.fill(0);
    openings::circular(&mut f, 80, 1.0);
    assert!(f.pixels.iter().all(|&v| v == 0));
}
#[test]
fn blob_constant_velocity_is_frame_rate_independent() {
    let simulate = |hz: i32| {
        let mut blob = openings::SoftBlob::default();
        blob.update((0, 0).into(), 320, 0.0, true);
        for n in 1..=hz {
            let t = n as f64 / hz as f64;
            blob.update(
                ((t * 120.0).round() as i32, 0).into(),
                320,
                t * 1000.0,
                true,
            );
        }
        blob.lag.x
    };
    let a = simulate(30);
    let b = simulate(60);
    let c = simulate(120);
    assert!((a - b).abs() < 0.01);
    assert!((a - c).abs() < 0.01);
}
#[test]
fn pixel_lens_keeps_pointer_core_at_negative_monitor_coordinates() {
    let point = Point { x: -1200, y: -300 };
    let mut m = pixel_lens::PixelLens::new(point, 160, 0.0, 12345);
    let bounds = pixel_lens::PixelLens::bounds(point, 160);
    let mut f = frame(bounds);
    for n in 1..=60 {
        m.update(point, 160, n as f64 * 1000.0 / 60.0, 1000.0 / 60.0, true);
    }
    m.apply(&mut f);
    let at = (((point.y - f.y) as u32 * f.width + (point.x - f.x) as u32) * 4) as usize;
    assert_eq!(f.pixels[at + 3], 255);
    assert!(f.pixels.chunks_exact(4).any(|p| p[3] == 0));
    assert_premultiplied(&f);
}

#[test]
fn pixel_lens_drag_speed_sweep_and_release_invariants() {
    let speeds = [
        30.0, 60.0, 120.0, 240.0, 480.0, 600.0, 900.0, 1200.0, 1800.0, 2400.0,
    ];
    let dt_ms = 1000.0 / 60.0;
    let radius = 160;
    for speed in speeds {
        let start = Point { x: 400, y: 400 };
        let mut lens = pixel_lens::PixelLens::new(start, radius, 0.0, 98765);
        let mut t_ms = 0.0;
        let mut pos_x = start.x as f64;
        let mut pos_y = start.y as f64;
        // 1. Settle opening briefly at origin.
        for _ in 0..12 {
            t_ms += dt_ms;
            lens.update(start, radius, t_ms, dt_ms, true);
        }
        let mut prev_center = lens.lens_center();
        let mut moved_samples = 0usize;
        // 2. Drag at constant speed along diagonal for 30 frames (0.5s).
        for step in 0..30 {
            t_ms += dt_ms;
            let ds = speed * (dt_ms / 1000.0);
            pos_x += ds * 0.8;
            pos_y += ds * 0.6;
            let point = Point {
                x: pos_x.round() as i32,
                y: pos_y.round() as i32,
            };
            let current_r = if step >= 15 { 220 } else { radius };
            lens.update(point, current_r, t_ms, dt_ms, true);
            let (lx, ly) = lens.lens_center();
            assert!(lx.is_finite() && ly.is_finite(), "NaN at speed {speed}");
            let lag = (lx - point.x as f64).hypot(ly - point.y as f64);
            assert!(
                lag <= current_r as f64 * 0.45 + 2.0,
                "lag {lag} exceeded bound at speed {speed}"
            );
            if lx >= prev_center.0 - 1.0 && ly >= prev_center.1 - 1.0 {
                moved_samples += 1;
            }
            prev_center = (lx, ly);

            if step == 10 || step == 29 {
                let bounds = pixel_lens::PixelLens::bounds(point, current_r);
                let area = lens.active_bounds(bounds);
                assert!(!area.is_empty(), "empty active bounds at speed {speed}");
                assert!(bounds.contains_rect(area));
                // Must stay strictly inside `bounds` so moving drags never clip into rectangular edges.
                assert!(
                    area.left > bounds.left
                        && area.right < bounds.right
                        && area.top > bounds.top
                        && area.bottom < bounds.bottom,
                    "active bounds touched rectangular frame wall at speed {speed}: area={area:?} bounds={bounds:?}"
                );
                let mut f = frame(bounds);
                lens.apply(&mut f);
                // Frame perimeter pixels must be completely transparent (zero rectangular wall).
                let fw = f.width as usize;
                let fh = f.height as usize;
                for x in 0..fw {
                    assert_eq!(f.pixels[x * 4 + 3], 0, "top border opaque at speed {speed}");
                    assert_eq!(
                        f.pixels[((fh - 1) * fw + x) * 4 + 3],
                        0,
                        "bottom border opaque at speed {speed}"
                    );
                }
                for y in 0..fh {
                    assert_eq!(
                        f.pixels[(y * fw) * 4 + 3],
                        0,
                        "left border opaque at speed {speed}"
                    );
                    assert_eq!(
                        f.pixels[(y * fw + fw - 1) * 4 + 3],
                        0,
                        "right border opaque at speed {speed}"
                    );
                }
                let at = (((point.y - f.y) as u32 * f.width + (point.x - f.x) as u32) * 4) as usize;
                assert_eq!(
                    f.pixels[at + 3],
                    255,
                    "pointer core must remain visible at speed {speed}"
                );
                assert_premultiplied(&f);
            }
        }
        assert!(
            moved_samples >= 25,
            "lens failed to follow pointer at speed {speed}"
        );
        // 3. Stop / release dwell: trailing cells settle without NaN or leak.
        let stop = Point {
            x: pos_x.round() as i32,
            y: pos_y.round() as i32,
        };
        for _ in 0..45 {
            t_ms += dt_ms;
            lens.update(stop, 220, t_ms, dt_ms, true);
        }
        let (lx, ly) = lens.lens_center();
        assert!((lx - stop.x as f64).hypot(ly - stop.y as f64) < 3.0);
        assert!(lens.active_cell_count() > 20);
        // 4. Reduced-motion fallback snaps cleanly with zero lag.
        let jump = Point {
            x: stop.x + 200,
            y: stop.y - 150,
        };
        lens.update(jump, 160, t_ms + dt_ms, dt_ms, false);
        assert_eq!(lens.lens_center(), (jump.x as f64, jump.y as f64));
        assert!(lens.cell_size() >= 12);
    }
}
#[test]
fn voronoi_cells_only_discard_subfourpixel_slivers() {
    let clip = Rect::from_center(Point::default(), 120, 120);
    let model = openings::Glass::new(Point::default(), 160, 0.0, 23456, Some(clip));
    let sum = model.cells.iter().map(|c| c.area).sum::<f64>();
    assert!(
        sum <= 242.0 * 242.0 + 0.01 && sum >= 242.0 * 242.0 - 8.0,
        "sum={sum}"
    );
    assert!(model.cells.len() > 10);
}
#[test]
fn glass_mask_and_flight_remain_premultiplied() {
    let point = Point { x: -90, y: 40 };
    let bounds = Rect::from_center(point, 160, 160);
    let mut model = openings::Glass::new(point, 72, 0.0, 777, Some(bounds));
    for n in 1..=40 {
        model.update(point, 72, n as f64 * 16.67, 16.67);
    }
    let mut f = frame(bounds);
    model.apply(&mut f, 666.8);
    model.draw_dust(&mut f, 666.8);
    model.draw_flash(&mut f, 666.8);
    assert!(f.pixels.chunks_exact(4).any(|p| p[3] == 255));
    assert!(f.pixels.chunks_exact(4).any(|p| p[3] == 0));
    assert_premultiplied(&f);
}

#[test]
fn normalize_executable_path_extracts_stem_while_keeping_setting_name_strict() {
    assert_eq!(
        normalize_executable_path(r"C:\Program Files\Google\Chrome\Application\chrome.exe"),
        "chrome"
    );
    assert_eq!(
        normalize_executable_path(r"D:\Program Files\bilibili\哔哩哔哩.EXE"),
        "哔哩哔哩"
    );
    assert_eq!(normalize_executable_path("Weixin.exe"), "weixin");
    // Persisted setting sanitizer must still reject raw path strings.
    assert_eq!(normalize_name(r"C:\Program Files\chrome.exe"), "");
}

#[test]
fn pixel_lens_renders_strictly_achromatic_on_neutral_desktop() {
    let start = Point { x: 300, y: 300 };
    let radius = 160;
    let mut lens = pixel_lens::PixelLens::new(start, radius, 0.0, 24680);
    let mut point = start;
    for step in 1..=28 {
        point = Point {
            x: start.x + step * 3,
            y: start.y + step * 2,
        };
        lens.update(point, radius, step as f64 * 16.67, 16.67, true);
    }
    let bounds = pixel_lens::PixelLens::bounds(point, radius);
    let w = bounds.width() as u32;
    let h = bounds.height() as u32;
    let mut f = RevealFrame {
        width: w,
        height: h,
        pixels: vec![0; (w * h * 4) as usize],
        x: bounds.left,
        y: bounds.top,
        active_bounds: None,
    };
    for y in 0..h {
        for x in 0..w {
            let v = if ((x / 24) + (y / 24)) % 2 == 0 {
                92u8
            } else {
                176u8
            };
            let i = ((y * w + x) * 4) as usize;
            f.pixels[i..i + 4].copy_from_slice(&[v, v, v, 255]);
        }
    }
    lens.apply(&mut f);
    assert_premultiplied(&f);
    for (idx, px) in f.pixels.chunks_exact(4).enumerate() {
        assert!(
            px[0] == px[1] && px[1] == px[2],
            "non-neutral color cast at pixel {idx}: BGRA={px:?}"
        );
    }
}

#[test]
fn glass_large_radius_speed_sweep_rebase_and_dwell_invariants() {
    use std::collections::HashMap;
    // Sweep 30..=2400 px/s including every threshold constant neighborhood:
    // dust gate (680), crack fade gate (1050), silent gate (1150), hysteresis*60Hz (1440).
    let speeds = [
        30.0, 60.0, 120.0, 240.0, 480.0, 650.0, 680.0, 710.0, 900.0, 1020.0, 1050.0, 1080.0,
        1120.0, 1150.0, 1180.0, 1440.0, 1800.0, 2400.0,
    ];
    let dt_ms = 1000.0 / 60.0;
    let is_holed = |s: openings::GlassState| {
        matches!(
            s,
            openings::GlassState::Flying
                | openings::GlassState::Broken
                | openings::GlassState::Restoring
        )
    };

    for &radius in &[542, 640] {
        for &speed in &speeds {
            let start = Point { x: 1000, y: 1000 };
            let mut glass = openings::Glass::new(start, radius, 0.0, 54321, None);
            let mut t_ms = 0.0;
            // 1. Settle initial shatter wave at origin.
            for _ in 0..26 {
                t_ms += dt_ms;
                glass.update(start, radius, t_ms, dt_ms);
            }

            let mut pos_x = start.x as f64;
            let mut pos_y = start.y as f64;
            let mut opened_frame: HashMap<u64, usize> = HashMap::new();
            for c in &glass.cells {
                if is_holed(c.state) {
                    opened_frame.insert(c.id, 0);
                }
            }
            let initial_max_x = glass
                .cells
                .iter()
                .filter(|c| is_holed(c.state))
                .map(|c| c.center.x)
                .fold(f64::NEG_INFINITY, f64::max);
            let mut prev_max_x = initial_max_x;
            let mut rebased_count = 0usize;

            // 2. Drag for 36 frames (0.6s) across large radii (forces rebase at 542 and 640).
            for step in 1..=36 {
                t_ms += dt_ms;
                let ds = speed * (dt_ms / 1000.0);
                pos_x += ds * 0.8;
                pos_y += ds * 0.6;
                let point = Point {
                    x: pos_x.round() as i32,
                    y: pos_y.round() as i32,
                };
                let bounds = Rect::from_center(point, radius + 150, radius + 150);
                if !glass.extent.contains_rect(bounds) {
                    let before: HashMap<u64, (f64, f64, bool)> = glass
                        .cells
                        .iter()
                        .filter(|c| {
                            bounds.contains(Point {
                                x: c.center.x.round() as i32,
                                y: c.center.y.round() as i32,
                            })
                        })
                        .map(|c| (c.id, (c.center.x, c.center.y, is_holed(c.state))))
                        .collect();
                    glass.rebase(point, radius, t_ms);
                    rebased_count += 1;
                    // Verify screen-locked determinism: overlapping interior cells keep identical
                    // geometry and broken/hole state across rebase (zero edge mutation!).
                    let inner = Rect::from_center(point, radius, radius);
                    for c in &glass.cells {
                        let pt = Point {
                            x: c.center.x.round() as i32,
                            y: c.center.y.round() as i32,
                        };
                        if inner.contains(pt) {
                            if let Some(&(bx, by, b_holed)) = before.get(&c.id) {
                                assert!(
                                    (c.center.x - bx).abs() < 1e-6
                                        && (c.center.y - by).abs() < 1e-6,
                                    "cell geometry shifted across rebase at r={radius} speed={speed}"
                                );
                                assert_eq!(
                                    is_holed(c.state),
                                    b_holed,
                                    "cell hole state flipped across rebase at r={radius} speed={speed}"
                                );
                            }
                        }
                    }
                }

                glass.update(point, radius, t_ms, dt_ms);
                assert!(
                    glass.smoothed_radius().is_finite() && glass.speed.is_finite(),
                    "NaN state at r={radius} speed={speed}"
                );
                for c in &glass.cells {
                    assert!(
                        c.center.x.is_finite()
                            && c.center.y.is_finite()
                            && c.area.is_finite()
                            && c.polygon.iter().all(|p| p.x.is_finite() && p.y.is_finite()),
                        "NaN polygon at r={radius} speed={speed}"
                    );
                    let holed = is_holed(c.state);
                    if holed {
                        opened_frame.entry(c.id).or_insert(step);
                    } else if let Some(born_step) = opened_frame.remove(&c.id) {
                        if speed < 1000.0 && born_step > 0 {
                            assert!(
                                step - born_step >= 5,
                                "transient shard popped and vanished in {} frames at r={radius} speed={speed}",
                                step - born_step
                            );
                        }
                    }
                }

                let max_x = glass
                    .cells
                    .iter()
                    .filter(|c| is_holed(c.state))
                    .map(|c| c.center.x)
                    .fold(f64::NEG_INFINITY, f64::max);
                assert!(
                    max_x >= prev_max_x - 4.0,
                    "leading fracture edge retreated unexpectedly during forward drag at r={radius} speed={speed}"
                );
                prev_max_x = max_x;

                if step == 36 {
                    let mut f = frame(bounds);
                    glass.apply(&mut f, t_ms);
                    assert_premultiplied(&f);
                    let fw = f.width as usize;
                    let fh = f.height as usize;
                    for x in 0..fw {
                        assert_eq!(
                            f.pixels[x * 4 + 3],
                            0,
                            "top frame wall clipped at r={radius} speed={speed}"
                        );
                        assert_eq!(
                            f.pixels[((fh - 1) * fw + x) * 4 + 3],
                            0,
                            "bottom frame wall clipped at r={radius} speed={speed}"
                        );
                    }
                    for y in 0..fh {
                        assert_eq!(
                            f.pixels[(y * fw) * 4 + 3],
                            0,
                            "left frame wall clipped at r={radius} speed={speed}"
                        );
                        assert_eq!(
                            f.pixels[(y * fw + fw - 1) * 4 + 3],
                            0,
                            "right frame wall clipped at r={radius} speed={speed}"
                        );
                    }
                }
            }

            if speed >= 1200.0 {
                assert!(rebased_count >= 1, "high speed drag should exercise rebase");
            }
            let expected_dx = speed * 0.6 * 0.8;
            let actual_dx = prev_max_x - initial_max_x;
            assert!(
                (actual_dx - expected_dx).abs() <= 96.0,
                "leading edge displacement {actual_dx:.1} diverged from pointer displacement {expected_dx:.1} at r={radius} speed={speed}"
            );

            // 3. Stop / release dwell: settle cleanly to 0 active animations.
            let stop = Point {
                x: pos_x.round() as i32,
                y: pos_y.round() as i32,
            };
            for _ in 0..55 {
                t_ms += dt_ms;
                glass.update(stop, radius, t_ms, dt_ms);
            }
            assert!(
                glass.is_settled(t_ms),
                "glass failed to settle after stop at r={radius} speed={speed}"
            );
        }
    }
}
#[test]
fn compatibility_holes_never_include_translucent_edges() {
    let mut f = frame(Rect::from_center(Point::default(), 16, 16));
    f.pixels[(16 * 32 + 16) * 4 + 3] = 254;
    let rects = passthrough::opaque_near(
        &f,
        Point::default(),
        Rect::from_center(Point::default(), 100, 100),
    );
    assert!(!rects.iter().any(|r| r.contains(Point::default())));
    assert!(!rects.iter().any(|r| r.contains((1, 1).into())));
    assert!(rects.iter().any(|r| r.contains((-10, -10).into())));
}

#[test]
#[ignore = "read-only probe of the current desktop icon surface"]
fn reports_visible_desktop_input_surface() {
    let _dpi = native::DpiContext::physical();
    let shell = unsafe { native::GetShellWindow() };
    let scene = desktop_scene::DesktopScene::scan(&native::windows());
    for monitor in crate::platform::display_rectangles() {
        let point = Point {
            x: monitor.left + (monitor.right - monitor.left) / 2,
            y: monitor.top,
        };
        let target = scene
            .target_at(point)
            .expect("visible input surface at the top edge");
        println!(
            "top edge {point:?}: {}, process {}, managed={}",
            native::class(target.window),
            native::process_name(target.pid).unwrap(),
            scene.needs_native(target)
        );
        assert_ne!(unsafe { native::IsWindowVisible(target.window) }, 0);
        assert!(native::raw_bounds(target.window).unwrap().contains(point));
        if target.shell_list {
            assert_eq!(target.pid, native::process_id(shell));
        }
    }
}

#[test]
fn managed_aperture_reaches_monitor_top_without_exposing_translucent_pixels() {
    let point = Point { x: -900, y: -400 };
    let monitor = Rect {
        left: -1000,
        top: -400,
        right: 0,
        bottom: 200,
    };
    let mut f = frame(Rect::from_center(point, 16, 16));
    for y in 0..16 {
        for x in 0..32 {
            f.pixels[(y * 32 + x) * 4 + 3] = 0;
        }
    }
    let spans = passthrough::opaque_near(&f, point, monitor);
    assert!(spans.iter().any(|r| r.contains(point)));
    assert!(spans.iter().all(|r| monitor.contains_rect(*r)));
    f.pixels[(16 * 32 + 16) * 4 + 3] = 254;
    assert!(!passthrough::opaque_near(&f, point, monitor)
        .iter()
        .any(|r| r.contains(point)));
}

#[test]
fn detached_panel_is_composited_and_removed_with_a_stationary_pointer() {
    use std::sync::Arc;
    let path = std::env::temp_dir().join(format!("interesting-popup-test-{}", std::process::id()));
    let mut engine = RevealEngine::new(&path).unwrap();
    let bounds = Rect::from_center(Point::default(), 2, 2);
    let image = |window, color: u8| Captured {
        window,
        pid: 10,
        bounds,
        pixels: Arc::new([color, 0, 0, 255].repeat(16)),
        revision: 1,
        failure: None,
        premultiplied: true,
    };
    engine.desktop = Some(image(1, 20));
    let closed = engine.scene_revision();
    Arc::get_mut(&mut engine.desktop_scene)
        .unwrap()
        .panels
        .push((2, 10, bounds));
    engine.captures.insert(2, image(2, 200));
    assert_ne!(engine.scene_revision(), closed);
    engine.compose_frame(bounds, 1000);
    assert_eq!(
        &engine.frame.as_ref().unwrap().pixels[..4],
        &[200, 0, 0, 255]
    );
    Arc::get_mut(&mut engine.desktop_scene)
        .unwrap()
        .panels
        .clear();
    assert_eq!(engine.scene_revision(), closed);
    engine.compose_frame(bounds, 1000);
    assert_eq!(
        &engine.frame.as_ref().unwrap().pixels[..4],
        &[20, 0, 0, 255]
    );
}

#[test]
fn moving_over_managed_desktop_freezes_recapture_until_pointer_settles() {
    use std::sync::Arc;
    let path = std::env::temp_dir().join(format!(
        "interesting-freeze-test-{}-{}",
        std::process::id(),
        native::tick()
    ));
    let mut engine = RevealEngine::new(&path).unwrap();
    let bounds = Rect {
        left: 0,
        top: 0,
        right: 320,
        bottom: 240,
    };
    engine.desktop = Some(Captured {
        window: 1,
        pid: 10,
        bounds,
        pixels: Arc::new([10, 20, 30, 255].repeat(320 * 240)),
        revision: 1,
        failure: None,
        premultiplied: false,
    });
    engine.desktop_dirty = false;

    // Moving over a managed desktop must freeze recapture and defer refresh until settled.
    assert!(engine.update_desktop_freeze(1000, true, false, true));
    assert_eq!(engine.last_frozen_at, 1000);
    assert!(!engine.desktop_dirty);
    assert!(engine.managed_hover_pending);

    // Settling after motion triggers one refresh and then stays clean while stationary.
    assert!(!engine.update_desktop_freeze(1150, false, false, true));
    assert!(engine.desktop_dirty);
    assert!(!engine.managed_hover_pending);
    engine.desktop_dirty = false;
    assert!(!engine.update_desktop_freeze(2000, false, false, true));
    assert!(!engine.desktop_dirty);

    // Active desktop dragging keeps live recapture unfrozen.
    assert!(!engine.update_desktop_freeze(2100, true, true, true));
    assert!(engine.desktop_dirty);
}

#[test]
fn translated_whitelist_window_keeps_captured_pixels_and_ready_state() {
    use std::sync::Arc;
    let directory = std::env::temp_dir().join(format!(
        "interesting-whitelist-translate-{}-{}",
        std::process::id(),
        native::tick()
    ));
    std::fs::create_dir_all(&directory).unwrap();
    {
        let mut engine = RevealEngine::new(&directory).unwrap();
        let viewport = Rect {
            left: 0,
            top: 0,
            right: 8,
            bottom: 8,
        };
        engine.desktop = Some(Captured {
            window: 1,
            pid: 10,
            bounds: viewport,
            pixels: Arc::new([12, 24, 36, 255].repeat(64)),
            revision: 1,
            failure: None,
            premultiplied: false,
        });
        let initial = Rect {
            left: 1,
            top: 1,
            right: 3,
            bottom: 3,
        };
        engine.captures.insert(
            99,
            Captured {
                window: 99,
                pid: 42,
                bounds: initial,
                pixels: Arc::new([180, 90, 45, 255].repeat(4)),
                revision: 5,
                failure: None,
                premultiplied: true,
            },
        );
        let moved = Rect {
            left: 5,
            top: 4,
            right: 7,
            bottom: 6,
        };
        assert!(matching_capture(&engine.captures[&99], 42, moved));
        engine.windows.push(WindowEntry {
            handle: 99,
            pid: 42,
            name: "cloudmusic".into(),
            bounds: moved,
            activated: 1,
            first_seen: 100,
            widget: false,
            ready: true,
        });
        engine.compose_frame(viewport, 500);
        let frame = engine.frame.as_ref().unwrap();
        let at_old = ((1 * 8 + 1) * 4) as usize;
        let at_new = ((4 * 8 + 5) * 4) as usize;
        assert_eq!(&frame.pixels[at_old..at_old + 4], &[12, 24, 36, 255]);
        assert_eq!(&frame.pixels[at_new..at_new + 4], &[180, 90, 45, 255]);

        // Transient Capturing placeholder must never overwrite an existing good capture.
        engine.store_window_capture(Captured {
            window: 99,
            pid: 42,
            bounds: moved,
            pixels: Arc::new(Vec::new()),
            revision: 6,
            failure: Some("Capturing window…".into()),
            premultiplied: true,
        });
        assert!(usable_capture(&engine.captures[&99], 42));

        // Cross-DPI resize transition bridges with scaled retained pixels instead of flashing white.
        let resized = Rect {
            left: 4,
            top: 3,
            right: 8,
            bottom: 7,
        };
        assert!(!matching_capture(&engine.captures[&99], 42, resized));
        assert!(usable_capture(&engine.captures[&99], 42));
        engine.windows[0].bounds = resized;
        engine.compose_frame(viewport, 520);
        let frame = engine.frame.as_ref().unwrap();
        let at_scaled = ((5 * 8 + 6) * 4) as usize;
        assert_eq!(&frame.pixels[at_scaled..at_scaled + 4], &[180, 90, 45, 255]);

        // Freshly discovered window within 250ms grace period does not flash white placeholder.
        engine.windows.push(WindowEntry {
            handle: 100,
            pid: 43,
            name: "newapp".into(),
            bounds: Rect {
                left: 0,
                top: 0,
                right: 2,
                bottom: 2,
            },
            activated: 2,
            first_seen: 500,
            widget: false,
            ready: false,
        });
        engine.compose_frame(viewport, 600);
        assert_eq!(
            &engine.frame.as_ref().unwrap().pixels[..4],
            &[12, 24, 36, 255]
        );
        // After 250ms without any frame, status card becomes visible.
        engine.compose_frame(viewport, 800);
        assert_ne!(
            &engine.frame.as_ref().unwrap().pixels[..4],
            &[12, 24, 36, 255]
        );

        // Presented gesture retains window session across brief release (<3s) without dropping generation.
        let gen_before = engine.generation;
        engine.active = true;
        engine.presented = true;
        engine.deactivate(1000);
        assert!(engine.retain_windows);
        assert_eq!(engine.generation, gen_before);
    }
    let _ = std::fs::remove_dir_all(directory);
}
