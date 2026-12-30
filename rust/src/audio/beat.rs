//! Original short-window broadband onset, tempo autocorrelation and phase prediction.
use super::{fft, Complex, SAMPLE_RATE};
const N: usize = 2048;
const HOP: usize = 441;
const BANDS: usize = 128;
const HISTORY: usize = 1000;
const FIRST: usize = 30;
const LAST: usize = 100;
const COMB: [(f64, f64); 6] = [
    (1.0, 1.0),
    (2.0, 0.5),
    (3.0, 0.33),
    (4.0, 0.25),
    (0.5, 0.5),
    (0.25, 0.25),
];
const KERNEL: [(i32, f64); 5] = [(-2, 0.25), (-1, 0.6), (0, 1.0), (1, 0.6), (2, 0.25)];
fn edge(b: usize) -> f64 {
    30.0 * (16000.0f64 / 30.0).powf(b as f64 / 128.0)
}
fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}
fn modulo(x: f64, m: f64) -> f64 {
    x - (x / m).floor() * m
}
fn interpolate(values: &[f64], x: f64) -> f64 {
    let x = x.clamp(0.0, (values.len() - 1) as f64);
    let i = (x as usize).min(values.len() - 2);
    values[i] + (values[i + 1] - values[i]) * (x - i as f64)
}
#[derive(Default)]
pub struct Pulse {
    pub beat: f32,
    pub onset: f32,
    pub period: f32,
}
pub struct BeatTracker {
    left: Vec<f32>,
    right: Vec<f32>,
    left_bins: Vec<Complex>,
    right_bins: Vec<Complex>,
    first: Vec<usize>,
    last: Vec<usize>,
    weights: Vec<Vec<f32>>,
    weight_sum: Vec<f32>,
    filled: usize,
    zero_run: usize,
    quiet_frames: usize,
    level: Vec<f32>,
    previous: Vec<f32>,
    onset_band: usize,
    has_previous: bool,
    peak: f32,
    loudness: f32,
    previous_loudest: f32,
    silent_frames: usize,
    strength: Vec<f32>,
    series: Vec<f64>,
    correlation: Vec<f64>,
    score: Vec<f64>,
    total: Vec<f64>,
    memory: Vec<f64>,
    prior: Vec<f64>,
    phase_score: Vec<f64>,
    resumed: i64,
    mean: f64,
    short_mean: f64,
    peak_mean: f64,
    period: f64,
    candidate: f64,
    candidate_seconds: f64,
    tempo_strength: f64,
    settling: f64,
    anchor: f64,
    last_fired: f64,
    last_onset: f64,
    rhythm: f32,
    pattern: [f64; 4],
    beat_index: u64,
    observe_at: f64,
    observe_slot: usize,
    frames: i64,
    beats: u64,
    onsets: u64,
    beat_strength: f32,
    onset_strength: f32,
    read_beats: u64,
    read_onsets: u64,
}
impl Default for BeatTracker {
    fn default() -> Self {
        let mut first = vec![];
        let mut last = vec![];
        let mut weights = vec![];
        let mut weight_sum = vec![];
        for band in 0..BANDS {
            let lower = edge(band) * N as f64 / SAMPLE_RATE as f64;
            let upper = edge(band + 1) * N as f64 / SAMPLE_RATE as f64;
            let f = (lower.floor() as usize).max(1);
            let l = (upper.ceil() as usize).min(N / 2);
            first.push(f);
            last.push(l);
            let w: Vec<_> = (f..=l)
                .map(|bin| {
                    (upper.min(bin as f64 + 0.5) - lower.max(bin as f64 - 0.5)).max(0.0) as f32
                })
                .collect();
            weight_sum.push(w.iter().sum());
            weights.push(w);
        }
        let onset_band = (0..128)
            .find(|b| (edge(*b) * edge(*b + 1)).sqrt() >= 150.0)
            .unwrap_or(128);
        let prior = (FIRST..=LAST)
            .map(|lag| {
                let octaves = (6000.0 / lag as f64 / 110.0).log2();
                (-0.5 * octaves * octaves / (0.7 * 0.7)).exp()
            })
            .collect();
        Self {
            left: vec![0.0; N],
            right: vec![0.0; N],
            left_bins: vec![Complex::default(); N],
            right_bins: vec![Complex::default(); N],
            first,
            last,
            weights,
            weight_sum,
            filled: 0,
            zero_run: 0,
            quiet_frames: 0,
            level: vec![0.0; BANDS],
            previous: vec![0.0; BANDS],
            onset_band,
            has_previous: false,
            peak: -200.0,
            loudness: -200.0,
            previous_loudest: -200.0,
            silent_frames: 0,
            strength: vec![0.0; HISTORY],
            series: vec![0.0; HISTORY],
            correlation: vec![0.0; 401],
            score: vec![0.0; 71],
            total: vec![0.0; 71],
            memory: vec![0.0; 71],
            prior,
            phase_score: vec![0.0; 102],
            resumed: 0,
            mean: 1e-3,
            short_mean: 0.0,
            peak_mean: 0.0,
            period: 0.0,
            candidate: 0.0,
            candidate_seconds: 0.0,
            tempo_strength: 0.0,
            settling: 0.0,
            anchor: f64::NAN,
            last_fired: f64::NEG_INFINITY,
            last_onset: f64::NEG_INFINITY,
            rhythm: 0.0,
            pattern: [0.0; 4],
            beat_index: 0,
            observe_at: f64::NAN,
            observe_slot: 0,
            frames: 0,
            beats: 0,
            onsets: 0,
            beat_strength: 0.0,
            onset_strength: 0.0,
            read_beats: 0,
            read_onsets: 0,
        }
    }
}
impl BeatTracker {
    fn trusted(&self) -> bool {
        self.period > 0.0
            && self.tempo_strength >= 0.15
            && !self.anchor.is_nan()
            && self.frames - self.resumed >= 200
    }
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
                (self.zero_run + 1).min(N)
            } else {
                0
            };
            if self.filled < N {
                continue;
            }
            let mut decibels = [-140f32; BANDS];
            if self.zero_run < N {
                fft(&self.left, &mut self.left_bins);
                fft(&self.right, &mut self.right_bins);
                for band in 0..BANDS {
                    let mut power = 0.0;
                    for bin in self.first[band]..=self.last[band] {
                        let l = self.left_bins[bin];
                        let r = self.right_bins[bin];
                        power += self.weights[band][bin - self.first[band]] as f64
                            * (l.r * l.r + l.i * l.i + r.r * r.r + r.i * r.i)
                            / 2.0;
                    }
                    decibels[band] = (10.0
                        * (16.0 * power / (self.weight_sum[band] as f64).max(1e-9) + 1e-14).log10())
                        as f32;
                }
            }
            self.push(&decibels);
            self.left.copy_within(HOP.., 0);
            self.right.copy_within(HOP.., 0);
            self.filled = N - HOP;
        }
    }
    pub fn pause(&mut self) {
        self.filled = 0;
        self.zero_run = 0;
        self.has_previous = false;
        self.strength.fill(0.0);
        self.anchor = f64::NAN;
        self.observe_at = f64::NAN;
        self.last_fired = f64::NEG_INFINITY;
        self.last_onset = f64::NEG_INFINITY;
        self.resumed = self.frames;
        self.mean = 1e-3;
        self.short_mean = 0.0;
    }
    pub fn push(&mut self, decibels: &[f32]) {
        let loudest = decibels.iter().copied().fold(-200f32, f32::max);
        self.peak = loudest.max(self.peak - 0.03);
        for k in 0..BANDS {
            self.level[k] = decibels[k].max(self.peak - 60.0) / 20.0;
        }
        let mut value = 0.0;
        if self.has_previous {
            let mut rise = 0.0;
            let mut rising = 0;
            for k in self.onset_band..BANDS {
                let reference = self.previous[k.saturating_sub(2)..=(k + 2).min(BANDS - 1)]
                    .iter()
                    .copied()
                    .fold(f32::NEG_INFINITY, f32::max);
                let up = self.level[k] - reference;
                if up <= 0.0 {
                    continue;
                }
                rise += up.min(0.6) as f64;
                if up > 0.05 {
                    rising += 1;
                }
            }
            let share = rising as f64 / (BANDS - self.onset_band) as f64;
            value = if self.previous_loudest < -65.0 {
                0.0
            } else {
                6.0 * (rise * share * share / 6.0).tanh()
            };
        }
        self.previous_loudest = loudest;
        self.previous.copy_from_slice(&self.level);
        self.has_previous = true;
        let now = self.frames;
        self.strength[now as usize % HISTORY] = value as f32;
        self.quiet_frames = if value as f32 == 0.0 {
            (self.quiet_frames + 1).min(HISTORY)
        } else {
            0
        };
        self.frames += 1;
        self.mean += (value - self.mean) * (1.0 - (-1.0 / 300.0f64).exp());
        self.short_mean += (value - self.short_mean) * (1.0 - (-1.0 / 100.0f64).exp());
        self.peak_mean *= (-1.0 / 300.0f64).exp();
        self.loudness += (loudest - self.loudness) * (1.0 - (-1.0 / 50.0f64).exp()) as f32;
        self.silent_frames = if self.loudness < -65.0 {
            (self.silent_frames + 1).min(201)
        } else {
            0
        };
        if self.silent_frames == 200 {
            self.strength.fill(0.0);
            self.resumed = self.frames;
            self.anchor = f64::NAN;
            self.period = 0.0;
            self.candidate = 0.0;
            for value in &mut self.memory {
                *value *= 0.5;
            }
            self.pattern.fill(0.0);
        }
        self.find_onset(now);
        if self.frames - self.resumed >= 250 && self.frames % 25 == 0 {
            self.find_tempo();
        }
        if self.period > 0.0 {
            self.find_phase(now);
        } else {
            self.rhythm *= (-1.0 / 50.0f64).exp() as f32;
        }
        self.observe(now);
        self.announce(now);
    }
    fn value(&self, frame: i64) -> f32 {
        if frame < 0
            || frame >= self.frames
            || frame < self.frames - HISTORY as i64
            || frame < self.resumed
        {
            0.0
        } else {
            self.strength[frame as usize % HISTORY]
        }
    }
    fn at(&self, frame: f64) -> f32 {
        let i = frame.floor() as i64;
        let f = frame - i as f64;
        (self.value(i) as f64 * (1.0 - f) + self.value(i + 1) as f64 * f) as f32
    }
    fn find_onset(&mut self, now: i64) {
        if now < 2 {
            return;
        }
        let (before, peak, after) = (self.value(now - 2), self.value(now - 1), self.value(now));
        if !(peak >= before
            && peak > after
            && peak as f64 > 2.0 * self.short_mean + 1e-4
            && peak as f64 > 0.3 * self.peak_mean
            && (now - 1) as f64 - self.last_onset >= 5.0)
        {
            return;
        }
        self.peak_mean = if self.peak_mean <= 0.0 {
            peak as f64
        } else {
            self.peak_mean + (peak as f64 - self.peak_mean) * 0.1
        };
        self.last_onset = (now - 1) as f64;
        self.onsets += 1;
        self.onset_strength = (peak as f64 / (1.5 * self.peak_mean)).clamp(0.1, 1.0) as f32;
        if !self.trusted()
            && self.onset_strength > 0.35
            && (now - 1) as f64 - self.last_fired >= 25.0
        {
            self.fire((now - 1) as f64, 0.7 * self.onset_strength);
        }
    }
    fn find_tempo(&mut self) {
        let n = (self.frames - self.resumed).min(HISTORY as i64) as usize;
        if self.quiet_frames >= n {
            self.tempo_strength = 0.0;
            return;
        }
        let mut mean = 0.0;
        for i in 0..n {
            self.series[i] = self.value(self.frames - n as i64 + i as i64) as f64;
            mean += self.series[i];
        }
        mean /= n as f64;
        for value in &mut self.series[..n] {
            *value -= mean;
        }
        let top = 400.min(n - 50);
        for lag in 0..=top {
            let mut sum = 0.0;
            for i in 0..n - lag {
                sum += self.series[i] * self.series[i + lag];
            }
            self.correlation[lag] = sum / (n - lag) as f64;
        }
        if self.correlation[0] <= 1e-12 {
            self.tempo_strength = 0.0;
            return;
        }
        for lag in (0..=top).rev() {
            self.correlation[lag] /= self.correlation[0];
        }
        let mut strength = 0f64;
        for j in 0..71 {
            let mut score = 0.0;
            for (multiple, weight) in COMB {
                let x = (FIRST + j) as f64 * multiple;
                let i = x as usize;
                if i + 1 > top {
                    continue;
                }
                score += weight
                    * (self.correlation[i]
                        + (self.correlation[i + 1] - self.correlation[i]) * (x - i as f64));
            }
            self.score[j] = score.max(0.0) * self.prior[j];
            strength = strength.max(self.score[j]);
        }
        self.tempo_strength = strength;
        if strength <= 1e-9 {
            return;
        }
        if strength > 0.15 {
            for j in 0..71 {
                self.memory[j] +=
                    (self.score[j] / strength - self.memory[j]) * (1.0 - (-0.25 / 20.0f64).exp());
            }
        }
        for j in 0..71 {
            self.total[j] = self.score[j] / strength + 0.8 * self.memory[j];
        }
        if strength < 0.15 {
            return;
        }
        let highest = self.total.iter().copied().fold(0f64, f64::max);
        let mut lags = vec![];
        for _ in 0..3 {
            let mut best = None;
            for j in 0..71 {
                if self.total[j] < 0.5 * highest
                    || j > 0 && self.total[j - 1] > self.total[j]
                    || j < 70 && self.total[j + 1] >= self.total[j]
                    || lags
                        .iter()
                        .any(|lag: &f64| (lag - (FIRST + j) as f64).abs() < 2.0)
                {
                    continue;
                }
                if best.is_none_or(|b| self.total[j] > self.total[b]) {
                    best = Some(j)
                }
            }
            let Some(best) = best else { break };
            let mut offset = 0.0;
            if best > 0 && best < 70 {
                let (a, b, c) = (self.total[best - 1], self.total[best], self.total[best + 1]);
                let curve = a - 2.0 * b + c;
                if curve != 0.0 {
                    offset = (0.5 * (a - c) / curve).clamp(-0.5, 0.5);
                }
            }
            lags.push(FIRST as f64 + best as f64 + offset);
        }
        if lags.is_empty() {
            return;
        }
        let peaks = lags.len();
        if self.period > 0.0 {
            lags.push(self.period);
        }
        let mut weights: Vec<_> = lags.iter().map(|lag| self.beat_evidence(*lag)).collect();
        let most = weights.iter().copied().fold(0f64, f64::max);
        for i in 0..lags.len() {
            weights[i] = interpolate(&self.total, lags[i] - FIRST as f64)
                * if most > 0.0 {
                    (weights[i] / most).sqrt()
                } else {
                    1.0
                };
        }
        let chosen = (0..peaks)
            .max_by(|a, b| weights[*a].total_cmp(&weights[*b]))
            .unwrap();
        let found = lags[chosen];
        if self.period == 0.0 {
            self.period = found;
            self.settling = 6.0;
            return;
        }
        self.settling = (self.settling - 0.25).max(0.0);
        if (found - self.period).abs() / self.period < 0.03 {
            self.period += (found - self.period) * 0.3;
            self.candidate = 0.0;
            return;
        }
        let settling = self.settling > 0.0;
        if weights[chosen] > weights[weights.len() - 1] * if settling { 1.0 } else { 1.1 } {
            if self.candidate > 0.0 && (found - self.candidate).abs() / self.candidate < 0.03 {
                self.candidate_seconds += 0.25;
            } else {
                self.candidate = found;
                self.candidate_seconds = 0.25;
            }
            if self.candidate_seconds >= if settling { 0.5 } else { 1.5 } {
                self.period = found;
                self.candidate = 0.0;
            }
        } else {
            self.candidate = 0.0;
        }
    }
    fn phase_norm(&self) -> f64 {
        let (mut norm, mut f) = (0.0, 1.0);
        for _ in 0..8 {
            norm += f;
            f *= 0.85;
        }
        norm * 2.65 * self.mean
    }
    fn phase_score(&self, now: i64, offset: usize, period: f64) -> f64 {
        let (mut sum, mut fade) = (0.0, 1.0);
        for j in 0..8 {
            let at = now as f64 - offset as f64 - j as f64 * period;
            for (shift, weight) in KERNEL {
                sum += fade * weight * self.at(at + shift as f64) as f64;
            }
            fade *= 0.85;
        }
        sum
    }
    fn beat_evidence(&self, period: f64) -> f64 {
        let now = self.frames - 1;
        let count = (period.ceil() as usize).min(102);
        let best = (0..count)
            .map(|k| self.phase_score(now, k, period))
            .fold(0f64, f64::max);
        best / self.phase_norm().max(1e-9)
    }
    fn find_phase(&mut self, now: i64) {
        let period = self.period;
        let count = (period.ceil() as usize).min(102);
        let (mut best, mut best_at) = (0.0, 0);
        for k in 0..count {
            let s = self.phase_score(now, k, period);
            self.phase_score[k] = s;
            if s > best {
                best = s;
                best_at = k;
            }
        }
        let evidence = best / self.phase_norm().max(1e-9);
        let mut played = 0;
        if !self.anchor.is_nan() {
            for j in 0..12 {
                let centre = (self.anchor - j as f64 * period).round_ties_even() as i64;
                let near = (centre - 3..=centre + 3)
                    .map(|f| self.value(f))
                    .fold(0f32, f32::max);
                if near as f64 >= 0.2f64.max(0.3 * self.peak_mean) {
                    played += 1;
                }
            }
        }
        let clear =
            smooth((evidence - 2.0) as f32 / 5.0) * smooth((played as f32 / 12.0 - 0.4) / 0.4);
        self.rhythm += (clear - self.rhythm) * (1.0 - (-1.0 / 50.0f64).exp()) as f32;
        if self.anchor.is_nan() {
            if best > 0.0 {
                self.anchor = now as f64 - best_at as f64;
            }
            return;
        }
        let predicted = modulo(now as f64 - self.anchor, period);
        if evidence < 3.0 {
            self.anchor = now as f64 - predicted;
            return;
        }
        best = -1.0;
        for k in 0..count {
            let distance =
                (modulo(k as f64 - predicted + period / 2.0, period) - period / 2.0).abs();
            let s = self.phase_score[k] * (0.35 + (-0.5 * distance * distance / 9.0).exp());
            if s > best {
                best = s;
                best_at = k;
            }
        }
        self.anchor = now as f64 - best_at as f64;
    }
    fn announce(&mut self, now: i64) {
        if !self.trusted() || self.loudness < -65.0 {
            return;
        }
        for due in [self.anchor, self.anchor + self.period] {
            if due <= self.last_fired + 0.75 * self.period {
                continue;
            }
            if now as f64 >= due - 3.0 {
                let sum = self.pattern.iter().sum::<f64>();
                let accent = if sum > 0.0 {
                    (self.pattern[self.beat_index as usize % 4] / (sum / 4.0)).clamp(0.75, 1.25)
                } else {
                    1.0
                };
                self.fire(
                    due,
                    ((0.3 + 0.7 * self.rhythm as f64) * accent).clamp(0.0, 1.0) as f32,
                );
            }
            return;
        }
    }
    fn fire(&mut self, due: f64, strength: f32) {
        self.last_fired = due;
        self.beat_strength = strength;
        self.beats += 1;
        self.observe_at = due + 4.0;
        self.observe_slot = self.beat_index as usize % 4;
        self.beat_index += 1;
    }
    fn observe(&mut self, now: i64) {
        if self.observe_at.is_nan() || (now as f64) < self.observe_at {
            return;
        }
        let centre = (self.observe_at - 4.0).round_ties_even() as i64;
        let peak = (centre - 3..=centre + 3)
            .map(|f| self.value(f))
            .fold(0f32, f32::max);
        self.pattern[self.observe_slot] += (peak as f64 - self.pattern[self.observe_slot]) * 0.5;
        self.observe_at = f64::NAN;
    }
    pub fn read(&mut self) -> Pulse {
        let pulse = Pulse {
            beat: if self.beats != self.read_beats {
                self.beat_strength
            } else {
                0.0
            },
            onset: if self.onsets != self.read_onsets {
                self.onset_strength
            } else {
                0.0
            },
            period: if self.trusted() {
                (self.period / 100.0) as f32
            } else {
                0.0
            },
        };
        self.read_beats = self.beats;
        self.read_onsets = self.onsets;
        pulse
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn broadband_clicks_establish_a_half_second_period() {
        let mut tracker = BeatTracker::default();
        for frame in 0..1000 {
            let phase = frame % 50;
            let db = (-18.0 - phase as f32 * 5.0).max(-50.0);
            tracker.push(&[db; 128]);
        }
        assert!(tracker.trusted());
        assert!((tracker.read().period - 0.5).abs() < 0.03);
    }
}
