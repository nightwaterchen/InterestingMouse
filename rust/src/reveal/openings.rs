//! Opening geometry is ported from the v0.99.28 models, in physical pixels.
use super::{Point, Rect, RevealFrame};
pub fn opening_progress(seconds: f64) -> f64 {
    1.0 - (1.0 - (seconds / 0.5).clamp(0.0, 1.0)).powi(3)
}
pub fn feather(distance: f64, radius: f64) -> u8 {
    if distance >= radius {
        return 0;
    }
    let t = ((radius - distance) / 18.0).clamp(0.0, 1.0);
    (t * t * (3.0 - 2.0 * t) * 255.0).round() as u8
}
pub fn step_radius(radius: i32, detents: i32) -> i32 {
    let mut r = radius;
    for _ in 0..detents.unsigned_abs().min(100) {
        r = if detents > 0 {
            (r + 20).max((r as f64 * 1.18).round_ties_even() as i32)
        } else {
            (r - 20).min((r as f64 / 1.18).round_ties_even() as i32)
        };
        if r <= 72 || r >= 640 {
            break;
        }
    }
    r.clamp(72, 640)
}
fn multiply(pixel: &mut [u8], a: u8) {
    if a == 255 {
        return;
    }
    for c in pixel {
        *c = ((*c as u32 * a as u32 + 127) / 255) as u8;
    }
}
pub fn circular(frame: &mut RevealFrame, radius: i32, progress: f64) {
    let w = frame.width as usize;
    let h = frame.height as usize;
    let cx = (w - 1) as f64 / 2.0;
    let cy = (h - 1) as f64 / 2.0;
    let r = (radius as f64 * progress).max(1.0);
    for y in 0..h {
        for x in 0..w {
            let d = ((x as f64 - cx).powi(2) + (y as f64 - cy).powi(2)).sqrt();
            let base = feather(d, radius as f64) as u32;
            let a = if progress >= 1.0 {
                base as u8
            } else {
                let t = ((r - d) / r.min(18.0)).clamp(0.0, 1.0);
                let opening = (t * t * (3.0 - 2.0 * t) * 255.0).round_ties_even() as u32;
                ((base * opening + 127) / 255) as u8
            };
            multiply(&mut frame.pixels[(y * w + x) * 4..][..4], a);
        }
    }
}
#[derive(Clone, Copy, Default, Debug)]
pub struct Vec2 {
    pub x: f64,
    pub y: f64,
}
impl Vec2 {
    fn distance(self, b: Self) -> f64 {
        ((self.x - b.x).powi(2) + (self.y - b.y).powi(2)).sqrt()
    }
}
impl From<Point> for Vec2 {
    fn from(p: Point) -> Self {
        Self {
            x: p.x as f64,
            y: p.y as f64,
        }
    }
}
#[derive(Default)]
pub struct SoftBlob {
    pointer: Point,
    pub lag: Vec2,
    updated: Option<f64>,
    started: f64,
    radius: i32,
    pub contour: Vec<Vec2>,
}
impl SoftBlob {
    pub fn update(&mut self, pointer: Point, radius: i32, now: f64, animations: bool) {
        let seconds = self.updated.map(|t| (now - t) / 1000.0).unwrap_or(0.0);
        if self.updated.is_none() {
            self.started = now;
        }
        if !animations || self.updated.is_none() || seconds > 0.25 {
            self.lag = Vec2::default();
        } else if seconds > 0.0 {
            let decay = (-seconds / 0.12).exp();
            let travel = 0.12 * (1.0 - decay) / seconds;
            self.lag.x = self.lag.x * decay - (pointer.x - self.pointer.x) as f64 * travel;
            self.lag.y = self.lag.y * decay - (pointer.y - self.pointer.y) as f64 * travel;
        }
        let length = self.lag.distance(Vec2::default());
        let limit = radius as f64 * 0.32;
        if length > limit {
            self.lag.x *= limit / length;
            self.lag.y *= limit / length;
        }
        self.pointer = pointer;
        self.radius = radius;
        self.updated = Some(now);
    }
    pub fn apply(&mut self, frame: &mut RevealFrame, progress: f64, animations: bool) {
        let phase = if animations {
            (self.updated.unwrap_or(self.started) - self.started) / 1000.0 * 0.8
        } else {
            0.0
        };
        let length = self.lag.distance(Vec2::default());
        let (axis_x, axis_y) = if length > 0.001 {
            (self.lag.x / length, self.lag.y / length)
        } else {
            (0.0, 0.0)
        };
        self.contour.clear();
        for i in 0..96 {
            let a = i as f64 * std::f64::consts::TAU / 96.0;
            let (x, y) = (a.cos(), a.sin());
            let radius = self.radius as f64
                * (1.0 + 0.075 * (2.0 * a + phase).sin() + 0.022 * (3.0 * a - phase * 0.7).sin());
            let along = x * axis_x + y * axis_y;
            let ox = x * radius + self.lag.x * (0.45 + 0.35 * along)
                - (x - axis_x * along) * length * 0.1;
            let oy = y * radius + self.lag.y * (0.45 + 0.35 * along)
                - (y - axis_y * along) * length * 0.1;
            self.contour.push(Vec2 {
                x: (self.pointer.x - frame.x) as f64 + ox * progress,
                y: (self.pointer.y - frame.y) as f64 + oy * progress,
            });
        }
        apply_convex(&mut frame.pixels, frame.width, frame.height, &self.contour);
    }
}
pub(super) fn coverage_spans(
    width: u32,
    height: u32,
    contour: &[Vec2],
    mut emit: impl FnMut(usize, usize, u8),
) {
    let top = contour
        .iter()
        .map(|p| p.y)
        .fold(f64::INFINITY, f64::min)
        .floor()
        .clamp(0.0, height as f64) as usize;
    let bottom = contour
        .iter()
        .map(|p| p.y)
        .fold(f64::NEG_INFINITY, f64::max)
        .ceil()
        .clamp(0.0, height as f64) as usize;
    for y in top..bottom {
        let mut left = [f64::INFINITY; 4];
        let mut right = [f64::NEG_INFINITY; 4];
        for i in 0..contour.len() {
            let (mut a, mut b) = (contour[i], contour[(i + 1) % contour.len()]);
            if a.y > b.y {
                std::mem::swap(&mut a, &mut b);
            }
            if b.y <= y as f64 || a.y >= y as f64 + 1.0 || b.y - a.y < 0.0001 {
                continue;
            }
            let slope = (b.x - a.x) / (b.y - a.y);
            for s in 0..4 {
                let sy = y as f64 + (s as f64 + 0.5) / 4.0;
                if sy < a.y || sy >= b.y {
                    continue;
                }
                let x = a.x + (sy - a.y) * slope;
                left[s] = left[s].min(x);
                right[s] = right[s].max(x);
            }
        }
        let start = left
            .iter()
            .copied()
            .fold(f64::INFINITY, f64::min)
            .floor()
            .clamp(0.0, width as f64) as usize;
        let end = right
            .iter()
            .copied()
            .fold(f64::NEG_INFINITY, f64::max)
            .ceil()
            .clamp(0.0, width as f64) as usize;
        for x in start..end {
            let mut c = 0.0;
            for s in 0..4 {
                c += (((x + 1) as f64).min(right[s]) - (x as f64).max(left[s])).clamp(0.0, 1.0);
            }
            emit(x, y, (c * 255.0 / 4.0 + 0.5) as u8);
        }
    }
}
fn apply_convex(pixels: &mut [u8], width: u32, height: u32, contour: &[Vec2]) {
    let mut mask = vec![0u8; width as usize * height as usize];
    coverage_spans(width, height, contour, |x, y, a| {
        mask[y * width as usize + x] = a
    });
    for (p, a) in pixels.chunks_exact_mut(4).zip(mask) {
        multiply(p, a);
    }
}

pub fn hash(x: i32, y: i32) -> f64 {
    let mut h = x
        .wrapping_mul(374761393)
        .wrapping_add(y.wrapping_mul(668265263));
    h = (h ^ (h >> 13)).wrapping_mul(1274126177);
    (h ^ (h >> 16)) as u32 as f64 / 4294967296.0
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum GlassState {
    Intact,
    Armed,
    Flying,
    Broken,
    Restoring,
}
pub struct GlassCell {
    pub id: u64,
    pub polygon: Vec<Vec2>,
    pub center: Vec2,
    pub max_r: f64,
    pub area: f64,
    /// Signed radial fracture offset factor in `[-1.0, 1.0]`, scaled by bounded pixel roughness.
    pub jitter: f64,
    pub delay: f64,
    pub seed: f64,
    pub state: GlassState,
    pub break_at: f64,
    pub changed_at: f64,
    pub broken_at: f64,
    pub motion: [f64; 5],
    pub restore: [f64; 6],
}
pub struct GlassEdge {
    pub a: Vec2,
    pub b: Vec2,
    pub mid: Vec2,
    pub first: usize,
    pub second: usize,
}
#[derive(Clone, Copy)]
struct SavedGlassCell {
    state: GlassState,
    break_at: f64,
    changed_at: f64,
    broken_at: f64,
    motion: [f64; 5],
    restore: [f64; 6],
}
pub struct Glass {
    pub cells: Vec<GlassCell>,
    pub edges: Vec<GlassEdge>,
    pub impact: Point,
    pub impact_at: f64,
    pub flash_at: f64,
    pub extent: Rect,
    radius: f64,
    target: i32,
    crack_speed: f64,
    last: Option<Point>,
    pub speed: f64,
    seed: i32,
    pub clip: Option<Rect>,
    mask: Vec<u8>,
    mask_states: Vec<bool>,
    dust: Vec<GlassDust>,
}
struct GlassDust {
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
    born: f64,
    life: f64,
    size: f64,
}
const GLASS_MACRO_STEP: f64 = 90.0;
const GLASS_FRAME_MARGIN: i32 = 150;
const GLASS_REBASE_CUSHION: i32 = 360;
const GLASS_HYSTERESIS_PX: f64 = 24.0;
const GLASS_MIN_DWELL_MS: f64 = 115.0;

#[inline]
fn glass_hash_u32(x: i32, y: i32, k: i32, seed: i32) -> u32 {
    let mut h = (x as u32)
        .wrapping_mul(0x9e3779b1)
        .wrapping_add((y as u32).wrapping_mul(0x85ebca77))
        .wrapping_add((k as u32).wrapping_mul(0xc2b2ae3d))
        ^ (seed as u32).wrapping_mul(0x27d4eb2f);
    h = (h ^ (h >> 15)).wrapping_mul(0x85ebca6b);
    h = (h ^ (h >> 13)).wrapping_mul(0xc2b2ae35);
    h ^ (h >> 16)
}

#[inline]
fn glass_rand(x: i32, y: i32, k: i32, seed: i32) -> f64 {
    glass_hash_u32(x, y, k, seed) as f64 / 4294967296.0
}

#[inline]
fn glass_warp(x: f64, y: f64, seed: i32) -> (f64, f64) {
    let scale = 1.0 / 240.0;
    let sx = x * scale;
    let sy = y * scale;
    let ix = sx.floor() as i32;
    let iy = sy.floor() as i32;
    let fx = sx - ix as f64;
    let fy = sy - iy as f64;
    let ux = fx * fx * (3.0 - 2.0 * fx);
    let uy = fy * fy * (3.0 - 2.0 * fy);
    let sample = |channel: i32| {
        let a = glass_rand(ix, iy, channel, seed) * 2.0 - 1.0;
        let b = glass_rand(ix + 1, iy, channel, seed) * 2.0 - 1.0;
        let c = glass_rand(ix, iy + 1, channel, seed) * 2.0 - 1.0;
        let d = glass_rand(ix + 1, iy + 1, channel, seed) * 2.0 - 1.0;
        let x0 = a + (b - a) * ux;
        let x1 = c + (d - c) * ux;
        x0 + (x1 - x0) * uy
    };
    (sample(71) * 21.0, sample(73) * 21.0)
}

#[inline]
fn pack_site_id(kind: u8, a: i32, b: i32, sub: u8) -> u64 {
    ((kind as u64) << 56)
        | ((sub as u64) << 48)
        | (((a as u32 as u64) & 0x00ff_ffff) << 24)
        | ((b as u32 as u64) & 0x00ff_ffff)
}

impl Glass {
    pub fn extent_for(center: Point, radius: i32) -> Rect {
        let half = radius.clamp(72, 640) + GLASS_FRAME_MARGIN + GLASS_REBASE_CUSHION;
        Rect::from_center(center, half, half)
    }

    #[inline]
    pub fn radial_jitter_amp(radius: f64) -> f64 {
        (radius * 0.14).clamp(11.0, 32.0)
    }

    pub fn new(impact: Point, radius: i32, now: f64, seed: u64, clip: Option<Rect>) -> Self {
        let clamped = radius.clamp(48, 640);
        let seed_i32 = ((seed ^ (seed >> 32)) as i32) | 1;
        let mut m = Self {
            cells: Vec::new(),
            edges: Vec::new(),
            impact,
            impact_at: now,
            flash_at: now,
            extent: Self::extent_for(impact, clamped),
            radius: clamped as f64,
            target: clamped,
            crack_speed: (clamped as f64 / 260.0).clamp(0.65, 3.2),
            last: None,
            speed: 0.0,
            seed: seed_i32,
            clip,
            mask: Vec::new(),
            mask_states: Vec::new(),
            dust: Vec::new(),
        };
        m.generate(None);
        m
    }

    fn generate(&mut self, preserved: Option<&std::collections::HashMap<u64, SavedGlassCell>>) {
        self.cells.clear();
        self.edges.clear();
        self.mask.resize(
            self.extent.width() as usize * self.extent.height() as usize,
            0,
        );
        self.mask.fill(0);
        self.mask_states.clear();
        if preserved.is_none() {
            self.dust.clear();
        }
        let bounds = self
            .clip
            .map(|c| self.extent.intersect(c))
            .unwrap_or(self.extent);
        if bounds.is_empty() {
            return;
        }

        // Screen-locked multi-scale Voronoi sites:
        // 1. Variable 1..=3 sub-sites per 90px screen macro-cell + domain warp -> non-uniform
        //    mixed-scale irregular shards (~24..86 px), fixed in screen space regardless of
        //    pointer position or wheel zoom radius.
        // 2. Fixed impact-origin radial splinters anchored permanently at `self.impact`.
        let pad = (GLASS_MACRO_STEP * 3.0).ceil() as i32;
        let expand = Rect {
            left: bounds.left - pad,
            top: bounds.top - pad,
            right: bounds.right + pad,
            bottom: bounds.bottom + pad,
        };
        let gx0 = (expand.left as f64 / GLASS_MACRO_STEP).floor() as i32;
        let gx1 = (expand.right as f64 / GLASS_MACRO_STEP).ceil() as i32;
        let gy0 = (expand.top as f64 / GLASS_MACRO_STEP).floor() as i32;
        let gy1 = (expand.bottom as f64 / GLASS_MACRO_STEP).ceil() as i32;

        let impact_v = Vec2::from(self.impact);
        let seed = self.seed;
        let mut raw_sites: Vec<(u64, Vec2, i32, i32, i32)> =
            Vec::with_capacity(((gx1 - gx0 + 1) * (gy1 - gy0 + 1) * 2).max(32) as usize);

        if expand.contains(self.impact)
            || impact_v.distance(Vec2 {
                x: expand.left.clamp(self.impact.x, expand.right) as f64,
                y: expand.top.clamp(self.impact.y, expand.bottom) as f64,
            }) < 160.0
        {
            raw_sites.push((pack_site_id(2, 0, 0, 0), impact_v, 0, 0, 900));
            for (ring_idx, (base_r, count)) in [(31.0, 6usize), (68.0, 10usize)].into_iter().enumerate()
            {
                let phase = glass_rand(ring_idx as i32, 17, 901, seed) * std::f64::consts::TAU;
                for i in 0..count {
                    let h_ang = glass_rand(ring_idx as i32, i as i32, 902, seed);
                    let h_rad = glass_rand(ring_idx as i32, i as i32, 903, seed);
                    let angle = phase
                        + i as f64 * std::f64::consts::TAU / count as f64
                        + (h_ang - 0.5) * (0.72 / count as f64 * 6.0);
                    let dist = base_r * (0.78 + 0.46 * h_rad);
                    let p = Vec2 {
                        x: impact_v.x + angle.cos() * dist,
                        y: impact_v.y + angle.sin() * dist,
                    };
                    raw_sites.push((
                        pack_site_id(2, ring_idx as i32 + 1, i as i32, 0),
                        p,
                        ring_idx as i32 + 1,
                        i as i32,
                        910 + ring_idx as i32,
                    ));
                }
            }
        }

        // Non-uniform sub-cell anchors for 1, 2, or 3 sites inside a macro-cell.
        for gy in gy0..=gy1 {
            let base_y = gy as f64 * GLASS_MACRO_STEP;
            for gx in gx0..=gx1 {
                let base_x = gx as f64 * GLASS_MACRO_STEP;
                let density_h = glass_rand(gx, gy, 0, seed);
                let count: u8 = if density_h < 0.25 {
                    1
                } else if density_h < 0.72 {
                    2
                } else {
                    3
                };
                let rot = glass_rand(gx, gy, 1, seed) * std::f64::consts::TAU;
                for sub in 0..count {
                    let k_base = 10 + (sub as i32) * 4;
                    let rx = glass_rand(gx, gy, k_base, seed);
                    let ry = glass_rand(gx, gy, k_base + 1, seed);
                    let (local_x, local_y) = if count == 1 {
                        (0.18 + 0.64 * rx, 0.18 + 0.64 * ry)
                    } else {
                        let a = rot + sub as f64 * std::f64::consts::TAU / count as f64;
                        let r = 0.22 + 0.16 * rx;
                        (
                            (0.5 + a.cos() * r + (ry - 0.5) * 0.22).clamp(0.06, 0.94),
                            (0.5 + a.sin() * r + (rx - 0.5) * 0.22).clamp(0.06, 0.94),
                        )
                    };
                    let ux = base_x + local_x * GLASS_MACRO_STEP;
                    let uy = base_y + local_y * GLASS_MACRO_STEP;
                    let (wx, wy) = glass_warp(ux, uy, seed);
                    let p = Vec2 {
                        x: ux + wx,
                        y: uy + wy,
                    };
                    let d_imp = p.distance(impact_v);
                    if d_imp < 88.0 {
                        // Blend smoothly out of the radial impact core so polygons don't crowd.
                        if d_imp < 48.0
                            || glass_rand(gx, gy, k_base + 2, seed) < (88.0 - d_imp) / 40.0
                        {
                            continue;
                        }
                    }
                    raw_sites.push((pack_site_id(1, gx, gy, sub), p, gx, gy, k_base + 3));
                }
            }
        }

        // Bucket sites into a uniform spatial grid for exact O(N) Voronoi half-plane clipping,
        // discarding any near-coincident site (< 8 px) deterministically.
        let b_step = GLASS_MACRO_STEP;
        let bx0 = (expand.left as f64 / b_step).floor() as i32 - 1;
        let by0 = (expand.top as f64 / b_step).floor() as i32 - 1;
        let bw = ((expand.right as f64 / b_step).ceil() as i32 + 2 - bx0).max(1) as usize;
        let bh = ((expand.bottom as f64 / b_step).ceil() as i32 + 2 - by0).max(1) as usize;
        let mut buckets: Vec<Vec<usize>> = vec![Vec::new(); bw * bh];
        let mut sites: Vec<(u64, Vec2, i32, i32, i32)> = Vec::with_capacity(raw_sites.len());

        for item in raw_sites {
            let p = item.1;
            let bx = ((p.x / b_step).floor() as i32 - bx0).clamp(0, bw as i32 - 1);
            let by = ((p.y / b_step).floor() as i32 - by0).clamp(0, bh as i32 - 1);
            let mut too_close = false;
            'check: for yy in (by - 1).max(0)..=(by + 1).min(bh as i32 - 1) {
                for xx in (bx - 1).max(0)..=(bx + 1).min(bw as i32 - 1) {
                    for &existing in &buckets[yy as usize * bw + xx as usize] {
                        if sites[existing].1.distance(p) < 8.0 {
                            too_close = true;
                            break 'check;
                        }
                    }
                }
            }
            if !too_close {
                let idx = sites.len();
                sites.push(item);
                buckets[by as usize * bw + bx as usize].push(idx);
            }
        }

        let clip_l = bounds.left as f64 - 1.0;
        let clip_t = bounds.top as f64 - 1.0;
        let clip_r = bounds.right as f64 + 1.0;
        let clip_b = bounds.bottom as f64 + 1.0;
        let max_ring = bw.max(bh) as i32;
        let mut ring_neighbors: Vec<(f64, Vec2)> = Vec::with_capacity(48);

        for (index, &(id, site, hx, hy, hk)) in sites.iter().enumerate() {
            // Fast skip for padding sites well outside `bounds` that cannot reach the clip box.
            let near_x = site.x.clamp(clip_l, clip_r);
            let near_y = site.y.clamp(clip_t, clip_b);
            if (site.x - near_x).hypot(site.y - near_y) > GLASS_MACRO_STEP * 2.2 {
                continue;
            }

            let mut polygon = vec![
                Vec2 { x: clip_l, y: clip_t },
                Vec2 { x: clip_r, y: clip_t },
                Vec2 { x: clip_r, y: clip_b },
                Vec2 { x: clip_l, y: clip_b },
            ];
            let sbx = ((site.x / b_step).floor() as i32 - bx0).clamp(0, bw as i32 - 1);
            let sby = ((site.y / b_step).floor() as i32 - by0).clamp(0, bh as i32 - 1);
            let mut far = polygon
                .iter()
                .map(|p| site.distance(*p))
                .fold(0.0, f64::max);

            for ring in 0..=max_ring {
                if ring >= 2 && ((ring - 1) as f64 * b_step) * 0.5 >= far {
                    break;
                }
                ring_neighbors.clear();
                let y_min = (sby - ring).max(0);
                let y_max = (sby + ring).min(bh as i32 - 1);
                let x_min = (sbx - ring).max(0);
                let x_max = (sbx + ring).min(bw as i32 - 1);
                for yy in y_min..=y_max {
                    for xx in x_min..=x_max {
                        if ring > 0 && (xx - sbx).abs().max((yy - sby).abs()) != ring {
                            continue;
                        }
                        for &other in &buckets[yy as usize * bw + xx as usize] {
                            if other != index {
                                let q = sites[other].1;
                                let d = site.distance(q);
                                if d * 0.5 < far {
                                    ring_neighbors.push((d, q));
                                }
                            }
                        }
                    }
                }
                if ring_neighbors.is_empty() {
                    continue;
                }
                ring_neighbors.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
                for &(distance, q) in &ring_neighbors {
                    if distance * 0.5 >= far {
                        break;
                    }
                    let qx = q.x - site.x;
                    let qy = q.y - site.y;
                    let half = (qx * qx + qy * qy) * 0.5;
                    let mut next = Vec::with_capacity(polygon.len() + 1);
                    for i in 0..polygon.len() {
                        let a = polygon[i];
                        let b = polygon[(i + 1) % polygon.len()];
                        let fa = (a.x - site.x) * qx + (a.y - site.y) * qy - half;
                        let fb = (b.x - site.x) * qx + (b.y - site.y) * qy - half;
                        if fa <= 0.0 {
                            next.push(a);
                        }
                        if (fa < 0.0 && fb > 0.0) || (fa > 0.0 && fb < 0.0) {
                            let t = fa / (fa - fb);
                            next.push(Vec2 {
                                x: a.x + (b.x - a.x) * t,
                                y: a.y + (b.y - a.y) * t,
                            });
                        }
                    }
                    polygon = next;
                    if polygon.len() < 3 {
                        break;
                    }
                    far = polygon
                        .iter()
                        .map(|p| site.distance(*p))
                        .fold(0.0, f64::max);
                }
                if polygon.len() < 3 {
                    break;
                }
            }
            if polygon.len() < 3 {
                continue;
            }
            let area = polygon
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let q = polygon[(i + 1) % polygon.len()];
                    p.x * q.y - q.x * p.y
                })
                .sum::<f64>()
                .abs()
                * 0.5;
            if area < 4.0 {
                continue;
            }
            let center = Vec2 {
                x: polygon.iter().map(|p| p.x).sum::<f64>() / polygon.len() as f64,
                y: polygon.iter().map(|p| p.y).sum::<f64>() / polygon.len() as f64,
            };
            let max_r = polygon
                .iter()
                .map(|p| center.distance(*p))
                .fold(0.0, f64::max);
            // Triangular-distributed jitter in `[-1.0, 1.0]` so ragged splinters exist without
            // uniform flat bands.
            let j1 = glass_rand(hx, hy, hk + 100, seed);
            let j2 = glass_rand(hx, hy, hk + 101, seed);
            let jitter = (j1 + j2) - 1.0;
            let delay = glass_rand(hx, hy, hk + 102, seed) * 36.0;
            let cell_seed = glass_rand(hx, hy, hk + 103, seed);
            let saved = preserved.and_then(|map| map.get(&id)).copied();
            self.cells.push(GlassCell {
                id,
                polygon,
                center,
                max_r,
                area,
                jitter,
                delay,
                seed: cell_seed,
                state: saved.map_or(GlassState::Intact, |s| s.state),
                break_at: saved.map_or(0.0, |s| s.break_at),
                changed_at: saved.map_or(0.0, |s| s.changed_at),
                broken_at: saved.map_or(0.0, |s| s.broken_at),
                motion: saved.map_or([0.0; 5], |s| s.motion),
                restore: saved.map_or([0.0; 6], |s| s.restore),
            });
        }

        // Precompute shared interior polygon edges once in deterministic sorted order so
        // `draw_cracks` performs zero per-frame HashMap allocations and is cross-run deterministic.
        let key = |p: Vec2| {
            let x = (p.x * 2.0).round_ties_even() as i64;
            let y = (p.y * 2.0).round_ties_even() as i64;
            (x << 32) ^ (y & 0xffff_ffff)
        };
        let mut edge_map: std::collections::HashMap<(i64, i64), (Vec2, Vec2, usize, Option<usize>)> =
            std::collections::HashMap::with_capacity(self.cells.len() * 3);
        for (cell_idx, c) in self.cells.iter().enumerate() {
            for i in 0..c.polygon.len() {
                let a = c.polygon[i];
                let b = c.polygon[(i + 1) % c.polygon.len()];
                let ka = key(a);
                let kb = key(b);
                if ka == kb {
                    continue;
                }
                let k = if ka < kb { (ka, kb) } else { (kb, ka) };
                if let Some(entry) = edge_map.get_mut(&k) {
                    entry.3 = Some(cell_idx);
                } else {
                    edge_map.insert(k, (a, b, cell_idx, None));
                }
            }
        }
        let mut keyed_edges: Vec<((i64, i64), GlassEdge)> = edge_map
            .into_iter()
            .filter_map(|(k, (a, b, first, second))| {
                let second = second?;
                Some((
                    k,
                    GlassEdge {
                        a,
                        b,
                        mid: Vec2 {
                            x: (a.x + b.x) * 0.5,
                            y: (a.y + b.y) * 0.5,
                        },
                        first,
                        second,
                    },
                ))
            })
            .collect();
        keyed_edges.sort_unstable_by_key(|(k, _)| *k);
        self.edges = keyed_edges.into_iter().map(|(_, e)| e).collect();
    }

    pub fn update(&mut self, pointer: Point, radius: i32, now: f64, dt: f64) {
        let clamped_r = radius.clamp(48, 640);
        self.target = clamped_r;
        self.radius += (clamped_r as f64 - self.radius) * (1.0 - (-dt / 85.0).exp());
        if (self.radius - clamped_r as f64).abs() < 0.05 {
            self.radius = clamped_r as f64;
        }
        if let Some(last) = self.last {
            let instant = Vec2::from(last).distance(pointer.into()) / dt.max(0.5) * 1000.0;
            self.speed += (instant - self.speed) * (1.0 - (-dt / 65.0).exp());
        }
        self.last = Some(pointer);

        let silent = self.speed > 1150.0;
        let allow_dust = self.speed < 680.0 && self.dust.len() < 160;
        let (mut animating, mut area) = (0usize, 0.0);
        for c in &self.cells {
            if matches!(c.state, GlassState::Flying | GlassState::Restoring) {
                animating += 1;
                area += c.area;
            }
        }
        let max_area = (self.radius * self.radius * 0.90).max(180_000.0);
        let mut launched = 0usize;
        let initial_wave = now - self.impact_at < 360.0;
        let pointer_v: Vec2 = pointer.into();
        let center: Vec2 = if initial_wave {
            self.impact.into()
        } else {
            pointer_v
        };
        let jitter_amp = Self::radial_jitter_amp(self.radius);
        let frame_bound_r = (clamped_r as f64).min(self.radius) + GLASS_FRAME_MARGIN as f64;

        for c in &mut self.cells {
            let dist = c.center.distance(pointer_v);
            // Guarantee every holed polygon vertex stays strictly inside the `radius + 150`
            // reveal window so trailing shards never clip against a rectangular frame wall.
            let safe_r = (frame_bound_r - c.max_r - 10.0).max(24.0);
            let break_r = (self.radius + c.jitter * jitter_amp)
                .clamp(18.0, (safe_r - GLASS_HYSTERESIS_PX - 6.0).max(18.0));
            let heal_r = (break_r + GLASS_HYSTERESIS_PX).min((safe_r - 4.0).max(break_r));
            let hold_band = matches!(
                c.state,
                GlassState::Armed | GlassState::Flying | GlassState::Broken
            );
            let inside = dist < if hold_band { heal_r } else { break_r };
            let budget = animating < 96 && area + c.area <= max_area;
            let near_wall = dist >= safe_r - 22.0;

            match c.state {
                GlassState::Intact => {
                    if inside {
                        if silent {
                            c.state = GlassState::Broken;
                            c.changed_at = now;
                            c.broken_at = now;
                        } else {
                            c.break_at = if initial_wave {
                                now.max(
                                    self.impact_at
                                        + (c.center.distance(self.impact.into()) + c.delay)
                                            / self.crack_speed,
                                ) + c.seed * 36.0
                            } else {
                                now + 6.0 + c.seed * 26.0
                            };
                            c.state = GlassState::Armed;
                        }
                    }
                }
                GlassState::Armed => {
                    if !inside {
                        c.state = GlassState::Intact;
                    } else if now >= c.break_at {
                        if !silent && launched < 18 && budget {
                            let dx = c.center.x - center.x;
                            let dy = c.center.y - center.y;
                            let d = (dx * dx + dy * dy).sqrt().max(1.0);
                            let r1 = c.seed;
                            let r2 = (c.seed * 7.31).fract();
                            let r3 = (c.seed * 13.7).fract();
                            let v = 150.0 * (0.5 + r1);
                            c.motion = [
                                dx / d * v + (r2 - 0.5) * v * 0.6,
                                dy / d * v * 0.6 + (r3 - 0.5) * v * 0.4 - 40.0,
                                (r1 - 0.5) * 2.0 * 2.6,
                                1.5 + r2 * 3.0,
                                r3 * 6.28,
                            ];
                            c.state = GlassState::Flying;
                            c.changed_at = now;
                            c.broken_at = now;
                            launched += 1;
                            animating += 1;
                            area += c.area;
                            if allow_dust || initial_wave {
                                for k in 0..(0.5 * (2.0 + r1 * 4.0)).round_ties_even() as i32 {
                                    let seed = (c.seed * 1e6) as i32;
                                    let rnd = |n: i32| {
                                        hash(seed.wrapping_add(k * 31), n.wrapping_add(now as i32))
                                    };
                                    self.dust.push(GlassDust {
                                        x: c.center.x + (rnd(1) - 0.5) * 20.0,
                                        y: c.center.y + (rnd(2) - 0.5) * 20.0,
                                        vx: dx / d * (80.0 + rnd(3) * 220.0)
                                            + (rnd(4) - 0.5) * 160.0,
                                        vy: dy / d * (60.0 + rnd(5) * 160.0) - 60.0
                                            + (rnd(6) - 0.5) * 120.0,
                                        born: now,
                                        life: 250.0 + rnd(7) * 350.0,
                                        size: 1.0 + rnd(8) * 1.8,
                                    });
                                }
                            }
                        } else if silent || !budget {
                            c.state = GlassState::Broken;
                            c.changed_at = now;
                            c.broken_at = now;
                        }
                    }
                }
                GlassState::Flying => {
                    if dist >= safe_r {
                        c.state = GlassState::Intact;
                        c.changed_at = now;
                    } else if !inside
                        && (silent || near_wall || now - c.broken_at >= GLASS_MIN_DWELL_MS)
                    {
                        if silent {
                            c.state = GlassState::Intact;
                        } else {
                            c.restore =
                                glass_pose(c, now).unwrap_or([0.0, 0.0, 0.0, 0.75, 1.0, 0.0]);
                            c.state = GlassState::Restoring;
                            c.changed_at = now;
                        }
                    } else if now - c.changed_at > 550.0 {
                        c.state = GlassState::Broken;
                        c.changed_at = now;
                    }
                }
                GlassState::Broken => {
                    if dist >= safe_r {
                        c.state = GlassState::Intact;
                        c.changed_at = now;
                    } else if !inside
                        && (silent || near_wall || now - c.broken_at >= GLASS_MIN_DWELL_MS)
                    {
                        if silent || !budget {
                            c.state = GlassState::Intact;
                        } else {
                            c.restore = [
                                (c.seed - 0.5) * 60.0,
                                30.0,
                                (c.seed - 0.5) * 0.8,
                                0.75,
                                1.0,
                                0.0,
                            ];
                            c.state = GlassState::Restoring;
                            c.changed_at = now;
                            animating += 1;
                            area += c.area;
                        }
                    }
                }
                GlassState::Restoring => {
                    if inside {
                        // Pointer returned over a closing hole: keep the hole open smoothly
                        // without slamming opaque (`Intact`) or spawning a duplicate explosion.
                        c.state = GlassState::Broken;
                        c.changed_at = now;
                        c.broken_at = now;
                    } else if dist >= safe_r || now - c.changed_at >= 220.0 {
                        c.state = GlassState::Intact;
                        c.changed_at = now;
                        c.break_at = 0.0;
                    }
                }
            }
        }
    }

    pub fn apply(&mut self, frame: &mut RevealFrame, now: f64) {
        self.dust.retain(|p| now - p.born < p.life);
        let fw = frame.width as usize;
        let fh = frame.height as usize;
        self.mask_states.resize(self.cells.len(), false);
        let mask_width = self.extent.width() as usize;
        for (index, c) in self.cells.iter().enumerate() {
            let holed = matches!(
                c.state,
                GlassState::Flying | GlassState::Broken | GlassState::Restoring
            );
            if holed == self.mask_states[index] {
                continue;
            }
            self.mask_states[index] = holed;
            let poly: Vec<_> = c
                .polygon
                .iter()
                .map(|p| Vec2 {
                    x: p.x - self.extent.left as f64,
                    y: p.y - self.extent.top as f64,
                })
                .collect();
            coverage_spans(
                self.extent.width() as u32,
                self.extent.height() as u32,
                &poly,
                |x, y, a| {
                    let i = y * mask_width + x;
                    self.mask[i] = if holed {
                        self.mask[i].saturating_add(a)
                    } else {
                        self.mask[i].saturating_sub(a)
                    };
                },
            );
        }

        // Fast row-sliced mask application: zero-fills outside rows/columns and skips interior
        // `a == 255` pixels without per-pixel 4-channel division.
        let frame_bounds = frame.bounds();
        let overlap = frame_bounds.intersect(self.extent);
        if overlap.is_empty() {
            frame.pixels.fill(0);
        } else {
            let ox0 = (overlap.left - frame.x) as usize;
            let ox1 = (overlap.right - frame.x) as usize;
            let oy0 = (overlap.top - frame.y) as usize;
            let oy1 = (overlap.bottom - frame.y) as usize;
            if oy0 > 0 {
                frame.pixels[..oy0 * fw * 4].fill(0);
            }
            if oy1 < fh {
                frame.pixels[oy1 * fw * 4..].fill(0);
            }
            let mx0 = (overlap.left - self.extent.left) as usize;
            let span_w = ox1 - ox0;
            for fy in oy0..oy1 {
                let row_start = fy * fw * 4;
                if ox0 > 0 {
                    frame.pixels[row_start..row_start + ox0 * 4].fill(0);
                }
                if ox1 < fw {
                    frame.pixels[row_start + ox1 * 4..row_start + fw * 4].fill(0);
                }
                let my = (frame.y + fy as i32 - self.extent.top) as usize;
                let mask_row = &self.mask[my * mask_width + mx0..my * mask_width + mx0 + span_w];
                let dst_row = &mut frame.pixels[row_start + ox0 * 4..row_start + ox1 * 4];
                for (px, &a) in dst_row.chunks_exact_mut(4).zip(mask_row) {
                    if a == 0 {
                        px.fill(0);
                    } else if a != 255 {
                        multiply(px, a);
                    }
                }
            }
        }
        super::glass_painter::draw_cracks(frame, self, now, self.last.unwrap_or(self.impact));
    }

    pub fn smoothed_radius(&self) -> f64 {
        self.radius
    }

    pub fn crack_front(&self, now: f64) -> f64 {
        if now - self.impact_at >= 360.0 {
            f64::INFINITY
        } else {
            (now - self.impact_at).max(0.0) * self.crack_speed
        }
    }

    pub fn is_settled(&self, now: f64) -> bool {
        (self.radius - self.target as f64).abs() < 0.05
            && now - self.flash_at >= 160.0
            && self.dust.iter().all(|p| now - p.born >= p.life)
            && !self.cells.iter().any(|c| {
                matches!(
                    c.state,
                    GlassState::Armed | GlassState::Flying | GlassState::Restoring
                )
            })
    }

    /// Pans or expands `self.extent` to cover `point` and `radius` while preserving the
    /// screen-locked Voronoi geometry and every existing cell's live fracture/flight state.
    pub fn rebase(&mut self, point: Point, radius: i32, _now: f64) {
        let clamped = radius.clamp(48, 640);
        let saved: std::collections::HashMap<u64, SavedGlassCell> = self
            .cells
            .iter()
            .filter(|c| c.state != GlassState::Intact)
            .map(|c| {
                (
                    c.id,
                    SavedGlassCell {
                        state: c.state,
                        break_at: c.break_at,
                        changed_at: c.changed_at,
                        broken_at: c.broken_at,
                        motion: c.motion,
                        restore: c.restore,
                    },
                )
            })
            .collect();
        self.extent = Self::extent_for(point, clamped);
        self.target = clamped;
        self.generate(Some(&saved));
    }
    pub fn draw_flash(&self, frame: &mut RevealFrame, now: f64) {
        let flash = (now - self.flash_at) / 160.0;
        if (0.0..1.0).contains(&flash) {
            let a = 0.9 * 0.5 * (1.0 - flash);
            let radius = 90.0 * (1.0 + flash);
            let center = Vec2::from(self.impact);
            for y in 0..frame.height {
                for x in 0..frame.width {
                    let p = Vec2 {
                        x: frame.x as f64 + x as f64 + 0.5,
                        y: frame.y as f64 + y as f64 + 0.5,
                    };
                    let d = p.distance(center);
                    if d < radius {
                        blend(
                            &mut frame.pixels[((y * frame.width + x) * 4) as usize..][..4],
                            [255, 255, 255],
                            a * (1.0 - d / radius).powi(2),
                        );
                    }
                }
            }
        }
    }
    pub fn draw_dust(&self, frame: &mut RevealFrame, now: f64) {
        for p in &self.dust {
            let t = (now - p.born) / 1000.0;
            let u = (now - p.born) / p.life;
            if !(0.0..1.0).contains(&u) {
                continue;
            }
            let alpha = 1.0 - u;
            let size = p.size * (1.0 - u * 0.5);
            let cx = p.x + p.vx * t;
            let cy = p.y + p.vy * t + 700.0 * t * t;
            let area = Rect {
                left: (cx - size).floor() as i32,
                top: (cy - size).floor() as i32,
                right: (cx + size).ceil() as i32 + 1,
                bottom: (cy + size).ceil() as i32 + 1,
            }
            .intersect(frame.bounds());
            for y in area.top..area.bottom {
                for x in area.left..area.right {
                    let coverage = (size + 0.5 - (x as f64 + 0.5 - cx).hypot(y as f64 + 0.5 - cy))
                        .clamp(0.0, 1.0);
                    if coverage > 0.0 {
                        let i = (((y - frame.y) as u32 * frame.width + (x - frame.x) as u32) * 4)
                            as usize;
                        blend(
                            &mut frame.pixels[i..i + 4],
                            [255, 246, 234],
                            alpha * coverage,
                        );
                    }
                }
            }
        }
    }
}
pub fn glass_pose(c: &GlassCell, now: f64) -> Option<[f64; 6]> {
    match c.state {
        GlassState::Flying => {
            let t = (now - c.changed_at) / 1000.0;
            let u = (t / 0.55).clamp(0.0, 1.0);
            Some([
                c.motion[0] * t,
                c.motion[1] * t + 0.5 * 650.0 * t * t,
                c.motion[2] * t,
                1.0 - 0.35 * u,
                1.0 - 0.5 * 0.9 * (c.motion[4] + c.motion[3] * t).sin().abs(),
                if u < 0.55 {
                    1.0
                } else {
                    1.0 - (u - 0.55) / 0.45
                },
            ])
        }
        GlassState::Restoring => {
            let u = 1.0 - (1.0 - ((now - c.changed_at) / 220.0).clamp(0.0, 1.0)).powi(3);
            let f = c.restore;
            Some([
                f[0] * (1.0 - u),
                f[1] * (1.0 - u),
                f[2] * (1.0 - u),
                f[3] + (1.0 - f[3]) * u,
                f[4] + (1.0 - f[4]) * u,
                (f[5] + (1.0 - f[5]) * (u * 2.5).min(1.0)).clamp(0.0, 1.0),
            ])
        }
        _ => None,
    }
}
pub fn blend(p: &mut [u8], color: [u8; 3], a: f64) {
    let a = (a.clamp(0.0, 1.0) * 255.0).round() as u32;
    for c in 0..3 {
        p[c] = ((color[c] as u32 * a + p[c] as u32 * (255 - a) + 127) / 255).min(255) as u8;
    }
    p[3] = (a + (p[3] as u32 * (255 - a) + 127) / 255).min(255) as u8;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn opening_and_radius_match_original() {
        assert_eq!(opening_progress(0.0), 0.0);
        assert_eq!(opening_progress(0.25), 0.875);
        assert_eq!(opening_progress(0.5), 1.0);
        assert_eq!(step_radius(160, 1), 189);
        assert_eq!(step_radius(160, -1), 136);
        assert_eq!(step_radius(72, -1), 72);
        assert_eq!(step_radius(640, 1), 640);
        assert_eq!(feather(142.0, 160.0), 255);
        assert_eq!(feather(160.0, 160.0), 0);
    }
    #[test]
    fn blob_lag_is_clamped() {
        let mut b = SoftBlob::default();
        b.update((0, 0).into(), 160, 0.0, true);
        b.update((1000, 0).into(), 160, 16.0, true);
        assert!(b.lag.distance(Vec2::default()) <= 51.20001);
    }
}
