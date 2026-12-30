//! Exercises only windows owned by this test; no input hook or desktop-item mutation.
use super::{
    glass_painter::GlassPainter,
    native, openings,
    pixel_lens::PixelLens,
    wgc::{WgcApartment, WgcCapture},
};
use super::{Point, Rect, RevealFrame};
use crate::platform::{self, LayeredWindow, RevealStage};
use std::{
    thread,
    time::{Duration, Instant},
};

fn marked_frame(x: i32, y: i32, width: u32, height: u32) -> RevealFrame {
    let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
    for py in 0..height {
        for px in 0..width {
            pixels.extend_from_slice(&[px as u8 + 10, py as u8 + 20, 70, 255]);
        }
    }
    RevealFrame {
        width,
        height,
        pixels,
        x,
        y,
        active_bounds: None,
    }
}

#[test]
fn monitor_clipping_keeps_negative_screen_coordinates() {
    let frame = Rect {
        left: -16,
        top: -5,
        right: 16,
        bottom: 15,
    };
    let left = Rect {
        left: -64,
        top: -32,
        right: 0,
        bottom: 32,
    };
    let right = Rect {
        left: 0,
        top: -32,
        right: 80,
        bottom: 32,
    };
    let a = frame.intersect(left);
    let b = frame.intersect(right);
    assert_eq!(
        a,
        Rect {
            left: -16,
            top: -5,
            right: 0,
            bottom: 15
        }
    );
    assert_eq!(
        b,
        Rect {
            left: 0,
            top: -5,
            right: 16,
            bottom: 15
        }
    );
    assert_eq!(
        a.width() * a.height() + b.width() * b.height(),
        frame.width() * frame.height()
    );
    assert!(!a.contains(Point { x: 0, y: 0 }));
    assert!(b.contains(Point { x: 0, y: 0 }));
}

fn assert_fixed_stage(
    stage: &RevealStage,
    hwnd: isize,
    monitor: platform::Rect,
    frame: &RevealFrame,
    (left, top, right, bottom): (i32, i32, i32, i32),
) {
    let viewport = stage.diagnostic_viewport(hwnd).expect("visible region");
    assert_eq!(
        (viewport.left, viewport.top, viewport.right, viewport.bottom),
        (left, top, right, bottom)
    );
    let mut actual = platform::Rect::default();
    assert_ne!(unsafe { platform::GetWindowRect(hwnd, &mut actual) }, 0);
    assert_eq!(
        (actual.left, actual.top, actual.right, actual.bottom),
        (monitor.left, monitor.top, monitor.right, monitor.bottom)
    );
    let width = (right - left) as u32;
    let height = (bottom - top) as u32;
    let ox = (left - monitor.left) as u32;
    let oy = (top - monitor.top) as u32;
    for y in 0..height {
        for x in 0..width {
            let sx = (left - frame.x) as u32 + x;
            let sy = (top - frame.y) as u32 + y;
            let index = ((sy * frame.width + sx) * 4) as usize;
            let expected: [u8; 4] = frame.pixels[index..index + 4].try_into().unwrap();
            assert_eq!(stage.diagnostic_pixel(hwnd, ox + x, oy + y), Some(expected));
        }
    }
    if ox > 0 {
        assert_eq!(stage.diagnostic_pixel(hwnd, ox - 1, oy), Some([0, 0, 0, 0]));
    }
    if oy > 0 {
        assert_eq!(stage.diagnostic_pixel(hwnd, ox, oy - 1), Some([0, 0, 0, 0]));
    }
    if ox + width < (monitor.right - monitor.left) as u32 {
        assert_eq!(
            stage.diagnostic_pixel(hwnd, ox + width, oy),
            Some([0, 0, 0, 0])
        );
    }
    if oy + height < (monitor.bottom - monitor.top) as u32 {
        assert_eq!(
            stage.diagnostic_pixel(hwnd, ox, oy + height),
            Some([0, 0, 0, 0])
        );
    }
}

#[test]
#[ignore = "Native z-order test with offscreen layered windows, no input"]
fn pinned_cover_stays_above_reveal_after_dodge() {
    let mut pointer = LayeredWindow::new("InterestingMouse.Test.Dodge.Pointer", true).unwrap();
    pointer.register_pointer_overlay();
    let mut cover = LayeredWindow::new("InterestingMouse.Test.Dodge.Cover", true).unwrap();
    let bounds = platform::Rect {
        left: -30000,
        top: -30000,
        right: -29936,
        bottom: -29936,
    };
    let mut stage = RevealStage::diagnostic_with_monitors(vec![bounds]).unwrap();
    let surface = marked_frame(bounds.left, bounds.top, 64, 64);
    for w in [&mut pointer, &mut cover] {
        w.present(&surface.pixels, 64, 64, bounds.left, bounds.top, 255)
            .unwrap();
    }
    let monitor = stage.windows()[0];
    for scattered in [true, false] {
        cover.set_click_through(true);
        cover.set_cloaked(scattered).unwrap();
        stage.present(&surface).unwrap();
        cover.set_click_through(false);
        cover.set_cloaked(false).unwrap();
        stage.stack_with_widgets([&cover], None);
        let windows = native::windows();
        let rank = |hwnd| windows.iter().position(|&h| h == hwnd).unwrap();
        assert!(rank(pointer.hwnd) < rank(cover.hwnd));
        assert!(
            rank(cover.hwnd) < rank(monitor),
            "pinned cover behind reveal: cover={} stage={} scattered={scattered}",
            rank(cover.hwnd),
            rank(monitor)
        );
        assert_eq!(stage.stack_with_widgets([&cover], None), 0);
        stage.hide();
    }
}

#[test]
#[ignore = "Explicit native viewport readback; creates only offscreen test windows"]
fn reveal_viewport_clips_and_reuses_dibs_on_negative_monitors() {
    let _dpi = native::DpiContext::physical();
    let left_monitor = platform::Rect {
        left: -32700,
        top: -24500,
        right: -31936,
        bottom: -23952,
    };
    let right_monitor = platform::Rect {
        left: -31936,
        top: -24500,
        right: -31200,
        bottom: -23952,
    };
    let mut stage = RevealStage::diagnostic_with_monitors(vec![left_monitor, right_monitor]).unwrap();
    let handles = stage.windows();
    assert_eq!(handles.len(), 2);
    let [left, right] = handles.as_slice() else {
        unreachable!()
    };
    let first = marked_frame(-31952, -23992, 48, 20);
    stage.present_revision(&first, 1).unwrap();
    assert_fixed_stage(&stage, *left, left_monitor, &first, (-31952, -23992, -31936, -23972));
    assert_fixed_stage(&stage, *right, right_monitor, &first, (-31936, -23992, -31904, -23972));
    assert_eq!(stage.diagnostic_capacity(*left), Some((764, 548)));
    assert_eq!(stage.diagnostic_capacity(*right), Some((736, 548)));

    // Same revision skips re-copying even if the caller passes a different buffer.
    let ignored = marked_frame(-31920, -23976, 8, 8);
    stage.present_revision(&ignored, 1).unwrap();
    assert_fixed_stage(&stage, *right, right_monitor, &first, (-31936, -23992, -31904, -23972));

    let second = marked_frame(-31920, -23976, 8, 8);
    stage.present_revision(&second, 2).unwrap();
    assert_fixed_stage(&stage, *right, right_monitor, &second, (-31920, -23976, -31912, -23968));
    // Stale pixels from `first` on the right monitor must be cleared.
    assert_eq!(
        stage.diagnostic_pixel(*right, 0, (-23992 - right_monitor.top) as u32),
        Some([0, 0, 0, 0])
    );
    assert!(stage.diagnostic_viewport(*left).is_none());
    assert_eq!(stage.diagnostic_capacity(*left), Some((0, 0)));
    assert_eq!(stage.diagnostic_capacity(*right), Some((736, 548)));

    let mut cropped = marked_frame(-31980, -23990, 48, 20);
    cropped.active_bounds = Some(platform::Rect {
        left: -31972,
        top: -23986,
        right: -31964,
        bottom: -23978,
    });
    stage.present_revision(&cropped, 3).unwrap();
    assert_fixed_stage(&stage, *left, left_monitor, &cropped, (-31972, -23986, -31964, -23978));
    assert!(stage.diagnostic_viewport(*right).is_none());
    assert_eq!(stage.diagnostic_capacity(*right), Some((0, 0)));
    assert_eq!(stage.diagnostic_capacity(*left), Some((764, 548)));
    assert_eq!(stage.windows(), handles);
    stage.hide();
    assert!(stage.diagnostic_viewport(*left).is_none());
    assert_eq!(stage.diagnostic_capacity(*left), Some((0, 0)));
}

#[test]
#[ignore = "presents and captures only test-owned windows on the current display"]
fn owned_window_capture_renders_all_four_reveal_openings() {
    let _dpi = native::DpiContext::physical();
    let monitor = platform::display_rectangles()
        .into_iter()
        .find(|rect| rect.left <= 0 && rect.right > 0 && rect.top <= 0 && rect.bottom > 0)
        .expect("primary display");
    let pid = std::process::id();
    let (width, height) = (256u32, 192u32);
    let x = monitor.left + 24;
    let y = monitor.top + 64;
    assert!(x + width as i32 <= monitor.right && y + height as i32 <= monitor.bottom);
    let mut source =
        LayeredWindow::new(&format!("InterestingMouse.Test.WgcSource.{pid}"), true).unwrap();
    let pixels: Vec<_> = (0..width * height)
        .flat_map(|i| {
            if i % width < width / 2 {
                [30, 70, 200, 255]
            } else {
                [200, 80, 30, 255]
            }
        })
        .collect();
    source.present(&pixels, width, height, x, y, 255).unwrap();
    assert_eq!(native::process_id(source.hwnd), pid);
    assert_ne!(unsafe { native::IsWindowVisible(source.hwnd) }, 0);
    let bounds = native::bounds(source.hwnd).expect("owned DWM bounds");
    assert_eq!(
        (bounds.width(), bounds.height()),
        (width as i32, height as i32)
    );
    let apartment = WgcApartment::new().expect("initialize WinRT on the test thread");
    let mut capture =
        WgcCapture::new(&apartment, source.hwnd).expect("capture only the owned HWND");
    let deadline = Instant::now() + Duration::from_secs(3);
    let captured = loop {
        assert!(platform::pump_messages());
        if let Some((w, h, image)) = capture.read().expect("WGC readback") {
            assert_eq!((w, h), (bounds.width(), bounds.height()));
            assert_eq!(image.len(), pixels.len());
            let sample = |px, py| {
                let offset = ((py * width + px) * 4) as usize;
                &image[offset..offset + 4]
            };
            let left = sample(width / 4, height / 2);
            let right = sample(width * 3 / 4, height / 2);
            if left[2] > left[0] && right[0] > right[2] && left[3] == 255 && right[3] == 255 {
                break image;
            }
        }
        assert!(
            Instant::now() < deadline,
            "no frame with the owned test pattern"
        );
        thread::sleep(Duration::from_millis(20));
    };
    // Preserve the early-close order that exposed the unload crash.
    drop(capture);
    source.hide();

    let mut stage = RevealStage::new().unwrap();
    let point = Point {
        x: width as i32 / 2,
        y: height as i32 / 2,
    };
    let radius = 48;
    let clip = Rect {
        left: 0,
        top: 0,
        right: width as i32,
        bottom: height as i32,
    };
    for mode in ["Ring", "GlassShatter", "PixelLens", "SoftBlob"] {
        let mut frame = RevealFrame {
            width,
            height,
            pixels: captured.clone(),
            x: monitor.left - 12,
            y,
            active_bounds: None,
        };
        match mode {
            "Ring" => openings::circular(&mut frame, radius, 0.8),
            "GlassShatter" => {
                let mut glass = openings::Glass::new(point, radius, 0.0, 12345, Some(clip));
                let mut painter = GlassPainter::from_surface(clip, pixels.clone());
                for n in 1..=24 {
                    glass.update(point, radius, n as f64 * 16.67, 16.67);
                }
                glass.apply(&mut frame, 400.08);
                painter.draw(&mut frame, &glass, 400.08);
                glass.draw_dust(&mut frame, 400.08);
                glass.draw_flash(&mut frame, 400.08);
            }
            "PixelLens" => {
                let mut lens = PixelLens::new(point, radius, 0.0, 12345);
                for n in 1..=60 {
                    lens.update(point, radius, n as f64 * 16.67, 16.67, true);
                }
                lens.apply(&mut frame);
            }
            "SoftBlob" => {
                let mut blob = openings::SoftBlob::default();
                blob.update(point, radius, 0.0, true);
                blob.apply(&mut frame, 0.8, true);
            }
            _ => unreachable!(),
        }
        assert_ne!(
            frame.pixels, captured,
            "{mode} did not change the captured frame"
        );
        assert!(
            frame.pixels.chunks_exact(4).any(|pixel| pixel[3] > 0),
            "{mode} is fully transparent"
        );
        stage.present(&frame).unwrap();
        let handles = stage.windows();
        let primary = handles
            .iter()
            .copied()
            .find(|hwnd| {
                stage
                    .diagnostic_viewport(*hwnd)
                    .is_some_and(|r| r.left == monitor.left)
            })
            .expect("primary viewport");
        assert_eq!(native::process_id(primary), pid);
        assert_ne!(unsafe { native::IsWindowVisible(primary) }, 0);
        assert_fixed_stage(
            &stage,
            primary,
            monitor,
            &frame,
            (monitor.left, y, frame.x + width as i32, y + height as i32),
        );

        frame.x = monitor.left + 16;
        frame.active_bounds = Some(platform::Rect {
            left: frame.x + 32,
            top: y + 24,
            right: frame.x + 160,
            bottom: y + 128,
        });
        stage.present(&frame).unwrap();
        assert_eq!(stage.windows(), handles);
        assert_fixed_stage(
            &stage,
            primary,
            monitor,
            &frame,
            (frame.x + 32, y + 24, frame.x + 160, y + 128),
        );
        stage.hide();
        assert!(stage.diagnostic_viewport(primary).is_none());
        assert_eq!(stage.diagnostic_capacity(primary), Some((0, 0)));
        assert_eq!(unsafe { native::IsWindowVisible(primary) }, 0);
        println!("{mode}: rendered captured pixels on fixed monitor stage, moved content, then hid");
    }
}

#[test]
#[ignore = "opens and closes WGC sessions on two test-owned windows"]
fn wgc_reopens_after_closing_last_session() {
    let _dpi = native::DpiContext::physical();
    let monitor = platform::display_rectangles()
        .into_iter()
        .find(|rect| rect.left <= 0 && rect.right > 0 && rect.top <= 0 && rect.bottom > 0)
        .expect("primary display");
    let pid = std::process::id();
    let mut left =
        LayeredWindow::new(&format!("InterestingMouse.Test.WgcClose.Left.{pid}"), true).unwrap();
    let mut right =
        LayeredWindow::new(&format!("InterestingMouse.Test.WgcClose.Right.{pid}"), true).unwrap();
    let (width, height) = (128, 96);
    let pixels = [30, 70, 200, 255].repeat(width as usize * height as usize);
    let x = monitor.left + 24;
    let y = monitor.top + 64;
    let present = |window: &mut LayeredWindow, x| {
        assert_eq!(native::process_id(window.hwnd), pid);
        window.present(&pixels, width, height, x, y, 255).unwrap();
    };
    let read = |capture: &mut WgcCapture<'_>| {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            assert!(platform::pump_messages());
            if let Some((w, h, pixels)) = capture.read().expect("WGC readback") {
                assert_eq!((w, h), (width as i32, height as i32));
                if pixels
                    .chunks_exact(4)
                    .any(|pixel| pixel[2] > pixel[0] && pixel[3] == 255)
                {
                    return;
                }
            }
            assert!(Instant::now() < deadline, "no owned window frame");
            thread::sleep(Duration::from_millis(20));
        }
    };

    let apartment = WgcApartment::new().expect("initialize WinRT on the test thread");
    present(&mut left, x);
    present(&mut right, x + width as i32 + 8);
    for hide_source in [false, true] {
        let mut capture = WgcCapture::new(&apartment, left.hwnd).unwrap();
        read(&mut capture);
        drop(capture);
        if hide_source {
            left.hide();
        }
        // The old failure happened after close returned, while the thread kept working.
        let deadline = Instant::now() + Duration::from_millis(200);
        while Instant::now() < deadline {
            assert!(platform::pump_messages());
            thread::sleep(Duration::from_millis(10));
        }
    }

    present(&mut left, x);
    let mut first = WgcCapture::new(&apartment, left.hwnd).unwrap();
    let mut second = WgcCapture::new(&apartment, right.hwnd).unwrap();
    read(&mut first);
    drop(first);
    read(&mut second);
    drop(second);
    left.hide();
    right.hide();
}

#[test]
#[ignore = "captures only test-owned windows; run alone to let the last WinRT thread exit"]
fn wgc_readback_survives_capture_thread_restart() {
    // No WinRT apartment on the parent thread. The second thread must be able to
    // copy pixels after the first has closed every session and uninitialized WinRT.
    thread::spawn(owned_window_capture_renders_all_four_reveal_openings)
        .join()
        .unwrap();
    thread::spawn(wgc_reopens_after_closing_last_session)
        .join()
        .unwrap();
}
