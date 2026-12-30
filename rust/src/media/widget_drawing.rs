use crate::platform::{self, Canvas};
use serde_json::Value;

pub(super) fn default_big_size(settings: &Value) -> u32 {
    let v = &settings["desktopCoverCluster"];
    let cursor = platform::cursor_position();
    let x = v["x"]
        .as_i64()
        .filter(|n| *n != i32::MIN as i64)
        .map(|n| n as i32)
        .unwrap_or(cursor.0);
    let y = v["y"]
        .as_i64()
        .filter(|n| *n != i32::MIN as i64)
        .map(|n| n as i32)
        .unwrap_or(cursor.1);
    (192.0 * platform::dpi_at((x, y)) as f32 / 96.0).round_ties_even() as u32
}
pub(super) fn standalone_scale(settings: &Value, x: i32, y: i32) -> f32 {
    let width = (32.0 * platform::dpi_at((x, y)) as f32 / 96.0)
        .round_ties_even()
        .max(32.0);
    let percent = settings["musicScalePercent"]
        .as_f64()
        .or_else(|| settings["cursorScalePercent"].as_f64())
        .unwrap_or(70.0)
        .clamp(50.0, 200.0);
    (width / 32.0).clamp(0.85, 4.0) * percent as f32 / 100.0
}
pub(super) fn blank(c: &mut Canvas, start: [u8; 3], end: [u8; 3]) {
    let color = |p: [u8; 3]| 0xff000000 | (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32;
    c.linear_gradient_rect(
        0.0,
        0.0,
        c.width as f32,
        c.height as f32,
        65.0,
        &[color(start), color(end)],
        &[0.0, 1.0],
    );
}

pub(super) fn crop_cover(c: &mut Canvas, art: &Canvas, age: f32, opacity: f32, interpolation: i32) {
    let _ = super::cover_raster::CoverRaster::default().paint(c, art, age, opacity, interpolation);
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_cover_colour_preserves_age_opacity_and_premultiplied_alpha() {
        for a in [128, 255] {
            let rgba = image::RgbaImage::from_pixel(32, 24, image::Rgba([80, 120, 200, a]));
            let art = Canvas::from_rgba(&rgba).unwrap();
            for age in [0.0f32, 0.75, 7.5] {
                for opacity in [0.0f32, 0.3, 1.0] {
                    for interpolation in [6, 7] {
                        let mut target = Canvas::new(20, 20).unwrap();
                        crop_cover(&mut target, &art, age, opacity, interpolation);
                        target.flush();
                        assert!(target
                            .pixels
                            .chunks_exact(4)
                            .all(|p| p[..3].iter().all(|c| *c <= p[3])));
                        let p = &target.pixels[(10 * 20 + 10) * 4..][..4];
                        let s = 1.0 - 0.07 * age;
                        let b = 1.0 - 0.045 * age;
                        let grey = 80.0 * 0.213 + 120.0 * 0.715 + 200.0 * 0.072;
                        let expected = [200.0, 120.0, 80.0]
                            .map(|v| (grey + (v - grey) * s) * b * (a as f32 / 255.0) * opacity);
                        for (channel, expected) in p[..3].iter().zip(expected) {
                            assert!((*channel as f32 - expected).abs() <= 2.0,
                                "age={age} opacity={opacity} alpha={a}: {p:?}, expected colour {expected}");
                        }
                        assert!((p[3] as f32 - a as f32 * opacity).abs() <= 1.0);
                    }
                }
            }
        }
    }
}
pub(super) fn fill_solid_pixels(pixels: &mut [u8], color: u32) {
    let sa = (color >> 24) & 0xff;
    if sa == 0 {
        return;
    }
    let sr = ((color >> 16) & 0xff) * sa;
    let sg = ((color >> 8) & 0xff) * sa;
    let sb = (color & 0xff) * sa;
    if sa == 255 {
        let p = [
            (sb / 255) as u8,
            (sg / 255) as u8,
            (sr / 255) as u8,
            255,
        ];
        for dst in pixels.chunks_exact_mut(4) {
            dst.copy_from_slice(&p);
        }
        return;
    }
    let inv = 255 - sa;
    let src = [
        (sb + 127) / 255,
        (sg + 127) / 255,
        (sr + 127) / 255,
        sa,
    ];
    for dst in pixels.chunks_exact_mut(4) {
        let out_a = src[3] + (dst[3] as u32 * inv + 127) / 255;
        dst[0] = (src[0] + (dst[0] as u32 * inv + 127) / 255).min(out_a) as u8;
        dst[1] = (src[1] + (dst[1] as u32 * inv + 127) / 255).min(out_a) as u8;
        dst[2] = (src[2] + (dst[2] as u32 * inv + 127) / 255).min(out_a) as u8;
        dst[3] = out_a as u8;
    }
}

pub(super) fn clear_shadow_pixels(
    pixels: &mut [u8],
    width: u32,
    height: u32,
    tiles: &[(f32, f32, f32, f32, f32)],
    scale: f32,
    moving: bool,
) {
    pixels.fill(0);
    // Preserve the existing shadow on the settled frame. Large moving cards
    // can use half the mask resolution while the shadow is in motion.
    let step = if moving && scale >= 1.75 { 12 } else { 6 };
    let sw = width as usize / step + 2;
    let sh = height as usize / step + 2;
    let sample = step as f32;
    let mut mask = vec![0i32; sw * sh];
    for &(x, y, side, radius, opacity) in tiles {
        if opacity <= 0.0 {
            continue;
        }
        let shrink = 4.0 * scale;
        let x0 = (x + shrink) / sample;
        let y0 = (y + shrink + 8.0 * scale) / sample;
        let x1 = (x + side - shrink) / sample;
        let y1 = (y + side - shrink + 8.0 * scale) / sample;
        let radius = (radius / sample).max(0.5).min((x1 - x0).min(y1 - y0) / 2.0);
        for yy in y0.floor().max(0.0) as usize..(y1.ceil() as usize).min(sh) {
            for xx in x0.floor().max(0.0) as usize..(x1.ceil() as usize).min(sw) {
                let px = xx as f32 + 0.5;
                let py = yy as f32 + 0.5;
                let dx = (x0 + radius - px).max(px - (x1 - radius)).max(0.0);
                let dy = (y0 + radius - py).max(py - (y1 - radius)).max(0.0);
                let coverage = (radius - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0);
                let alpha = (150.0 * opacity.min(1.0) * coverage) as i32;
                mask[yy * sw + xx] = alpha + mask[yy * sw + xx] * (255 - alpha) / 255;
            }
        }
    }
    let reach = (10.0 * scale / sample).round_ties_even().max(1.0) as usize;
    let mut line = vec![0; sw.max(sh)];
    for _ in 0..3 {
        platform::box_blur_plane(&mut mask, &mut line, sw, sh, reach);
    }
    let columns: Vec<_> = (0..width as usize)
        .map(|x| {
            let p = (x as f32 + 0.5) / sample - 0.5;
            let ix = (p.floor() as i32).clamp(0, sw as i32 - 2) as usize;
            (ix, ((p - ix as f32) * 256.0).clamp(0.0, 256.0) as i32)
        })
        .collect();
    let stride = width as usize * 4;
    // Reuse the two interpolated rows across the entire moving shadow.
    let mut upper = vec![0; columns.len()];
    let mut lower = vec![0; columns.len()];
    let mut previous_iy = None;
    for (i, row) in pixels.chunks_exact_mut(stride).enumerate() {
        let p = (i as f32 + 0.5) / sample - 0.5;
        let iy = (p.floor() as i32).clamp(0, sh as i32 - 2) as usize;
        let wy = ((p - iy as f32) * 256.0).clamp(0.0, 256.0) as i32;
        if previous_iy != Some(iy) {
            for (x, &(ix, wx)) in columns.iter().enumerate() {
                upper[x] = mask[iy * sw + ix] * (256 - wx) + mask[iy * sw + ix + 1] * wx;
                lower[x] =
                    mask[(iy + 1) * sw + ix] * (256 - wx) + mask[(iy + 1) * sw + ix + 1] * wx;
            }
            previous_iy = Some(iy);
        }
        for x in 0..columns.len() {
            row[x * 4 + 3] = ((upper[x] * (256 - wy) + lower[x] * wy) >> 16) as u8;
        }
    }
}

pub(super) fn standalone_placement(v: &Value) -> super::Placement {
    let cursor = platform::cursor_position();
    let work = platform::work_area(cursor);
    let x = v["x"]
        .as_i64()
        .filter(|n| *n != i32::MIN as i64)
        .map(|n| n as i32)
        .unwrap_or((work.left + work.right) / 2);
    let y = v["y"]
        .as_i64()
        .filter(|n| *n != i32::MIN as i64)
        .map(|n| n as i32)
        .unwrap_or((work.top + work.bottom) / 2);
    super::Placement {
        enabled: v["enabled"].as_bool().unwrap_or(false),
        x,
        y,
        size: 1,
        height: 0,
        display_mode: 2,
    }
}

pub(super) fn player_placement(settings: &Value) -> super::Placement {
    let v = &settings["desktopMusicWidget"];
    let x = v["x"]
        .as_i64()
        .filter(|n| *n != i32::MIN as i64)
        .map(|n| n as i32);
    let y = v["y"]
        .as_i64()
        .filter(|n| *n != i32::MIN as i64)
        .map(|n| n as i32);
    let work = platform::work_area((x.unwrap_or(0), y.unwrap_or(0)));
    let mut p = super::Placement::from_value(v, "size", 320, 192, 568);
    p.size = p
        .size
        .min((work.right - work.left).min(work.bottom - work.top).max(1) as u32);
    if let Some(x) = x {
        p.x = x.clamp(work.left, (work.right - p.size as i32).max(work.left));
        p.y = y
            .unwrap_or(0)
            .clamp(work.top, (work.bottom - p.size as i32).max(work.top));
    } else {
        p.x = work.right - p.size as i32 - 24;
        p.y = work.bottom - p.size as i32 - 24;
    }
    p
}
pub(super) fn cluster_placement(
    settings: &Value,
    opening: &[super::layout::Slot],
) -> super::Placement {
    let v = &settings["desktopCoverCluster"];
    let cursor = crate::platform::cursor_position();
    let x = v["x"]
        .as_i64()
        .filter(|n| *n != i32::MIN as i64)
        .map(|n| n as i32);
    let y = v["y"]
        .as_i64()
        .filter(|n| *n != i32::MIN as i64)
        .map(|n| n as i32);
    let work = platform::work_area((x.unwrap_or(cursor.0), y.unwrap_or(cursor.1)));
    let mut p = super::Placement::from_value(v, "bigSize", default_big_size(settings), 128, 568);
    let e = super::layout::extent(opening);
    let scale = p.size as f32 / 192.0;
    if x.is_none() || y.is_none() {
        p.x = work.right - (e.2 as f32 * scale).round() as i32 - 24;
        p.y = work.bottom - (e.3 as f32 * scale).round() as i32 - 24;
    }
    p
}
pub(super) fn grab_core(pixels: &mut [u8], width: u32, height: u32, x: i32, y: i32, radius: f32) {
    if radius < 1.0 {
        return;
    }
    for yy in (y - (radius.ceil() as i32)).max(0)..(y + radius.ceil() as i32).min(height as i32) {
        for xx in (x - radius.ceil() as i32).max(0)..(x + radius.ceil() as i32).min(width as i32) {
            if (xx as f32 + 0.5 - x as f32).powi(2) + (yy as f32 + 0.5 - y as f32).powi(2)
                <= radius * radius
            {
                let at = ((yy as u32 * width + xx as u32) * 4 + 3) as usize;
                if pixels[at] == 0 {
                    pixels[at] = 1;
                }
            }
        }
    }
}

pub(super) fn draw_wave(c: &mut crate::frontend::Canvas, points: &[(f32, f32)], right: f32) {
    if points.len() < 2 || right <= 0.0 {
        return;
    }
    let mut path = vec![0.0, points[0].0, points[0].1];
    for i in 0..points.len() - 1 {
        let p0 = points[i.saturating_sub(1)];
        let p1 = points[i];
        let p2 = points[i + 1];
        let p3 = points[(i + 2).min(points.len() - 1)];
        path.extend([
            2.0,
            p1.0 + (p2.0 - p0.0) / 6.0,
            p1.1 + (p2.1 - p0.1) / 6.0,
            p2.0 - (p3.0 - p1.0) / 6.0,
            p2.1 - (p3.1 - p1.1) / 6.0,
            p2.0,
            p2.1,
        ]);
    }
    c.clip_rect(0.0, 90.0, right, 110.0);
    if right >= 320.0 {
        c.path(&path, 0.0, 0.0, 1.0, 0x46ffffff, Some(4.0));
        c.path(&path, 0.0, 0.0, 1.0, 0xffffffff, Some(1.6));
    } else {
        let fade = 24.0f32.min(right / 2.0);
        for i in 0..points.len() - 1 {
            let start = 3 + i * 7;
            let mut part = vec![0.0, points[i].0, points[i].1];
            part.extend(&path[start..start + 7]);
            let amount = ((right - (points[i].0 + points[i + 1].0) / 2.0) / fade).clamp(0.0, 1.0);
            c.path(
                &part,
                0.0,
                0.0,
                1.0,
                ((70.0 * amount) as u32) << 24 | 0xffffff,
                Some(4.0),
            );
            c.path(
                &part,
                0.0,
                0.0,
                1.0,
                ((255.0 * amount) as u32) << 24 | 0xffffff,
                Some(1.6),
            );
        }
    }
    c.reset_clip();
}
