use super::{paint::Painter, path::Kind, preview, *};

fn sample(point: (i32, i32), milliseconds: u64, monitor: isize) -> Sample {
    Sample::desktop(point, 96, monitor, Duration::from_millis(milliseconds))
}

fn replay(style: TrailStyle, points: &[(i32, i32)]) -> (Trail, u64) {
    let mut trail = Trail::default();
    for (i, &point) in points.iter().enumerate() {
        trail.update(style, sample(point, i as u64 * preview::SAMPLE_MS, 1), true);
    }
    (trail, (points.len() - 1) as u64 * preview::SAMPLE_MS)
}

fn pixel(canvas: &Canvas, x: i32, y: i32) -> &[u8] {
    let i = (y as usize * canvas.width as usize + x as usize) * 4;
    &canvas.pixels[i..i + 4]
}

#[test]
#[ignore = "exports the production-rendered frames to INTERESTINGMOUSE_TRAIL_PREVIEW_DIR"]
fn write_mouse_trail_previews() {
    let destination = std::env::var_os("INTERESTINGMOUSE_TRAIL_PREVIEW_DIR")
        .expect("set INTERESTINGMOUSE_TRAIL_PREVIEW_DIR to the output directory");
    write_previews(std::path::Path::new(&destination)).unwrap();
}

#[test]
fn circuit_routes_around_both_corners_without_bridging_its_components() {
    let style = TrailStyle::Circuit;
    let (trail, _) = replay(style, &preview::double_corner());
    let mut canvas = Canvas::new(250, 154).unwrap();
    let mut painter = Painter::default();
    painter.draw(&mut canvas, (0, 0), &trail, style).unwrap();
    fn connected(canvas: &Canvas, (x, y): (i32, i32), a: (i32, i32), b: (i32, i32)) -> bool {
        let mut visited = [[false; 19]; 19];
        let mut pending = VecDeque::from([a]);
        while let Some((px, py)) = pending.pop_front() {
            if (px - x).abs() > 9 || (py - y).abs() > 9 || pixel(canvas, px, py)[3] < 64 {
                continue;
            }
            let visited = &mut visited[(py - y + 9) as usize][(px - x + 9) as usize];
            if *visited {
                continue;
            }
            *visited = true;
            if (px, py) == b {
                return true;
            }
            for dy in -1..=1 {
                for dx in -1..=1 {
                    pending.push_back((px + dx, py + dy));
                }
            }
        }
        false
    }
    assert!(connected(&canvas, (144, 109), (138, 108), (143, 103)));
    assert!(connected(&canvas, (144, 46), (143, 52), (150, 46)));
    assert_eq!(
        pixel(&canvas, 139, 104)[3],
        0,
        "first turn must not use a chord"
    );
    assert_eq!(
        pixel(&canvas, 149, 51)[3],
        0,
        "second turn must not use a chord"
    );
    assert!(pixel(&canvas, 213, 46)[3] > 64);

    let long_straight: Vec<_> = (24..=924).step_by(6).map(|x| (x, 82)).collect();
    let (straight, _) = replay(style, &long_straight);
    let coupler = straight
        .strokes
        .iter()
        .flat_map(|s| &s.pieces)
        .find(|piece| matches!(piece.kind, Kind::Motif(seed) if (paint::mix(seed) >> 9) % 8 == 1))
        .expect("long straight path must include the split SMD coupler variant");
    let shift = (((paint::mix(match coupler.kind {
        Kind::Motif(seed) => seed,
        Kind::Stroke => unreachable!(),
    }) >> 1)
        & 0xff) as f32
        / 255.0
        - 0.5)
        * 2.6;
    let t_center = (16.0 + shift * 0.7) / 32.0;
    let gap_x = (coupler.from.0 + (coupler.to.0 - coupler.from.0) * t_center).round() as i32;
    let mut canvas = Canvas::new(960, 155).unwrap();
    painter.draw(&mut canvas, (0, 0), &straight, style).unwrap();
    assert_eq!(
        pixel(&canvas, gap_x, 82)[3],
        0,
        "split SMD coupler must keep its designed isolation gap"
    );
}

#[test]
fn hard_cut_advances_continuously_without_repainting_remaining_pixels() {
    let points = preview::straight();
    let hotspot = *points.last().unwrap();
    let mut painter = Painter::default();
    let mut canvas = Canvas::new(338, 155).unwrap();
    for style in TrailStyle::ALL {
        let (mut trail, stop) = replay(style, &points);
        painter.draw(&mut canvas, (0, 0), &trail, style).unwrap();
        let baseline = canvas.pixels.clone();
        for offset in [0, 56, 69, 77, 85, 108, 160, 224, 300, 350] {
            let frame = trail
                .update(style, sample(hotspot, stop + offset, 1), true)
                .unwrap();
            assert_eq!(frame.retracting, offset >= 56);
            let desired = (hotspot.0 - points[0].0) as f32
                * ease(offset.saturating_sub(56) as f32 / 320.0);
            let stroke = &trail.strokes[0];
            assert_eq!(stroke.pieces.back().unwrap().to, (306.0, 82.0));
            let rear = stroke.pieces.front().unwrap().from.0 + stroke.cut.unwrap_or_default();
            assert!(
                (rear - 24.0 - desired).abs() < 0.01,
                "{style:?} at {offset} ms: {rear}"
            );
            painter.draw(&mut canvas, (0, 0), &trail, style).unwrap();
            let rgb = canvas.pixels.chunks_exact(4).zip(baseline.chunks_exact(4));
            for (i, (after, before)) in rgb.enumerate() {
                let x = (i % canvas.width as usize) as f32 + 0.5;
                if desired == 0.0 || x > rear + 4.0 {
                    assert_eq!(after, before, "{style:?} kept pixel {i} at {offset} ms");
                } else if x < rear - 0.2 {
                    assert_eq!(
                        after,
                        &[0, 0, 0, 0],
                        "{style:?} erased pixel {i} at {offset} ms"
                    );
                }
            }
            assert!(pixel(&canvas, 305, 81)[3] > 64);
        }
        assert!(trail
            .update(style, sample(hotspot, stop + 376, 1), true)
            .is_none());
        assert!(trail
            .update(style, sample(hotspot, stop + 500, 1), true)
            .is_none());
    }
}

#[test]
fn line_spine_ignores_pixel_jitter_and_bends_without_kinks() {
    let points: Vec<_> = (20..=200)
        .map(|x| {
            let jitter = if x == 20 || x == 200 {
                0
            } else if x % 2 == 0 {
                1
            } else {
                -1
            };
            (x, 70 + jitter)
        })
        .collect();
    let mut trail = Trail::default();
    for (i, &point) in points.iter().enumerate() {
        trail.update(TrailStyle::Line, sample(point, i as u64 * 2, 1), true);
    }
    let dense = &trail.strokes[0].pieces;
    assert_eq!(dense.front().unwrap().from, (20.0, 70.0));
    assert_eq!(dense.back().unwrap().to, (200.0, 70.0));
    assert!(
        dense.len() < points.len(),
        "ignore short oscillations between control points"
    );
    assert!(dense.iter().all(|p| (p.to.1 - 70.0).abs() <= 1.0));

    for (route, smallest) in [(preview::s_curve(), 0.95), (preview::double_corner(), 0.8)] {
        let (curved, _) = replay(TrailStyle::Line, &route);
        let pieces = &curved.strokes[0].pieces;
        for (a, b) in pieces.iter().zip(pieces.iter().skip(1)) {
            assert_eq!(a.to, b.from, "the spine must stay continuous");
            let dot = (a.to.0 - a.from.0) * (b.to.0 - b.from.0)
                + (a.to.1 - a.from.1) * (b.to.1 - b.from.1);
            assert!(
                dot / (a.length() * b.length()) > smallest,
                "unexpected angular jump: {a:?}, {b:?}"
            );
        }
    }
}

#[test]
fn patterned_trails_bend_their_motifs_along_arcs() {
    let arc: Vec<_> = (0..=40)
        .map(|i| {
            let angle = std::f32::consts::PI * i as f32 / 40.0;
            (
                (200.0 - 80.0 * angle.cos()).round() as i32,
                (200.0 - 80.0 * angle.sin()).round() as i32,
            )
        })
        .collect();
    let mut painter = Painter::default();
    let mut canvas = Canvas::new(400, 320).unwrap();
    for style in [TrailStyle::Circuit, TrailStyle::Sparks] {
        let (trail, _) = replay(style, &arc);
        let motifs: Vec<_> = trail
            .strokes
            .iter()
            .flat_map(|stroke| &stroke.pieces)
            .filter(|piece| matches!(piece.kind, Kind::Motif(_)))
            .collect();
        let expected = std::f32::consts::PI * 80.0 / style.motif_spacing().unwrap();
        assert!(
            motifs.len() as f32 + 2.0 >= expected,
            "{style:?} kept only {} motifs on the arc",
            motifs.len()
        );
        // A bent motif's rail still passes through the middle of its spine.
        painter.draw(&mut canvas, (0, 0), &trail, style).unwrap();
        for motif in motifs {
            let spine = motif.spine.as_ref().unwrap();
            assert!(spine.len() > 2, "an arc motif must carry its bend");
            let (middle, _) = motif.point_at(motif.length() * 0.5);
            // Hollow components such as the resistor ring leave their centre open.
            let covered = (-5..=5).any(|dy| {
                (-5..=5).any(|dx| {
                    pixel(&canvas, middle.0 as i32 + dx, middle.1 as i32 + dy)[3] > 0
                })
            });
            assert!(covered, "{style:?} motif lost its middle at {middle:?}");
        }
    }
}

#[test]
fn resuming_after_a_cut_never_restores_erased_ink_and_jumps_do_not_connect() {
    for style in TrailStyle::ALL {
        let (mut trail, stop) = replay(style, &preview::straight());
        trail.update(style, sample((306, 82), stop + 152, 1), true);
        let front_before =
            trail.strokes[0].pieces.front().unwrap().from.0 + trail.strokes[0].cut.unwrap();
        trail.update(style, sample((312, 82), stop + 160, 1), true);
        assert_eq!(trail.strokes.len(), 2);
        let oldest = &trail.strokes[0];
        assert!(oldest.pieces.front().unwrap().from.0 + oldest.cut.unwrap() > front_before);
        assert_eq!(trail.strokes[1].pieces.front().unwrap().from, (306.0, 82.0));
        assert_eq!(trail.strokes[1].pieces.back().unwrap().to, (312.0, 82.0));

        trail.update(style, sample((440, 99), stop + 168, 2), true);
        assert!(trail
            .strokes
            .iter()
            .all(|s| s.pieces.iter().all(|p| p.to.0 <= 312.0)));
        trail.update(style, sample((449, 99), stop + 176, 2), true);
        assert_eq!(
            trail.strokes.back().unwrap().pieces.front().unwrap().from,
            (440.0, 99.0)
        );
        trail.update(style, sample((515, 99), stop + 500, 2), true);
        assert!(trail
            .strokes
            .iter()
            .all(|s| s.pieces.iter().all(|p| p.to.0 < 515.0)));
    }
}

#[test]
#[ignore = "uses an offscreen Win32 layered window"]
fn window_only_paces_during_retraction_and_hides_at_the_end() {
    let mut overlay = TrailOverlay::default();
    let epoch = Instant::now();
    let period = Duration::from_millis(8);
    let update = |overlay: &mut TrailOverlay, x, t| {
        overlay.update(
            Some(TrailStyle::Line),
            true,
            sample((x, 20_000), t, 1),
            epoch + Duration::from_millis(t),
            period,
        )
    };
    assert!(update(&mut overlay, 20_000, 0).is_none());
    assert_eq!(
        update(&mut overlay, 20_050, 20),
        Some(epoch + Duration::from_millis(76))
    );
    assert!(overlay.wake_on_input());
    let original = overlay.drawn_revision;
    assert_eq!(
        update(&mut overlay, 20_050, 60),
        Some(epoch + Duration::from_millis(76))
    );
    assert_eq!(overlay.drawn_revision, original);
    assert!(update(&mut overlay, 20_050, 76).unwrap() < epoch + Duration::from_millis(86));
    assert!(!overlay.wake_on_input());
    assert!(update(&mut overlay, 20_050, 90).is_some());
    assert_ne!(overlay.drawn_revision, original);
    assert!(overlay.window.as_ref().unwrap().visible);
    assert_eq!(
        update(&mut overlay, 20_050, 390),
        Some(epoch + Duration::from_millis(396))
    );
    assert!(update(&mut overlay, 20_050, 396).is_none());
    assert!(!overlay.window.as_ref().unwrap().visible);
    assert!(overlay.wake_on_input());
}

#[test]
fn fast_motion_speed_sweep_stays_attached_smooth_and_free_of_whip() {
    // Sweep drag speeds from 30 px/s to 2400 px/s at 60 Hz plus stop/retract.
    for style in TrailStyle::ALL {
        for &speed_px_per_sec in &[30.0f32, 120.0, 360.0, 720.0, 1200.0, 1800.0, 2400.0] {
            let mut trail = Trail::default();
            let frame_ms = 16u64;
            let dt = frame_ms as f32 / 1000.0;
            let mut t_ms = 0u64;
            let mut last_tip = (100.0f32, 300.0f32);
            let mut prev_tail_point: Option<(f32, f32)> = None;
            let mut max_whip = 0.0f32;
            trail.update(style, sample((100, 300), 0, 1), true);
            for step in 1..=36 {
                t_ms = step * frame_ms;
                let s = step as f32 * speed_px_per_sec * dt;
                // Gentle sine curve so fast motion bends naturally.
                let x = 100.0 + s;
                let y = 300.0 + (s / 180.0).sin() * 48.0;
                let pt = (x.round() as i32, y.round() as i32);
                let Some(frame) = trail.update(style, sample(pt, t_ms, 1), true) else {
                    // Slow speeds (e.g. 30 px/s -> 0.48 px/frame) may stay on the start pixel on step 1.
                    assert_eq!(pt, (100, 300));
                    continue;
                };
                assert!(frame.bounds.right > frame.bounds.left);
                assert!(frame.bounds.bottom > frame.bounds.top);
                let stroke = trail.strokes.back().unwrap();
                for piece in &stroke.pieces {
                    assert!(
                        piece.from.0.is_finite()
                            && piece.from.1.is_finite()
                            && piece.to.0.is_finite()
                            && piece.to.1.is_finite(),
                        "NaN/inf in {style:?} at {speed_px_per_sec}px/s"
                    );
                }
                let tip = stroke.pieces.back().unwrap().to;
                assert!(
                    distance(tip, (pt.0 as f32, pt.1 as f32)) < 0.01,
                    "{style:?} at {speed_px_per_sec}px/s lagged behind pointer: tip={tip:?} pt={pt:?}"
                );
                // Measure how much the already-committed curve behind the previous pointer shifted.
                if let Some((px, py)) = prev_tail_point {
                    if let Some(nearest) = stroke
                        .pieces
                        .iter()
                        .filter(|p| (p.to.0 - px).abs() < 12.0)
                        .map(|p| (p.to.1 - py).abs())
                        .min_by(f32::total_cmp)
                    {
                        max_whip = max_whip.max(nearest);
                    }
                }
                let probe_x = last_tip.0 - 28.0;
                prev_tail_point = stroke
                    .pieces
                    .iter()
                    .find(|p| p.to.0 >= probe_x)
                    .map(|p| p.to);
                last_tip = tip;
            }
            assert!(
                max_whip < 3.5,
                "{style:?} at {speed_px_per_sec}px/s whipped laterally by {max_whip:.2}px"
            );
            // Release / stop moving and verify smooth retraction to empty.
            let stop_pt = (last_tip.0.round() as i32, last_tip.1.round() as i32);
            let mut retracted = false;
            for extra in (16..=600).step_by(16) {
                if trail
                    .update(style, sample(stop_pt, t_ms + extra, 1), true)
                    .is_none()
                {
                    retracted = true;
                    break;
                }
            }
            assert!(
                retracted,
                "{style:?} at {speed_px_per_sec}px/s failed to retract after stopping"
            );
        }
    }
}

#[test]
fn unequal_fast_steps_preserve_straight_line_without_lateral_jitter() {
    let mut trail = Trail::default();
    let points = [(20, 120), (26, 121), (110, 119), (118, 121), (220, 120), (340, 120)];
    for (i, &p) in points.iter().enumerate() {
        trail.update(TrailStyle::Line, sample(p, i as u64 * 16, 1), true);
    }
    let pieces = &trail.strokes[0].pieces;
    assert_eq!(pieces.back().unwrap().to, (340.0, 120.0));
    assert!(
        pieces.iter().all(|p| (p.to.1 - 120.0).abs() <= 1.5),
        "perpendicular smoothing must keep unequal fast steps steady: {pieces:?}"
    );
}

#[test]
fn hook_samples_never_fold_back_when_polled_cursor_pos_lags() {
    use crate::pointer::presenter::{build_trail_samples, effective_pointer_position};

    let epoch = Instant::now();
    let mut last_hook = None;
    let mut last_emitted_x = 100.0f32;

    // Simulate 20 fast frames (1800 px/s) where WH_MOUSE_LL delivers 4 samples/frame
    // while GetCursorPos lags 22 px behind the latest hook coordinate.
    for frame in 1..=20u64 {
        let frame_started = epoch + Duration::from_millis(frame * 8);
        let base_x = 100 + (frame as i32 - 1) * 16;
        let raw_motion: Vec<_> = (1..=4i32)
            .map(|k| {
                (
                    (base_x + k * 4, 240),
                    epoch + Duration::from_millis((frame - 1) * 8 + k as u64 * 2),
                )
            })
            .collect();
        let lagging_polled = (base_x - 6, 240);
        let point = effective_pointer_position(
            &raw_motion,
            lagging_polled,
            &mut last_hook,
            frame_started,
        );
        assert_eq!(point, (base_x + 16, 240));
        let samples = build_trail_samples(
            &raw_motion,
            point,
            epoch,
            frame_started.duration_since(epoch),
            96,
            1,
        );
        for s in &samples {
            assert!(
                s.point.0 >= last_emitted_x,
                "backward fold detected: {} -> {}",
                last_emitted_x,
                s.point.0
            );
            last_emitted_x = s.point.0;
        }
    }

    // First frame right after stopping: hook queue is empty, GetCursorPos still lags by 12 px.
    let stop_frame = epoch + Duration::from_millis(168);
    let settled = effective_pointer_position(&[], (408, 240), &mut last_hook, stop_frame);
    assert_eq!(
        settled,
        (420, 240),
        "must hold the hook tip during the settle window instead of snapping back"
    );
}

#[test]
fn continuous_fast_swipe_keeps_surface_stationary_and_retained_ink_exact() {
    for style in TrailStyle::ALL {
        let mut trail = Trail::default();
        let mut full_canvas = Canvas::new(1600, 360).unwrap();
        let mut retained_pixels = vec![0u8; 1600 * 360 * 4];
        let mut full_painter = Painter::default();
        let mut retained_painter = Painter::default();
        let mut prev_dirty: Option<Rect> = None;
        let mut surface: Option<Rect> = None;

        // 1.1 seconds of fast motion across 1100 px inside a synthetic offscreen region
        // plus verifies incremental dirty-rect painting matches full-frame painting byte-for-byte.
        for step in 0..=110u64 {
            let t_ms = step * 10;
            let x = 120 + (step as i32) * 11;
            let y = 180 + (((step as f32) * 0.12).sin() * 34.0).round() as i32;
            // Offscreen synthetic probe for stationary grid surface check:
            let off_bounds = Rect {
                left: 20_100 + (step as i32) * 2,
                top: 20_100,
                right: 20_220 + (step as i32) * 2,
                bottom: 20_180,
            };
            let chosen = TrailOverlay::choose_surface(surface, off_bounds).unwrap();
            if let Some(prev_surface) = surface {
                if prev_surface.contains_rect(off_bounds) {
                    assert_eq!(
                        chosen, prev_surface,
                        "window surface shifted while ink still fit inside it"
                    );
                }
            }
            surface = Some(chosen);

            let Some(frame) = trail.update(style, sample((x, y), t_ms, 1), true) else {
                continue;
            };
            full_painter
                .draw(&mut full_canvas, (0, 0), &trail, style)
                .unwrap();
            retained_painter
                .draw_into(
                    &mut retained_pixels,
                    1600,
                    360,
                    prev_dirty,
                    (0, 0),
                    &trail,
                    style,
                )
                .unwrap();
            assert_eq!(
                retained_pixels, full_canvas.pixels,
                "incremental dirty-region paint diverged from full paint for {style:?} at {t_ms}ms"
            );
            prev_dirty = Some(frame.bounds);
        }
    }
}

#[test]
fn soft_line_colors_render_exact_rgb_and_persist_across_settings() {
    let (trail, _) = replay(TrailStyle::Line, &preview::straight());
    let mut canvas = Canvas::new(338, 155).unwrap();
    let mut painter = Painter::default();

    for color in TrailLineColor::ALL {
        painter.set_line_color(color);
        painter
            .draw(&mut canvas, (0, 0), &trail, TrailStyle::Line)
            .unwrap();
        let px = pixel(&canvas, 160, 82);
        assert_eq!(px[3], 255, "center of soft line must be opaque for {color:?}");
        let expected_rgb = color.rgb();
        assert_eq!(
            [px[0], px[1], px[2]],
            [
                (expected_rgb & 0xff) as u8,
                ((expected_rgb >> 8) & 0xff) as u8,
                ((expected_rgb >> 16) & 0xff) as u8,
            ],
            "rendered BGRA mismatch for {color:?}"
        );
    }

    let dir = std::env::temp_dir().join(format!(
        "interesting-trail-color-test-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let mut settings = crate::settings::Settings::load(dir.clone()).unwrap();
    assert_eq!(TrailLineColor::read(&settings.data), TrailLineColor::Default);
    let pointer_settings = crate::pointer::PointerSettings::new(&settings.data);
    let (rev0, _) = pointer_settings.snapshot();

    settings.data[LINE_COLOR_KEY] = serde_json::json!("Violet");
    assert!(pointer_settings.publish(&settings.data));
    let (_, snap) = pointer_settings.refresh(rev0).unwrap();
    assert_eq!(TrailLineColor::read(&snap), TrailLineColor::Violet);

    settings.save().unwrap();
    let reloaded = crate::settings::Settings::load(dir.clone()).unwrap();
    assert_eq!(TrailLineColor::read(&reloaded.data), TrailLineColor::Violet);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn spark_trail_uses_the_old_third_slot_and_draws_flying_embers() {
    for old in ["Sketch", "Geometry", "sPaRkS"] {
        let settings = crate::settings::normalize_settings(
            &serde_json::json!({"mouseTrailStyle":old, "mouseTrailEnabled":false}),
        )
        .unwrap();
        assert_eq!(settings[STYLE_KEY], "Sparks");
        assert_eq!(settings[ENABLED_KEY], false);
    }
    let style = TrailStyle::Sparks;
    let (trail, _) = replay(style, &preview::straight());
    let mut canvas = Canvas::new(338, 155).unwrap();
    Painter::default()
        .draw(&mut canvas, (0, 0), &trail, style)
        .unwrap();
    let mut above = 0;
    let mut below = 0;
    for (i, px) in canvas.pixels.chunks_exact(4).enumerate() {
        assert!(px[..3].iter().all(|&v| v <= px[3]));
        if px[3] > 16 {
            assert!(px[2] > px[0]);
            let y = i / 338;
            above += usize::from(y < 74);
            below += usize::from(y > 90);
        }
    }
    assert!(above > 0 && below > 0);
    assert!(pixel(&canvas, 305, 81)[3] > 100);
}

#[test]
#[ignore = "offscreen Win32 portal and trail windows, run serially"]
fn only_sparks_open_the_portal_with_the_original_timing() {
    use crate::pointer::portal::{Gesture, Settings};
    let _dpi = crate::reveal::native::DpiContext::physical();
    let mut overlay = TrailOverlay::default();
    let cfg = crate::settings::normalize_settings(&serde_json::json!({})).unwrap();
    let settings = Settings::read(&cfg);
    let dt = 1.0 / 160.0;
    let point = |i: i32| {
        let a = i as f64 * std::f64::consts::TAU / 140.0;
        (
            20_180 + (a.cos() * 85.0).round() as i32,
            20_180 + (a.sin() * 85.0).round() as i32,
        )
    };
    for other in [None, Some(TrailStyle::Line), Some(TrailStyle::Circuit)] {
        for i in 0..600 {
            overlay
                .update_portal(other, point(i), dt, 1, &cfg, 0)
                .unwrap();
            assert!(overlay.portal.is_none());
        }
        // Interrupt a partial gesture. Re-enabling must not inherit its turns.
        for i in 0..250 {
            overlay
                .update_portal(Some(TrailStyle::Sparks), point(i), dt, 1, &cfg, 0)
                .unwrap();
        }
        assert!(!overlay.portal_visible());
        overlay
            .update_portal(other, point(250), dt, 1, &cfg, 0)
            .unwrap();
        let mut original = Gesture::default();
        let mut formed = false;
        for i in 250..770 {
            let p = point(i);
            let snapshot = original.update(p.0, p.1, dt, &settings);
            overlay
                .update_portal(Some(TrailStyle::Sparks), p, dt, 1, &cfg, 0)
                .unwrap();
            assert_eq!(overlay.portal_visible(), snapshot.visible(), "frame {i}");
            formed |= snapshot.ring >= 0.999;
        }
        assert!(formed && overlay.portal_visible());
        overlay
            .update_portal(other, point(770), dt, 1, &cfg, 0)
            .unwrap();
        assert!(!overlay.portal_visible());
        assert!(overlay.portal.is_none());
    }
}

#[test]
#[ignore = "release-only whole-process CPU per frame, real offscreen layered windows"]
fn trail_window_cpu_comparison() {
    extern "system" {
        fn GetCurrentProcess() -> isize;
        fn GetProcessTimes(
            process: isize,
            created: *mut u64,
            exited: *mut u64,
            kernel: *mut u64,
            user: *mut u64,
        ) -> i32;
    }
    let cpu = || {
        let (mut c, mut e, mut k, mut u) = (0, 0, 0, 0);
        unsafe {
            assert_ne!(
                GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u),
                0
            )
        };
        (k + u) as f64 / 10_000.0
    };
    let _dpi = crate::reveal::native::DpiContext::physical();
    let cfg = crate::settings::normalize_settings(&serde_json::json!({})).unwrap();
    let dt = Duration::from_micros(6250);
    let epoch = Instant::now();
    for style in TrailStyle::ALL
        .into_iter()
        .chain(TrailStyle::ALL.into_iter().rev())
    {
        let mut overlay = TrailOverlay::default();
        let mut before = cpu();
        for i in 0..=960 {
            let a = i as f64 * std::f64::consts::TAU / 160.0;
            let p = (
                20_200 + (a.cos() * 110.0) as i32,
                20_200 + (a.sin() * 110.0) as i32,
            );
            overlay
                .update_portal(Some(style), p, dt.as_secs_f64(), 1, &cfg, 0)
                .unwrap();
            overlay.update(
                Some(style),
                true,
                Sample::desktop(p, 192, 1, dt * i),
                epoch + dt * i,
                dt,
            );
            crate::platform::pump_messages();
            assert!(!overlay.failed);
            if i == 160 || i == 640 {
                before = cpu();
            }
            if i == 320 || i == 960 {
                let frames = if i == 320 { 160 } else { 320 };
                assert_eq!(
                    overlay.portal_visible(),
                    i == 960 && style == TrailStyle::Sparks
                );
                println!(
                    "{style:?} portal={} CPU ms/tick {:.3}",
                    overlay.portal_visible(),
                    (cpu() - before) / frames as f64
                );
            }
        }
    }
}
