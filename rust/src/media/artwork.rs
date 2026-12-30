//! Lanczos-3 and three back-projection passes, with the original neighbourhood deringing.
use super::Artwork;
fn kernel(source: usize, size: usize, lanczos: bool) -> (Vec<i32>, Vec<f32>, usize) {
    let scale = size as f64 / source as f64;
    let reach = if lanczos { 3.0 } else { 1.0 };
    let spread = if scale < 1.0 { reach / scale } else { reach };
    let squeeze = scale.min(1.0);
    let taps = (spread * 2.0).ceil() as usize + 1;
    let mut starts = vec![0; size];
    let mut weights = vec![0.0; size * taps];
    for i in 0..size {
        let centre = (i as f64 + 0.5) / scale - 0.5;
        let start = (centre - spread).ceil() as i32;
        starts[i] = start;
        let mut sum = 0.0;
        for tap in 0..taps {
            let x = ((start + tap as i32) as f64 - centre) * squeeze;
            let a = x.abs();
            let weight = if !lanczos {
                (1.0 - a).max(0.0)
            } else if a < 1e-6 {
                1.0
            } else if a >= 3.0 {
                0.0
            } else {
                let pi = std::f64::consts::PI * a;
                3.0 * pi.sin() * (pi / 3.0).sin() / (pi * pi)
            };
            weights[i * taps + tap] = weight as f32;
            sum += weight;
        }
        if sum != 0.0 {
            for tap in 0..taps {
                weights[i * taps + tap] = (weights[i * taps + tap] as f64 / sum) as f32;
            }
        }
    }
    (starts, weights, taps)
}
fn resample(
    source: &[f32],
    sw: usize,
    sh: usize,
    w: usize,
    h: usize,
    out: &mut [f32],
    horizontal: &mut [f32],
    lanczos: bool,
) {
    let (starts, weights, taps) = kernel(sw, w, lanczos);
    for y in 0..sh {
        for x in 0..w {
            let mut channels = [0f32; 4];
            for tap in 0..taps {
                let weight = weights[x * taps + tap];
                if weight == 0.0 {
                    continue;
                }
                let index =
                    (y * sw + (starts[x] + tap as i32).clamp(0, sw as i32 - 1) as usize) * 4;
                for c in 0..4 {
                    channels[c] += source[index + c] * weight;
                }
            }
            horizontal[(y * w + x) * 4..(y * w + x) * 4 + 4].copy_from_slice(&channels);
        }
    }
    let (starts, weights, taps) = kernel(sh, h, lanczos);
    for y in 0..h {
        for x in 0..w {
            let mut channels = [0f32; 4];
            for tap in 0..taps {
                let weight = weights[y * taps + tap];
                if weight == 0.0 {
                    continue;
                }
                let index = ((starts[y] + tap as i32).clamp(0, sh as i32 - 1) as usize * w + x) * 4;
                for c in 0..4 {
                    channels[c] += horizontal[index + c] * weight;
                }
            }
            out[(y * w + x) * 4..(y * w + x) * 4 + 4].copy_from_slice(&channels);
        }
    }
}
pub fn enhance(art: &Artwork) -> Option<Artwork> {
    let longest = art.width.max(art.height);
    if longest == 0 || longest >= 500 {
        return None;
    }
    let scale = 568u32.div_ceil(longest).clamp(1, (1024 / longest).max(1));
    if scale < 2 {
        return None;
    }
    let (sw, sh) = (art.width as usize, art.height as usize);
    let (w, h) = (sw * scale as usize, sh * scale as usize);
    let original: Vec<f32> = art.rgba.iter().map(|b| *b as f32).collect();
    let mut shrunk = vec![0.0; sw * sh * 4];
    let mut estimate = vec![0.0; w * h * 4];
    let mut correction = vec![0.0; w * h * 4];
    let mut across = vec![0.0; (w * sh).max(sw * h) * 4];
    resample(&original, sw, sh, w, h, &mut estimate, &mut across, true);
    for _ in 0..3 {
        resample(&estimate, w, h, sw, sh, &mut shrunk, &mut across, true);
        for i in 0..shrunk.len() {
            shrunk[i] = original[i] - shrunk[i];
        }
        resample(&shrunk, sw, sh, w, h, &mut correction, &mut across, true);
        for i in 0..estimate.len() {
            estimate[i] += correction[i] * 0.9;
        }
    }
    resample(&original, sw, sh, w, h, &mut correction, &mut across, false);
    for y in 0..h {
        for x in 0..w {
            for c in 0..3 {
                let (mut low, mut high) = (f32::MAX, f32::MIN);
                for ny in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                    for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                        let value = correction[(ny * w + nx) * 4 + c];
                        low = low.min(value);
                        high = high.max(value);
                    }
                }
                let index = (y * w + x) * 4 + c;
                estimate[index] = estimate[index].clamp(low, high);
            }
        }
    }
    Some(Artwork {
        width: w as u32,
        height: h as u32,
        rgba: estimate
            .into_iter()
            .map(|v| (v + 0.5).clamp(0.0, 255.0) as u8)
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn constant_image_does_not_create_edges() {
        let art = Artwork {
            width: 8,
            height: 8,
            rgba: [20u8, 50, 80, 255].repeat(64),
        };
        let out = enhance(&art).unwrap();
        assert!(out.rgba.chunks_exact(4).all(|p| p == [20, 50, 80, 255]));
    }
}
