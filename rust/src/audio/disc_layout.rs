//! Native source fracture construction: fixed nine sectors, freshly cut chords and crystals at each break.
use super::disc::{scatter, Piece, Shard};
use std::f32::consts::{PI, TAU};
const OUT: f32 = 28.0;
const RIM: f32 = 24.7;
const CLAMP: f32 = 12.6;
const HUB: f32 = 8.2;
fn polar(r: f32, a: f32) -> [f32; 2] {
    [r * a.cos(), r * a.sin()]
}
fn angle(p: [f32; 2]) -> f32 {
    p[1].atan2(p[0])
}
fn wrap(a: f32) -> f32 {
    a.rem_euclid(TAU)
}
fn remainder(a: f32) -> f32 {
    a - (a / TAU).round_ties_even() * TAU
}
fn near(mut a: f32, n: f32) -> f32 {
    while a < n - PI {
        a += TAU
    }
    while a > n + PI {
        a -= TAU
    }
    a
}
fn random(seed: i32, salt: i32) -> f32 {
    scatter(seed.wrapping_add(salt.wrapping_mul(131)))
}
fn chord(foot: f32, slant: f32, heading: [f32; 2], r: f32) -> [f32; 2] {
    let t = OUT * slant.cos()
        - (r * r - OUT * OUT * slant.sin() * slant.sin())
            .max(0.0)
            .sqrt();
    let at = polar(OUT, foot);
    [at[0] + heading[0] * t, at[1] + heading[1] * t]
}
fn along(r: f32, from: f32, to: f32) -> Vec<[f32; 2]> {
    let step = TAU / 90.0;
    let mut v = vec![];
    if to > from {
        let mut a = ((from / step).floor() + 1.0) * step;
        while a < to - 1e-3 {
            if a > from + 1e-3 {
                v.push(polar(r, a))
            }
            a += step
        }
    } else {
        let mut a = ((from / step).ceil() - 1.0) * step;
        while a > to + 1e-3 {
            if a < from - 1e-3 {
                v.push(polar(r, a))
            }
            a -= step
        }
    }
    v
}
fn stops(angles: impl Iterator<Item = f32>) -> Vec<f32> {
    let mut v: Vec<f32> = vec![];
    for a in angles.map(wrap) {
        if v.iter().all(|x| remainder(x - a).abs() > 1e-4) {
            v.push(a)
        }
    }
    for s in 0..90 {
        let a = TAU * s as f32 / 90.0;
        if v.iter().all(|x| remainder(x - a).abs() > 0.02) {
            v.push(a)
        }
    }
    v.sort_by(f32::total_cmp);
    v
}
fn arc(stops: &[f32], r: f32, a: f32, b: f32, reverse: bool) -> Vec<[f32; 2]> {
    let a = wrap(a);
    let span = wrap(b - a);
    let mut v: Vec<_> = stops
        .iter()
        .copied()
        .filter(|x| {
            let d = wrap(x - a);
            d > 1e-4 && d < span - 1e-4
        })
        .collect();
    v.sort_by(|x, y| wrap(x - a).total_cmp(&wrap(y - a)));
    if reverse {
        v.reverse()
    }
    v.into_iter().map(|a| polar(r, a)).collect()
}
#[derive(Clone)]
pub(super) struct Frame {
    foot: [f32; 9],
    slant: [f32; 9],
    inner: [f32; 9],
    tooth: [f32; 9],
    hub: [f32; 9],
    sign: [i32; 9],
    heading: [[f32; 2]; 9],
    middle: [f32; 9],
    pub shards: Vec<Shard>,
}
impl Frame {
    pub fn new(seed: i32) -> Self {
        let r = |salt| random(seed, salt);
        let mut f = Self {
            foot: [0.0; 9],
            slant: [0.0; 9],
            inner: [0.0; 9],
            tooth: [0.0; 9],
            hub: [0.0; 9],
            sign: [0; 9],
            heading: [[0.0; 2]; 9],
            middle: [0.0; 9],
            shards: vec![],
        };
        let mut gaps = [0.0; 16];
        let mut total = 0.0;
        for j in 0..16 {
            gaps[j] = 0.7 + 0.9 * r(10 + j as i32);
            total += gaps[j]
        }
        let mut phi = [0.0; 17];
        phi[0] = r(9) * TAU;
        for j in 0..16 {
            phi[j + 1] = phi[j] + gaps[j] / total * TAU
        }
        let mut signs = [0; 16];
        for attempt in 0..=41 {
            for j in 0..16 {
                signs[j] = if j < 8 { 1 } else { -1 }
            }
            for j in (1..16).rev() {
                let k = (r(40 + attempt * 17 + j as i32) * (j + 1) as f32) as usize % (j + 1);
                signs.swap(j, k)
            }
            if !(0..16).any(|j| signs[j] == signs[(j + 1) % 16] && signs[j] == signs[(j + 2) % 16])
                || attempt > 40
            {
                break;
            }
        }
        let (mut inner, mut slant, mut heading) = ([0.0; 16], [0.0; 16], [[0.0; 2]; 16]);
        for j in 0..16 {
            inner[j] = 16.0 + 4.5 * r(20 + j as i32);
            let narrow = gaps[j].min(gaps[(j + 15) % 16]) / total * TAU;
            slant[j] = ((5.0 + 17.0 * r(30 + j as i32)) * PI / 180.0)
                .min((0.35 * narrow * inner[j] / (OUT - inner[j])).atan());
            heading[j] = polar(1.0, phi[j] + PI + signs[j] as f32 * slant[j]);
        }
        let mut deck = [2, 2, 2, 2, 2, 2, 2, 1, 1];
        for g in (1..9).rev() {
            let k = (r(150 + g as i32) * (g + 1) as f32) as usize % (g + 1);
            deck.swap(g, k)
        }
        let start = (r(160) * 16.0) as usize % 16;
        let mut first = [0; 9];
        let mut w = 0;
        for g in 0..9 {
            first[g] = (start + w) % 16;
            w += deck[g];
            let j = first[g];
            let span = (0..deck[g]).map(|c| gaps[(j + c) % 16]).sum::<f32>();
            f.middle[g] = phi[j] + span / total * PI;
        }
        let mut ordered: Vec<_> = (0..9).collect();
        ordered.sort_by(|a, b| wrap(f.middle[*a] - PI).total_cmp(&wrap(f.middle[*b] - PI)));
        let mut range = [0; 9];
        for (rank, g) in ordered.into_iter().enumerate() {
            range[g] = rank
        }
        for g in 0..9 {
            f.shards.push(Shard {
                range: range[g],
                seed: r(300 + g as i32),
            });
            let j = first[g];
            f.foot[g] = wrap(phi[j]);
            f.slant[g] = slant[j];
            f.inner[g] = inner[j];
            f.sign[g] = signs[j];
            f.heading[g] = heading[j];
            let end = angle(f.chord(g, inner[j]));
            f.tooth[g] = wrap(end + (r(900 + g as i32) - 0.5) * 3.0 * PI / 180.0);
            f.hub[g] = wrap(f.tooth[g] + (r(910 + g as i32) - 0.5) * 12.0 * PI / 180.0);
        }
        f
    }
    fn chord(&self, d: usize, r: f32) -> [f32; 2] {
        chord(self.foot[d], self.slant[d], self.heading[d], r)
    }
    pub fn crack(&self, g: usize, time: u32) -> Vec<Piece> {
        let seed = 20260930i32
            .wrapping_mul(7919)
            .wrapping_add((g as i32).wrapping_mul(104729))
            .wrapping_add((time as i32).wrapping_mul(1299709));
        self.crack_seed(g, seed)
    }
    fn crack_seed(&self, g: usize, seed: i32) -> Vec<Piece> {
        let random = |salt: i32| random(seed, salt);
        let deg = PI / 180.0;
        let (d0, d1) = (g, (g + 1) % 9);
        let from = self.foot[d0];
        let to = from + wrap(self.foot[d1] - from);
        let tooth_from = near(self.tooth[d0], from);
        let tooth_to = near(self.tooth[d1], to);
        let hub_from = near(self.hub[d0], tooth_from);
        let hub_to = near(self.hub[d1], tooth_to);
        let width = to - from;
        let mut k = 1usize;
        let (mut feet, mut slants, mut inners, mut headings, mut tip) =
            (vec![], vec![], vec![], vec![], vec![]);
        for attempt in 0..24 {
            let salt = attempt * 37;
            let most = ((width / (12.0 * deg)) as usize).clamp(1, 3);
            let least = ((width / (30.0 * deg)).ceil() as usize).clamp(1, most);
            k = if attempt == 23 {
                1
            } else {
                least + (random(salt + 1) * (most - least + 1) as f32) as usize % (most - least + 1)
            };
            feet = vec![0.0; k + 1];
            slants = vec![0.0; k + 1];
            inners = vec![0.0; k + 1];
            let mut signs = vec![0; k + 1];
            headings = vec![[0.0; 2]; k + 1];
            feet[0] = from;
            feet[k] = to;
            for (i, d) in [(0, d0), (k, d1)] {
                slants[i] = self.slant[d];
                inners[i] = self.inner[d];
                signs[i] = self.sign[d];
                headings[i] = self.heading[d];
            }
            let weights: Vec<_> = (0..k)
                .map(|w| 0.8 + 0.45 * random(salt + 10 + w as i32))
                .collect();
            let sum = weights.iter().sum::<f32>();
            for w in 1..k {
                feet[w] = feet[w - 1] + weights[w - 1] / sum * width
            }
            let mut fits = attempt == 23
                || (0..k).all(|w| {
                    let a = feet[w + 1] - feet[w];
                    a >= 11.0 * deg && a <= 32.0 * deg
                });
            if !fits {
                continue;
            }
            for i in 1..k {
                signs[i] = if random(salt + 20 + i as i32) < 0.5 {
                    1
                } else {
                    -1
                };
                inners[i] = 16.0 + 4.5 * random(salt + 30 + i as i32);
                let narrow = (feet[i] - feet[i - 1]).min(feet[i + 1] - feet[i]);
                slants[i] = ((5.0 + 17.0 * random(salt + 40 + i as i32)) * deg)
                    .min((0.35 * narrow * inners[i] / (OUT - inners[i])).atan());
            }
            for i in 1..k {
                if signs[i - 1] == signs[i] && signs[i] == signs[i + 1] {
                    signs[i] = -signs[i]
                }
            }
            for i in 1..k {
                headings[i] = polar(1.0, feet[i] + PI + signs[i] as f32 * slants[i])
            }
            let at = |i: usize, r: f32| {
                if i == 0 {
                    self.chord(d0, r)
                } else if i == k {
                    self.chord(d1, r)
                } else {
                    chord(feet[i], slants[i], headings[i], r)
                }
            };
            tip = vec![0.0; k];
            for w in 0..k {
                if !fits {
                    break;
                }
                let mut a0 = near(angle(at(w, inners[w])), feet[w]);
                let mut a1 = near(angle(at(w + 1, inners[w + 1])), feet[w + 1]);
                if w == 0 {
                    a0 = a0.max(tooth_from + 1.5 * deg)
                }
                if w == k - 1 {
                    a1 = a1.min(tooth_to - 1.5 * deg)
                }
                fits = a1 - a0 > 3.0 * deg;
                tip[w] = a0 + (a1 - a0) * (0.35 + 0.3 * random(salt + 45 + w as i32));
            }
            for i in 0..k {
                if !fits {
                    break;
                }
                let deepest = inners[i].max(inners[i + 1]);
                for r in [OUT, RIM, 21.3, deepest] {
                    if r < deepest {
                        continue;
                    }
                    let a = near(angle(at(i, r)), feet[i]);
                    let b = near(angle(at(i + 1, r)), a);
                    if b - a < 4.0 * deg {
                        fits = false;
                        break;
                    }
                }
            }
            if fits || attempt == 23 {
                break;
            }
        }
        let at = |i: usize, r: f32| {
            if i == 0 {
                self.chord(d0, r)
            } else if i == k {
                self.chord(d1, r)
            } else {
                chord(feet[i], slants[i], headings[i], r)
            }
        };
        let (mut left, mut right, mut chipped) = (vec![0.0; k], vec![0.0; k], vec![false; k]);
        for w in 0..k {
            let span = feet[w + 1] - feet[w];
            chipped[w] = span < 18.0 * deg || random(700 + w as i32) < 0.3;
            if !chipped[w] {
                continue;
            }
            let highest = 21.8f32.min(OUT - span * 25.5 / 2.3);
            if highest < inners[w].max(inners[w + 1]) + 1.8 && span >= 18.0 * deg {
                chipped[w] = false;
                continue;
            }
            let chip = |inner: f32, roll: f32| inner + 1.5 + (highest - inner - 1.5) * roll;
            left[w] = chip(inners[w], random(710 + w as i32));
            right[w] = chip(inners[w + 1], random(711 + w as i32));
        }
        let mut ladders = vec![vec![]; k + 1];
        for i in 0..=k {
            let mut v = vec![OUT, RIM, inners[i]];
            if i < k && chipped[i] {
                v.push(left[i])
            }
            if i > 0 && chipped[i - 1] {
                v.push(right[i - 1])
            }
            v.sort_by(f32::total_cmp);
            v.dedup();
            ladders[i] = v
        }
        let down = |i: usize, a: f32, b: f32| {
            let mut v: Vec<_> = ladders[i]
                .iter()
                .copied()
                .filter(|r| *r >= a.min(b) - 1e-4 && *r <= a.max(b) + 1e-4)
                .collect();
            if a > b {
                v.reverse()
            }
            v.into_iter().map(|r| at(i, r)).collect::<Vec<_>>()
        };
        let cells = (((tooth_to - tooth_from) / (18.0 * deg)).ceil() as usize).max(
            (((tooth_to - tooth_from) / (TAU / 26.0)) * (0.85 + 0.3 * random(100)))
                .round_ties_even() as usize,
        );
        let (mut cut_foot, mut cut_head) = (vec![0.0; cells + 1], vec![0.0; cells + 1]);
        cut_foot[0] = hub_from;
        cut_head[0] = tooth_from;
        cut_foot[cells] = hub_to;
        cut_head[cells] = tooth_to;
        let weights: Vec<_> = (0..cells)
            .map(|i| 0.75 + 0.5 * random(101 + i as i32))
            .collect();
        let sum = weights.iter().sum::<f32>();
        let mut share = 0.0;
        for i in 1..cells {
            share += weights[i - 1] / sum;
            cut_foot[i] = hub_from + (hub_to - hub_from) * share;
            let head = tooth_from + (tooth_to - tooth_from) * share;
            let room = 0.3 * weights[i - 1].min(weights[i]) / sum * (tooth_to - tooth_from);
            cut_head[i] = head + ((random(110 + i as i32) - 0.5) * 24.0 * deg).clamp(-room, room);
        }
        let mut snapped = vec![false; k];
        for i in 1..cells {
            for w in 0..k {
                if !snapped[w]
                    && (tip[w] - cut_head[i]).abs() < 1.5 * deg
                    && tip[w] > cut_head[i - 1] + deg
                    && tip[w] < cut_head[i + 1] - deg
                {
                    cut_head[i] = tip[w];
                    snapped[w] = true;
                    break;
                }
            }
        }
        let mut cut_at = vec![vec![0.0, 1.0]; cells + 1];
        let mut across = vec![None; cells];
        for i in 0..cells {
            if random(120 + i as i32) >= 0.35 || cut_head[i + 1] - cut_head[i] > 18.0 * deg {
                continue;
            }
            let (l, r) = (
                0.4 + 0.2 * random(121 + i as i32),
                0.4 + 0.2 * random(122 + i as i32),
            );
            across[i] = Some((l, r));
            cut_at[i].push(l);
            cut_at[i + 1].push(r)
        }
        let cut = |i: usize, t: f32| {
            let fa = if i == 0 {
                self.hub[d0]
            } else if i == cells {
                self.hub[d1]
            } else {
                cut_foot[i]
            };
            let ha = if i == 0 {
                self.tooth[d0]
            } else if i == cells {
                self.tooth[d1]
            } else {
                cut_head[i]
            };
            let a = polar(HUB, fa);
            let b = polar(CLAMP, ha);
            [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
        };
        let up = |i: usize, a: f32, b: f32| {
            let mut v: Vec<_> = cut_at[i]
                .iter()
                .copied()
                .filter(|t| *t >= a.min(b) - 1e-5 && *t <= a.max(b) + 1e-5)
                .collect();
            v.sort_by(f32::total_cmp);
            v.dedup();
            if a > b {
                v.reverse()
            }
            v.into_iter().map(|t| cut(i, t)).collect::<Vec<_>>()
        };
        let ring_stops = stops(cut_head.iter().chain(tip.iter()).copied());
        let hub_stops = stops(cut_foot.iter().copied());
        let mut pieces = vec![];
        let mut add = |points: Vec<[f32; 2]>,
                       layer: u32,
                       weight: f32,
                       roots: Vec<[f32; 2]>,
                       rim: Vec<[f32; 2]>| {
            let mut centre = [0.0; 2];
            for p in &points {
                centre[0] += p[0];
                centre[1] += p[1]
            }
            centre[0] /= points.len() as f32;
            centre[1] /= points.len() as f32;
            let index = pieces.len() as i32;
            let upper = remainder(angle(centre) - self.middle[g]) > 0.0;
            pieces.push(Piece {
                points,
                centre,
                shard: g,
                part: 2 * self.shards[g].range + upper as usize,
                weight,
                seed: random(500 + index),
                ooze: 0.75 + 0.6 * random(600 + index),
                roots,
                rim,
                layer,
            });
        };
        for w in 0..k {
            let next = w + 1;
            let tip_point = polar(CLAMP, tip[w]);
            let mut rim = vec![at(w, OUT)];
            rim.extend(along(OUT, feet[w], feet[next]));
            rim.extend([at(next, OUT), at(next, RIM)]);
            rim.extend(along(
                RIM,
                near(angle(at(next, RIM)), feet[next]),
                near(angle(at(w, RIM)), feet[w]),
            ));
            rim.push(at(w, RIM));
            let r = if chipped[w] { right[w] } else { inners[next] };
            let l = if chipped[w] { left[w] } else { inners[w] };
            let mut wedge = down(next, OUT, r);
            if !chipped[w] {
                wedge.push(tip_point)
            }
            wedge.extend(down(w, l, OUT));
            wedge.extend(along(OUT, feet[w], feet[next]));
            let root = if chipped[w] {
                let a = at(w, l);
                let b = at(next, r);
                [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
            } else {
                tip_point
            };
            add(wedge, 2, 1.0, vec![root], rim);
            if chipped[w] {
                let mut chip = down(w, left[w], inners[w]);
                chip.push(tip_point);
                chip.extend(down(next, inners[next], right[w]));
                add(chip, 3, 0.9, vec![tip_point], vec![]);
            }
        }
        for w in 0..=k {
            let (a, apex, b) = if w == 0 {
                (tooth_from, at(0, inners[0]), tip[0])
            } else if w == k {
                (tip[k - 1], at(k, inners[k]), tooth_to)
            } else {
                (tip[w - 1], at(w, inners[w]), tip[w])
            };
            let mut tooth = vec![polar(CLAMP, a), apex, polar(CLAMP, b)];
            tooth.extend(arc(&ring_stops, CLAMP, a, b, true));
            add(tooth, 1, 0.85, vec![polar(CLAMP, (a + b) / 2.0)], vec![]);
        }
        for i in 0..cells {
            let next = i + 1;
            if let Some((l, r)) = across[i] {
                let mut low = up(i, 0.0, l);
                low.extend(up(next, r, 0.0));
                low.extend(arc(&hub_stops, HUB, cut_foot[i], cut_foot[next], true));
                add(low, 0, 0.7, vec![], vec![]);
                let mut high = up(i, l, 1.0);
                high.extend(arc(&ring_stops, CLAMP, cut_head[i], cut_head[next], false));
                high.extend(up(next, 1.0, r));
                add(high, 0, 0.7, vec![], vec![]);
            } else {
                let mut cell = up(i, 0.0, 1.0);
                cell.extend(arc(&ring_stops, CLAMP, cut_head[i], cut_head[next], false));
                cell.extend(up(next, 1.0, 0.0));
                cell.extend(arc(&hub_stops, HUB, cut_foot[i], cut_foot[next], true));
                add(cell, 0, 0.7, vec![], vec![]);
            }
        }
        pieces
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn generated_geometry_matches_source_fixture() {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("assets/disc-layout.json")).unwrap();
        let frame = Frame::new(20260930);
        for t in [0, 1, 5, 63] {
            for g in 0..9 {
                let actual = frame.crack(g, t);
                let expected = fixture["variants"][t as usize][g].as_array().unwrap();
                assert_eq!(actual.len(), expected.len(), "time {t} shard {g}");
                for (p, e) in actual.iter().zip(expected) {
                    let ep = e["points"].as_array().unwrap();
                    assert_eq!(p.points.len(), ep.len(), "time {t} shard {g}");
                    for (a, b) in p.points.iter().zip(ep) {
                        for k in 0..2 {
                            assert!(
                                (a[k] - b[k].as_f64().unwrap() as f32).abs() < 0.002,
                                "time {t} shard {g} point {a:?} expected {b}"
                            );
                        }
                    }
                    assert_eq!(p.part, e["part"].as_u64().unwrap() as usize);
                }
            }
        }
    }
    #[test]
    fn cracks_are_fresh_beyond_former_baked_cycle() {
        let f = Frame::new(20260930);
        let a = f.crack(0, 0);
        let b = f.crack(0, 64);
        assert!(a.len() != b.len() || a.iter().zip(b).any(|(a, b)| a.points != b.points));
    }
}
