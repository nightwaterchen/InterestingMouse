//! Original finite-element polygon modes, analytic square/strip/circle fields and bouncing sand.
use super::{band_frequency, AudioSnapshot};
use crate::platform::Canvas;
use std::{
    collections::{BTreeMap, HashMap},
    sync::OnceLock,
};
const PI: f64 = std::f64::consts::PI;
const TAU: f64 = std::f64::consts::TAU;
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Square,
    Circle,
    Line,
    Polygon,
}
#[derive(Clone)]
struct Shape {
    kind: Kind,
    sides: i32,
    offset_y: f64,
    normals: Vec<(f64, f64)>,
    apothem: f64,
}
impl Shape {
    fn new(sides: i32) -> Self {
        let sides = if [2, 3, 4, 5, 6, 7, 8, 9, 10, 12, 16, 24, 0].contains(&sides) {
            sides
        } else {
            24
        };
        let kind = match sides {
            0 => Kind::Circle,
            2 => Kind::Line,
            4 => Kind::Square,
            _ => Kind::Polygon,
        };
        let mut shape = Self {
            kind,
            sides,
            offset_y: 0.0,
            normals: vec![],
            apothem: if sides > 2 {
                (PI / sides as f64).cos()
            } else {
                1.0
            },
        };
        if kind == Kind::Polygon {
            let (mut low, mut high) = (1f64, -1f64);
            for k in 0..sides {
                let vertex = PI / 2.0 + TAU * k as f64 / sides as f64;
                let edge = vertex + PI / sides as f64;
                shape.normals.push((edge.cos(), edge.sin()));
                low = low.min(vertex.sin());
                high = high.max(vertex.sin());
            }
            shape.offset_y = (low + high) / 2.0;
        }
        shape
    }
    fn extent(&self, x: f64, y: f64) -> f64 {
        self.normals
            .iter()
            .map(|(nx, ny)| nx * x + ny * y)
            .fold(f64::NEG_INFINITY, f64::max)
            / self.apothem
    }
    fn inside(&self, x: f64, y: f64) -> bool {
        match self.kind {
            Kind::Square => (-1.0..=1.0).contains(&x) && (-1.0..=1.0).contains(&y),
            Kind::Line => (-1.0..=1.0).contains(&x) && (-0.22..=0.22).contains(&y),
            Kind::Circle => x * x + y * y <= 1.0,
            Kind::Polygon => self.extent(x, y) <= 1.0,
        }
    }
    fn clamp(&self, x: &mut f64, y: &mut f64) {
        match self.kind {
            Kind::Square => {
                *x = x.clamp(-0.999, 0.999);
                *y = y.clamp(-0.999, 0.999);
            }
            Kind::Line => {
                *x = x.clamp(-0.999, 0.999);
                *y = y.clamp(-0.22 * 0.995, 0.22 * 0.995);
            }
            _ => {
                let extent = if self.kind == Kind::Polygon {
                    self.extent(*x, *y)
                } else {
                    (*x * *x + *y * *y).sqrt()
                };
                if extent > 0.995 {
                    *x *= 0.995 / extent;
                    *y *= 0.995 / extent;
                }
            }
        }
    }
    fn sprinkle(&self, rng: &mut Random) -> (f64, f64) {
        if self.kind == Kind::Line {
            return (
                (rng.next() * 2.0 - 1.0) * 0.97,
                (rng.next() * 2.0 - 1.0) * 0.22 * 0.97,
            );
        }
        loop {
            let (x, y) = (rng.next() * 2.0 - 1.0, rng.next() * 2.0 - 1.0);
            if self.inside(x / 0.97, y / 0.97) {
                return (x, y);
            }
        }
    }
}
#[link(name = "bcrypt")]
extern "system" {
    fn BCryptGenRandom(algorithm: isize, buffer: *mut u8, length: u32, flags: u32) -> i32;
}
struct Random(u64);
impl Default for Random {
    fn default() -> Self {
        let mut seed = 0u64;
        let status = unsafe { BCryptGenRandom(0, (&mut seed as *mut u64).cast(), 8, 2) };
        if status < 0 || seed == 0 {
            seed = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos() as u64
                ^ 0x8a4597b51;
        }
        Self(seed)
    }
}
impl Random {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}
#[derive(Clone, Copy)]
struct Mode {
    kappa: f64,
    n: usize,
    m: usize,
    s: i32,
    j: f64,
    max: f32,
    poly: i32,
    index: usize,
    partner: i32,
}
impl Mode {
    fn plain(kappa: f64, n: usize, m: usize, s: i32) -> Self {
        Self {
            kappa,
            n,
            m,
            s,
            j: 0.0,
            max: 1.0,
            poly: 0,
            index: 0,
            partner: -1,
        }
    }
    fn phi(self) -> f64 {
        if self.s < 0 {
            -PI / 4.0
        } else if self.s > 0 {
            PI / 4.0
        } else {
            0.0
        }
    }
}
struct Poly {
    r: usize,
    data: Vec<i8>,
    modes: Vec<Mode>,
}
static POLYGONS: OnceLock<HashMap<i32, Poly>> = OnceLock::new();
fn polygons() -> &'static HashMap<i32, Poly> {
    POLYGONS.get_or_init(|| {
        let b = include_bytes!("assets/polygon-modes.bin");
        assert_eq!(&b[..4], b"CHLD");
        let mut at = 4;
        let read = |at: &mut usize| {
            let v = i32::from_le_bytes(b[*at..*at + 4].try_into().unwrap());
            *at += 4;
            v
        };
        assert_eq!(read(&mut at), 1);
        let count = read(&mut at);
        let mut all = HashMap::new();
        for _ in 0..count {
            let sides = read(&mut at);
            let r = read(&mut at) as usize;
            let count = read(&mut at) as usize;
            let mut lambda = vec![];
            for _ in 0..count {
                lambda.push(f32::from_bits(read(&mut at) as u32));
            }
            let mut pairs = vec![];
            for _ in 0..count {
                pairs.push(read(&mut at));
            }
            let len = count * r * r;
            let data = b[at..at + len].iter().map(|b| *b as i8).collect();
            at += len;
            let mut modes = vec![];
            for i in 0..count {
                if pairs[i] < 0 || pairs[i] > i as i32 {
                    let mut mode = Mode::plain((lambda[i] as f64).sqrt(), 0, 0, 0);
                    mode.poly = sides;
                    mode.index = i;
                    mode.partner = pairs[i];
                    modes.push(mode);
                }
            }
            all.insert(sides, Poly { r, data, modes });
        }
        assert_eq!(at, b.len());
        all
    })
}
static BESSEL: OnceLock<Vec<Vec<f32>>> = OnceLock::new();
static CIRCLE: OnceLock<Vec<Mode>> = OnceLock::new();
fn bessel() -> &'static Vec<Vec<f32>> {
    BESSEL.get_or_init(|| {
        let mut table = vec![vec![0f32; 4802]; 12];
        for n in 0..12 {
            for i in 0..4802 {
                let x = i as f64 * 0.01;
                let mut sum = 0.0;
                for q in 0..=96 {
                    let t = PI * q as f64 / 96.0;
                    sum += if q == 0 || q == 96 { 0.5 } else { 1.0 }
                        * (n as f64 * t - x * t.sin()).cos();
                }
                table[n][i] = (sum / 96.0) as f32;
            }
        }
        table
    })
}
fn bj(n: usize, x: f64) -> f64 {
    let t = x / 0.01;
    let i = t as usize;
    if x < 0.0 || i >= 4801 {
        return 0.0;
    }
    let row = &bessel()[n];
    row[i] as f64 + (row[i + 1] - row[i]) as f64 * (t - i as f64)
}
fn circle_modes() -> &'static Vec<Mode> {
    CIRCLE.get_or_init(|| {
        let table = bessel();
        let mut modes = vec![];
        for n in 0..11 {
            let row = &table[n];
            let derivative = |i: usize| {
                if n == 0 {
                    -table[1][i]
                } else {
                    (table[n - 1][i] - table[n + 1][i]) / 2.0
                }
            };
            let mut k = 0;
            let mut most = 0f32;
            let mut previous = derivative(1);
            for i in 2..row.len() {
                if k >= 6 {
                    break;
                }
                most = most.max(row[i].abs());
                let current = derivative(i);
                if previous * current < 0.0 {
                    let zero =
                        (i as f64 - 1.0 + previous as f64 / (previous - current) as f64) * 0.01;
                    if zero > if n > 0 { n as f64 + 0.3 } else { 0.5 } {
                        k += 1;
                        let mut mode = Mode::plain(zero, n, 0, 0);
                        mode.j = zero;
                        mode.max = most;
                        modes.push(mode);
                    }
                }
                previous = current;
            }
        }
        modes
    })
}
fn select_mode(shape: &Shape, midi: i32) -> Mode {
    let target = PI * (440.0 * 2f64.powf((midi - 69) as f64 / 12.0) / 35.0).sqrt();
    let mut list = vec![];
    match shape.kind {
        Kind::Polygon => list.extend_from_slice(&polygons()[&shape.sides].modes),
        Kind::Circle => list.extend_from_slice(circle_modes()),
        Kind::Square => {
            for n in 1..=16 {
                for m in 0..n {
                    for s in [-1, 1] {
                        list.push(Mode::plain(PI * ((n * n + m * m) as f64).sqrt(), n, m, s));
                    }
                }
            }
        }
        Kind::Line => {
            for n in 0..=24 {
                for m in 0..=3 {
                    if n == 0 && m == 0 {
                        continue;
                    }
                    list.push(Mode::plain(
                        PI * (n as f64 * n as f64 / 4.0
                            + m as f64 * m as f64 / (4.0 * 0.22 * 0.22))
                            .sqrt(),
                        n,
                        m,
                        0,
                    ));
                }
            }
        }
    }
    let penalty = if shape.kind == Kind::Polygon && shape.sides <= 8 {
        0.08
    } else {
        0.0
    };
    let cost = |mode: &Mode| {
        (mode.kappa / target).ln().abs() + if mode.partner >= 0 { penalty } else { 0.0 }
    };
    let best = list.iter().map(cost).fold(f64::INFINITY, f64::min);
    let mut candidates: Vec<_> = list
        .into_iter()
        .filter(|m| cost(m) <= best + 0.03)
        .collect();
    candidates.sort_by(|a, b| a.kappa.total_cmp(&b.kappa));
    candidates[midi.rem_euclid(candidates.len() as i32) as usize]
}
#[derive(Clone)]
struct Voice {
    midi: i32,
    mode: Mode,
    weight: f64,
    target: f64,
    phi: f64,
}
#[derive(Clone, Copy)]
struct Term {
    w: f64,
    c1: f64,
    c2: f64,
    mode: Mode,
}
fn chebyshev(c: f64, s: f64, n: usize) -> ([f64; 20], [f64; 20]) {
    let (mut cc, mut ss) = ([0.0; 20], [0.0; 20]);
    cc[0] = 1.0;
    cc[1] = c;
    ss[1] = s;
    for k in 2..=n {
        cc[k] = 2.0 * c * cc[k - 1] - cc[k - 2];
        ss[k] = 2.0 * c * ss[k - 1] - ss[k - 2];
    }
    (cc, ss)
}
struct Field {
    kind: Kind,
    terms: Vec<Term>,
    kappa: f64,
    max_n: usize,
}
impl Field {
    fn prepare(shape: &Shape, voices: &[Voice]) -> Self {
        let total = voices
            .iter()
            .filter(|v| v.weight >= 0.003)
            .take(8)
            .map(|v| v.weight)
            .sum::<f64>()
            .max(1e-3);
        let mut terms = vec![];
        let mut kappa = 3f64;
        for v in voices.iter().filter(|v| v.weight >= 0.003).take(8) {
            let (c, s) = (v.phi.cos(), v.phi.sin());
            let k = 1.0 / (c.abs() + s.abs());
            let mut term = Term {
                w: v.weight / total,
                c1: c * k,
                c2: s * k,
                mode: v.mode,
            };
            kappa = kappa.max(v.mode.kappa);
            if shape.kind == Kind::Circle {
                term.w /= v.mode.max as f64;
                term.c1 = if v.mode.n == 0 { 1.0 } else { c };
                term.c2 = if v.mode.n == 0 { 0.0 } else { s };
            } else if shape.kind == Kind::Polygon && v.mode.partner < 0 {
                term.c1 = 1.0;
                term.c2 = 0.0;
            }
            terms.push(term);
        }
        let max_n = terms
            .iter()
            .map(|t| t.mode.n.max(t.mode.m))
            .max()
            .unwrap_or(1)
            .min(19);
        Self {
            kind: shape.kind,
            terms,
            kappa,
            max_n,
        }
    }
    fn evaluate(&self, x: f64, y: f64, gradient: bool) -> (f64, f64, f64) {
        let square = if self.kind == Kind::Square {
            Some((
                chebyshev((PI * x).cos(), (PI * x).sin(), self.max_n),
                chebyshev((PI * y).cos(), (PI * y).sin(), self.max_n),
            ))
        } else {
            None
        };
        let (mut z, mut gx, mut gy) = (0.0, 0.0, 0.0);
        for term in &self.terms {
            let m = term.mode;
            let (w, a, b) = (term.w, term.c1, term.c2);
            match self.kind {
                Kind::Square => {
                    let ((cx, sx), (cy, sy)) = square.as_ref().unwrap();
                    let (n, m) = (m.n, m.m);
                    z += w * (a * cx[n] * cy[m] + b * cx[m] * cy[n]);
                    if gradient {
                        gx -=
                            w * PI * (a * n as f64 * sx[n] * cy[m] + b * m as f64 * sx[m] * cy[n]);
                        gy -=
                            w * PI * (a * m as f64 * cx[n] * sy[m] + b * n as f64 * cx[m] * sy[n]);
                    }
                }
                Kind::Line => {
                    let (a, b) = (m.n as f64 * PI / 2.0, m.m as f64 * PI / 0.44);
                    let (px, py) = (a * (x + 1.0), b * (y + 0.22));
                    z += w * px.cos() * py.cos();
                    if gradient {
                        gx -= w * a * px.sin() * py.cos();
                        gy -= w * b * px.cos() * py.sin();
                    }
                }
                Kind::Circle => {
                    let r = (x * x + y * y).sqrt();
                    let theta = y.atan2(x);
                    let angle = m.n as f64 * theta;
                    let angular = angle.cos() * a + angle.sin() * b;
                    let jn = bj(m.n, m.j * r);
                    z += w * jn * angular;
                    if gradient {
                        let jp = if m.n == 0 {
                            -bj(1, m.j * r)
                        } else {
                            (bj(m.n - 1, m.j * r) - bj(m.n + 1, m.j * r)) / 2.0
                        };
                        let dr = w * m.j * jp * angular;
                        let dt = -w * m.n as f64 * jn * (angle.sin() * a - angle.cos() * b);
                        let (c1, s1) = if r > 1e-9 { (x / r, y / r) } else { (1.0, 0.0) };
                        let ir = if r > 1e-6 { 1.0 / r } else { 0.0 };
                        gx += c1 * dr - s1 * ir * dt;
                        gy += s1 * dr + c1 * ir * dt;
                    }
                }
                Kind::Polygon => {
                    let p = &polygons()[&m.poly];
                    let h = (p.r - 1) as f64 / 2.0;
                    let fx = ((x + 1.0) * h).clamp(0.0, p.r as f64 - 1.0001);
                    let fy = ((1.0 - y) * h).clamp(0.0, p.r as f64 - 1.0001);
                    let (i, j) = (fx as usize, fy as usize);
                    let (tx, ty) = (fx - i as f64, fy - j as f64);
                    let index = j * p.r + i;
                    let fetch = |at: usize| {
                        let v = a * p.data[m.index * p.r * p.r + at] as f64;
                        if m.partner >= 0 {
                            v + b * p.data[m.partner as usize * p.r * p.r + at] as f64
                        } else {
                            v
                        }
                    };
                    let (v00, v10, v01, v11) = (
                        fetch(index),
                        fetch(index + 1),
                        fetch(index + p.r),
                        fetch(index + p.r + 1),
                    );
                    let top = v00 + (v10 - v00) * tx;
                    let bottom = v01 + (v11 - v01) * tx;
                    let weight = w / 127.0;
                    z += weight * (top + (bottom - top) * ty);
                    if gradient {
                        gx += weight * ((v10 - v00) * (1.0 - ty) + (v11 - v01) * ty) * h;
                        gy -= weight * (bottom - top) * h;
                    }
                }
            }
        }
        (z, gx, gy)
    }
}
#[derive(Clone)]
struct Grain {
    x: f32,
    y: f32,
    height: f32,
    vertical: f32,
    vx: f32,
    vy: f32,
    size: f32,
    tone: bool,
}
fn sprinkle(grain: &mut Grain, shape: &Shape, rng: &mut Random, first: bool) {
    let (x, y) = shape.sprinkle(rng);
    grain.x = x as f32;
    grain.y = y as f32;
    grain.height = ((if first {
        0.08 + rng.next() * 0.92
    } else {
        0.35 + rng.next() * 0.65
    }) * 0.45) as f32;
    grain.vertical = 0.0;
    grain.vx = ((rng.next() - 0.5) * 0.08) as f32;
    grain.vy = ((rng.next() - 0.5) * 0.08) as f32;
}
fn cell(x: f64, y: f64) -> usize {
    (((x + 1.0) * 40.0) as i32).clamp(0, 79) as usize
        + 80 * (((y + 1.0) * 40.0) as i32).clamp(0, 79) as usize
}
pub struct Chladni {
    shape: Shape,
    rng: Random,
    voices: Vec<Voice>,
    notes: BTreeMap<i32, f64>,
    cache: HashMap<i32, Mode>,
    energy: f64,
    clock: f64,
    last_onset: f64,
    pub vibration: f64,
    grains: Vec<Grain>,
    crowd: Vec<u16>,
    nodal: Vec<f32>,
    frame: u64,
    nodal_cells: usize,
}
impl Default for Chladni {
    fn default() -> Self {
        Self {
            shape: Shape::new(24),
            rng: Random::default(),
            voices: vec![],
            notes: BTreeMap::new(),
            cache: HashMap::new(),
            energy: 0.0,
            clock: 0.0,
            last_onset: -9.0,
            vibration: 0.0,
            grains: vec![],
            crowd: vec![0; 6400],
            nodal: vec![0.0; 6561],
            frame: 0,
            nodal_cells: 0,
        }
    }
}
impl Chladni {
    pub fn settled(&self) -> bool {
        self.vibration <= 1e-3
            && !self
                .grains
                .iter()
                .any(|g| g.height > 0.0 || g.vertical > 0.0)
    }
    pub fn reset(&mut self) {
        self.voices.clear();
        self.notes.clear();
        self.energy = 0.0;
        self.last_onset = -9.0;
        self.vibration = 0.0;
        for grain in &mut self.grains {
            sprinkle(grain, &self.shape, &mut self.rng, true);
        }
    }

    pub fn configure(&mut self, sides: i32, count: usize) {
        if sides != self.shape.sides {
            self.shape = Shape::new(sides);
            self.cache.clear();
            for voice in &mut self.voices {
                voice.mode = select_mode(&self.shape, voice.midi);
                voice.phi = voice.mode.phi();
            }
            for grain in &mut self.grains {
                if !self.shape.inside(grain.x as f64, grain.y as f64) {
                    sprinkle(grain, &self.shape, &mut self.rng, false);
                }
            }
            self.nodal_cells = 0;
        }
        let count = count.clamp(600, 12000);
        self.grains.truncate(count);
        while self.grains.len() < count {
            let mut grain = Grain {
                x: 0.0,
                y: 0.0,
                height: 0.0,
                vertical: 0.0,
                vx: 0.0,
                vy: 0.0,
                size: (0.7 + self.rng.next() * self.rng.next() * 1.4) as f32,
                tone: self.rng.next() < 0.28,
            };
            sprinkle(&mut grain, &self.shape, &mut self.rng, true);
            self.grains.push(grain);
        }
    }
    fn new_voice(&mut self, midi: i32, weight: f64, target: f64) -> Voice {
        let mode = *self
            .cache
            .entry(midi)
            .or_insert_with(|| select_mode(&self.shape, midi));
        Voice {
            midi,
            mode,
            weight,
            target,
            phi: mode.phi(),
        }
    }
    pub fn update(&mut self, audio: &AudioSnapshot, seconds: f64) {
        let dt = seconds.clamp(0.0, 0.1);
        self.clock += dt;
        if (audio.beat > 0.3 || audio.onset > 0.6) && self.clock - self.last_onset > 0.22 {
            self.last_onset = self.clock;
        }
        if self.voices.is_empty() {
            let voice = self.new_voice(57, 1.0, 1.0);
            self.voices.push(voice);
        }
        let bands = &audio.levels;
        let dx = (band_frequency(1) / band_frequency(0)).log2();
        let band_x: Vec<_> = (0..64)
            .map(|b| ((band_frequency(b) * band_frequency(b + 1)).sqrt() / 440.0).log2())
            .collect();
        let mut peaks = vec![];
        for m in 1usize..63 {
            let v = bands[m];
            if v < 0.05
                || v < bands[m - 1]
                || v < bands[m + 1]
                || m >= 2 && v < bands[m - 2]
                || m + 2 < 64 && v < bands[m + 2]
            {
                continue;
            }
            let (mut left, mut right) = (v, v);
            for j in (m.saturating_sub(3)..m).rev() {
                if bands[j] > v {
                    break;
                }
                left = left.min(bands[j]);
            }
            for j in m + 1..=(m + 3).min(63) {
                if bands[j] > v {
                    break;
                }
                right = right.min(bands[j]);
            }
            let prominence = v - left.max(right);
            if prominence < 0.03 {
                continue;
            }
            let den = bands[m - 1] - 2.0 * v + bands[m + 1];
            let p = if den < 0.0 {
                (0.5 * (bands[m - 1] - bands[m + 1]) / den).clamp(-0.5, 0.5)
            } else {
                0.0
            };
            let mu = band_x[m] + p as f64 * dx;
            if mu > -2.65 && mu < 2.2 {
                peaks.push((mu, prominence as f64));
            }
        }
        self.notes.retain(|_, energy| {
            *energy *= (-dt).exp();
            *energy >= 1e-4
        });
        peaks.sort_by(|a, b| b.1.total_cmp(&a.1));
        for (mu, prominence) in peaks.into_iter().take(6) {
            let midi = (69.0 + 12.0 * mu).round_ties_even() as i32;
            let band = (((mu - band_x[0]) / dx).round_ties_even() as i32).clamp(0, 63) as usize;
            *self.notes.entry(midi).or_default() +=
                prominence * bands[band].clamp(0.0, 1.0) as f64 * dt * 4.0;
        }
        if let Some((&best, _)) = self.notes.iter().max_by(|a, b| a.1.total_cmp(b.1)) {
            let current = self.voices.iter().find(|v| v.target > 0.0);
            let best = if let Some(current) = current {
                if current.midi != best
                    && self.notes.get(&current.midi).copied().unwrap_or(0.0) * 1.15
                        >= self.notes[&best]
                {
                    current.midi
                } else {
                    best
                }
            } else {
                best
            };
            for voice in &mut self.voices {
                voice.target = 0.0;
            }
            if let Some(chosen) = self.voices.iter_mut().find(|v| v.midi == best) {
                chosen.target = 1.0
            } else {
                let voice = self.new_voice(best, 0.0, 1.0);
                self.voices.push(voice);
            }
        }
        let up = 1.0 - 0.94f64.powf(dt * 60.0);
        let down = 1.0 - 0.95f64.powf(dt * 60.0);
        for voice in &mut self.voices {
            voice.weight += (voice.target - voice.weight)
                * if voice.target > voice.weight {
                    up
                } else {
                    down
                };
        }
        self.voices.retain(|v| v.target > 0.0 || v.weight > 0.004);
        let mean = bands.iter().map(|v| v.clamp(0.0, 1.0) as f64).sum::<f64>() / 64.0;
        self.energy += (mean - self.energy) * (1.0 - 0.9f64.powf(dt * 60.0));
        let beat = (-(self.clock - self.last_onset).max(0.0) * 7.0).exp();
        self.vibration = ((self.energy - 0.12) * 2.4)
            .max(0.0)
            .add(0.7 * beat)
            .min(2.4);
        let field = Field::prepare(&self.shape, &self.voices);
        self.step(dt, &field);
    }
    fn count_nodal(&mut self, field: &Field) -> usize {
        for j in 0..81 {
            for i in 0..81 {
                self.nodal[j * 81 + i] = field
                    .evaluate(
                        -1.0 + 2.0 * i as f64 / 80.0,
                        -1.0 + 2.0 * j as f64 / 80.0,
                        false,
                    )
                    .0 as f32;
            }
        }
        let mut count = 0;
        for j in 0..80 {
            for i in 0..80 {
                if !self.shape.inside(
                    -1.0 + 2.0 * (i as f64 + 0.5) / 80.0,
                    -1.0 + 2.0 * (j as f64 + 0.5) / 80.0,
                ) {
                    continue;
                }
                let a = self.nodal[j * 81 + i];
                let b = self.nodal[j * 81 + i + 1];
                let e = self.nodal[(j + 1) * 81 + i];
                let f = self.nodal[(j + 1) * 81 + i + 1];
                if a.min(b).min(e).min(f) < 0.0 && a.max(b).max(e).max(f) > 0.0 {
                    count += 1
                }
            }
        }
        count
    }
    fn step(&mut self, dt: f64, field: &Field) {
        let d = dt.min(1.0 / 30.0);
        self.crowd.fill(0);
        let mut ground = 0;
        for grain in &self.grains {
            if grain.height <= 0.0 {
                self.crowd[cell(grain.x as f64, grain.y as f64)] += 1;
                ground += 1;
            }
        }
        if self.frame % 4 == 0 || self.nodal_cells == 0 {
            self.nodal_cells = self.count_nodal(field);
        }
        self.frame += 1;
        let cap = (1.5 * ground as f64 / self.nodal_cells.max(20) as f64).max(4.0);
        let spill = 6.0 * d * self.vibration.min(1.0);
        let pull = 1.0 - (-4.0 * self.vibration * d).exp();
        let jitter = 1.4 * self.vibration * d;
        for grain in &mut self.grains {
            let (mut x, mut y) = (grain.x as f64, grain.y as f64);
            if grain.height > 0.0 || grain.vertical > 0.0 {
                x += grain.vx as f64 * d;
                y += grain.vy as f64 * d;
                grain.vertical -= (24.0 * d) as f32;
                grain.height += (grain.vertical as f64 * d) as f32;
                if grain.height <= 0.0 {
                    grain.height = 0.0;
                    grain.vertical = 0.0;
                    grain.vx = 0.0;
                    grain.vy = 0.0;
                }
            } else if self.vibration > 0.0 {
                let (z, gx, gy) = field.evaluate(x, y, true);
                let amp = self.vibration * z.abs();
                let random = self.rng.next();
                let hop = if amp > 0.04 {
                    (amp - 0.04) * 30.0 * d
                } else {
                    0.0
                };
                let crowd = self.crowd[cell(x, y)] as f64;
                let overflow = if crowd > cap {
                    (crowd - cap) / crowd * spill
                } else {
                    0.0
                };
                if random < hop {
                    let angle = self.rng.next() * TAU;
                    let u = 0.9 * (0.3 + 0.7 * self.rng.next()) * amp.max(0.15);
                    grain.vertical = (1.1 * (0.5 + self.rng.next()) * amp.max(0.05).sqrt()) as f32;
                    grain.height = 1e-4;
                    grain.vx = (angle.cos() * u) as f32;
                    grain.vy = (angle.sin() * u) as f32;
                } else if random < hop + overflow {
                    let g = (gx * gx + gy * gy).sqrt().max(1e-30);
                    let sign = if self.rng.next() < 0.5 { -1.0 } else { 1.0 };
                    let twist = (self.rng.next() - 0.5) * 0.8;
                    let (c, s) = (twist.cos(), twist.sin());
                    let (nx, ny) = (gx / g * sign, gy / g * sign);
                    let distance = (0.45 + 0.3 * self.rng.next()) * PI / field.kappa;
                    let v0 = 0.6 + 0.2 * self.rng.next();
                    let u = distance / (2.0 * v0 / 24.0);
                    grain.vertical = v0 as f32;
                    grain.height = 1e-4;
                    grain.vx = ((nx * c - ny * s) * u) as f32;
                    grain.vy = ((nx * s + ny * c) * u) as f32;
                } else {
                    let g2 = gx * gx + gy * gy;
                    if g2 > 1e-6 {
                        let g = g2.sqrt();
                        let mut s = -z / g2 * pull;
                        if s.abs() * g > 0.012 {
                            s = 0.012 * s.signum() / g;
                        }
                        x += gx * s;
                        y += gy * s;
                        let along = (self.rng.next() - 0.5) * jitter / g;
                        x -= gy * along;
                        y += gx * along;
                    }
                }
            }
            if !self.shape.inside(x, y) {
                if grain.height > 0.0 {
                    sprinkle(grain, &self.shape, &mut self.rng, false);
                    continue;
                }
                self.shape.clamp(&mut x, &mut y);
            }
            grain.x = x as f32;
            grain.y = y as f32;
        }
    }
    pub fn draw_scaled(&self, c: &mut Canvas, unit: f64) {
        if unit <= 0.001 {
            return;
        }
        c.flush();
        let half = 84.0 * unit;
        let centre = (c.width / 2) as f64;
        let base = unit;
        for pass in 0..2 {
            for grain in &self.grains {
                let height = grain.height as f64;
                let x = centre + grain.x as f64 * half;
                let y = centre - (grain.y as f64 - self.shape.offset_y) * half;
                let r = (base * grain.size as f64 * (1.0 + (height * 2.4).min(0.8))).max(2.0);
                if pass == 0 {
                    let off = (0.9 * unit).max(1.0) + (height * half * 0.4).min(11.0 * unit);
                    fill_rect(
                        c,
                        x - r / 2.0 + off * 0.7,
                        y - r / 2.0 + off,
                        r,
                        [34, 28, 20],
                        0.55,
                    );
                } else {
                    fill_rect(
                        c,
                        x - r / 2.0,
                        y - r / 2.0,
                        r,
                        [222, 210, 184],
                        if grain.tone { 0.72 } else { 0.96 },
                    );
                }
            }
        }
    }
}
use std::ops::Add;
fn fill_rect(c: &mut Canvas, x: f64, y: f64, size: f64, rgb: [u32; 3], alpha: f64) {
    let x0 = x.round_ties_even() as i32;
    let y0 = y.round_ties_even() as i32;
    let x1 = (x + size).round_ties_even() as i32;
    let y1 = (y + size).round_ties_even() as i32;
    let (x1, y1) = (
        x1.max(x0 + 1).min(c.width as i32),
        y1.max(y0 + 1).min(c.height as i32),
    );
    let a = (alpha * 255.0).round_ties_even() as u32;
    let keep = 255 - a;
    let src = [rgb[2] * a / 255, rgb[1] * a / 255, rgb[0] * a / 255, a];
    for y in y0.max(0)..y1 {
        for x in x0.max(0)..x1 {
            let index = (y as usize * c.width as usize + x as usize) * 4;
            for ch in 0..4 {
                c.pixels[index + ch] =
                    (src[ch] + c.pixels[index + ch] as u32 * keep / 255).min(255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finite_element_assets_include_all_polygon_shapes() {
        for sides in [3, 5, 6, 7, 8, 9, 10, 12, 16, 24] {
            let p = &polygons()[&sides];
            assert!(p.r >= 32);
            assert!(!p.modes.is_empty());
            let shape = Shape::new(sides);
            let mode = select_mode(&shape, 57);
            let f = Field::prepare(
                &shape,
                &[Voice {
                    midi: 57,
                    mode,
                    weight: 1.0,
                    target: 1.0,
                    phi: mode.phi(),
                }],
            );
            let (z, gx, gy) = f.evaluate(0.13, 0.11, true);
            assert!(z.is_finite() && gx.is_finite() && gy.is_finite());
        }
    }
    #[test]
    fn sand_settles_without_a_drawn_plate() {
        let mut model = Chladni::default();
        model.configure(24, 600);
        let audio = AudioSnapshot::default();
        for _ in 0..120 {
            model.update(&audio, 1.0 / 60.0);
        }
        assert!(model.grains.iter().all(|g| g.height == 0.0));
        assert!(model.vibration < 1e-3);
    }
}
