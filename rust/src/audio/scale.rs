//! Original 10 ms, dual-resolution, A-weighted eighteen-part disc hit analysis.
use super::{fft, Complex, SAMPLE_RATE};
const HOP: usize = 441;
const FINE: usize = 2048;
struct Shaper {
    size: usize,
    left: Vec<Complex>,
    right: Vec<Complex>,
    weights: Vec<f32>,
    analysis: Vec<f32>,
    shaped: Vec<f32>,
    previous: Vec<f32>,
    loudest: f32,
}
impl Shaper {
    fn new(size: usize) -> Self {
        let mut weights = vec![];
        let a = 12194.217f64.powi(2);
        let b = 20.598997f64.powi(2);
        let c = 107.65265f64.powi(2);
        let d = 737.86223f64.powi(2);
        let mut highest = 0f64;
        for k in 0..size / 2 {
            let f2 = (k as f64 * SAMPLE_RATE as f64 / size as f64).powi(2);
            let gain = 1.2589 * a * f2 * f2 / ((f2 + b) * ((f2 + c) * (f2 + d)).sqrt() * (f2 + a));
            highest = highest.max(gain);
            weights.push(highest.max(0.5) as f32);
        }
        Self {
            size,
            left: vec![Complex::default(); size],
            right: vec![Complex::default(); size],
            weights,
            analysis: vec![0.0; size / 2],
            shaped: vec![0.0; size / 2],
            previous: vec![0.0; size / 2],
            loudest: 0.0,
        }
    }
    fn transform(&mut self, left: &[f32], right: &[f32], silent: bool) {
        if !silent {
            fft(&left[left.len() - self.size..], &mut self.left);
            fft(&right[right.len() - self.size..], &mut self.right);
        }
        self.previous.copy_from_slice(&self.shaped);
        self.loudest = 0.0;
        let analysis_keep = 0.5f64.powf(0.01 / (1024.0 / 48000.0)) as f32;
        let rise_keep = 0.5f64.powf(0.01 / (1.0 / 60.0)) as f32;
        let fall_keep = 0.7f64.powf(0.01 / (1.0 / 60.0)) as f32;
        for k in 0..self.shaped.len() {
            let l = self.left[k];
            let r = self.right[k];
            let amplitude = if silent {
                0.0
            } else {
                (10.0 * (l.r * l.r + l.i * l.i + r.r * r.r + r.i * r.i).sqrt()) as f32
            };
            let weighted = amplitude * self.weights[k];
            self.analysis[k] = weighted * (1.0 - analysis_keep) + self.analysis[k] * analysis_keep;
            self.loudest = self.loudest.max(self.analysis[k]);
            let x = if self.analysis[k] > 1.0 {
                1.0 + (self.analysis[k] - 1.0) * 0.25
            } else {
                self.analysis[k]
            }
            .powf(1.5);
            let keep = if x > self.shaped[k] {
                rise_keep
            } else {
                fall_keep
            };
            self.shaped[k] = x * (1.0 - keep) + self.shaped[k] * keep;
        }
    }
    fn clear(&mut self) {
        self.analysis.fill(0.0);
        self.shaped.fill(0.0);
        self.previous.fill(0.0);
        self.loudest = 0.0;
    }
}
pub struct ScaleSpectrum {
    coarse: Shaper,
    fine: Shaper,
    left: Vec<f32>,
    right: Vec<f32>,
    filled: usize,
    zero_run: usize,
    before: [f64; 18],
    peak: [f64; 18],
    usual: [f64; 18],
    level: [f64; 18],
    last_hit: [i64; 18],
    hits: [f32; 18],
    beside: [f64; 18],
    beside_before: [f64; 18],
    beside_earlier: [f64; 18],
    has_previous: bool,
    heard: usize,
    quiet: usize,
    frames: i64,
}
impl Default for ScaleSpectrum {
    fn default() -> Self {
        Self {
            coarse: Shaper::new(1024),
            fine: Shaper::new(2048),
            left: vec![0.0; FINE],
            right: vec![0.0; FINE],
            filled: 0,
            zero_run: 0,
            before: [0.0; 18],
            peak: [0.0; 18],
            usual: [0.0; 18],
            level: [0.0; 18],
            last_hit: [0; 18],
            hits: [0.0; 18],
            beside: [0.0; 18],
            beside_before: [0.0; 18],
            beside_earlier: [0.0; 18],
            has_previous: false,
            heard: 0,
            quiet: 0,
            frames: 0,
        }
    }
}
impl ScaleSpectrum {
    pub fn feed(&mut self, stereo: &[f32], silent: bool) {
        for pair in stereo.chunks_exact(2) {
            let l = if !silent && pair[0].is_finite() {
                pair[0]
            } else {
                0.0
            };
            let r = if !silent && pair[1].is_finite() {
                pair[1]
            } else {
                0.0
            };
            self.left[self.filled] = l;
            self.right[self.filled] = r;
            self.filled += 1;
            self.zero_run = if l == 0.0 && r == 0.0 {
                (self.zero_run + 1).min(FINE)
            } else {
                0
            };
            if self.filled < FINE {
                continue;
            }
            let quiet = self.zero_run >= FINE;
            self.coarse.transform(&self.left, &self.right, quiet);
            self.fine.transform(&self.left, &self.right, quiet);
            self.find_hits(self.coarse.loudest.max(self.fine.loudest) >= 1e-3);
            self.has_previous = true;
            self.frames += 1;
            self.left.copy_within(HOP.., 0);
            self.right.copy_within(HOP.., 0);
            self.filled = FINE - HOP;
        }
    }
    fn find_hits(&mut self, sounding: bool) {
        if sounding {
            self.quiet = 0;
            self.heard = (self.heard + 1).min(21);
        } else {
            self.quiet = (self.quiet + 1).min(100);
            if self.quiet >= 100 {
                self.heard = 0;
            }
        }
        let mut rises = [0f32; 18];
        let mut falls = [0f32; 18];
        let mut levels = [0f64; 18];
        for part in 0usize..18 {
            let low = super::range_edge(part);
            let high = super::range_edge(part + 1);
            let shaper = if high <= 880.0 + 1e-6 {
                &self.fine
            } else {
                &self.coarse
            };
            let bin_hz = SAMPLE_RATE as f64 / shaper.size as f64;
            let first = (low / bin_hz).ceil() as usize;
            let end = ((high / bin_hz).ceil() as usize)
                .max(first + 1)
                .min(shaper.shaped.len());
            let (mut rise, mut fall, mut sum) = (0.0, 0.0, 0.0);
            for k in first..end {
                sum += shaper.shaped[k] as f64;
                if self.has_previous {
                    let change = shaper.shaped[k] - shaper.previous[k];
                    if change > 0.0 {
                        rise += change as f64
                    } else {
                        fall -= change as f64
                    }
                }
            }
            let n = (end - first) as f64;
            rises[part] = if sounding { (rise / n) as f32 } else { 0.0 };
            falls[part] = (fall / n) as f32;
            levels[part] = sum / n;
        }
        for part in 0usize..18 {
            let range = part / 2;
            let mut beside = 0f64;
            for other in (2 * range).saturating_sub(2)..(2 * range + 4).min(18) {
                if other / 2 != range {
                    beside = beside.max(rises[other].max(falls[other]) as f64);
                }
            }
            self.beside_earlier[part] = self.beside_before[part];
            self.beside_before[part] = self.beside[part];
            self.beside[part] = beside;
        }
        for part in 0usize..18 {
            let rise = rises[part] as f64;
            let peak = self.peak[part];
            let usual = self.usual[part];
            let floor = 0.02 * self.level[part] + 1e-6;
            let beside = self.beside[part]
                .max(self.beside_before[part])
                .max(self.beside_earlier[part]);
            let low = super::range_edge(part);
            let above = if low < 110.0 {
                3.4
            } else if low < 220.0 {
                3.0
            } else if low < 440.0 {
                2.4
            } else {
                2.2
            };
            let cooldown = if low < 110.0 {
                14
            } else if low < 220.0 {
                12
            } else {
                8
            };
            if self.heard > 20
                && peak >= self.before[part]
                && peak > rise
                && peak > usual * above + floor
                && peak >= 0.25 * beside
                && self.frames - 1 - self.last_hit[part] >= cooldown
            {
                self.last_hit[part] = self.frames - 1;
                let strength = ((peak - usual) / (8.0 * (usual + floor))).clamp(0.25, 4.0) as f32;
                self.hits[part] = self.hits[part].max(strength);
            }
            self.before[part] = peak;
            self.peak[part] = rise;
            let gain = 1.0 - (-1.0 / 150.0f64).exp();
            self.usual[part] += (rise - usual) * gain;
            self.level[part] += (levels[part] - self.level[part]) * gain;
        }
    }
    pub fn pause(&mut self) {
        self.filled = 0;
        self.zero_run = 0;
        self.has_previous = false;
        self.heard = 0;
        self.quiet = 0;
        self.coarse.clear();
        self.fine.clear();
        self.before.fill(0.0);
        self.peak.fill(0.0);
        self.hits.fill(0.0);
        self.beside.fill(0.0);
        self.beside_before.fill(0.0);
        self.beside_earlier.fill(0.0);
    }
    pub fn take_hits(&mut self) -> [f32; 18] {
        let hits = self.hits;
        self.hits.fill(0.0);
        hits
    }
}
