//! Open portal with a directly rasterized rim and small antialiased sparks.
use super::{Settings, Snapshot};
use crate::platform::Canvas;
use std::f64::consts::TAU;

fn smooth(start: f64, end: f64, value: f64) -> f64 {
    super::super::models::smooth((value - start) / (end - start).max(0.0001))
}
fn color(alpha: f64, rgb: u32) -> u32 {
    (alpha.clamp(0.0, 255.0).round_ties_even() as u32) << 24 | rgb
}
fn count(n: i32, amount: f64) -> usize {
    ((n as f64 * amount / 100.0).round_ties_even() as usize).max(1)
}
fn noise(i: usize, salt: u32) -> f64 {
    noise_cycle(i, 0, salt)
}
fn noise_cycle(i: usize, generation: i32, salt: u32) -> f64 {
    let mut v = (i as u32).wrapping_mul(0x9e3779b9)
        ^ (generation as u32).wrapping_mul(0xc2b2ae35)
        ^ salt.wrapping_mul(0x85ebca6b);
    v ^= v >> 16;
    v = v.wrapping_mul(0x7feb352d);
    v ^= v >> 15;
    v = v.wrapping_mul(0x846ca68b);
    v ^= v >> 16;
    ((v & 0xffffff) as f32 / 16777215.0) as f64
}
fn fraction(x: f64) -> f64 {
    if !x.is_finite() {
        return 0.0;
    }
    let x = x as f32;
    (x - x.floor()) as f64
}
fn arc(c: &mut Canvas, h: f32, r: f64, start: f64, sweep: f64, alpha: f64, rgb: u32, width: f64) {
    if alpha < 0.5 {
        return;
    }
    c.arc(
        h - r as f32,
        h - r as f32,
        (r * 2.0) as f32,
        (r * 2.0) as f32,
        start as f32,
        sweep as f32,
        color(alpha, rgb),
        width as f32,
    )
}
fn line(c: &mut Canvas, h: f32, a: (f64, f64), b: (f64, f64), alpha: f64, rgb: u32, width: f64) {
    if alpha < 0.5 {
        return;
    }
    c.line(
        h + a.0 as f32,
        h + a.1 as f32,
        h + b.0 as f32,
        h + b.1 as f32,
        color(alpha, rgb),
        width as f32,
    )
}
fn dot(c: &mut Canvas, h: f32, x: f64, y: f64, size: f64, alpha: f64, rgb: u32) {
    if alpha < 0.5 {
        return;
    }
    c.ellipse(
        h + (x - size / 2.0) as f32,
        h + (y - size / 2.0) as f32,
        size as f32,
        size as f32,
        color(alpha, rgb),
        None,
    )
}

#[inline(always)]
pub(in crate::pointer) fn blend(pixels: &mut [u8], idx: usize, rgb: u32, sa: u32) {
    if sa == 0 {
        return;
    }
    let (b, g, r) = (rgb & 0xff, (rgb >> 8) & 0xff, (rgb >> 16) & 0xff);
    let inv = 255 - sa.min(255);
    let out_a = (sa + (pixels[idx + 3] as u32 * inv + 127) / 255).min(255);
    for (k, v) in [b, g, r].into_iter().enumerate() {
        let s = ((v * sa + 127) / 255).min(sa);
        pixels[idx + k] = (s + (pixels[idx + k] as u32 * inv + 127) / 255).min(out_a) as u8;
    }
    pixels[idx + 3] = out_a as u8;
}

/// Full circle stroke centred in the canvas. Interior pixels are solid; edge
/// pixels use the same 8 x 4 subsample grid as GDI+ `SmoothingModeAntiAlias`.
fn ring_stroke(c: &mut Canvas, h: f32, r: f64, alpha: f64, rgb: u32, width: f64) {
    let alpha = alpha.clamp(0.0, 255.0).round_ties_even() as f32;
    if alpha < 0.5 || r <= 0.2 || width <= 0.02 {
        return;
    }
    let (w, ht) = (c.width as i32, c.height as i32);
    let pixels = &mut c.pixels;
    let r = r as f32;
    let hw = width as f32 * 0.5;
    let r_out = r + hw + 1.0;
    let r_in = (r - hw - 1.0).max(0.0);
    let (out_sq, in_sq) = (r_out * r_out, r_in * r_in);
    let dist = |x: f32, y: f32| ((x - h).hypot(y - h) - r).abs();
    for py in ((h - r_out).floor() as i32).max(0)..((h + r_out).ceil() as i32).min(ht) {
        let dy = py as f32 + 0.5 - h;
        let dy2 = dy * dy;
        if dy2 >= out_sq {
            continue;
        }
        let xo = (out_sq - dy2).sqrt();
        let (ol, or) = (((h - xo).floor() as i32).max(0), ((h + xo).ceil() as i32).min(w));
        let (il, ir) = if dy2 < in_sq {
            let xi = (in_sq - dy2).sqrt();
            (
                ((h - xi).ceil() as i32).clamp(ol, or),
                ((h + xi).floor() as i32).clamp(ol, or),
            )
        } else {
            (or, or)
        };
        for px in (ol..il).chain(ir..or) {
            let d = dist(px as f32 + 0.5, py as f32 + 0.5);
            let hits = if d <= hw - 0.6 {
                32
            } else if d >= hw + 0.6 {
                continue;
            } else {
                let mut n = 0;
                for j in 0..4 {
                    let y = py as f32 + (j as f32 + 0.5) * 0.25;
                    for i in 0..8 {
                        n += (dist(px as f32 + (i as f32 + 0.5) * 0.125, y) <= hw) as u32;
                    }
                }
                n
            };
            let idx = (py as usize * w as usize + px as usize) * 4;
            blend(pixels, idx, rgb, (alpha * hits as f32 / 32.0 + 0.5) as u32);
        }
    }
}

fn reveal(p: Snapshot, s: &Settings) -> f64 {
    if p.ring < 0.999 {
        return 0.0;
    }
    let r = if p.reveal == f64::INFINITY {
        1.0
    } else {
        smooth(0.0, s.fade_in, p.reveal)
    };
    r * r
}
fn fade(age: f64, s: &Settings) -> f64 {
    let age = age.clamp(0.0, 1.0);
    let first = if s.fade_in_percent <= 0.0 {
        1.0
    } else {
        smooth(0.0, s.fade_in_percent, age)
    };
    first * (1.0 - smooth(s.fade_out_percent, 1.0, age))
}
pub(in crate::pointer) fn motion(age: f64) -> f64 {
    1.0 - (1.0 - age.clamp(0.0, 1.0)).powf(1.35)
}

/// `c` must be cleared by the caller. Direct pixel writes are bracketed by
/// flushes so they order correctly with GDI+ drawing into the same buffer.
pub fn draw(c: &mut Canvas, h: f32, p: Snapshot, s: &Settings) {
    c.flush();
    formation(c, h, p, s);
    ring(c, h, p, s);
    sparks(c, h, p, s);
    tip(c, h, p, s);
    c.flush();
}
fn ring(c: &mut Canvas, h: f32, p: Snapshot, s: &Settings) {
    let r = reveal(p, s);
    if r <= 0.001 {
        return;
    }
    let direction = p.direction as f64;
    let start = p.arc_start.to_degrees();
    let pulse = 0.90 + 0.10 * (p.time * 10.0).sin();
    let opacity = p.opacity * pulse * r * s.ring_brightness;
    c.flush();
    for (alpha, rgb, width) in [
        (66.0, 0xff4f04, 15.0),
        (205.0, 0xff890d, 5.2),
        (238.0, 0xffe285, 1.45),
    ] {
        ring_stroke(c, h, p.radius, alpha * opacity, rgb, width * s.thickness)
    }
    for i in 0..count(34, s.ring_amount) {
        let position = noise(i, 11) * 360.0;
        let length = (2.5 + noise(i, 29) * 9.5).min((360.0 - position).max(0.0));
        if length <= 0.1 {
            continue;
        }
        let radius = p.radius + (noise(i, 47) - 0.5) * 7.0;
        let alpha = (95.0 + noise(i, 71) * 125.0) * opacity * s.spark_brightness;
        arc(
            c,
            h,
            radius,
            start + position * direction,
            length * direction,
            alpha,
            0xffb72d,
            (0.8 + noise(i, 83) * 1.4) * s.thickness,
        );
    }
}
fn formation(c: &mut Canvas, h: f32, p: Snapshot, s: &Settings) {
    if p.circle <= 0.001 || p.spark <= 0.001 {
        return;
    }
    let progress = p.circle.clamp(0.0, 1.0);
    let density = smooth(0.0, 0.70, progress);
    let r = reveal(p, s);
    let energy = p.spark.sqrt()
        * p.opacity
        * s.spark_brightness
        * (0.24 + density * 0.76)
        * (1.0 - r * 0.25);
    let full = count(9 + (density * 15.0).round_ties_even() as i32, s.ring_amount);
    let particles = ((full as f64 * progress.sqrt()).round_ties_even() as usize).max(1);
    let available = 360.0 * progress;
    let start = p.arc_start.to_degrees();
    let direction = p.direction as f64;
    for i in 0..particles {
        let phase = fraction(i as f64 * 0.61803398875 + noise(i, 307) * 0.16);
        let length = (1.2 + noise(i, 311) * 3.8).min(available);
        if length <= 0.1 {
            continue;
        }
        let maximum = (available - length).max(0.0);
        let drift = (p.time * (2.6 + noise(i, 311) * 2.2) + noise(i, 313) * 12.0).sin()
            * (2.4 * s.motion).min(available * 0.025);
        let fragment = (phase * maximum + drift).clamp(0.0, maximum);
        let flicker = 0.46
            + 0.54
                * (p.time * (8.0 + noise(i, 317) * 9.0) + noise(i, 319) * 19.0)
                    .sin()
                    .abs();
        let jitter =
            (noise(i, 331) - 0.5) * (7.0 - density * 2.0) + (p.time * 5.0 + i as f64).sin() * 1.2;
        let radius = p.radius + jitter;
        let alpha = energy * flicker * (0.64 + noise(i, 337) * 0.36);
        arc(
            c,
            h,
            radius,
            start + fragment * direction,
            length * direction,
            118.0 * alpha,
            0xff5003,
            2.4 + noise(i, 349) * 1.8,
        );
        arc(
            c,
            h,
            radius,
            start + fragment * direction,
            length * direction,
            242.0 * alpha,
            0xffdc70,
            0.85 + noise(i, 353) * 0.75,
        );
        if noise(i, 359) < 0.28 {
            let a = (start + (fragment + length * 0.72) * direction).to_radians();
            dot(
                c,
                h,
                a.cos() * radius,
                a.sin() * radius,
                0.7 + noise(i, 367) * 1.5,
                225.0 * alpha,
                0xffb835,
            );
        }
    }
}
fn sparks(c: &mut Canvas, h: f32, p: Snapshot, s: &Settings) {
    let progress = p.circle.clamp(0.0, 1.0);
    if progress <= 0.001 {
        return;
    }
    let energy = (p.spark.sqrt() * (0.64 + p.ring * 0.52)).clamp(0.0, 1.0);
    if energy <= 0.001 {
        return;
    }
    let particles = count(
        5 + (p.spark * 22.0 + p.ring * 55.0).round_ties_even() as i32,
        s.flying_amount,
    );
    let direction = p.direction as f64;
    for i in 0..particles {
        let lifetime = 0.34 + noise(i, 101) * 0.56;
        let life = (lifetime * s.flying_life).max(0.001);
        let age = fraction(p.time / life + noise(i, 127) * 7.0);
        let fade = fade(age, s);
        let angle = p.arc_start + direction * noise(i, 197) * TAU * progress;
        let radial = (angle.cos(), angle.sin());
        let tangent = (-radial.1 * direction, radial.0 * direction);
        let radius = p.radius + (noise(i, 211) - 0.5) * 8.0;
        let start = (radial.0 * radius, radial.1 * radius);
        let mut radial_speed = (13.0 + noise(i, 223) * 43.0) * s.motion;
        if noise(i, 239) < 0.18 {
            radial_speed *= -0.38
        }
        let tangent_speed = (20.0 + noise(i, 251) * 67.0) * s.motion;
        let velocity = (
            radial.0 * radial_speed + tangent.0 * tangent_speed,
            radial.1 * radial_speed + tangent.1 * tangent_speed,
        );
        let seconds = lifetime * motion(age);
        let position = (
            start.0 + velocity.0 * seconds,
            start.1 + velocity.1 * seconds + 24.0 * s.motion * seconds * seconds,
        );
        let speed = velocity.0.hypot(velocity.1).max(1.0);
        let streak = (2.8 + noise(i, 263) * 11.0) * fade.sqrt() * s.motion;
        let tail = (
            position.0 - velocity.0 / speed * streak,
            position.1 - velocity.1 / speed * streak,
        );
        let alpha = p.opacity * energy * fade * s.spark_brightness * (0.62 + noise(i, 277) * 0.38);
        line(c, h, tail, position, 126.0 * alpha, 0xff5b04, 3.7);
        line(c, h, tail, position, 245.0 * alpha, 0xffe07e, 1.05);
        dot(
            c,
            h,
            position.0,
            position.1,
            0.8 + noise(i, 293) * 1.8,
            230.0 * alpha,
            0xffbe47,
        );
    }
}
fn tip(c: &mut Canvas, h: f32, p: Snapshot, s: &Settings) {
    if p.spark <= 0.001 || p.direction == 0 {
        return;
    }
    let r = reveal(p, s);
    let energy = p.spark.sqrt() * p.opacity * (1.0 - smooth(0.12, 0.88, r)) * s.spark_brightness;
    if energy <= 0.001 {
        return;
    }
    let direction = p.direction as f64;
    let span = s.tip_arc * (0.74 + p.spark.sqrt() * 0.26);
    let start = p.current_angle.to_degrees() - span * direction;
    let sweep = span * direction;
    let pulse = 0.84 + 0.16 * (p.time * 15.0).sin();
    for layer in 0..3 {
        let radius = p.radius + (layer as f64 - 1.0) * 2.3;
        let alpha = energy * pulse * (1.0 - layer as f64 * 0.18);
        arc(
            c,
            h,
            radius,
            start,
            sweep,
            if layer == 1 { 238.0 } else { 116.0 } * alpha,
            if layer == 1 { 0xffde80 } else { 0xff6605 },
            if layer == 1 {
                1.35
            } else {
                3.2 + layer as f64 * 0.65
            },
        );
    }
    for i in 0..count(
        10 + (p.spark * 16.0).round_ties_even() as i32,
        s.flying_amount,
    ) {
        let lifetime = 0.22 + noise(i, 401) * 0.34;
        let life = (lifetime * s.tip_life).max(0.001);
        let cycles = (p.time / life) as f32 as f64 + noise(i, 409) * 6.0;
        let generation = cycles.floor() as i32;
        let age = fraction(cycles);
        let fade = fade(age, s);
        let e = emission(i, generation);
        let angle = (start + sweep * e[0]).to_radians();
        let radial = (angle.cos(), angle.sin());
        let tangent = (angle.sin() * direction, -angle.cos() * direction);
        let radius = p.radius + e[1];
        let spawn = (radial.0 * radius, radial.1 * radius);
        let velocity = (
            radial.0 * e[2] * s.motion + tangent.0 * e[3] * s.motion,
            radial.1 * e[2] * s.motion + tangent.1 * e[3] * s.motion,
        );
        let seconds = lifetime * motion(age);
        let position = (
            spawn.0 + velocity.0 * seconds,
            spawn.1 + velocity.1 * seconds + e[4] * s.motion * seconds * seconds,
        );
        let speed = velocity.0.hypot(velocity.1).max(1.0);
        let streak = e[5] * fade.sqrt() * s.motion;
        let tail = (
            position.0 - velocity.0 / speed * streak,
            position.1 - velocity.1 / speed * streak,
        );
        let alpha = energy * fade * e[6];
        line(c, h, tail, position, 132.0 * alpha, 0xff5303, 3.5);
        line(c, h, tail, position, 248.0 * alpha, 0xffe591, 0.95);
        dot(c, h, position.0, position.1, e[7], 235.0 * alpha, 0xffbc37);
    }
}
pub(in crate::pointer) fn emission(i: usize, generation: i32) -> [f64; 8] {
    [
        0.35 + noise_cycle(i, generation, 419).powf(0.72) * 0.65,
        (noise_cycle(i, generation, 421) - 0.5) * 10.0,
        (noise_cycle(i, generation, 431) - 0.22) * 72.0,
        26.0 + noise_cycle(i, generation, 439) * 80.0,
        12.0 + noise_cycle(i, generation, 441) * 16.0,
        2.2 + noise_cycle(i, generation, 443) * 8.5,
        0.58 + noise_cycle(i, generation, 449) * 0.42,
        0.75 + noise_cycle(i, generation, 457) * 1.65,
    ]
}
