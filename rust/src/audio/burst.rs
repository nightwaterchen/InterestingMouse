//! The original launched, outward-flowing liquid burst, evaluated as polar distance fields.
use super::AudioSnapshot;
use crate::platform::Canvas;
use serde_json::Value;
use std::sync::OnceLock;
const TAU: f32 = std::f32::consts::TAU;
const PI: f32 = std::f32::consts::PI;
fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}
fn scatter(i: i32) -> f32 {
    let mut n = (i as u32).wrapping_mul(747796405).wrapping_add(2891336453);
    n = ((n >> ((n >> 28) + 4)) ^ n).wrapping_mul(277803737);
    ((n >> 22) ^ n) as f32 / u32::MAX as f32
}
fn band(b: &[f32], i: usize, n: usize) -> f32 {
    let first = i * b.len() / n;
    let last = ((i + 1) * b.len() / n).max(first + 1).min(b.len());
    b[first..last]
        .iter()
        .map(|v| v.clamp(0.0, 1.0))
        .sum::<f32>()
        / (last - first).max(1) as f32
}
fn around(a: f32) -> f32 {
    a - (a / TAU).round_ties_even() * TAU
}
fn thrown(level: f32, mean: f32) -> f32 {
    smooth((level - 0.22) / 0.62 + (level - mean) * 1.6)
}
struct HitFinder {
    average: [f32; 64],
    usual: [f32; 21],
    cooldown: [f32; 21],
    armed: [bool; 21],
    primed: bool,
    hits: [f32; 21],
}
impl Default for HitFinder {
    fn default() -> Self {
        Self {
            average: [0.0; 64],
            usual: [0.0; 21],
            cooldown: [0.0; 21],
            armed: [false; 21],
            primed: false,
            hits: [0.0; 21],
        }
    }
}
impl HitFinder {
    fn update(&mut self, bands: &[f32], dt: f32) {
        for p in 0..21 {
            self.hits[p] = 0.0;
            let first = p * 64 / 21;
            let last = ((p + 1) * 64 / 21).max(first + 1);
            let rise = (first..last)
                .map(|i| {
                    (bands.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0) - self.average[i])
                        .max(0.0)
                })
                .sum::<f32>()
                / (last - first) as f32;
            self.cooldown[p] -= dt;
            if self.primed {
                let bar = self.usual[p] * 1.8 + 0.012;
                if rise < self.usual[p] * 1.1 + 0.006 {
                    self.armed[p] = true
                }
                if self.armed[p] && rise > bar && self.cooldown[p] <= 0.0 {
                    self.hits[p] = ((rise - self.usual[p]) / bar * 0.6).clamp(0.35, 1.0);
                    self.armed[p] = false;
                    self.cooldown[p] = 0.12;
                }
            }
            self.usual[p] += (rise - self.usual[p]) * (1.0 - (-dt / 2.0).exp());
        }
        for i in 0..64 {
            let level = bands.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
            self.average[i] = if self.primed {
                self.average[i] + (level - self.average[i]) * (1.0 - (-dt / 0.3).exp())
            } else {
                level
            };
        }
        self.primed = true;
    }
}
pub struct Burst {
    held: [f32; 64],
    strength: [f32; 84],
    age: [f32; 84],
    aside: [f32; 84],
    since: [f32; 21],
    next: [usize; 21],
    launched: i32,
    hits: HitFinder,
    grid_side: u32,
    grid: Vec<(f32, f32, f32, usize)>,
    inks: Inks,
    mask: u32,
}
impl Default for Burst {
    fn default() -> Self {
        Self {
            held: [0.0; 64],
            strength: [0.0; 84],
            age: [0.0; 84],
            aside: [0.0; 84],
            since: [0.0; 21],
            next: [0; 21],
            launched: 0,
            hits: HitFinder::default(),
            grid_side: 0,
            grid: vec![],
            inks: Inks::new(127),
            mask: 127,
        }
    }
}
#[derive(Clone, Copy, Default)]
struct Form {
    angle: f32,
    bend: f32,
    tail: f32,
    head: f32,
    inv_length: f32,
    width: f32,
    spread: f32,
    root: f32,
    tip: f32,
    wobble: f32,
    splash: f32,
    erode: f32,
    light: f32,
    needle: bool,
}
const WINGS: [(f32, f32, f32); 4] = [
    (-2.72, 50.0, 0.24),
    (-2.14, 34.0, 0.13),
    (0.36, 44.0, 0.18),
    (-1.02, 24.0, 0.1),
];
const FANS: [(f32, f32, usize, f32); 5] = [
    (1.65, 0.85, 8, 48.0),
    (-0.34, 0.26, 3, 32.0),
    (-1.58, 0.1, 2, 24.0),
    (1.02, 0.2, 2, 40.0),
    (2.62, 0.35, 2, 32.0),
];
const RINGS: [f32; 9] = [3.0, 6.0, 10.0, 15.0, 21.0, 28.0, 36.0, 46.0, 62.0];
fn ripple(r: f32) -> f32 {
    0.5 + 0.055 * r
}
fn flight(length: f32, strength: f32, life: f32) -> (f32, f32) {
    let emerge = smooth(life / 0.06);
    let travel = 1.0 - (1.0 - ((life - 0.02) / 0.98).clamp(0.0, 1.0)).powf(2.6);
    let reach = length * (0.6 + 0.4 * strength);
    let tail = reach * 0.78 * travel;
    let head = (tail + reach * (0.18 + 0.12 * strength) * emerge * (1.0 + 0.8 * life)).min(49.0);
    (tail.min(head - 1.0), head)
}
fn finish(f: &mut Form, left: f32) {
    f.inv_length = 1.0 / (f.head - f.tail).max(0.5);
    f.erode = (1.0 - smooth(left / 0.15))
        * (f.width + f.spread * f.head + f.wobble * (1.0 + f.splash) * ripple(f.head) + 1.0);
}
fn distance(f: &Form, r: f32, theta: f32, wave: f32) -> f32 {
    let mut a = theta - f.angle - f.bend * r;
    if a > PI {
        a -= TAU
    } else if a < -PI {
        a += TAU
    }
    let u = ((r - f.tail) * f.inv_length).clamp(0.0, 1.0);
    let mut profile = f.root + (1.0 - f.root) * smooth(u / 0.45);
    let mut splash = 1.0;
    if u > f.tip {
        let q = (u - f.tip) / (1.0 - f.tip);
        profile *= 1.0 - q * q;
        splash += f.splash * q;
    }
    let across = a.abs() * r - (f.width + f.spread * r) * profile;
    across.max((f.tail - r).max(r - f.head)) + f.wobble * splash * wave + f.erode
}
fn needle(f: &Form, r: f32, theta: f32) -> f32 {
    let u = (r - f.tail) * f.inv_length;
    if u <= 0.0 || u >= 1.0 {
        return 0.0;
    }
    let mut a = theta - f.angle;
    if a > PI {
        a -= TAU
    } else if a < -PI {
        a += TAU
    }
    let profile = if u < f.tip {
        u / f.tip
    } else {
        (1.0 - u) / (1.0 - f.tip)
    };
    let across = a.abs() * r / (f.width * profile + 0.25);
    if across > 3.0 {
        0.0
    } else {
        f.light * profile * (-across * across).exp()
    }
}
impl Burst {
    pub fn idle(&self) -> bool {
        self.strength.iter().all(|v| *v == 0.0) && self.held.iter().all(|v| *v == 0.0)
    }
    pub fn reset(&mut self) {
        self.held.fill(0.0);
        self.strength.fill(0.0);
        self.age.fill(0.0);
        self.aside.fill(0.0);
        self.since.fill(0.0);
        self.hits = Default::default();
    }

    pub fn update(&mut self, audio: &AudioSnapshot, seconds: f64) {
        let dt = seconds.clamp(0.0, 0.1) as f32;
        for i in 0..64 {
            let level = audio.levels[i].clamp(0.0, 1.0);
            self.held[i] += (level - self.held[i])
                * (1.0 - (-dt / if level > self.held[i] { 0.05 } else { 0.9 }).exp());
            if self.held[i] < 0.002 {
                self.held[i] = 0.0;
            }
        }
        for i in 0..84 {
            if self.strength[i] > 0.0 {
                self.age[i] += dt;
                if self.age[i] >= 1.3 {
                    self.strength[i] = 0.0;
                    self.age[i] = 0.0;
                }
            }
        }
        self.hits.update(&audio.levels, dt);
        let mean = band(&audio.levels, 0, 1);
        for s in 0..21 {
            self.since[s] += dt;
            let reach = thrown(band(&audio.levels, s, 21), mean);
            let hit = self.hits.hits[s];
            if reach < 0.06
                || !(hit > 0.0 && self.since[s] > 0.12 || self.since[s] > 1.1 - 0.5 * reach)
            {
                continue;
            }
            let k = s * 4 + self.next[s];
            self.strength[k] =
                (reach.max(0.25) * if hit > 0.0 { 1.0 + 0.3 * hit } else { 1.0 }).min(1.0);
            self.age[k] = dt;
            self.launched = self.launched.wrapping_add(1);
            self.aside[k] =
                (scatter(self.launched.wrapping_mul(7919).wrapping_add(s as i32)) - 0.5) * 0.34;
            self.next[s] = (self.next[s] + 1) % 4;
            self.since[s] = 0.0;
        }
    }
    fn forms(&self, time: f32) -> Vec<Form> {
        let mut forms = vec![];
        let turn = time * 0.04;
        for k in 0..84 {
            let power = self.strength[k];
            if power <= 0.0 {
                continue;
            }
            let slice = k / 4;
            let life = (self.age[k] / 1.3).clamp(0.0, 1.0);
            let fade = power * (1.0 - smooth((life - 0.45) / 0.55));
            if slice < 4 {
                let (angle, length, spread) = WINGS[slice];
                let (tail, head) = flight(length, power, life);
                let mut f = Form {
                    tail,
                    head,
                    angle: around(angle + self.aside[k] * 0.6 + turn),
                    bend: (scatter(slice as i32 + 200) - 0.5) * 0.004,
                    width: (1.1 + 1.3 * power) * (1.0 + 0.6 * life),
                    spread: spread * (0.5 + 0.5 * power) * (1.0 + 0.4 * life),
                    root: 0.5,
                    tip: 0.72,
                    wobble: 1.0,
                    splash: 2.0,
                    ..Default::default()
                };
                finish(&mut f, fade);
                forms.push(f);
                continue;
            }
            let mut n = 0;
            while 4 + n * 7 % 17 != slice {
                n += 1
            }
            let mut ribbon = n;
            for (centre, across, count, length) in FANS {
                if ribbon >= count {
                    ribbon -= count;
                    continue;
                }
                let (tail, head) =
                    flight(length * (0.65 + 0.45 * scatter(n as i32 + 70)), power, life);
                let mut f = Form {
                    tail,
                    head,
                    angle: around(
                        centre
                            + (if count == 1 {
                                0.0
                            } else {
                                ribbon as f32 / (count as f32 - 1.0) - 0.5
                            }) * across
                            + (scatter(n as i32 + 40) - 0.5) * 0.12
                            + self.aside[k]
                            + turn,
                    ),
                    bend: (scatter(n as i32 + 80) - 0.5) * 0.005,
                    width: (0.6 + 1.1 * scatter(n as i32 + 75).powf(1.3))
                        * (0.7 + 0.6 * power)
                        * (1.0 + 0.6 * life),
                    spread: (0.012 + 0.022 * scatter(n as i32 + 85)) * (0.5 + 0.5 * power),
                    root: 0.3,
                    tip: 0.68 + 0.2 * scatter(n as i32 + 90),
                    wobble: 0.42,
                    splash: 1.3,
                    ..Default::default()
                };
                finish(&mut f, fade);
                forms.push(f);
                if slice >= 16 {
                    let tail = (head * 0.6 + 6.0 + 10.0 * life).min(41.0);
                    let head = tail + 5.0 + 7.0 * power;
                    forms.push(Form {
                        angle: around(scatter(slice as i32 + 820) * TAU + turn),
                        tail,
                        head,
                        inv_length: 1.0 / (head - tail),
                        width: 0.35 + 0.25 * scatter(slice as i32 + 840),
                        tip: 0.3,
                        light: power * (1.0 - life).powf(1.5),
                        needle: true,
                        ..Default::default()
                    });
                }
                break;
            }
        }
        forms
    }
    fn grid(&mut self, side: u32) {
        if self.grid_side == side {
            return;
        }
        self.grid_side = side;
        self.grid.clear();
        let mid = (side / 2) as f32;
        for y in 0..side {
            for x in 0..side {
                let (px, py) = (x as f32 + 0.5 - mid, y as f32 + 0.5 - mid);
                let angle = py.atan2(px);
                let turn = (angle + PI) / TAU;
                self.grid.push((
                    (px * px + py * py).sqrt(),
                    angle,
                    turn * 512.0,
                    ((turn * 64.0) as usize).min(63),
                ));
            }
        }
    }
    pub fn draw_scaled(&mut self, c: &mut Canvas, looks: &Value, time: f64, unit: f32) {
        if unit <= 0.001 {
            return;
        }
        let mask = super::effects::look(looks, "burstColors", &[], 127) & 255;
        if mask != self.mask {
            self.mask = mask;
            self.inks = Inks::new(mask)
        }
        self.grid(c.width);
        let bass = band(&self.held, 0, 6);
        let treble = band(&self.held, 5, 6);
        let loud = band(&self.held, 0, 1);
        let forms = self.forms(time as f32);
        let mut cells = [0u128; 576];
        for (k, f) in forms.iter().enumerate() {
            let mut inner = 0.0;
            for (ring, outer) in RINGS.into_iter().enumerate() {
                let margin = f.wobble * (1.0 + f.splash) * ripple(outer) + 1.8 + 3.5 - f.erode;
                if outer < f.tail - margin || inner > f.head + margin {
                    inner = outer;
                    continue;
                }
                let half = (f.width + f.spread * outer + margin) / inner.max(0.5)
                    + f.bend.abs() * (outer - inner) * 0.5
                    + PI / 64.0;
                if half <= 0.0 {
                    inner = outer;
                    continue;
                }
                let (first, last) = if half < PI {
                    let centre = f.angle + f.bend * (inner + outer) * 0.5 + PI;
                    (
                        ((centre - half) / TAU * 64.0).floor() as i32,
                        ((centre + half) / TAU * 64.0).floor() as i32,
                    )
                } else {
                    (0, 63)
                };
                for b in first..=last {
                    cells[ring * 64 + b.rem_euclid(64) as usize] |= 1u128 << k;
                }
                inner = outer;
            }
        }
        let spokes: Vec<_> = (0..64).map(|k| band(&self.held, k * 23 % 64, 64)).collect();
        let flow = (time * 9.0 % 128.0) as f32;
        let flow_inside = (time * 7.0 % 128.0) as f32;
        let drift = (time * 0.3 % 128.0) as f32;
        let glow = 0.95 * smooth(loud * 1.5 - 0.1);
        let bloom = 1.0 / (2.5 + 3.0 * loud).powi(2);
        let white = 0.6 + 0.4 * treble;
        let (edges, inside) = noises();
        c.flush();
        for (i, &(radius, theta, column, bin)) in self.grid.iter().enumerate() {
            let r = radius / unit;
            if r >= 62.0 {
                continue;
            }
            let ring = RINGS.partition_point(|v| r >= *v);
            let mut mask = cells[ring * 64 + bin];
            let empty = mask == 0;
            if empty && r > 20.0 || empty && glow <= 0.0 && r > 2.2 {
                continue;
            }
            let mut p = Pixel::default();
            let mut spark = 0f32;
            if !empty {
                let wave = sample(edges, 512, r - flow, column);
                let rip = (wave * 2.0 - 1.0) * ripple(r);
                let mut d = 99f32;
                while mask != 0 {
                    let k = mask.trailing_zeros() as usize;
                    mask &= mask - 1;
                    let f = &forms[k];
                    if f.needle {
                        spark = spark.max(needle(f, r, theta));
                        continue;
                    }
                    let dk = distance(f, r, theta, rip);
                    let h = (1.8 - (d - dk).abs()).max(0.0) / 1.8;
                    d = d.min(dk) - h * h * 0.45;
                }
                if d < 3.5 {
                    if d > 0.0 {
                        p.over(self.inks.haze, 0.5 * (-d * 0.9).exp());
                    }
                    let cover = (0.5 - d * unit).clamp(0.0, 1.0);
                    if cover > 0.0 {
                        let field = sample(
                            inside,
                            256,
                            r * 0.8 - flow_inside + 50.0,
                            column * 0.5 + 91.0,
                        );
                        let hot = (-r * 0.19).exp() * (0.55 + 0.45 * bass);
                        let heat = ((field - 0.33) * 2.3 + hot).clamp(0.0, 1.0);
                        let mut col = self.inks.ramp[(heat * 255.0) as usize];
                        let pool = smooth((wave - 0.62) * 8.0) * (1.0 - heat) * 0.6;
                        for k in 0..3 {
                            col[k] += (self.inks.teal[k] - col[k]) * pool;
                        }
                        let island = (1.0 - (field - 0.38).abs() * 25.0).clamp(0.0, 1.0)
                            * (1.0 - hot)
                            * 0.85;
                        let cyan = (island + 0.6 * (d * 1.4).exp()).min(1.0);
                        for k in 0..3 {
                            col[k] += (self.inks.glow[k] - col[k]) * cyan;
                        }
                        p.over(col, cover * 0.96);
                    }
                    p.over(self.inks.glow, 0.9 * (-d * d * 1.6).exp());
                    p.over([245.0, 255.0, 255.0], white * (-d * d * 7.0).exp());
                }
                if spark > 0.004 {
                    p.over(self.inks.spark, (spark * 1.3).min(1.0) * 0.6);
                    p.over([236.0, 252.0, 255.0], spark * spark);
                }
            }
            if r < 20.0 {
                let at = column * 0.125;
                let s0 = at as usize;
                let spoke =
                    spokes[s0 % 64] + (spokes[(s0 + 1) % 64] - spokes[s0 % 64]) * (at - s0 as f32);
                let streak =
                    smooth((sample(edges, 512, 20.0 + r * 0.05 - drift, column * 3.0) - 0.5) * 4.0);
                p.over(
                    [255.0, 240.0, 248.0],
                    (glow * (-r * r * bloom).exp()
                        + 0.85 * spoke * spoke * streak * (-r / (2.0 + 12.0 * spoke)).exp())
                    .min(1.0),
                );
                if r < 2.2 {
                    p.over(
                        [6.0, 8.0, 28.0],
                        0.92 * ((1.3 - r) * unit + 0.5).clamp(0.0, 1.0),
                    );
                    p.over(self.inks.eye, 0.9 * (-(r - 1.45) * (r - 1.45) * 16.0).exp());
                }
            }
            let a = (p.a * 255.0 + 0.5) as u8;
            let pixel = &mut c.pixels[i * 4..i * 4 + 4];
            pixel.copy_from_slice(&[
                (p.c[2] as u8).min(a),
                (p.c[1] as u8).min(a),
                (p.c[0] as u8).min(a),
                a,
            ]);
        }
    }
}
#[derive(Default)]
struct Pixel {
    c: [f32; 3],
    a: f32,
}
impl Pixel {
    fn over(&mut self, c: [f32; 3], a: f32) {
        if a <= 0.0 {
            return;
        }
        let keep = 1.0 - a;
        for k in 0..3 {
            self.c[k] = c[k] * a + self.c[k] * keep;
        }
        self.a = a + self.a * keep;
    }
}
fn noise(x: f32, y: f32, px: i32, py: i32) -> f32 {
    let (ix, iy) = (x.floor() as i32, y.floor() as i32);
    let fx = smooth(x - ix as f32);
    let fy = smooth(y - iy as f32);
    let corner = |x: i32, y: i32| scatter(x.rem_euclid(px) + y.rem_euclid(py) * 1031);
    let (a, b, c, d) = (
        corner(ix, iy),
        corner(ix + 1, iy),
        corner(ix, iy + 1),
        corner(ix + 1, iy + 1),
    );
    (a + (b - a) * fx) * (1.0 - fy) + (c + (d - c) * fx) * fy
}
fn make_noise(columns: usize) -> Vec<f32> {
    let mut field = vec![0.0; columns * 128];
    for y in 0..128 {
        for x in 0..columns {
            field[y * columns + x] = noise(x as f32 / 8.0, y as f32 / 8.0, columns as i32 / 8, 16)
                * 0.55
                + noise(
                    x as f32 / 4.0 + 31.0,
                    y as f32 / 4.0 + 17.0,
                    columns as i32 / 4,
                    32,
                ) * 0.3
                + noise(
                    x as f32 / 2.0 + 7.0,
                    y as f32 / 2.0 + 3.0,
                    columns as i32 / 2,
                    64,
                ) * 0.15;
        }
    }
    field
}
static NOISE: OnceLock<(Vec<f32>, Vec<f32>)> = OnceLock::new();
fn noises() -> (&'static [f32], &'static [f32]) {
    let (a, b) = NOISE.get_or_init(|| (make_noise(512), make_noise(256)));
    (a, b)
}
fn sample(field: &[f32], columns: usize, row: f32, column: f32) -> f32 {
    let r0 = row.floor() as i32;
    let c0 = column.floor() as i32;
    let (fr, fc) = (row - r0 as f32, column - c0 as f32);
    let i0 = (r0 & 127) as usize * columns;
    let i1 = ((r0 + 1) & 127) as usize * columns;
    let j0 = c0 as usize & (columns - 1);
    let j1 = (j0 + 1) & (columns - 1);
    let top = field[i0 + j0] + (field[i0 + j1] - field[i0 + j0]) * fc;
    let bottom = field[i1 + j0] + (field[i1 + j1] - field[i1 + j0]) * fc;
    top + (bottom - top) * fr
}
struct Inks {
    ramp: Vec<[f32; 3]>,
    glow: [f32; 3],
    haze: [f32; 3],
    teal: [f32; 3],
    spark: [f32; 3],
    eye: [f32; 3],
}
fn hue(c: [f32; 3]) -> f32 {
    let max = c[0].max(c[1]).max(c[2]);
    let min = c[0].min(c[1]).min(c[2]);
    let d = max - min;
    if d <= 1e-6 {
        0.0
    } else if max == c[0] {
        60.0 * ((c[1] - c[2]) / d).rem_euclid(6.0)
    } else if max == c[1] {
        60.0 * ((c[2] - c[0]) / d + 2.0)
    } else {
        60.0 * ((c[0] - c[1]) / d + 4.0)
    }
}
impl Inks {
    fn new(mask: u32) -> Self {
        let inside = [
            [20.0, 150.0, 210.0],
            [22.0, 34.0, 120.0],
            [84.0, 46.0, 200.0],
            [205.0, 44.0, 160.0],
            [255.0, 96.0, 178.0],
            [255.0, 150.0, 70.0],
            [255.0, 226.0, 110.0],
            [30.0, 170.0, 100.0],
        ];
        let glows = [
            [120.0, 232.0, 255.0],
            [110.0, 150.0, 255.0],
            [190.0, 150.0, 255.0],
            [255.0, 120.0, 220.0],
            [255.0, 170.0, 215.0],
            [255.0, 190.0, 120.0],
            [255.0, 236.0, 150.0],
            [130.0, 255.0, 180.0],
        ];
        let chosen: Vec<_> = (0..8).filter(|i| mask & (1 << i) != 0).collect();
        let chosen = if chosen.is_empty() {
            vec![0, 1, 2, 3, 4, 5, 6]
        } else {
            chosen
        };
        let first = chosen[0];
        let inner = if chosen.len() == 1 {
            &chosen[..]
        } else {
            &chosen[1..]
        };
        let mut stops = vec![(0.0, [5.0, 6.0, 24.0])];
        for (i, &at) in inner.iter().enumerate() {
            let position = if inner.len() == 6 {
                [0.22, 0.38, 0.52, 0.66, 0.8, 0.9][i]
            } else if inner.len() == 1 {
                0.56
            } else {
                0.22 + (0.9 - 0.22) * i as f32 / (inner.len() - 1) as f32
            };
            stops.push((position, inside[at]));
        }
        stops.push((1.0, [255.0, 255.0, 240.0]));
        let mut ramp = vec![];
        for i in 0..256 {
            let heat = i as f32 / 255.0;
            let mut j = 1;
            while j < stops.len() - 1 && stops[j].0 < heat {
                j += 1
            }
            let f = ((heat - stops[j - 1].0) / (stops[j].0 - stops[j - 1].0)).clamp(0.0, 1.0);
            let mut c = [0.0; 3];
            for k in 0..3 {
                c[k] = (stops[j - 1].1[k] + (stops[j].1[k] - stops[j - 1].1[k]) * f) as i32 as f32;
            }
            ramp.push(c);
        }
        let degrees = hue(inside[first]) - hue(inside[0]);
        let turned = |c: [f32; 3]| {
            let turned = super::effects::turn(c.map(|v| v / 255.0), degrees);
            turned.map(|v| v * 255.0)
        };
        Self {
            ramp,
            glow: glows[first],
            haze: turned([40.0, 120.0, 255.0]),
            teal: turned([30.0, 190.0, 180.0]),
            spark: turned([60.0, 160.0, 255.0]),
            eye: turned([120.0, 235.0, 255.0]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn burst_noise_wraps_and_culling_fits_u128() {
        let mut burst = Burst::default();
        let mut audio = AudioSnapshot::default();
        audio.levels.fill(0.8);
        for _ in 0..100 {
            burst.update(&audio, 0.02);
        }
        assert!(burst.forms(1.0).len() <= 128);
        let (a, _) = noises();
        assert!((sample(a, 512, 1.3, 5.7) - sample(a, 512, 129.3, 517.7)).abs() < 1e-5);
    }
}
