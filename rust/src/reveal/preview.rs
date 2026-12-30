//! Deterministic synthetic scenes for reviewing the migrated native opening renderers.
use super::{
    glass_painter::GlassPainter, openings, pixel_lens::PixelLens, Point, Rect, RevealFrame,
};
use crate::platform::Canvas;
use serde_json::{json, Value};
use std::{path::Path, time::Instant};
pub fn write_opening_previews(directory: &Path) -> Result<Value, String> {
    std::fs::create_dir_all(directory).map_err(|e| e.to_string())?;
    let (w, h) = (960, 700);
    let point = Point { x: 480, y: 350 };
    let radius = 160;
    let bounds = Rect {
        left: 0,
        top: 0,
        right: w as i32,
        bottom: h as i32,
    };
    let mut desktop = Canvas::new(w, h)?;
    for y in 0..h {
        let t = y as f64 / h as f64;
        let color = 0xff000000
            | (((31.0 + 21.0 * t) as u32) << 16)
            | (((93.0 + 29.0 * t) as u32) << 8)
            | (119.0 + 19.0 * t) as u32;
        desktop.fill_rect(0.0, y as f32, w as f32, 1.0, color);
    }
    for (i, label) in ["工作文件", "音乐", "照片", "应用程序", "回收站"]
        .iter()
        .enumerate()
    {
        let y = 70.0 + i as f32 * 116.0;
        desktop.fill_rect(420.0, y, 52.0, 47.0, 0xffe6ce8d);
        desktop.text(478.0, y, 180.0, 48.0, label, 16.0, 0xfffafafa, false);
    }
    desktop.flush();
    let mut foreground = Canvas::new(w, h)?;
    foreground.clear(0xfff6f4ef);
    foreground.fill_rect(0.0, 0.0, w as f32, 48.0, 0xffe8e3d7);
    foreground.text(
        28.0,
        12.0,
        660.0,
        30.0,
        concat!(
            "InterestingMouse ",
            env!("CARGO_PKG_VERSION"),
            " · 桌面透视"
        ),
        16.0,
        0xff55524b,
        false,
    );
    foreground.text(65.0, 112.0, 620.0, 40.0, "桌面透视", 30.0, 0xff343630, true);
    for y in [190.0, 238.0, 286.0, 334.0, 382.0, 430.0, 478.0, 526.0] {
        foreground.fill_rect(65.0, y, 780.0, 2.0, 0xffe4e0d7);
    }
    foreground.text(
        65.0,
        602.0,
        820.0,
        38.0,
        "合成场景用于检查原生模型；尚不代表与旧版实机逐帧视觉验收。",
        14.0,
        0xff77736b,
        false,
    );
    foreground.flush();
    let mut report = serde_json::Map::new();
    for (name, label) in [
        ("ring", "圆环"),
        ("soft-blob", "柔性气泡"),
        ("glass", "玻璃碎裂"),
        ("pixel-lens", "像素透镜"),
    ] {
        let started = Instant::now();
        let mut f = RevealFrame {
            width: w,
            height: h,
            pixels: desktop.pixels.clone(),
            x: 0,
            y: 0,
            active_bounds: None,
        };
        match name {
            "ring" => openings::circular(&mut f, radius, 1.0),
            "soft-blob" => {
                let mut b = openings::SoftBlob::default();
                b.update((430, 350).into(), radius, 0.0, true);
                for n in 1..=30 {
                    b.update((430 + n * 2, 350).into(), radius, n as f64 * 16.67, true);
                }
                b.apply(&mut f, 1.0, true);
            }
            "glass" => {
                let mut g = openings::Glass::new(point, radius, 0.0, 12345, Some(bounds));
                let mut p = GlassPainter::from_surface(bounds, foreground.pixels.clone());
                for n in 1..=24 {
                    g.update(point, radius, n as f64 * 16.67, 16.67);
                }
                g.apply(&mut f, 400.08);
                p.draw(&mut f, &g, 400.08);
                g.draw_dust(&mut f, 400.08);
                g.draw_flash(&mut f, 400.08);
            }
            "pixel-lens" => {
                let start = Point {
                    x: point.x - 84,
                    y: point.y + 36,
                };
                let mut lens = PixelLens::new(start, radius, 0.0, 12345);
                for n in 1..=42 {
                    let t = (n as f64 / 42.0).min(1.0);
                    let p = Point {
                        x: (start.x as f64 + (point.x - start.x) as f64 * t).round() as i32,
                        y: (start.y as f64 + (point.y - start.y) as f64 * t).round() as i32,
                    };
                    lens.update(p, radius, n as f64 * 16.67, 16.67, true);
                }
                lens.apply(&mut f);
            }
            _ => {}
        }
        let mut output = Canvas::new(w, h)?;
        output.pixels.copy_from_slice(&foreground.pixels);
        for (dst, src) in output
            .pixels
            .chunks_exact_mut(4)
            .zip(f.pixels.chunks_exact(4))
        {
            let a = src[3] as u32;
            for c in 0..4 {
                dst[c] = (src[c] as u32 + (dst[c] as u32 * (255 - a) + 127) / 255).min(255) as u8;
            }
        }
        output.text(680.0, 62.0, 230.0, 42.0, label, 24.0, 0xff494d47, true);
        let path = directory.join(format!("opening-{name}.png"));
        output.save_png(&path)?;
        report.insert(
            name.to_string(),
            json!({"path":path,"milliseconds":started.elapsed().as_millis()}),
        );
    }
    Ok(Value::Object(report))
}
