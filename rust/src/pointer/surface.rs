use super::PointerFrame;
use crate::platform::LayeredWindow;

/// Keep the hotspot in sprite coordinates. No motion margin, no simultaneous
/// translation of the window and counter-translation of the sprite inside it.
pub(super) fn present(
    window: &mut LayeredWindow,
    frame: &PointerFrame,
    point: (i32, i32),
    redraw: bool,
) -> Result<(), String> {
    let x = point.0 - frame.hotspot_x;
    let y = point.1 - frame.hotspot_y;
    if redraw || !window.visible {
        // Submit the new image and its destination together. Never move the
        // old image first when the pointer is turning or changing shape.
        window.present(&frame.pixels, frame.width, frame.height, x, y, 255)?;
    } else if (window.x, window.y) != (x, y) {
        window.move_to(x, y);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{FrameDamage, GetWindowRect, Rect};

    #[test]
    fn swipes_move_the_window_without_ever_rebasing_its_hotspot() {
        let _dpi = crate::reveal::native::DpiContext::physical();
        let mut window = LayeredWindow::new("InterestingMouse.Test.Sprite", true).unwrap();
        let mut positions = vec![0, 60, 190, 339, 510, 745, 550, 245, 110, 0];
        for hz in [60, 160, 240] {
            for speed in [30, 125, 480, 1200, 2400, 16000] {
                let step = (speed / hz).max(1);
                positions.extend([-2 * step, -step, 0, step, 2 * step, step, 0, -step, -step]);
            }
        }
        for (width, height, hx, hy) in [
            (135, 135, 67, 67),
            (119, 119, 59, 59),
            (21, 32, 0, 0),
            (740, 90, 739, 8),
        ] {
            let mut frame = PointerFrame {
                width,
                height,
                hotspot_x: hx,
                hotspot_y: hy,
                pixels: vec![0; (width * height * 4) as usize],
            };
            let marker = (hy as usize * width as usize + hx as usize) * 4;
            for (i, &dx) in positions.iter().enumerate() {
                let point = (-24000 + dx, -24500 - dx / 3);
                let redraw = i % 3 == 0;
                if redraw {
                    frame.pixels[marker..marker + 4].copy_from_slice(&[0, i as u8, 128, 255]);
                }
                if i == 7 {
                    window.hide();
                }
                present(&mut window, &frame, point, redraw).unwrap();
                assert!(window.visible);
                let mut rect = Rect::default();
                assert_ne!(unsafe { GetWindowRect(window.hwnd, &mut rect) }, 0);
                assert_eq!((rect.left + hx, rect.top + hy), point);
                assert_eq!((rect.width() as u32, rect.height() as u32), (width, height));
                window
                    .paint_retained(
                        width,
                        height,
                        window.x,
                        window.y,
                        255,
                        |pixels, recreated| {
                            assert!(!recreated);
                            assert!(pixels == frame.pixels);
                            Ok(FrameDamage::Unchanged)
                        },
                    )
                    .unwrap();
            }
        }
    }
}
