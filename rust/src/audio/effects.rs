//! Native audio-response rendering. Ring field and colour profile follow the existing effect.
use super::AudioSnapshot;
use crate::platform::Canvas;
use serde_json::Value;
use std::cell::RefCell;
#[derive(Clone, Copy)]
struct Ring {
    index: u64,
    age: f64,
    level: f32,
    low: f32,
    high: f32,
}
pub struct EffectRenderer {
    rings: Vec<Ring>,
    next: u64,
    since_emit: f64,
    last_time: f64,
    excursion: [f32; 18],
    chladni_model: super::chladni::Chladni,
    burst_model: super::burst::Burst,
    disc_model: super::disc::Disc,
    last_pulse_revision: Option<u64>,
    bands_quiet: bool,
}
impl Default for EffectRenderer {
    fn default() -> Self {
        Self {
            rings: vec![],
            next: 0,
            since_emit: 99.0,
            last_time: 0.0,
            excursion: [0.0; 18],
            chladni_model: Default::default(),
            burst_model: Default::default(),
            disc_model: Default::default(),
            last_pulse_revision: None,
            bands_quiet: true,
        }
    }
}
thread_local! {static EFFECT:RefCell<EffectRenderer>=RefCell::new(EffectRenderer::default());}
pub fn advance_effects(audio: &AudioSnapshot, time: f64) {
    EFFECT.with(|r| r.borrow_mut().advance(audio, time));
}
pub fn reset_effects() {
    EFFECT.with(|r| r.borrow_mut().reset());
}
/// Shape-only source predicate; callers separately require Active, Presence>=1 and exclude Astra Contour.
pub fn is_still(effect: u32) -> bool {
    EFFECT.with(|r| r.borrow().is_still(effect))
}
pub fn render_effect_presence(
    audio: &AudioSnapshot,
    effect: u32,
    looks: &Value,
    scale: f32,
    shape: f32,
    time: f64,
) -> Result<Canvas, String> {
    EFFECT.with(|renderer| {
        renderer
            .borrow_mut()
            .render_presence(audio, effect, looks, scale, shape, time)
    })
}
pub fn effect_reach(effect: u32) -> f32 {
    match effect {
        0 => 44.1,
        3 => 92.0,
        4 => 100.0,
        _ => 70.0,
    }
}
pub fn look(looks: &Value, key: &str, names: &[&str], default: u32) -> u32 {
    let v = &looks[key];
    if let Some(n) = v.as_u64() {
        return n as u32;
    }
    let Some(text) = v.as_str() else {
        return default;
    };
    if key == "burstColors" {
        let mut mask = 0;
        for name in text.split(',').map(str::trim) {
            if name.eq_ignore_ascii_case("default") {
                mask |= 127
            } else if name.eq_ignore_ascii_case("all") {
                mask |= 255
            } else if let Some(i) = [
                "Cyan", "Blue", "Violet", "Magenta", "Pink", "Orange", "Gold", "Green",
            ]
            .iter()
            .position(|v| v.eq_ignore_ascii_case(name))
            {
                mask |= 1 << i
            } else if !name.eq_ignore_ascii_case("none") {
                return default;
            }
        }
        return if mask == 0 { default } else { mask };
    }
    names
        .iter()
        .position(|n| n.eq_ignore_ascii_case(text))
        .map(|i| i as u32)
        .unwrap_or(default)
}
fn band(bands: &[f32], index: usize, slices: usize) -> f32 {
    let first = index * bands.len() / slices;
    let last = ((index + 1) * bands.len() / slices)
        .max(first + 1)
        .min(bands.len());
    bands[first..last].iter().sum::<f32>() / (last - first).max(1) as f32
}
fn rgb(h: f32, s: f32, v: f32) -> [f32; 3] {
    let h = h.rem_euclid(360.0) / 60.0;
    let c = v * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let a = match h as u32 {
        0 => [c, x, 0.0],
        1 => [x, c, 0.0],
        2 => [0.0, c, x],
        3 => [0.0, x, c],
        4 => [x, 0.0, c],
        _ => [c, 0.0, x],
    };
    a.map(|c| c + v - v * s)
}
fn lerp(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}
fn over(c: &mut [f32; 3], a: &mut f32, src: [f32; 3], sa: f32) {
    let sa = sa.clamp(0.0, 1.0);
    if sa <= 0.0 {
        return;
    }
    let out = sa + *a * (1.0 - sa);
    if out <= 1e-5 {
        return;
    }
    for k in 0..3 {
        c[k] = (src[k] * sa + c[k] * *a * (1.0 - sa)) / out
    }
    *a = out;
}
pub(super) fn turn(c: [f32; 3], degrees: f32) -> [f32; 3] {
    if degrees == 0.0 {
        return c;
    }
    let max = c[0].max(c[1]).max(c[2]);
    let min = c[0].min(c[1]).min(c[2]);
    let d = max - min;
    if d <= 1e-8 {
        return c;
    }
    let hue = if max == c[0] {
        60.0 * ((c[1] - c[2]) / d).rem_euclid(6.0)
    } else if max == c[1] {
        60.0 * ((c[2] - c[0]) / d + 2.0)
    } else {
        60.0 * ((c[0] - c[1]) / d + 4.0)
    };
    rgb(hue + degrees, if max > 0.0 { d / max } else { 0.0 }, max)
}
impl EffectRenderer {
    pub fn is_still(&self, effect: u32) -> bool {
        match effect {
            0 => self.bands_quiet,
            1 => self.disc_model.whole(),
            2 => self.burst_model.idle(),
            3 => {
                self.bands_quiet
                    && self.rings.is_empty()
                    && self.excursion.iter().all(|&e| e < 1e-4)
            }
            4 => self.chladni_model.settled(),
            _ => false,
        }
    }
    pub fn reset(&mut self) {
        self.rings.clear();
        self.since_emit = 99.0;
        self.excursion.fill(0.0);
        self.disc_model.reset();
        self.burst_model.reset();
        self.chladni_model.reset();
    }
    pub fn render_presence(
        &mut self,
        audio: &AudioSnapshot,
        effect: u32,
        looks: &Value,
        scale: f32,
        shape: f32,
        time: f64,
    ) -> Result<Canvas, String> {
        let scale = scale.max(0.001);
        let side = 2 * (effect_reach(effect) * scale + 3.0).ceil() as u32 + 1;
        self.render_inner(audio, effect, looks, side, scale, shape, time)
    }
    pub fn advance(&mut self, audio: &AudioSnapshot, time: f64) {
        self.bands_quiet = audio.levels.iter().all(|v| *v == 0.0);
        let dt = (time - self.last_time).clamp(0.0, 0.1);
        self.last_time = time;
        if dt <= 0.0 {
            return;
        }
        let mut audio = audio.clone();
        if self.last_pulse_revision == Some(audio.pulse_revision) {
            audio.beat = 0.0;
            audio.onset = 0.0;
            audio.hits.fill(0.0);
        } else {
            self.last_pulse_revision = Some(audio.pulse_revision);
        }
        for i in 0..18 {
            self.excursion[i] = (self.excursion[i] * (-dt / 0.25).exp() as f32).max(audio.hits[i]);
        }
        self.disc_model.update(&audio, dt);
        self.burst_model.update(&audio, dt);
        self.update_rings(&audio, dt);
        self.chladni_model.update(&audio, dt);
    }
    fn render_inner(
        &mut self,
        audio: &AudioSnapshot,
        effect: u32,
        looks: &Value,
        side: u32,
        scale: f32,
        shape: f32,
        time: f64,
    ) -> Result<Canvas, String> {
        self.advance(audio, time);
        let mut c = Canvas::new(side, side)?;
        let unit = scale * shape.clamp(0.0, 1.11);
        match effect {
            3 => {
                self.paint_rings(&mut c, audio, looks, unit);
            }
            1 => {
                self.disc_model.draw_scaled(&mut c, looks, unit);
            }
            2 => {
                self.burst_model.draw_scaled(&mut c, looks, time, unit);
            }
            4 => {
                let fullscale = scale as f64;
                let count = ((168.0 * fullscale).powi(2) * 12000.0 / (480.0 * 480.0))
                    .round_ties_even() as usize;
                self.chladni_model
                    .configure(looks["chladniSides"].as_i64().unwrap_or(24) as i32, count);
                self.chladni_model.draw_scaled(&mut c, unit as f64);
            }
            _ => {
                let bg = look(
                    looks,
                    "contourBackground",
                    &["Default", "Black", "White", "Transparent"],
                    0,
                );
                let (body, outline) = match bg {
                    1 => (0xff000000, 0xffffffff),
                    2 => (0xffffffff, 0xff000000),
                    3 => (0, 0xff000000),
                    _ => (0xffffffff, 0xff000000),
                };
                return render_contour_scaled(
                    &audio.levels,
                    shape,
                    time,
                    side,
                    scale,
                    body,
                    outline,
                );
            }
        }
        Ok(c)
    }
    fn update_rings(&mut self, audio: &AudioSnapshot, dt: f64) {
        let bass = band(&audio.levels, 0, 6);
        let loud = (0..12)
            .map(|i| band(&audio.levels, i, 12))
            .fold(0f32, f32::max);
        for r in &mut self.rings {
            r.age += dt * (1.0 + bass as f64 * 1.2)
        }
        self.rings.retain(|r| r.age < 4.2);
        self.since_emit += dt;
        if (audio.beat > 0.3 || audio.onset > 0.6) && loud > 0.12 && self.since_emit > 0.42 {
            self.rings.push(Ring {
                index: self.next,
                age: 0.0,
                level: ((loud - 0.12) / 0.5).clamp(0.0, 1.0),
                low: ((band(&audio.levels, 0, 3) - 0.1) / 0.45).clamp(0.0, 1.0),
                high: ((band(&audio.levels, 2, 3) - 0.06) / 0.35).clamp(0.0, 1.0),
            });
            self.next += 1;
            self.since_emit = 0.0;
        }
    }
    fn paint_rings(&self, c: &mut Canvas, audio: &AudioSnapshot, looks: &Value, unit: f32) {
        let turns = [0.0, 28.0, 48.0, 125.0, 185.0, 222.0, 268.0, 305.0];
        let degrees = turns[(look(
            looks,
            "ringAccent",
            &[
                "Default", "Orange", "Gold", "Green", "Cyan", "Blue", "Violet", "Magenta",
            ],
            0,
        ) as usize)
            .min(7)];
        let tubes = [
            ([0.353, 0.0, 0.024], [1.0, 0.102, 0.102]),
            ([0.431, 0.0, 0.031], [1.0, 0.2, 0.149]),
            ([0.29, 0.0, 0.016], [0.878, 0.063, 0.063]),
        ];
        let hot = turn([1.0, 0.882, 0.882], degrees);
        let glow = turn([1.0, 0.157, 0.157], degrees);
        let mut rings = vec![];
        let mut inner = 0.0;
        for ring in self.rings.iter().rev() {
            let u = (ring.age / 4.2) as f32;
            let radius = 74.0 * u.clamp(0.0, 1.0).powf(0.85);
            let alpha = if u < 0.55 {
                1.0
            } else {
                (1.0 - (u - 0.55) / 0.45).max(0.0)
            };
            rings.push((*ring, radius, inner, alpha));
            inner = radius;
        }
        if unit <= 0.001 {
            return;
        }
        let bass = band(&audio.levels, 0, 6);
        let mut profile = vec![0u32; 181];
        for (i, p) in profile.iter_mut().enumerate() {
            let r = (1.0 - i as f32 / 180.0) * 81.4;
            let (mut a, mut col) = (0.0, [0.0; 3]);
            for &(ring, radius, inner, alpha) in &rings {
                if r <= inner || r > radius || radius - inner < 0.2 {
                    continue;
                }
                let span = radius - inner;
                let width = span * (0.35 + 0.65 * ring.level);
                let mid = inner + span * 0.5;
                let t = (r - (mid - width * 0.5)) / width;
                if !(0.0..=1.0).contains(&t) {
                    break;
                }
                let (dark, lite) = tubes[ring.index as usize % 3];
                let (dark, lite) = (turn(dark, degrees), turn(lite, degrees));
                let tube = if t < 0.55 {
                    lerp(dark, lite, t / 0.55)
                } else {
                    lerp(lite, dark, (t - 0.55) / 0.45)
                };
                let grey = (tube[0] * 0.3 + tube[1] * 0.59 + tube[2] * 0.11) * 0.8;
                let washed = lerp(tube, [grey + 0.06, grey, grey], 0.65);
                let shade = if ring.level < 0.5 {
                    lerp(washed, tube, ring.level * 2.0)
                } else {
                    lerp(tube, lite, (ring.level - 0.5) * 0.7)
                };
                over(&mut col, &mut a, shade, alpha * (0.4 + ring.level * 0.6));
                break;
            }
            for &(ring, radius, inner, alpha) in &rings {
                let spacing = (radius - inner).max(0.6);
                if ring.low > 0.15 {
                    let width = spacing * (0.12 + 0.3 * ring.low);
                    let d = (r - radius).abs();
                    if d < width {
                        over(
                            &mut col,
                            &mut a,
                            [0.0; 3],
                            alpha * (0.5 + 0.45 * ring.low) * (1.0 - d / width),
                        );
                    }
                }
                if ring.high > 0.15 {
                    let mid = inner + (radius - inner) * 0.5;
                    let d = (r - mid).abs();
                    let hw = spacing * (0.06 + ring.high * 0.16);
                    let gw = hw * 3.6;
                    if d >= gw {
                        continue;
                    }
                    let strength = alpha * (0.3 + ring.high * 0.7);
                    over(&mut col, &mut a, glow, strength * 0.45 * (1.0 - d / gw));
                    if d < hw {
                        over(&mut col, &mut a, hot, strength * (1.0 - d / hw));
                    }
                }
            }
            let core = 10.0 * (1.0 + bass * 0.25);
            if r < core * 1.6 {
                if r > core * 1.15 {
                    over(
                        &mut col,
                        &mut a,
                        glow,
                        0.35 * (1.0 - (r - core * 1.15) / (core * 0.45)),
                    );
                }
                over(
                    &mut col,
                    &mut a,
                    [0.0; 3],
                    if r < core {
                        1.0
                    } else {
                        (1.0 - (r - core) / (core * 0.45)).max(0.0)
                    },
                );
            }
            let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
            *p = (byte(a) << 24) | (byte(col[0]) << 16) | (byte(col[1]) << 8) | byte(col[2]);
        }
        let positions: Vec<_> = (0..=180).map(|i| i as f32 / 180.0).collect();
        let centre = (c.width / 2) as f32;
        c.radial_profile(centre, centre, 81.4 * unit, &profile, &positions);
    }
}

/// The original twenty-four anchors and 180 samples, in effect units centred at the click point.
pub fn contour_points(bands: &[f32], shape: f32, time: f64) -> Vec<(f32, f32)> {
    let scatter = |i: usize| {
        let x = (i as f32 * 127.1 + 311.7).sin() * 43758.547;
        x - x.floor()
    };
    let (mut loud, mut at, mut spread) = ([0f32; 24], [0f32; 24], [0f32; 24]);
    for i in 0..24 {
        let first = i * bands.len() / 24;
        let last = ((i + 1) * bands.len() / 24).max(first + 1).min(bands.len());
        let mean = if last > first {
            bands[first..last].iter().sum::<f32>() / (last - first) as f32
        } else {
            0.0
        };
        loud[i] = mean.clamp(0.0, 1.0) * (0.55 + 0.75 * scatter(i));
        at[i] = i as f32 * 2.39996
            + (scatter(i + 50) - 0.5) * 1.1
            + time as f32 * (scatter(i + 90) - 0.5) * 0.5;
        spread[i] = 0.1 + 0.16 * scatter(i + 130);
    }
    let waterline = loud.iter().sum::<f32>() / 24.0;
    (0..180)
        .map(|s| {
            let a = (s as f64 * std::f64::consts::TAU / 180.0) as f32;
            let (mut swell, mut weight) = (0.0, 0.0);
            for i in 0..24 {
                let mut delta = a - at[i];
                delta -= (delta / std::f32::consts::TAU).round_ties_even() * std::f32::consts::TAU;
                let reach = delta / spread[i];
                if !(-3.0..=3.0).contains(&reach) {
                    continue;
                }
                let w = (-reach * reach).exp();
                swell += loud[i] * w;
                weight += w;
            }
            swell = if weight > 0.0 {
                swell / weight
            } else {
                waterline
            };
            let r =
                ((13.0 + 12.0 * waterline + 30.0 * (swell - waterline)) * shape).clamp(3.0, 41.0);
            (a.cos() * r, a.sin() * r)
        })
        .collect()
}
pub fn contour_path(bands: &[f32], shape: f32, time: f64) -> Vec<f32> {
    let points = contour_points(bands, shape, time);
    let mut path = vec![0.0, points[0].0, points[0].1];
    for i in 0..points.len() {
        let p0 = points[(i + points.len() - 1) % points.len()];
        let p1 = points[i];
        let p2 = points[(i + 1) % points.len()];
        let p3 = points[(i + 2) % points.len()];
        let k = 0.25 / 3.0;
        path.extend([
            2.0,
            p1.0 + (p2.0 - p0.0) * k,
            p1.1 + (p2.1 - p0.1) * k,
            p2.0 - (p3.0 - p1.0) * k,
            p2.1 - (p3.1 - p1.1) * k,
            p2.0,
            p2.1,
        ]);
    }
    path.push(3.0);
    path
}
pub fn render_contour_scaled(
    bands: &[f32],
    shape: f32,
    time: f64,
    side: u32,
    unit: f32,
    body_argb: u32,
    outline_argb: u32,
) -> Result<Canvas, String> {
    let mut c = Canvas::new(side, side)?;
    let mid = (side / 2) as f32;
    let path = contour_path(bands, shape, time);
    let hollow = body_argb >> 24 == 0;
    c.path(
        &path,
        mid + 1.2 * unit,
        mid + 1.8 * unit,
        unit,
        0x34000000,
        if hollow { Some(2.6) } else { None },
    );
    if !hollow {
        c.path(&path, mid, mid, unit, body_argb, None);
    }
    c.path(&path, mid, mid, unit, outline_argb, Some(2.6));
    Ok(c)
}
