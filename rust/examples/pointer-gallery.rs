//! Offscreen contact sheet; never creates a native window or owns a cursor.
use image::{Rgba, RgbaImage};
use interestingmouse_rs::pointer::{CursorKind, PointerEngine};
use serde_json::json;
use std::path::PathBuf;
fn main() -> Result<(), String> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let destination = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("artifacts/pointer-gallery.png"));
    let mut engine = PointerEngine::new(&root.join("assets"))?;
    const CELL: u32 = 120;
    let mut sheet = RgbaImage::from_pixel(CELL * 8, CELL * 16, Rgba([225, 228, 233, 255]));
    for (t, theme) in ["Standard", "Black", "CartoonHand", "Astra"]
        .iter()
        .enumerate()
    {
        for index in 1..33 {
            let frame = engine.preview(
                &json!({"CursorTheme":theme,"CursorScalePercent":100}),
                CursorKind::from_index(index).unwrap(),
                96,
            )?;
            let col = ((index - 1) % 8) as u32;
            let row = ((index - 1) / 8 + t * 4) as u32;
            let ox = col as i32 * CELL as i32 + CELL as i32 / 2 - frame.hotspot_x;
            let oy = row as i32 * CELL as i32 + CELL as i32 / 3 - frame.hotspot_y;
            for y in 0..frame.height {
                for x in 0..frame.width {
                    let dx = ox + x as i32;
                    let dy = oy + y as i32;
                    if dx < 0 || dy < 0 || dx >= sheet.width() as i32 || dy >= sheet.height() as i32
                    {
                        continue;
                    }
                    let p = &frame.pixels[((y * frame.width + x) * 4) as usize..][..4];
                    let a = p[3] as f32 / 255.0;
                    let bg = sheet.get_pixel(dx as u32, dy as u32).0;
                    sheet.put_pixel(
                        dx as u32,
                        dy as u32,
                        Rgba([
                            (p[2] as f32 + bg[0] as f32 * (1.0 - a)).round() as u8,
                            (p[1] as f32 + bg[1] as f32 * (1.0 - a)).round() as u8,
                            (p[0] as f32 + bg[2] as f32 * (1.0 - a)).round() as u8,
                            255,
                        ]),
                    );
                }
            }
            let hx = col * CELL + CELL / 2;
            let hy = row * CELL + CELL / 3;
            // Red marker is a diagnostic of the genuine click point.
            sheet.put_pixel(hx, hy, Rgba([232, 50, 57, 255]));
        }
    }
    if let Some(parent) = destination.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?
    }
    sheet.save(&destination).map_err(|e| e.to_string())?;
    println!("{}", destination.display());
    Ok(())
}
