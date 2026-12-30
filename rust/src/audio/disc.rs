//! Finite fracture envelopes, freshly generated native fracture geometry and glass rendering.
use super::AudioSnapshot;
use crate::platform::Canvas;
use serde::Deserialize;
use serde_json::Value;
#[derive(Clone, Deserialize)]
pub(super) struct Piece {
    pub(super) points: Vec<[f32; 2]>,
    pub(super) centre: [f32; 2],
    pub(super) shard: usize,
    pub(super) part: usize,
    pub(super) weight: f32,
    pub(super) seed: f32,
    pub(super) ooze: f32,
    pub(super) roots: Vec<[f32; 2]>,
    pub(super) rim: Vec<[f32; 2]>,
    pub(super) layer: u32,
}
#[derive(Clone, Deserialize)]
pub(super) struct Shard {
    pub(super) range: usize,
    pub(super) seed: f32,
}
pub(super) fn scatter(i: i32) -> f32 {
    let mut n = (i as u32).wrapping_mul(747796405).wrapping_add(2891336453);
    n = ((n >> ((n >> 28) + 4)) ^ n).wrapping_mul(277803737);
    ((n >> 22) ^ n) as f32 / u32::MAX as f32
}
fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}
#[derive(Clone, Copy, Default)]
struct Envelope {
    phase: u8,
    from: f32,
    peak: f32,
    t: f32,
    hang: f32,
    home: f32,
    settled: f32,
    pause: f32,
    hitch: bool,
    out: f32,
    floor: f32,
    relax: f32,
}
impl Envelope {
    fn hit(
        &mut self,
        strength: f32,
        current: f32,
        hang: f32,
        home: f32,
        hitch: bool,
        pause: f32,
        out: f32,
        floor: f32,
        relax: f32,
    ) {
        *self = Self {
            from: current,
            peak: current.max(strength),
            t: 0.0,
            phase: 1,
            hang,
            home,
            hitch,
            pause,
            out,
            floor: floor.min(current.max(strength)),
            relax,
            ..Default::default()
        };
    }
    fn hanging(&self, t: f32) -> f32 {
        if self.relax > 0.0 {
            self.floor + (self.peak - self.floor) * (1.0 - smooth((t / self.relax).min(1.0)))
        } else {
            self.peak * (1.0 - 0.06 * t / self.hang)
        }
    }
    fn step(&mut self, dt: f32, out: f32) {
        if self.phase == 0 {
            return;
        }
        self.t += dt;
        let out = if self.out > 0.0 { self.out } else { out };
        if self.phase == 1 && self.t >= out {
            self.phase = 2;
            self.t -= out
        }
        if self.phase == 2 && self.t >= self.hang {
            self.settled = self.hanging(self.hang);
            self.phase = 3;
            self.t -= self.hang
        }
        if self.phase == 3 && self.t >= self.home + if self.hitch { self.pause } else { 0.0 } {
            self.phase = 0;
            self.t = 0.0;
            self.peak = 0.0;
        }
    }
    fn value(&self, out: f32) -> f32 {
        match self.phase {
            1 => {
                let u = (self.t / if self.out > 0.0 { self.out } else { out }).min(1.0);
                self.from + (self.peak - self.from) * (1.0 - (1.0 - u).powi(3))
            }
            2 => self.hanging(self.t),
            3 => {
                if !self.hitch {
                    return self.settled * (1.0 - smooth(self.t / self.home));
                }
                let reach = 0.45 * self.home;
                let caught = 0.52 * self.settled;
                if self.t < reach {
                    self.settled - (self.settled - caught) * smooth(self.t / reach)
                } else if self.t < reach + self.pause {
                    caught
                } else {
                    caught * (1.0 - smooth((self.t - reach - self.pause) / (0.55 * self.home)))
                }
            }
            _ => 0.0,
        }
    }
}
struct MovingPiece {
    piece: Piece,
    envelope: Envelope,
    open: f32,
    pop: f32,
    target: f32,
}
impl MovingPiece {
    fn new(piece: Piece) -> Self {
        Self {
            piece,
            envelope: Default::default(),
            open: 0.0,
            pop: 0.0,
            target: 0.0,
        }
    }
}
pub struct Disc {
    frame: super::disc_layout::Frame,
    pieces: Vec<MovingPiece>,
    shards: Vec<Shard>,
    shard: [Envelope; 9],
    open: [f32; 9],
    broken: [u32; 9],
    kick: [bool; 9],
    last_hit: [f32; 9],
    interval: [f32; 9],
    drive: [f32; 9],
    steady: [u32; 9],
    held: [bool; 9],
    run: [u32; 9],
    run_start: [f32; 9],
    rest_until: [f32; 9],
    spent: [bool; 9],
    clock: f32,
    breaks: i32,
    moment_hit: [f32; 9],
    moment_stood: [f32; 9],
    moment_start: f32,
    in_moment: bool,
    moment_size: usize,
    past_at: [f32; 48],
    past_sum: [f32; 48],
    past: usize,
}
impl Default for Disc {
    fn default() -> Self {
        let frame = super::disc_layout::Frame::new(20260930);
        let pieces = (0..9)
            .flat_map(|g| frame.crack(g, 0))
            .map(MovingPiece::new)
            .collect();
        let shards = frame.shards.clone();
        Self {
            frame,
            pieces,
            shards,
            shard: [Envelope::default(); 9],
            open: [0.0; 9],
            broken: [0; 9],
            kick: [false; 9],
            last_hit: [f32::NEG_INFINITY; 9],
            interval: [0.0; 9],
            drive: [0.0; 9],
            steady: [0; 9],
            held: [false; 9],
            run: [0; 9],
            run_start: [0.0; 9],
            rest_until: [0.0; 9],
            spent: [false; 9],
            clock: 0.0,
            breaks: 0,
            moment_hit: [0.0; 9],
            moment_stood: [0.0; 9],
            moment_start: f32::NEG_INFINITY,
            in_moment: false,
            moment_size: 0,
            past_at: [0.0; 48],
            past_sum: [0.0; 48],
            past: 0,
        }
    }
}
impl Disc {
    pub fn whole(&self) -> bool {
        self.open.iter().all(|v| *v == 0.0) && self.pieces.iter().all(|p| p.open == 0.0)
    }
    pub fn reset(&mut self) {
        for p in &mut self.pieces {
            p.envelope = Default::default();
            p.open = 0.0;
            p.pop = 0.0;
            p.target = 0.0;
        }
        self.shard = [Envelope::default(); 9];
        self.open.fill(0.0);
        self.kick.fill(false);
        self.run.fill(0);
        self.interval.fill(0.0);
        self.drive.fill(0.0);
        self.steady.fill(0);
        self.held.fill(false);
        self.run_start.fill(0.0);
        self.rest_until.fill(0.0);
        self.spent.fill(false);
        self.last_hit.fill(f32::NEG_INFINITY);
        self.clock = 0.0;
        self.moment_hit.fill(0.0);
        self.moment_stood.fill(0.0);
        self.in_moment = false;
        self.moment_size = 0;
        self.moment_start = f32::NEG_INFINITY;
        self.past = 0;
    }
    fn busy(&self, s: usize) -> bool {
        self.kick[s]
            || self.shard[s].phase != 0 && (self.open[s] > 0.12 || self.shard[s].phase == 1)
    }
    fn hang(&self, s: usize) -> f32 {
        0.35 * (0.8 + 0.4 * self.shards[s].seed)
    }
    fn at_rest(&self, s: usize) -> bool {
        self.shard[s].phase == 0
            && self.open[s] <= 0.0
            && !self.pieces.iter().any(|p| {
                p.piece.shard == s
                    && (p.open > 0.0 || p.pop > 0.0 || p.target > 0.0 || p.envelope.phase != 0)
            })
    }
    fn break_out(&mut self, s: usize, reach: f32) {
        let before = self.broken[s];
        self.broken[s] = before.wrapping_add(1);
        if before > 0 && self.at_rest(s) {
            let fresh = self.frame.crack(s, self.broken[s]);
            self.pieces.retain(|p| p.piece.shard != s);
            self.pieces.extend(fresh.into_iter().map(MovingPiece::new));
            self.pieces.sort_by_key(|p| p.piece.shard);
        }
        self.breaks = self.breaks.wrapping_add(1);
        self.run[s] = 1;
        self.interval[s] = 0.0;
        self.steady[s] = 0;
        self.held[s] = false;
        self.last_hit[s] = self.clock;
        self.run_start[s] = self.clock;
        let seed = self.shards[s].seed;
        self.shard[s].hit(
            reach,
            self.open[s],
            self.hang(s),
            1.1 * (0.85 + 0.3 * seed),
            scatter(self.breaks.wrapping_mul(53).wrapping_add(s as i32)) < 0.5,
            0.2 + 0.1 * scatter(self.breaks.wrapping_mul(59).wrapping_add(s as i32)),
            0.0,
            0.0,
            0.0,
        );
        self.kick[s] = true;
    }
    fn break_hit(&mut self, s: usize, strength: f32, period: f32) {
        if strength < 0.25 || self.spent[s] || self.clock < self.rest_until[s] {
            return;
        }
        let reach = 0.55 + 0.45 * strength;
        let gap = if period > 0.0 {
            (2.2 * period).clamp(0.5, 1.6)
        } else {
            1.3
        };
        let since = self.clock - self.last_hit[s];
        let going = self.shard[s].phase != 0 && since <= gap;
        if going || self.busy(s) {
            self.run[s] = if going { (self.run[s] + 1).min(4) } else { 1 };
            if !going {
                self.interval[s] = 0.0;
                self.steady[s] = 0;
                self.drive[s] = strength;
            } else if since >= 0.12 {
                let even = self.interval[s] > 0.0
                    && [1.0, 2.0, 0.5]
                        .iter()
                        .any(|times| (since / (self.interval[s] * times) - 1.0).abs() <= 0.22);
                self.steady[s] = if even { self.steady[s] + 1 } else { 0 };
                self.interval[s] = since;
                self.drive[s] = 0.6 * self.drive[s] + 0.4 * strength;
            }
            self.last_hit[s] = self.clock;
            let was_held = self.held[s];
            let outranked = (0..9)
                .filter(|other| {
                    *other != s && self.held[*other] && self.drive[*other] >= self.drive[s]
                })
                .count();
            self.held[s] = self.steady[s] > 0 && outranked < 2;
            if was_held && !self.held[s] {
                self.run_start[s] = self.clock;
            }
            let most = if period > 0.0 {
                (2.0 * period).clamp(0.8, 1.6)
            } else {
                1.2
            };
            if !self.held[s] && self.run[s] >= 3 && self.clock - self.run_start[s] >= most {
                self.spent[s] = true;
                return;
            }
            let shard = self.shard[s];
            let reached = if shard.phase == 1 || shard.phase == 2 {
                self.open[s].max(shard.peak)
            } else {
                self.open[s]
            };
            let target = if going {
                reach.max(reached + 0.25 * reach).min(1.35)
            } else {
                reach
            };
            if self.held[s] {
                let floor = 0.6 + 0.3 * self.drive[s].min(1.0);
                let peak = (floor + 0.6 * strength).min(1.35);
                let relax = (self.interval[s] - 0.1).max(0.08);
                let hold = (1.3 * self.interval[s] - 0.1).clamp(relax.min(gap), gap);
                self.shard[s].hit(
                    peak,
                    self.open[s],
                    hold,
                    shard.home,
                    shard.hitch,
                    shard.pause,
                    0.1,
                    floor,
                    relax,
                );
            } else {
                self.shard[s].hit(
                    target.max(self.open[s]),
                    self.open[s],
                    self.hang(s),
                    shard.home,
                    shard.hitch,
                    shard.pause,
                    0.0,
                    0.0,
                    0.0,
                );
            }
            self.kick[s] = true;
            return;
        }
        let already = (0..9)
            .filter(|other| *other != s && self.busy(*other))
            .count();
        if already >= 3 || strength < 0.25 + 0.7 * already as f32 {
            return;
        }
        self.break_out(s, reach);
        self.drive[s] = strength;
    }
    fn standing(&self) -> f32 {
        let sum = self.moment_hit.iter().sum::<f32>();
        if sum < 4.0 {
            return 0.0;
        }
        let mut recent: Vec<_> = (0..self.past.min(48))
            .filter(|i| self.clock - self.past_at[*i] <= 4.0)
            .map(|i| self.past_sum[i])
            .collect();
        if recent.len() < 4 {
            return 0.0;
        }
        recent.sort_by(f32::total_cmp);
        let n = recent.len();
        let usual = recent[n / 2..].iter().sum::<f32>() / (n - n / 2) as f32;
        if usual > 0.0 {
            sum / usual
        } else {
            0.0
        }
    }
    fn burst(&mut self, size: usize, broke: &mut [bool; 9]) {
        let mut busy = (0..9).filter(|s| self.busy(*s)).count();
        let mut pick: Vec<_> = (0..9)
            .filter(|s| {
                self.moment_hit[self.shards[*s].range] >= 0.25
                    && !self.busy(*s)
                    && !self.spent[*s]
                    && self.clock >= self.rest_until[*s]
            })
            .collect();
        pick.sort_by(|a, b| {
            let ha = self.moment_stood[self.shards[*a].range];
            let hb = self.moment_stood[self.shards[*b].range];
            hb.total_cmp(&ha)
                .then_with(|| self.shards[*a].range.cmp(&self.shards[*b].range))
        });
        let gain = (1.0 + 0.07 * (size as f32 - 1.0)).min(1.35);
        for s in pick {
            if busy >= size {
                break;
            }
            let strength = self.moment_hit[self.shards[s].range];
            self.break_out(s, ((0.55 + 0.45 * strength) * gain).min(1.35));
            self.drive[s] = strength;
            broke[s] = true;
            busy += 1;
        }
    }
    pub fn update(&mut self, audio: &AudioSnapshot, seconds: f64) {
        let dt = seconds.clamp(0.0, 0.1) as f32;
        self.clock += dt;
        if self.clock >= 1024.0 {
            let shift = self.clock;
            self.clock = 0.0;
            for s in 0..9 {
                self.last_hit[s] -= shift;
                self.run_start[s] -= shift;
                self.rest_until[s] -= shift;
            }
            self.moment_start -= shift;
            for value in &mut self.past_at {
                *value -= shift;
            }
        }
        let mut order: Vec<_> = (0..9)
            .filter_map(|s| {
                let r = self.shards[s].range;
                let stood = audio.hits[r * 2].max(audio.hits[r * 2 + 1]);
                (stood > 0.0).then_some((s, stood))
            })
            .collect();
        order.sort_by(|a, b| {
            b.1.total_cmp(&a.1)
                .then_with(|| self.shards[a.0].range.cmp(&self.shards[b.0].range))
        });
        if self.in_moment && self.clock - self.moment_start > 0.08 {
            let index = self.past % 48;
            self.past_at[index] = self.moment_start;
            self.past_sum[index] = self.moment_hit.iter().sum();
            self.past += 1;
            if self.past >= 96 {
                self.past -= 48
            }
            self.in_moment = false;
        }
        if !order.is_empty() && !self.in_moment {
            self.in_moment = true;
            self.moment_start = self.clock;
            self.moment_size = 0;
            self.moment_hit.fill(0.0);
            self.moment_stood.fill(0.0);
        }
        let mut burst_now = [false; 9];
        if self.in_moment {
            for &(s, stood) in &order {
                let range = self.shards[s].range;
                self.moment_hit[range] = self.moment_hit[range].max(stood.min(1.0));
                self.moment_stood[range] = self.moment_stood[range].max(stood);
            }
            let times = self.standing();
            let size = if times < 1.6 {
                0
            } else {
                (2 + ((times - 1.6) / 0.45) as usize).min(6)
            };
            if size > self.moment_size {
                self.moment_size = size;
                self.burst(size, &mut burst_now);
            }
        }
        for (s, strength) in order {
            if !burst_now[s] {
                self.break_hit(s, strength.min(1.0), audio.period);
            }
        }
        for s in 0..9 {
            self.shard[s].step(dt, 0.3);
            self.open[s] = self.shard[s].value(0.3);
            if self.shard[s].phase == 0 {
                self.held[s] = false;
                if self.spent[s] {
                    self.spent[s] = false;
                    self.rest_until[s] = self.clock + 0.5;
                }
            }
        }
        let settle = if audio.period > 0.0 {
            (audio.period * 0.35).clamp(0.08, 0.3)
        } else {
            0.2
        };
        for p in &mut self.pieces {
            let s = p.piece.shard;
            let seed = p.piece.seed;
            if self.kick[s] {
                p.target = p.target.max(0.5 * self.shard[s].peak * (0.6 + 0.4 * seed));
            }
            let hit = if self.shard[s].phase == 1 || self.shard[s].phase == 2 {
                audio.hits[p.piece.part].min(1.0)
            } else {
                0.0
            };
            if hit > 0.0 {
                let run = 1.0 + 0.2 * (self.run[s].clamp(1, 4) - 1) as f32;
                let target = (0.35 + 0.65 * hit)
                    * p.piece.weight
                    * (1.4 * self.shard[s].peak).min(1.0)
                    * run;
                if target > 1.1 * p.open {
                    p.envelope.hit(
                        target,
                        p.open,
                        0.2 * (0.8 + 0.4 * seed),
                        0.8 * p.piece.ooze,
                        false,
                        0.0,
                        0.0,
                        0.0,
                        0.0,
                    );
                }
            }
            let amount = p.open.max(self.open[s]);
            if audio.beat > 0.0 && amount > 0.05 {
                p.target = p.target.max(audio.beat * (amount * 1.5).min(1.0));
            }
            p.envelope.step(dt, 0.22);
            p.open = p.envelope.value(0.22);
            p.target *= (-dt / settle).exp();
            p.pop += (p.target - p.pop)
                * (1.0 - (-dt / if p.target > p.pop { 0.07 } else { 0.14 }).exp());
            if p.open.max(self.open[s]) <= 0.0 {
                p.pop = 0.0;
                p.target = 0.0;
            } else if p.pop < 0.002 {
                p.pop = 0.0;
            }
        }
        self.kick.fill(false);
    }
}

struct Flight {
    piece: usize,
    travel: f32,
    amount: f32,
    face: Vec<[f32; 2]>,
    back: Vec<[f32; 2]>,
    rim: Vec<[f32; 2]>,
    rim_back: Vec<[f32; 2]>,
    roots: Vec<[f32; 2]>,
    across: [f32; 2],
    half: f32,
    share: f32,
    sweep: [f32; 2],
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}
fn argb(c: [f32; 3], a: f32) -> u32 {
    ((a.clamp(0.0, 1.0) * 255.0) as u32) << 24
        | ((c[0].clamp(0.0, 255.0)) as u32) << 16
        | ((c[1].clamp(0.0, 255.0)) as u32) << 8
        | (c[2].clamp(0.0, 255.0)) as u32
}
struct Inks {
    body: [f32; 3],
    clamp: [f32; 3],
    lip: [f32; 3],
    gloss: [f32; 3],
    seam: [f32; 3],
    wall_lip: [f32; 3],
    strand: [f32; 3],
    film: [[f32; 3]; 5],
    slate: [[f32; 3]; 3],
}
impl Inks {
    fn new(mode: usize) -> Self {
        let degrees = [0.0, 30.0, 85.0, 125.0, 172.0, -150.0, -46.0, 0.0][mode.min(7)];
        let turn = |c: [f32; 3]| {
            let mut c = super::effects::turn(c.map(|v| v / 255.0), degrees);
            if mode == 7 {
                let max = c[0].max(c[1]).max(c[2]);
                for value in &mut c {
                    *value = max + (*value - max) * 0.12;
                }
            }
            c.map(|v| (v * 255.0 + 0.5).floor())
        };
        Self {
            body: turn([16.0, 64.0, 70.0]),
            clamp: turn([26.0, 80.0, 86.0]),
            lip: turn([12.0, 36.0, 42.0]),
            gloss: turn([58.0, 128.0, 160.0]),
            seam: turn([6.0, 18.0, 24.0]),
            wall_lip: turn([200.0, 230.0, 255.0]),
            strand: turn([0.0, 180.0, 200.0]),
            film: [
                [40.0, 30.0, 150.0],
                [50.0, 75.0, 235.0],
                [40.0, 120.0, 250.0],
                [20.0, 170.0, 245.0],
                [150.0, 220.0, 255.0],
            ]
            .map(turn),
            slate: [[34.0, 60.0, 72.0], [52.0, 84.0, 98.0], [78.0, 112.0, 124.0]].map(turn),
        }
    }
    fn film(&self, x: f32) -> [f32; 3] {
        let i = (x as usize).min(3);
        mix(self.film[i], self.film[i + 1], x - i as f32)
    }
    fn rim(&self, y: f32) -> [f32; 3] {
        let at = [
            0.0, 0.2667, 0.2979, 0.335, 0.3833, 0.4396, 0.5, 0.5604, 0.6167, 0.665, 0.7021, 0.7333,
            1.0,
        ];
        let light = [
            0.8, 0.8, 0.735, 0.585, 0.27, 0.12, 0.12, 0.46, 0.775, 0.93, 1.0, 1.0, 1.0,
        ];
        let t = ((y + 60.0) / 120.0).clamp(0.0, 1.0);
        let j = at.partition_point(|v| *v < t).clamp(1, 12);
        let f = (t - at[j - 1]) / (at[j] - at[j - 1]);
        mix(
            self.body,
            [172.0, 186.0, 190.0],
            light[j - 1] + (light[j] - light[j - 1]) * f,
        )
    }
}
fn reflected(t: f32) -> f32 {
    let t = t.rem_euclid(2.0);
    if t > 1.0 {
        2.0 - t
    } else {
        t
    }
}
fn point(p: [f32; 2], mid: f32, unit: f32) -> (f32, f32) {
    (mid + p[0] * unit, mid + p[1] * unit)
}
fn polygon(c: &mut Canvas, p: &[[f32; 2]], mid: f32, u: f32, color: u32, stroke: Option<f32>) {
    let pts: Vec<_> = p.iter().map(|p| point(*p, mid, u)).collect();
    c.polygon(&pts, color, stroke);
}
/// Rasterise a union once, preserving translucent wall alpha where component quads overlap.
fn union(
    c: &mut Canvas,
    polys: &[Vec<[f32; 2]>],
    mid: f32,
    u: f32,
    shade: impl Fn(f32, f32) -> ([f32; 3], f32),
) {
    if polys.is_empty() {
        return;
    }
    let points: Vec<Vec<_>> = polys
        .iter()
        .map(|poly| {
            poly.iter()
                .map(|p| (mid + p[0] * u, mid + p[1] * u))
                .collect()
        })
        .collect();
    let points = points
        .into_iter()
        .map(|mut p| {
            let area = (0..p.len())
                .map(|i| {
                    let j = (i + 1) % p.len();
                    p[i].0 * p[j].1 - p[j].0 * p[i].1
                })
                .sum::<f32>();
            if area < 0.0 {
                p.reverse()
            }
            p
        })
        .collect::<Vec<_>>();
    let Ok(mask) = c.polygon_path_mask(&points, false) else {
        return;
    };
    mask.flush();
    c.flush();
    for (ordinal, (src, dst)) in mask
        .pixels
        .chunks_exact(4)
        .zip(c.pixels.chunks_exact_mut(4))
        .enumerate()
    {
        if src[3] == 0 {
            continue;
        }
        let x = (ordinal % c.width as usize) as f32;
        let y = (ordinal / c.width as usize) as f32;
        let (rgb, alpha) = shade((x + 0.5 - mid) / u, (y + 0.5 - mid) / u);
        let a = (alpha * src[3] as f32).clamp(0.0, 255.0) / 255.0;
        let out_a = (255.0 * a + dst[3] as f32 * (1.0 - a)).clamp(0.0, 255.0) as u8;
        for k in 0..3 {
            let c = rgb[2 - k].clamp(0.0, 255.0);
            dst[k] = ((c * a + dst[k] as f32 * (1.0 - a)).clamp(0.0, 255.0) as u8).min(out_a);
        }
        dst[3] = out_a;
    }
}

fn alternate(
    c: &mut Canvas,
    polys: &[Vec<[f32; 2]>],
    mid: f32,
    u: f32,
    shade: impl Fn(f32, f32) -> [f32; 3],
) {
    let pts: Vec<Vec<_>> = polys
        .iter()
        .map(|p| p.iter().map(|p| (mid + p[0] * u, mid + p[1] * u)).collect())
        .collect();
    let Ok(mask) = c.polygon_path_mask(&pts, true) else {
        return;
    };
    mask.flush();
    c.flush();
    for (i, (src, dst)) in mask
        .pixels
        .chunks_exact(4)
        .zip(c.pixels.chunks_exact_mut(4))
        .enumerate()
    {
        if src[3] == 0 {
            continue;
        }
        let rgb = shade(
            ((i % c.width as usize) as f32 + 0.5 - mid) / u,
            ((i / c.width as usize) as f32 + 0.5 - mid) / u,
        );
        let a = src[3] as f32 / 255.0;
        let out_a = (255.0 * a + dst[3] as f32 * (1.0 - a)).clamp(0.0, 255.0) as u8;
        for k in 0..3 {
            let c = rgb[2 - k].clamp(0.0, 255.0);
            dst[k] = ((c * a + dst[k] as f32 * (1.0 - a)).clamp(0.0, 255.0) as u8).min(out_a);
        }
        dst[3] = out_a;
    }
}
fn slab(face: &[[f32; 2]], back: &[[f32; 2]]) -> Vec<Vec<[f32; 2]>> {
    let mut result = vec![back.to_vec()];
    for j in 0..face.len() {
        let k = (j + 1) % face.len();
        result.push(vec![face[j], face[k], back[k], back[j]]);
    }
    result
}
impl Disc {
    fn flights(&self) -> Vec<Flight> {
        let mut flights = vec![];
        for (p, part) in self.pieces.iter().enumerate() {
            let chunk = &part.piece;
            let own = part.open;
            let carried = self.open[chunk.shard];
            let amount = own.max(carried);
            if amount <= 0.0 {
                continue;
            }
            let crystal = chunk.layer == 0;
            let [cx, cy] = chunk.centre;
            let reach = (cx * cx + cy * cy).sqrt().max(0.01);
            let (ux, uy) = (cx / reach, cy / reach);
            let (tx, ty) = (-uy, ux);
            let salt = (chunk.seed * 1e6) as i32;
            let (carry_share, push_share, loose) = match chunk.layer {
                2 => (1.0, 1.0, 0.06),
                3 => (0.51, 0.55, 0.06),
                1 => (0.47, 0.55, 0.15),
                _ => (0.14, 0.35, 0.25),
            };
            let carry = carried
                * 13.0
                * (1.0 + 0.38 * self.shards[chunk.shard].seed)
                * (1.5 - 0.5 * carried)
                * carry_share;
            let push = push_share
                * (own
                    * (if crystal {
                        3.0 + 3.0 * chunk.seed
                    } else {
                        2.0 + 3.0 * chunk.seed
                    })
                    + part.pop * (1.0 + 1.5 * chunk.seed) * (3.0 * amount).min(1.0));
            let travel = (carry + push).min(24.0);
            if travel < 0.12 {
                continue;
            }
            let slide = (scatter(salt + 7) - 0.5) * 2.0 * loose * travel;
            let turn = (scatter(salt + 9) - 0.5) * loose * amount;
            let wall = (match chunk.layer {
                0 => (0.6 * travel).min(1.5),
                2 => (0.22 * travel).min(3.2),
                _ => (0.5 * travel).min(2.6),
            }) * if scatter(salt + 19) < 0.22 { 0.35 } else { 1.0 };
            let share = (wall / 3.2).min(1.0);
            let squeeze = 1.0 - if crystal { 0.3 } else { 0.1 } * share;
            let (tc, ts) = (turn.cos(), turn.sin());
            let (ox, oy) = (ux * travel + tx * slide, uy * travel + ty * slide);
            let moved = |q: [f32; 2]| {
                let (dx, dy) = (q[0] - cx, q[1] - cy);
                let (rx, ry) = (tc * dx - ts * dy, ts * dx + tc * dy);
                let along = (rx * ux + ry * uy) * squeeze;
                let aside = rx * tx + ry * ty;
                [
                    cx + ox + ux * along + tx * aside,
                    cy + oy + uy * along + ty * aside,
                ]
            };
            let face: Vec<_> = chunk.points.iter().map(|p| moved(*p)).collect();
            let centre = moved(chunk.centre);
            let lean = if (p & 1 == 0) ^ (scatter(salt + 13) < 0.5) {
                1.0
            } else {
                -1.0
            } * (8.0 + 22.0 * scatter(salt + 11))
                * std::f32::consts::PI
                / 180.0;
            let (wx, wy) = (
                -wall * (lean.cos() * ux + lean.sin() * tx) + 0.15 * wall * 0.42,
                -wall * (lean.cos() * uy + lean.sin() * ty) + 0.15 * wall * 0.9,
            );
            let half = face
                .iter()
                .map(|q| ((q[0] - centre[0]) * tx + (q[1] - centre[1]) * ty).abs())
                .fold(0.01, f32::max);
            let taper = if scatter(salt + 17) < 0.5 {
                0.35
            } else {
                -0.35
            };
            let behind = |q: [f32; 2]| {
                let k = 1.0 + taper * ((q[0] - centre[0]) * tx + (q[1] - centre[1]) * ty) / half;
                [q[0] + wx * k, q[1] + wy * k]
            };
            let back = face.iter().map(|q| behind(*q)).collect();
            let rim: Vec<_> = chunk.rim.iter().map(|q| moved(*q)).collect();
            let rim_back = rim.iter().map(|q| behind(*q)).collect();
            let roots = chunk.roots.iter().map(|q| moved(*q)).collect();
            flights.push(Flight {
                piece: p,
                travel,
                amount,
                face,
                back,
                rim,
                rim_back,
                roots,
                across: [tx, ty],
                half,
                share,
                sweep: [wx, wy],
            });
        }
        flights
    }
    pub fn draw_scaled(&self, c: &mut Canvas, looks: &Value, u: f32) {
        if u <= 0.001 {
            return;
        }
        let inks = Inks::new(super::effects::look(
            looks,
            "discColor",
            &[
                "Default", "Blue", "Violet", "Magenta", "Red", "Orange", "Green", "Graphite",
            ],
            0,
        ) as usize);
        let mid = (c.width / 2) as f32;
        let mut flights = self.flights();
        c.flush();
        // Original 90-sided Alternate paths: each piece is subtracted from the material it left.
        let circle = |r: f32| {
            (0..90)
                .map(|i| {
                    let a = std::f32::consts::TAU * i as f32 / 90.0;
                    [a.cos() * r, a.sin() * r]
                })
                .collect::<Vec<_>>()
        };
        let mut body = vec![circle(28.0), circle(5.6)];
        let mut clamp = vec![circle(12.6), circle(5.6)];
        let mut ring = vec![circle(28.0), circle(24.7)];
        for f in &flights {
            let piece = &self.pieces[f.piece].piece;
            body.push(piece.points.clone());
            if piece.layer == 0 {
                clamp.push(piece.points.clone())
            }
            if !piece.rim.is_empty() {
                ring.push(piece.rim.clone())
            }
        }
        alternate(c, &body, mid, u, |_, _| inks.body);
        alternate(c, &clamp, mid, u, |_, _| inks.clamp);
        alternate(c, &ring, mid, u, |_, y| inks.rim(y));
        alternate(c, &[circle(8.2), circle(5.6)], mid, u, |_, _| {
            [200.0, 212.0, 214.0]
        });
        alternate(c, &[circle(6.2), circle(5.6)], mid, u, |_, _| inks.lip);
        polygon(c, &circle(6.2 + 0.5 / u), mid, u, 0xffe8f0f2, Some(1.0));
        for f in &flights {
            let chunk = &self.pieces[f.piece].piece;
            for (k, to) in f.roots.iter().enumerate() {
                let from = chunk.roots[k];
                let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
                let length = (dx * dx + dy * dy).sqrt();
                let hold = smooth(1.0 - length / 12.0) * (f.amount * 4.0).min(1.0);
                if length < 0.3 || hold < 0.02 {
                    continue;
                }
                let (nx, ny) = (-dy / length, dx / length);
                let end = 0.6;
                let neck = end * (0.12 + 0.88 / (1.0 + length * 0.25));
                let middle = [(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0];
                let pts = [
                    [from[0] + nx * end, from[1] + ny * end],
                    [middle[0] + nx * neck, middle[1] + ny * neck],
                    [to[0] + nx * end, to[1] + ny * end],
                    [to[0] - nx * end, to[1] - ny * end],
                    [middle[0] - nx * neck, middle[1] - ny * neck],
                    [from[0] - nx * end, from[1] - ny * end],
                ];
                polygon(
                    c,
                    &pts,
                    mid,
                    u,
                    argb(inks.strand, 150.0 / 255.0 * hold),
                    None,
                );
            }
        }
        for f in &flights {
            let chunk = &self.pieces[f.piece].piece;
            if chunk.layer != 1 && chunk.layer != 3 {
                continue;
            }
            let glow = smooth(f.travel / 1.5) * (1.0 - smooth((f.travel - 2.0) / 3.0));
            if glow < 1.0 / 255.0 {
                continue;
            }
            union(c, &[chunk.points.clone()], mid, u, |x, y| {
                let t = reflected(((x + 10.0) * 20.0 + (y + 7.0) * 14.0) / 596.0);
                (inks.film(t * 4.0), glow)
            });
        }
        // Crystals sit under the larger slabs.
        let crystal: Vec<_> = flights
            .iter()
            .filter(|f| self.pieces[f.piece].piece.layer == 0)
            .collect();
        let furthest = crystal.iter().map(|f| f.travel).fold(0f32, f32::max);
        if furthest > 0.0 {
            let sockets: Vec<_> = crystal
                .iter()
                .map(|f| self.pieces[f.piece].piece.points.clone())
                .collect();
            union(c, &sockets, mid, u, |x, y| {
                (
                    inks.film(reflected(((x + 10.0) * 20.0 + (y + 7.0) * 14.0) / 596.0) * 4.0),
                    smooth(furthest / 1.5),
                )
            });
            let walls: Vec<_> = crystal
                .iter()
                .flat_map(|f| slab(&f.face, &f.back))
                .collect();
            union(c, &walls, mid, u, |x, y| {
                (
                    inks.film(reflected(((x + 10.0) * 20.0 + (y + 7.0) * 14.0) / 596.0) * 4.0),
                    240.0 / 255.0,
                )
            });
            for f in crystal {
                polygon(c, &f.face, mid, u, argb(inks.clamp, 1.0), None);
                polygon(
                    c,
                    &f.face,
                    mid,
                    u,
                    argb(inks.seam, 200.0 / 255.0 * smooth(furthest / 1.5)),
                    Some((0.2 * u).max(1.0)),
                );
            }
        }
        flights.sort_by(|a, b| a.travel.total_cmp(&b.travel));
        for f in flights
            .iter()
            .filter(|f| self.pieces[f.piece].piece.layer != 0)
        {
            let chunk = &self.pieces[f.piece].piece;
            let salt = (chunk.seed * 1e6) as i32;
            let alpha = smooth(f.travel / 1.5);
            let mut centre = [0.0; 2];
            for q in &f.face {
                centre[0] += q[0] / f.face.len() as f32;
                centre[1] += q[1] / f.face.len() as f32;
            }
            let from = [
                centre[0] - f.across[0] * f.half,
                centre[1] - f.across[1] * f.half,
            ];
            let to = [
                centre[0] + f.across[0] * f.half,
                centre[1] + f.across[1] * f.half,
            ];
            let start = 2.6 * scatter(salt + 21);
            let colors = if chunk.layer == 2 && scatter(salt + 23) < 0.12 {
                inks.slate
            } else {
                [
                    inks.film(start),
                    inks.film(start + 0.7),
                    inks.film(start + 1.4),
                ]
            };
            let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
            union(c, &slab(&f.face, &f.back), mid, u, |x, y| {
                let t = reflected(
                    ((x - from[0]) * dx + (y - from[1]) * dy) / (dx * dx + dy * dy).max(0.01),
                );
                (
                    if t < 0.5 {
                        mix(colors[0], colors[1], t * 2.0)
                    } else {
                        mix(colors[1], colors[2], (t - 0.5) * 2.0)
                    },
                    alpha,
                )
            });
            if !f.rim.is_empty() {
                union(c, &slab(&f.rim, &f.rim_back), mid, u, |_, _| {
                    ([104.0, 118.0, 124.0], alpha)
                });
            }
            let length = (f.sweep[0] * f.sweep[0] + f.sweep[1] * f.sweep[1])
                .sqrt()
                .max(1e-4);
            let mut back = f.back.clone();
            let area = (0..back.len())
                .map(|i| {
                    let j = (i + 1) % back.len();
                    back[i][0] * back[j][1] - back[j][0] * back[i][1]
                })
                .sum::<f32>();
            if area < 0.0 {
                back.reverse()
            }
            for j in 0..back.len() {
                let k = (j + 1) % back.len();
                let (ex, ey) = (back[k][0] - back[j][0], back[k][1] - back[j][1]);
                let edge = (ex * ex + ey * ey).sqrt();
                if edge > 1e-4 && (ey * f.sweep[0] - ex * f.sweep[1]) / (edge * length) > 0.25 {
                    let a = point(back[j], mid, u);
                    let b = point(back[k], mid, u);
                    c.line(
                        a.0,
                        a.1,
                        b.0,
                        b.1,
                        argb(inks.wall_lip, 200.0 / 255.0 * smooth(f.travel / 3.0)),
                        (0.18 * u).max(1.0),
                    );
                }
            }
            polygon(
                c,
                &f.face,
                mid,
                u,
                argb(mix(inks.body, inks.gloss, 0.35 * f.share * f.share), 1.0),
                None,
            );
            if !f.rim.is_empty() {
                union(c, &[f.rim.clone()], mid, u, |_, y| (inks.rim(y), 1.0));
            }
            polygon(
                c,
                &f.face,
                mid,
                u,
                argb(inks.seam, 200.0 / 255.0 * alpha),
                Some((0.2 * u).max(1.0)),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fracture_rests_exactly_and_ranges_do_not_rotate() {
        let mut disc = Disc::default();
        let ranges: Vec<_> = disc.shards.iter().map(|s| s.range).collect();
        let mut sorted = ranges.clone();
        sorted.sort();
        assert_eq!(sorted, (0..9).collect::<Vec<_>>());
        let mut audio = AudioSnapshot::default();
        audio.hits[0] = 0.8;
        disc.update(&audio, 1.0 / 60.0);
        audio.hits.fill(0.0);
        for _ in 0..300 {
            disc.update(&audio, 1.0 / 60.0);
        }
        assert!(disc.open.iter().all(|v| *v == 0.0));
        assert_eq!(
            ranges,
            disc.shards.iter().map(|s| s.range).collect::<Vec<_>>()
        );
    }
}
