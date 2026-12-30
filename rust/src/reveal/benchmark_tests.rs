//! Explicit release-only CPU measurements; excludes capture, presentation and PNG encoding.
use super::*;
use std::time::Instant;

#[test]
#[ignore = "Explicit renderer CPU measurement; run a release test executable"]
fn opening_cpu_measurements() {
    let _dpi = native::DpiContext::physical();
    assert!(
        !cfg!(debug_assertions),
        "use cargo test --release --lib --no-run"
    );
    let mut report = serde_json::Map::new();
    for radius in [160, 640] {
        for mode in [
            Opening::Ring,
            Opening::SoftBlob,
            Opening::Glass,
            Opening::PixelLens,
        ] {
            let origin = Point { x: 1000, y: 1000 };
            let mut blob = openings::SoftBlob::default();
            let mut glass = openings::Glass::new(origin, radius, 0.0, 12345, None);
            let mut glass_painter = glass_painter::GlassPainter::from_surface(
                glass.extent,
                vec![128; glass.extent.width() as usize * glass.extent.height() as usize * 4],
            );
            let mut pixel_lens = pixel_lens::PixelLens::new(origin, radius, 0.0, 12345);
            let mut costs = Vec::new();
            let mut update_costs = Vec::new();
            let mut paint_costs = Vec::new();
            let mut frame = RevealFrame {
                width: 0,
                height: 0,
                pixels: Vec::new(),
                x: 0,
                y: 0,
                active_bounds: None,
            };
            // Moving through each effect exercises updates and invalidated painter blocks.
            for n in 1..=36 {
                let point = Point {
                    x: origin.x + n * 3,
                    y: origin.y + n,
                };
                let now = n as f64 * 16.67;
                let start = Instant::now();
                match mode {
                    Opening::Ring => {}
                    Opening::SoftBlob => blob.update(point, radius, now, true),
                    Opening::Glass => glass.update(point, radius, now, 16.67),
                    Opening::PixelLens => pixel_lens.update(point, radius, now, 16.67, true),
                }
                let update_time = start.elapsed();
                let bounds = match mode {
                    Opening::Ring => Rect::from_center(point, radius, radius),
                    Opening::SoftBlob => {
                        let half = (radius as f64 * 1.4).ceil() as i32 + 2;
                        Rect::from_center(point, half, half)
                    }
                    Opening::Glass => Rect::from_center(point, radius + 150, radius + 150),
                    Opening::PixelLens => pixel_lens::PixelLens::bounds(point, radius),
                };
                frame.width = bounds.width() as u32;
                frame.height = bounds.height() as u32;
                frame.x = bounds.left;
                frame.y = bounds.top;
                frame
                    .pixels
                    .resize(frame.width as usize * frame.height as usize * 4, 128);
                frame.pixels.fill(128);
                for alpha in frame.pixels.iter_mut().skip(3).step_by(4) {
                    *alpha = 255;
                }
                let active = match mode {
                    Opening::PixelLens => Some(pixel_lens.active_bounds(bounds)),
                    _ => None,
                };
                frame.active_bounds = active.map(|r| crate::platform::Rect {
                    left: r.left,
                    top: r.top,
                    right: r.right,
                    bottom: r.bottom,
                });
                if let Some(active) = active {
                    // The host supplies only this opaque desktop rectangle; outside is already transparent.
                    frame.pixels.fill(0);
                    for y in active.top..active.bottom {
                        let at = ((y - frame.y) as usize * frame.width as usize
                            + (active.left - frame.x) as usize)
                            * 4;
                        for pixel in
                            frame.pixels[at..at + active.width() as usize * 4].chunks_exact_mut(4)
                        {
                            pixel.copy_from_slice(&[128, 128, 128, 255]);
                        }
                    }
                }
                let start = Instant::now();
                match mode {
                    Opening::Ring => openings::circular(&mut frame, radius, 1.0),
                    Opening::SoftBlob => {
                        blob.apply(&mut frame, 1.0, true);
                    }
                    Opening::Glass => {
                        glass.apply(&mut frame, now);
                        glass_painter.draw(&mut frame, &glass, now);
                        glass.draw_dust(&mut frame, now);
                        glass.draw_flash(&mut frame, now);
                    }
                    Opening::PixelLens => {
                        pixel_lens.apply(&mut frame);
                    }
                }
                if n > 6 {
                    let paint_time = start.elapsed();
                    costs.push((update_time + paint_time).as_secs_f64() * 1000.0);
                    update_costs.push(update_time.as_secs_f64() * 1000.0);
                    paint_costs.push(paint_time.as_secs_f64() * 1000.0);
                }
                std::hint::black_box(&frame.pixels);
            }
            costs.sort_by(f64::total_cmp);
            update_costs.sort_by(f64::total_cmp);
            paint_costs.sort_by(f64::total_cmp);
            let key = format!("{:?}@{}", mode, radius);
            report.insert(key, serde_json::json!({ "p50Ms":costs[costs.len()/2], "p95Ms":costs[costs.len()*95/100], "updateP50Ms":update_costs[update_costs.len()/2], "paintP50Ms":paint_costs[paint_costs.len()/2], "samples":costs.len(), "frameWidth":frame.width, "frameHeight":frame.height, "activeWidth":frame.active_bounds.map(|r|r.right-r.left), "activeHeight":frame.active_bounds.map(|r|r.bottom-r.top) }));
        }
    }
    println!("{}", serde_json::Value::Object(report));
}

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

fn process_cpu_ms() -> f64 {
    let (mut c, mut e, mut k, mut u) = (0u64, 0u64, 0u64, 0u64);
    unsafe {
        assert_ne!(
            GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u),
            0
        );
    }
    (k + u) as f64 / 10_000.0
}

/// Real-window stage pipeline whole-process CPU/frame comparison across hold, drag, and wheel zoom.
#[test]
#[ignore = "Explicit real-window whole-process CPU comparison; run in release mode"]
fn stage_opening_process_cpu_comparison() {
    let _dpi = native::DpiContext::physical();
    assert!(
        !cfg!(debug_assertions),
        "use cargo test --release --lib --no-run"
    );
    let monitor = crate::platform::display_rectangles()
        .into_iter()
        .find(|r| r.left <= 0 && r.right > 0 && r.top <= 0 && r.bottom > 0)
        .expect("primary monitor");
    let origin = Point {
        x: (monitor.left + monitor.right) / 2,
        y: (monitor.top + monitor.bottom) / 2,
    };
    let mut stage = crate::platform::RevealStage::new().unwrap();
    let mut report = serde_json::Map::new();
    let frames = 90i32; // 30 hold + 30 drag + 30 wheel-zoom

    for mode in [
        Opening::Ring,
        Opening::SoftBlob,
        Opening::Glass,
        Opening::PixelLens,
    ] {
        let mut blob = openings::SoftBlob::default();
        let mut glass = openings::Glass::new(origin, 160, 0.0, 12345, None);
        let mut glass_painter = glass_painter::GlassPainter::from_surface(
            glass.extent,
            vec![128; glass.extent.width() as usize * glass.extent.height() as usize * 4],
        );
        let mut pixel_lens = pixel_lens::PixelLens::new(origin, 160, 0.0, 12345);
        let mut frame = RevealFrame {
            width: 0,
            height: 0,
            pixels: Vec::new(),
            x: 0,
            y: 0,
            active_bounds: None,
        };
        let wall_start = Instant::now();
        let cpu_start = process_cpu_ms();
        for n in 1..=frames {
            let (point, radius) = if n <= 30 {
                (origin, 160)
            } else if n <= 60 {
                let k = n - 30;
                (
                    Point {
                        x: origin.x + k * 6,
                        y: origin.y + k * 3,
                    },
                    160,
                )
            } else {
                let k = n - 60;
                let r = (160 + k * 16).min(640);
                (
                    Point {
                        x: origin.x + 180 - k * 3,
                        y: origin.y + 90 - k * 2,
                    },
                    r,
                )
            };
            let now = n as f64 * 16.67;
            match mode {
                Opening::Ring => {}
                Opening::SoftBlob => blob.update(point, radius, now, true),
                Opening::Glass => {
                    if !glass.extent.contains_rect(Rect::from_center(
                        point,
                        radius + 150,
                        radius + 150,
                    )) {
                        glass.rebase(point, radius, now);
                        glass_painter.rebase();
                    }
                    glass.update(point, radius, now, 16.67);
                }
                Opening::PixelLens => pixel_lens.update(point, radius, now, 16.67, true),
            }
            let bounds = match mode {
                Opening::Ring => Rect::from_center(point, radius, radius),
                Opening::SoftBlob => {
                    let half = (radius as f64 * 1.4).ceil() as i32 + 2;
                    Rect::from_center(point, half, half)
                }
                Opening::Glass => Rect::from_center(point, radius + 150, radius + 150),
                Opening::PixelLens => pixel_lens::PixelLens::bounds(point, radius),
            };
            frame.width = bounds.width() as u32;
            frame.height = bounds.height() as u32;
            frame.x = bounds.left;
            frame.y = bounds.top;
            let active = match mode {
                Opening::PixelLens => Some(pixel_lens.active_bounds(bounds)),
                _ => None,
            };
            frame.active_bounds = active.map(|r| crate::platform::Rect {
                left: r.left,
                top: r.top,
                right: r.right,
                bottom: r.bottom,
            });
            frame
                .pixels
                .resize(frame.width as usize * frame.height as usize * 4, 0);
            if let Some(a) = active {
                frame.pixels.fill(0);
                for y in a.top..a.bottom {
                    let at = ((y - frame.y) as usize * frame.width as usize
                        + (a.left - frame.x) as usize)
                        * 4;
                    for p in frame.pixels[at..at + a.width() as usize * 4].chunks_exact_mut(4) {
                        p.copy_from_slice(&[110, 150, 180, 255]);
                    }
                }
            } else {
                for p in frame.pixels.chunks_exact_mut(4) {
                    p.copy_from_slice(&[110, 150, 180, 255]);
                }
            }
            match mode {
                Opening::Ring => openings::circular(&mut frame, radius, (now / 500.0).min(1.0)),
                Opening::SoftBlob => blob.apply(&mut frame, (now / 500.0).min(1.0), true),
                Opening::Glass => {
                    glass.apply(&mut frame, now);
                    glass_painter.draw(&mut frame, &glass, now);
                    glass.draw_dust(&mut frame, now);
                    glass.draw_flash(&mut frame, now);
                }
                Opening::PixelLens => pixel_lens.apply(&mut frame),
            }
            stage.present_revision(&frame, n as u64).unwrap();
            crate::platform::pump_messages();
        }
        let cpu_ms = process_cpu_ms() - cpu_start;
        let wall_ms = wall_start.elapsed().as_secs_f64() * 1000.0;
        stage.hide();
        report.insert(
            format!("{mode:?}"),
            serde_json::json!({
                "frames": frames,
                "processCpuMsPerFrame": cpu_ms / frames as f64,
                "wallMsPerFrame": wall_ms / frames as f64,
                "totalProcessCpuMs": cpu_ms,
            }),
        );
    }
    println!("{}", serde_json::Value::Object(report));
}
