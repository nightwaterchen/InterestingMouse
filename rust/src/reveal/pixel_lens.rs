//! Screen-locked pixel lens reveal opening.
//!
//! Renders an organically warped, critically damped reveal aperture quantized to a
//! fixed screen-space square grid, with per-cell asynchronous attack/release
//! scaling, crisp colorless integer pixel borders, soft neutral edge definition,
//! speed-gated scan boxes, and a whisper-faint interior lattice.
use super::{Point, Rect, RevealFrame};
use std::collections::HashMap;
use std::f64::consts::TAU;

const BUCKETS: usize = 8;
const OUTER_GLOW_BLEED: i32 = 2;
const FULL_EASE_THRESHOLD: f64 = 0.94;

// Premultiplied-compatible neutral achromatic BGR values (`B == G == R`, zero color cast).
const RIM_NEUTRAL_BGR: [u32; 3] = [216, 216, 216];
const CORE_NEUTRAL_BGR: [u32; 3] = [252, 252, 252];
const HALO_NEUTRAL_BGR: [u32; 3] = [116, 116, 116];
const SCAN_BOX_BGR: [u32; 3] = [242, 242, 242];
const DARK_BACKING_BGR: [u32; 3] = [36, 36, 36];

#[derive(Clone, Copy, Default)]
struct CellState {
    /// Openness in `[0.0, 1.0]`.
    open: f32,
    /// Fresh-scan outline flash in `[0.0, 1.0]`.
    scan: f32,
    /// Whether this cell is currently selected inside the organic lens field.
    target: bool,
    /// Last update generation for sparse pruning without rebuilding maps.
    seen: u64,
}

impl CellState {
    #[inline]
    fn ease_open(open: f32) -> f64 {
        let inv = 1.0 - open as f64;
        1.0 - inv * inv * inv
    }

    #[inline]
    fn is_full(open: f32) -> bool {
        Self::ease_open(open) >= FULL_EASE_THRESHOLD
    }
}

pub struct PixelLens {
    cells: HashMap<(i32, i32), CellState>,
    cell_px: i32,
    seed: i32,
    elapsed: f64,
    presence: f64,
    pointer: Point,
    lens_x: f64,
    lens_y: f64,
    vx: f64,
    vy: f64,
    speed: f64,
    smoothed_radius: f64,
    tick: u64,
    // Reusable scratch & baked per-frame dense grid (zero per-frame heap allocs in steady state).
    noise_buf: Vec<f64>,
    live_rect: Rect,
    grid_x0: i32,
    grid_y0: i32,
    grid_w: usize,
    grid_h: usize,
    grid_open: Vec<f32>,
    grid_full: Vec<u8>,
    scan_cells: Vec<(i32, i32, f32)>,
}

impl PixelLens {
    pub fn bounds(p: Point, r: i32) -> Rect {
        // Organic max radius (~1.42r) + clamped lag (~0.20r) + safe smooth-decay margin.
        let half = (r as f64 * 1.75).ceil() as i32 + 64;
        Rect::from_center(p, half, half)
    }

    pub fn new(pointer: Point, r: i32, _now: f64, seed: i32) -> Self {
        // Even physical cell size in 12..=22 so lattice and centered squares align cleanly.
        let raw = (14.0 * (r.max(72) as f64 / 160.0).powf(0.35) / 2.0).round() as i32 * 2;
        let cell_px = raw.clamp(12, 22);
        Self {
            cells: HashMap::with_capacity(512),
            cell_px,
            seed: seed.rem_euclid(1 << 20),
            elapsed: 0.0,
            presence: 0.0,
            pointer,
            lens_x: pointer.x as f64,
            lens_y: pointer.y as f64,
            vx: 0.0,
            vy: 0.0,
            speed: 0.0,
            smoothed_radius: r.max(1) as f64,
            tick: 0,
            noise_buf: Vec::new(),
            live_rect: Rect::default(),
            grid_x0: 0,
            grid_y0: 0,
            grid_w: 0,
            grid_h: 0,
            grid_open: Vec::new(),
            grid_full: Vec::new(),
            scan_cells: Vec::with_capacity(64),
        }
    }

    #[cfg(test)]
    pub(crate) fn cell_size(&self) -> i32 {
        self.cell_px
    }

    #[cfg(test)]
    pub(crate) fn lens_center(&self) -> (f64, f64) {
        (self.lens_x, self.lens_y)
    }

    #[cfg(test)]
    pub(crate) fn active_cell_count(&self) -> usize {
        self.cells.len()
    }

    pub fn update(&mut self, p: Point, r: i32, _now: f64, dt_ms: f64, animations: bool) {
        let dt = (dt_ms / 1000.0).clamp(0.0005, 0.05);
        self.tick = self.tick.wrapping_add(1);

        let moved = ((p.x - self.pointer.x) as f64).hypot((p.y - self.pointer.y) as f64);
        let inst_speed = moved / dt;
        self.speed += (inst_speed - self.speed) * (1.0 - (-dt / 0.06).exp());
        self.pointer = p;

        let target_r = r.clamp(72, 640) as f64;
        if !animations {
            self.smoothed_radius = target_r;
            self.presence = 1.0;
            self.lens_x = p.x as f64;
            self.lens_y = p.y as f64;
            self.vx = 0.0;
            self.vy = 0.0;
            self.speed = 0.0;
        } else {
            self.elapsed += dt;
            let r_alpha = 1.0 - (-dt / 0.065).exp();
            self.smoothed_radius += (target_r - self.smoothed_radius) * r_alpha;
            if (self.smoothed_radius - target_r).abs() < 0.05 {
                self.smoothed_radius = target_r;
            }
            self.presence += (1.0 - self.presence) * (1.0 - (-dt * 10.5).exp());
            if self.presence > 0.999 {
                self.presence = 1.0;
            }

            // Snappy critically-damped spring follow (visualDuration ~0.085s, zero bounce).
            let omega = TAU / (0.085 * 1.2);
            let stiffness = omega * omega;
            let damping = 2.0 * omega;
            let h = dt / 4.0;
            let tx = p.x as f64;
            let ty = p.y as f64;
            for _ in 0..4 {
                self.vx += (stiffness * (tx - self.lens_x) - damping * self.vx) * h;
                self.vy += (stiffness * (ty - self.lens_y) - damping * self.vy) * h;
                self.lens_x += self.vx * h;
                self.lens_y += self.vy * h;
            }
            if !self.lens_x.is_finite() || !self.lens_y.is_finite() {
                self.lens_x = tx;
                self.lens_y = ty;
                self.vx = 0.0;
                self.vy = 0.0;
            }
            // Keep lens tightly coupled to pointer so pointer never detaches from the aperture.
            let max_lag = (self.smoothed_radius * 0.20).max(16.0);
            let lx = self.lens_x - tx;
            let ly = self.lens_y - ty;
            let lag = lx.hypot(ly);
            if lag > max_lag {
                let scale = max_lag / lag;
                self.lens_x = tx + lx * scale;
                self.lens_y = ty + ly * scale;
                let nx = lx / lag;
                let ny = ly / lag;
                let outward = self.vx * nx + self.vy * ny;
                if outward > 0.0 {
                    self.vx -= nx * outward;
                    self.vy -= ny * outward;
                }
            }
        }

        let mut atk = [0.0f32; BUCKETS];
        let mut rel = [0.0f32; BUCKETS];
        // Slightly faster attack & release while moving fast so edges stay agile without streaking.
        let motion_boost = (self.speed / 1200.0).clamp(0.0, 1.0);
        let atk_rate = 18.0 + 14.0 * motion_boost;
        let rel_rate = 9.0 + 10.0 * motion_boost;
        for b in 0..BUCKETS {
            let bh = (b as f64 + 0.5) / BUCKETS as f64;
            atk[b] = (1.0 - (-atk_rate * (0.78 + 0.44 * bh) * dt).exp()) as f32;
            rel[b] = (-rel_rate * (0.85 + 0.30 * (1.0 - bh)) * dt).exp() as f32;
        }

        let s = self.cell_px;
        let sf = s as f64;
        let r_field = self.smoothed_radius * 1.08;
        let reach = r_field * 1.48;
        let gx0 = ((self.lens_x - reach) / sf).floor() as i32 - 1;
        let gx1 = ((self.lens_x + reach) / sf).ceil() as i32 + 1;
        let gy0 = ((self.lens_y - reach) / sf).floor() as i32 - 1;
        let gy1 = ((self.lens_y + reach) / sf).ceil() as i32 + 1;

        let ptr_gx = p.x.div_euclid(s);
        let ptr_gy = p.y.div_euclid(s);
        let ns = 1.0 / (self.smoothed_radius * 0.85).max(24.0);
        let tz = self.elapsed * 0.20;
        let organic = 0.44;
        let diamond = 0.14;
        let scan_decay = (dt / 0.18) as f32;
        let allow_scan = self.speed < 950.0;
        let tick = self.tick;
        let seed = self.seed;
        let presence = self.presence;
        let keep_core = presence > 0.08;

        // Safe containment boundary strictly inside `Self::bounds(p, r)` so no cell ever clips
        // into a rectangular frame wall even during 2400 px/s drags.
        let safe_half = (target_r * 1.75).ceil() + 64.0 - (s as f64 + OUTER_GLOW_BLEED as f64 + 4.0);
        let soft_fade_start = self.smoothed_radius * 1.18;
        let soft_fade_span = (self.smoothed_radius * 0.38).max(32.0);
        let px_f = p.x as f64;
        let py_f = p.y as f64;

        // Evaluate coarse 2-cell noise lattice into reusable buffer (zero heap allocs).
        let ng_step = 2i32;
        let ngx0 = gx0.div_euclid(ng_step) - 1;
        let ngy0 = gy0.div_euclid(ng_step) - 1;
        let ngw = (gx1.div_euclid(ng_step) - ngx0 + 3).max(2) as usize;
        let ngh = (gy1.div_euclid(ng_step) - ngy0 + 3).max(2) as usize;
        self.noise_buf.resize(ngw * ngh, 0.0);
        for j in 0..ngh {
            let py = ((ngy0 + j as i32) * ng_step) as f64 * sf;
            for i in 0..ngw {
                let px = ((ngx0 + i as i32) * ng_step) as f64 * sf;
                self.noise_buf[j * ngw + i] = fbm3(px * ns, py * ns, tz, seed);
            }
        }
        let nb = &self.noise_buf;
        let sample_noise = |gx: i32, gy: i32| -> f64 {
            let fx = (gx as f64 + 0.5) / ng_step as f64 - ngx0 as f64;
            let fy = (gy as f64 + 0.5) / ng_step as f64 - ngy0 as f64;
            let ix = fx.floor().clamp(0.0, (ngw - 2) as f64) as usize;
            let iy = fy.floor().clamp(0.0, (ngh - 2) as f64) as usize;
            let tx = (fx - ix as f64).clamp(0.0, 1.0);
            let ty = (fy - iy as f64).clamp(0.0, 1.0);
            let k = iy * ngw + ix;
            let a = nb[k];
            let b = nb[k + 1];
            let c = nb[k + ngw];
            let d = nb[k + ngw + 1];
            a + (b - a) * tx + (c - a) * ty + (a - b - c + d) * tx * ty
        };

        for gy in gy0..=gy1 {
            let cy = (gy as f64 + 0.5) * sf;
            if (cy - py_f).abs() > safe_half {
                continue;
            }
            let dy = cy - self.lens_y;
            let ady = dy.abs();
            for gx in gx0..=gx1 {
                let cx = (gx as f64 + 0.5) * sf;
                if (cx - px_f).abs() > safe_half {
                    continue;
                }
                let dx = cx - self.lens_x;
                let adx = dx.abs();
                let is_ptr = keep_core && gx == ptr_gx && gy == ptr_gy;

                let on = if is_ptr {
                    true
                } else {
                    let e = (dx * dx + dy * dy).sqrt();
                    let m = (adx + ady) * 0.78;
                    let mut d = (e + (m - e) * diamond) / r_field;
                    if d < 1.55 {
                        let warp = (1.0 + organic * sample_noise(gx, gy)).clamp(0.68, 1.38);
                        d *= warp;
                    }
                    let f = (1.0 - d) * presence;
                    let h = cell_hash(gx, gy, seed);
                    let was_on = self.cells.get(&(gx, gy)).is_some_and(|c| c.target);
                    let thr = 0.36 + (h - 0.5) * 0.20 - if was_on { 0.03 } else { 0.0 };
                    f > thr
                };

                if !on {
                    continue;
                }

                let h = cell_hash(gx, gy, seed);
                let bucket = ((h * BUCKETS as f64) as usize).min(BUCKETS - 1);
                let entry = self.cells.entry((gx, gy)).or_default();
                entry.seen = tick;
                if !animations {
                    entry.open = 1.0;
                    entry.scan = 0.0;
                    entry.target = true;
                } else {
                    if !entry.target && entry.open < 0.45 && !is_ptr && allow_scan {
                        entry.scan = 1.0;
                    }
                    if is_ptr {
                        entry.open = 1.0;
                    } else {
                        entry.open += (1.0 - entry.open) * atk[bucket];
                        if entry.open > 0.992 {
                            entry.open = 1.0;
                        }
                    }
                    entry.target = true;
                }
            }
        }

        // Release decay with distance-accelerated fade so trailing cells always shrink to 0
        // organically well before reaching the rectangular `bounds` wall.
        let mut min_gx = i32::MAX;
        let mut min_gy = i32::MAX;
        let mut max_gx = i32::MIN;
        let mut max_gy = i32::MIN;
        self.scan_cells.clear();

        self.cells.retain(|&(gx, gy), cell| {
            let cx = (gx as f64 + 0.5) * sf;
            let cy = (gy as f64 + 0.5) * sf;
            if (cx - px_f).abs() > safe_half || (cy - py_f).abs() > safe_half {
                return false;
            }
            if cell.seen != tick {
                cell.target = false;
                cell.scan = 0.0;
                if !animations {
                    return false;
                }
                let h = cell_hash(gx, gy, seed);
                let bucket = ((h * BUCKETS as f64) as usize).min(BUCKETS - 1);
                let mut factor = rel[bucket];
                let dist_p = (cx - px_f).hypot(cy - py_f);
                if dist_p > soft_fade_start {
                    let u = (dist_p - soft_fade_start) / soft_fade_span;
                    factor *= (-34.0 * u * u * dt).exp() as f32;
                }
                cell.open *= factor;
                if cell.open < 0.055 {
                    return false;
                }
            } else if cell.scan > 0.0 {
                cell.scan = (cell.scan - scan_decay).max(0.0);
            }

            if cell.open <= 0.0 {
                return false;
            }
            min_gx = min_gx.min(gx);
            min_gy = min_gy.min(gy);
            max_gx = max_gx.max(gx);
            max_gy = max_gy.max(gy);
            if cell.target && cell.scan > 0.22 && cell.open > 0.15 {
                self.scan_cells.push((gx, gy, cell.scan));
            }
            true
        });

        if min_gx > max_gx || min_gy > max_gy {
            self.live_rect = Rect::default();
            self.grid_w = 0;
            self.grid_h = 0;
            return;
        }

        // Exact tight bounding box in screen space (includes 2px outer neutral halo).
        self.live_rect = Rect {
            left: min_gx * s - OUTER_GLOW_BLEED,
            top: min_gy * s - OUTER_GLOW_BLEED,
            right: (max_gx + 1) * s + OUTER_GLOW_BLEED,
            bottom: (max_gy + 1) * s + OUTER_GLOW_BLEED,
        };

        // Bake dense cell tables with a 2-cell border so `apply()` needs zero hashing or allocs.
        self.grid_x0 = min_gx - 2;
        self.grid_y0 = min_gy - 2;
        self.grid_w = (max_gx - min_gx + 5) as usize;
        self.grid_h = (max_gy - min_gy + 5) as usize;
        let len = self.grid_w * self.grid_h;
        self.grid_open.resize(len, 0.0);
        self.grid_open.fill(0.0);
        self.grid_full.resize(len, 0);
        self.grid_full.fill(0);
        for (&(gx, gy), cell) in &self.cells {
            let idx = (gy - self.grid_y0) as usize * self.grid_w + (gx - self.grid_x0) as usize;
            self.grid_open[idx] = cell.open;
            self.grid_full[idx] = u8::from(CellState::is_full(cell.open));
        }
    }

    pub fn active_bounds(&self, bounds: Rect) -> Rect {
        if self.live_rect.is_empty() {
            Rect::default()
        } else {
            self.live_rect.intersect(bounds)
        }
    }

    pub fn apply(&self, frame: &mut RevealFrame) {
        let frame_bounds = frame.bounds();
        let active = self.active_bounds(frame_bounds);
        let fw = frame.width as usize;

        let clear_region = frame
            .active_bounds
            .map(|r| Rect {
                left: r.left,
                top: r.top,
                right: r.right,
                bottom: r.bottom,
            })
            .unwrap_or(frame_bounds)
            .intersect(frame_bounds);

        if active.is_empty() || self.grid_w == 0 || self.grid_h == 0 {
            clear_rect(frame, clear_region);
            return;
        }

        if clear_region != active {
            clear_rect(
                frame,
                Rect {
                    left: clear_region.left,
                    top: clear_region.top,
                    right: clear_region.right,
                    bottom: active.top,
                },
            );
            clear_rect(
                frame,
                Rect {
                    left: clear_region.left,
                    top: active.bottom,
                    right: clear_region.right,
                    bottom: clear_region.bottom,
                },
            );
            clear_rect(
                frame,
                Rect {
                    left: clear_region.left,
                    top: active.top,
                    right: active.left,
                    bottom: active.bottom,
                },
            );
            clear_rect(
                frame,
                Rect {
                    left: active.right,
                    top: active.top,
                    right: clear_region.right,
                    bottom: active.bottom,
                },
            );
        }

        let s = self.cell_px;
        let sf = s as f64;
        let gw = self.grid_w;
        let gx0 = self.grid_x0;
        let gy0 = self.grid_y0;
        let gx_start = active.left.div_euclid(s).max(gx0 + 1);
        let gy_start = active.top.div_euclid(s).max(gy0 + 1);
        let gx_end = (active.right - 1)
            .div_euclid(s)
            .min(gx0 + gw as i32 - 2);
        let gy_end = (active.bottom - 1)
            .div_euclid(s)
            .min(gy0 + self.grid_h as i32 - 2);

        for gy in gy_start..=gy_end {
            let y0 = gy * s;
            let y1 = y0 + s;
            let cy0 = y0.max(active.top);
            let cy1 = y1.min(active.bottom);
            if cy0 >= cy1 {
                continue;
            }
            let row_ci = (gy - gy0) as usize * gw;

            for gx in gx_start..=gx_end {
                let x0 = gx * s;
                let x1 = x0 + s;
                let cx0 = x0.max(active.left);
                let cx1 = x1.min(active.right);
                if cx0 >= cx1 {
                    continue;
                }
                let ci = row_ci + (gx - gx0) as usize;
                let full = self.grid_full[ci] != 0;

                if full {
                    // Case 1: Full tile. Desktop pixels are already in place; only draw faint
                    // interior lattice and exposed 2px colorless borders/concave corners.
                    let l_full = self.grid_full[ci - 1] != 0;
                    let r_full = self.grid_full[ci + 1] != 0;
                    let u_full = self.grid_full[ci - gw] != 0;
                    let d_full = self.grid_full[ci + gw] != 0;

                    // Whisper-faint 1px cell lattice (top & left edge of cell).
                    if y0 >= cy0 && y0 < cy1 {
                        let fy = (y0 - frame.y) as usize;
                        let start = (fy * fw + (cx0 - frame.x) as usize) * 4;
                        let len = (cx1 - cx0) as usize * 4;
                        for px in frame.pixels[start..start + len].chunks_exact_mut(4) {
                            blend_bgr_u32(px, RIM_NEUTRAL_BGR, 10);
                        }
                    }
                    if x0 >= cx0 && x0 < cx1 {
                        let fx = (x0 - frame.x) as usize;
                        for py in cy0.max(y0 + 1)..cy1 {
                            let i = ((py - frame.y) as usize * fw + fx) * 4;
                            blend_bgr_u32(&mut frame.pixels[i..i + 4], RIM_NEUTRAL_BGR, 10);
                        }
                    }

                    if !l_full {
                        paint_v_strip(frame, x0, cy0, cy1, cx0, cx1, CORE_NEUTRAL_BGR, 190);
                        paint_v_strip(frame, x0 + 1, cy0, cy1, cx0, cx1, RIM_NEUTRAL_BGR, 105);
                    }
                    if !r_full {
                        paint_v_strip(frame, x1 - 1, cy0, cy1, cx0, cx1, CORE_NEUTRAL_BGR, 190);
                        paint_v_strip(frame, x1 - 2, cy0, cy1, cx0, cx1, RIM_NEUTRAL_BGR, 105);
                    }
                    if !u_full {
                        paint_h_strip(frame, y0, cx0, cx1, cy0, cy1, CORE_NEUTRAL_BGR, 190);
                        paint_h_strip(frame, y0 + 1, cx0, cx1, cy0, cy1, RIM_NEUTRAL_BGR, 105);
                    }
                    if !d_full {
                        paint_h_strip(frame, y1 - 1, cx0, cx1, cy0, cy1, CORE_NEUTRAL_BGR, 190);
                        paint_h_strip(frame, y1 - 2, cx0, cx1, cy0, cy1, RIM_NEUTRAL_BGR, 105);
                    }
                    // Concave inner corner pixels so diagonal staircases connect seamlessly.
                    if l_full && u_full && self.grid_full[ci - gw - 1] == 0 {
                        paint_px(frame, x0, y0, cx0, cx1, cy0, cy1, CORE_NEUTRAL_BGR, 180);
                        paint_px(frame, x0 + 1, y0, cx0, cx1, cy0, cy1, RIM_NEUTRAL_BGR, 95);
                        paint_px(frame, x0, y0 + 1, cx0, cx1, cy0, cy1, RIM_NEUTRAL_BGR, 95);
                    }
                    if r_full && u_full && self.grid_full[ci - gw + 1] == 0 {
                        paint_px(frame, x1 - 1, y0, cx0, cx1, cy0, cy1, CORE_NEUTRAL_BGR, 180);
                        paint_px(frame, x1 - 2, y0, cx0, cx1, cy0, cy1, RIM_NEUTRAL_BGR, 95);
                        paint_px(frame, x1 - 1, y0 + 1, cx0, cx1, cy0, cy1, RIM_NEUTRAL_BGR, 95);
                    }
                    if l_full && d_full && self.grid_full[ci + gw - 1] == 0 {
                        paint_px(frame, x0, y1 - 1, cx0, cx1, cy0, cy1, CORE_NEUTRAL_BGR, 180);
                        paint_px(frame, x0 + 1, y1 - 1, cx0, cx1, cy0, cy1, RIM_NEUTRAL_BGR, 95);
                        paint_px(frame, x0, y1 - 2, cx0, cx1, cy0, cy1, RIM_NEUTRAL_BGR, 95);
                    }
                    if r_full && d_full && self.grid_full[ci + gw + 1] == 0 {
                        paint_px(frame, x1 - 1, y1 - 1, cx0, cx1, cy0, cy1, CORE_NEUTRAL_BGR, 180);
                        paint_px(frame, x1 - 2, y1 - 1, cx0, cx1, cy0, cy1, RIM_NEUTRAL_BGR, 95);
                        paint_px(frame, x1 - 1, y1 - 2, cx0, cx1, cy0, cy1, RIM_NEUTRAL_BGR, 95);
                    }
                    continue;
                }

                let open = self.grid_open[ci];
                if open > 0.0 {
                    // Case 2: Opening or closing partial tile -> crisp centered integer square
                    // framed in colorless neutral white/gray.
                    let e = CellState::ease_open(open);
                    let side = (e * sf).round().clamp(2.0, (s - 2) as f64) as i32;
                    let bx0 = x0 + (s - side) / 2;
                    let by0 = y0 + (s - side) / 2;
                    let bx1 = bx0 + side;
                    let by1 = by0 + side;
                    let tint = ((1.0 - e) * 72.0).clamp(0.0, 64.0) as u32;
                    // Fade rim gently as tiny 2x2 specks vanish.
                    let fade_alpha = (open as f64 / 0.22).clamp(0.25, 1.0);
                    let core_a = (195.0 * fade_alpha).round() as u32;
                    let rim_a = (110.0 * fade_alpha).round() as u32;
                    let halo_a = (44.0 * fade_alpha).round() as u32;

                    for py in cy0..cy1 {
                        let fy = (py - frame.y) as usize;
                        let row_base = fy * fw;
                        if py < by0 - 1 || py >= by1 + 1 {
                            let start = (row_base + (cx0 - frame.x) as usize) * 4;
                            frame.pixels[start..start + (cx1 - cx0) as usize * 4].fill(0);
                            continue;
                        }
                        if py == by0 - 1 || py == by1 {
                            // 1px soft outer neutral halo above/below the shrinking square.
                            let start = (row_base + (cx0 - frame.x) as usize) * 4;
                            frame.pixels[start..start + (cx1 - cx0) as usize * 4].fill(0);
                            let hx0 = bx0.max(cx0);
                            let hx1 = bx1.min(cx1);
                            for px in hx0..hx1 {
                                let i = (row_base + (px - frame.x) as usize) * 4;
                                write_halo(&mut frame.pixels[i..i + 4], halo_a);
                            }
                            continue;
                        }

                        // Clear left and right margins outside `[bx0..bx1)`.
                        let left_end = bx0.min(cx1);
                        if cx0 < left_end {
                            let start = (row_base + (cx0 - frame.x) as usize) * 4;
                            frame.pixels[start..start + (left_end - cx0) as usize * 4].fill(0);
                        }
                        let right_start = bx1.max(cx0);
                        if right_start < cx1 {
                            let start = (row_base + (right_start - frame.x) as usize) * 4;
                            frame.pixels[start..start + (cx1 - right_start) as usize * 4].fill(0);
                        }
                        if bx0 - 1 >= cx0 && bx0 - 1 < cx1 {
                            let i = (row_base + (bx0 - 1 - frame.x) as usize) * 4;
                            write_halo(&mut frame.pixels[i..i + 4], halo_a);
                        }
                        if bx1 >= cx0 && bx1 < cx1 {
                            let i = (row_base + (bx1 - frame.x) as usize) * 4;
                            write_halo(&mut frame.pixels[i..i + 4], halo_a);
                        }

                        // Paint the square interior + 2px colorless border.
                        let ix0 = bx0.max(cx0);
                        let ix1 = bx1.min(cx1);
                        let is_outer_y = py == by0 || py == by1 - 1;
                        let is_ring_y = side >= 4 && (py == by0 + 1 || py == by1 - 2);
                        for px in ix0..ix1 {
                            let i = (row_base + (px - frame.x) as usize) * 4;
                            let dst = &mut frame.pixels[i..i + 4];
                            if tint > 0 {
                                blend_bgr_u32(dst, DARK_BACKING_BGR, tint);
                            }
                            if is_outer_y || px == bx0 || px == bx1 - 1 {
                                blend_bgr_u32(dst, CORE_NEUTRAL_BGR, core_a);
                            } else if is_ring_y || (side >= 4 && (px == bx0 + 1 || px == bx1 - 2)) {
                                blend_bgr_u32(dst, RIM_NEUTRAL_BGR, rim_a);
                            }
                        }
                    }
                    continue;
                }

                // Case 3: Empty cell -> fast memset clear, then stamp 2px soft outer halo ONLY
                // on edges/corners directly touching an adjacent full cell.
                let start_x = (cx0 - frame.x) as usize;
                let len = (cx1 - cx0) as usize * 4;
                for py in cy0..cy1 {
                    let at = ((py - frame.y) as usize * fw + start_x) * 4;
                    frame.pixels[at..at + len].fill(0);
                }

                let l_full = self.grid_full[ci - 1] != 0;
                let r_full = self.grid_full[ci + 1] != 0;
                let u_full = self.grid_full[ci - gw] != 0;
                let d_full = self.grid_full[ci + gw] != 0;

                if l_full {
                    halo_v_strip(frame, x0, cy0, cy1, cx0, cx1, 48);
                    halo_v_strip(frame, x0 + 1, cy0, cy1, cx0, cx1, 18);
                }
                if r_full {
                    halo_v_strip(frame, x1 - 1, cy0, cy1, cx0, cx1, 48);
                    halo_v_strip(frame, x1 - 2, cy0, cy1, cx0, cx1, 18);
                }
                if u_full {
                    halo_h_strip(frame, y0, cx0, cx1, cy0, cy1, 48);
                    halo_h_strip(frame, y0 + 1, cx0, cy1, cy0, cy1, 18);
                }
                if d_full {
                    halo_h_strip(frame, y1 - 1, cx0, cx1, cy0, cy1, 48);
                    halo_h_strip(frame, y1 - 2, cx0, cx1, cy0, cy1, 18);
                }
                if !l_full && !u_full && self.grid_full[ci - gw - 1] != 0 {
                    halo_px(frame, x0, y0, cx0, cx1, cy0, cy1, 30);
                    halo_px(frame, x0 + 1, y0, cx0, cx1, cy0, cy1, 11);
                    halo_px(frame, x0, y0 + 1, cx0, cx1, cy0, cy1, 11);
                }
                if !r_full && !u_full && self.grid_full[ci - gw + 1] != 0 {
                    halo_px(frame, x1 - 1, y0, cx0, cx1, cy0, cy1, 30);
                    halo_px(frame, x1 - 2, y0, cx0, cx1, cy0, cy1, 11);
                    halo_px(frame, x1 - 1, y0 + 1, cx0, cx1, cy0, cy1, 11);
                }
                if !l_full && !d_full && self.grid_full[ci + gw - 1] != 0 {
                    halo_px(frame, x0, y1 - 1, cx0, cx1, cy0, cy1, 30);
                    halo_px(frame, x0 + 1, y1 - 1, cx0, cx1, cy0, cy1, 11);
                    halo_px(frame, x0, y1 - 2, cx0, cx1, cy0, cy1, 11);
                }
                if !r_full && !d_full && self.grid_full[ci + gw + 1] != 0 {
                    halo_px(frame, x1 - 1, y1 - 1, cx0, cx1, cy0, cy1, 30);
                    halo_px(frame, x1 - 2, y1 - 1, cx0, cx1, cy0, cy1, 11);
                    halo_px(frame, x1 - 1, y1 - 2, cx0, cx1, cy0, cy1, 11);
                }
            }
        }

        // Freshly scanned active cells: outlined + diagonally crossed neutral scan boxes.
        for &(gx, gy, scan) in &self.scan_cells {
            let strength = ((scan - 0.22) / 0.58).clamp(0.0, 1.0);
            let border_a = (strength * 175.0).round() as u32;
            let diag_a = (strength * 70.0).round() as u32;
            if border_a == 0 {
                continue;
            }
            let x0 = gx * s;
            let y0 = gy * s;
            let x1 = x0 + s;
            let y1 = y0 + s;
            let cx0 = x0.max(active.left);
            let cx1 = x1.min(active.right);
            let cy0 = y0.max(active.top);
            let cy1 = y1.min(active.bottom);
            if cx0 >= cx1 || cy0 >= cy1 {
                continue;
            }
            let last = s - 1;
            for py in cy0..cy1 {
                let ly = py - y0;
                let fy = (py - frame.y) as usize;
                let is_h_edge = ly == 0 || ly == last;
                for px in cx0..cx1 {
                    let lx = px - x0;
                    let is_edge = is_h_edge || lx == 0 || lx == last;
                    let is_diag = !is_edge && (lx == ly || lx + ly == last);
                    if !is_edge && !is_diag {
                        continue;
                    }
                    let fx = (px - frame.x) as usize;
                    let dst = &mut frame.pixels[(fy * fw + fx) * 4..(fy * fw + fx) * 4 + 4];
                    if is_edge {
                        blend_bgr_u32(dst, SCAN_BOX_BGR, border_a);
                    } else if diag_a > 0 {
                        blend_bgr_u32(dst, RIM_NEUTRAL_BGR, diag_a);
                    }
                }
            }
        }
    }
}

#[inline]
fn blend_bgr_u32(dst: &mut [u8], bgr: [u32; 3], a: u32) {
    if a == 0 {
        return;
    }
    let inv = 255 - a;
    let na = (a + (dst[3] as u32 * inv + 127) / 255).min(255);
    dst[0] = (((bgr[0] * a + dst[0] as u32 * inv + 127) / 255).min(na)) as u8;
    dst[1] = (((bgr[1] * a + dst[1] as u32 * inv + 127) / 255).min(na)) as u8;
    dst[2] = (((bgr[2] * a + dst[2] as u32 * inv + 127) / 255).min(na)) as u8;
    dst[3] = na as u8;
}

#[inline]
fn write_halo(dst: &mut [u8], ga: u32) {
    if ga <= dst[3] as u32 {
        return;
    }
    let c = ((HALO_NEUTRAL_BGR[0] * ga + 127) / 255) as u8;
    dst[0] = c;
    dst[1] = c;
    dst[2] = c;
    dst[3] = ga as u8;
}

#[inline]
fn paint_px(
    frame: &mut RevealFrame,
    px: i32,
    py: i32,
    cx0: i32,
    cx1: i32,
    cy0: i32,
    cy1: i32,
    bgr: [u32; 3],
    a: u32,
) {
    if px < cx0 || px >= cx1 || py < cy0 || py >= cy1 {
        return;
    }
    let i = ((py - frame.y) as usize * frame.width as usize + (px - frame.x) as usize) * 4;
    blend_bgr_u32(&mut frame.pixels[i..i + 4], bgr, a);
}

#[inline]
fn paint_h_strip(
    frame: &mut RevealFrame,
    py: i32,
    cx0: i32,
    cx1: i32,
    cy0: i32,
    cy1: i32,
    bgr: [u32; 3],
    a: u32,
) {
    if py < cy0 || py >= cy1 || cx0 >= cx1 {
        return;
    }
    let start = ((py - frame.y) as usize * frame.width as usize + (cx0 - frame.x) as usize) * 4;
    let len = (cx1 - cx0) as usize * 4;
    for px in frame.pixels[start..start + len].chunks_exact_mut(4) {
        blend_bgr_u32(px, bgr, a);
    }
}

#[inline]
fn paint_v_strip(
    frame: &mut RevealFrame,
    px: i32,
    cy0: i32,
    cy1: i32,
    cx0: i32,
    cx1: i32,
    bgr: [u32; 3],
    a: u32,
) {
    if px < cx0 || px >= cx1 || cy0 >= cy1 {
        return;
    }
    let fw = frame.width as usize;
    let fx = (px - frame.x) as usize;
    for py in cy0..cy1 {
        let i = ((py - frame.y) as usize * fw + fx) * 4;
        blend_bgr_u32(&mut frame.pixels[i..i + 4], bgr, a);
    }
}

#[inline]
fn halo_px(
    frame: &mut RevealFrame,
    px: i32,
    py: i32,
    cx0: i32,
    cx1: i32,
    cy0: i32,
    cy1: i32,
    ga: u32,
) {
    if px < cx0 || px >= cx1 || py < cy0 || py >= cy1 {
        return;
    }
    let i = ((py - frame.y) as usize * frame.width as usize + (px - frame.x) as usize) * 4;
    write_halo(&mut frame.pixels[i..i + 4], ga);
}

#[inline]
fn halo_h_strip(
    frame: &mut RevealFrame,
    py: i32,
    cx0: i32,
    cx1: i32,
    cy0: i32,
    cy1: i32,
    ga: u32,
) {
    if py < cy0 || py >= cy1 || cx0 >= cx1 {
        return;
    }
    let start = ((py - frame.y) as usize * frame.width as usize + (cx0 - frame.x) as usize) * 4;
    let len = (cx1 - cx0) as usize * 4;
    for px in frame.pixels[start..start + len].chunks_exact_mut(4) {
        write_halo(px, ga);
    }
}

#[inline]
fn halo_v_strip(
    frame: &mut RevealFrame,
    px: i32,
    cy0: i32,
    cy1: i32,
    cx0: i32,
    cx1: i32,
    ga: u32,
) {
    if px < cx0 || px >= cx1 || cy0 >= cy1 {
        return;
    }
    let fw = frame.width as usize;
    let fx = (px - frame.x) as usize;
    for py in cy0..cy1 {
        let i = ((py - frame.y) as usize * fw + fx) * 4;
        write_halo(&mut frame.pixels[i..i + 4], ga);
    }
}

fn clear_rect(frame: &mut RevealFrame, rect: Rect) {
    let rect = rect.intersect(frame.bounds());
    if rect.is_empty() {
        return;
    }
    let fw = frame.width as usize;
    let start_x = (rect.left - frame.x) as usize;
    let len = rect.width() as usize * 4;
    for y in rect.top..rect.bottom {
        let at = ((y - frame.y) as usize * fw + start_x) * 4;
        frame.pixels[at..at + len].fill(0);
    }
}

#[inline]
fn cell_hash(x: i32, y: i32, seed: i32) -> f64 {
    let mut h = x
        .wrapping_mul(374761393)
        ^ y.wrapping_mul(668265263)
        ^ seed.wrapping_mul(2147483647);
    h = (h ^ (h >> 13)).wrapping_mul(1274126177);
    ((h ^ (h >> 16)) as u32) as f64 / 4294967296.0
}

#[inline]
fn hash3_signed(x: i32, y: i32, z: i32, seed: i32) -> f64 {
    let mut h = x
        .wrapping_mul(374761393)
        .wrapping_add(y.wrapping_mul(668265263))
        .wrapping_add(z.wrapping_mul(1442695041))
        ^ seed.wrapping_mul(2246822519u32 as i32);
    h = (h ^ (h >> 13)).wrapping_mul(1274126177);
    let u = ((h ^ (h >> 16)) as u32) as f64 / 4294967296.0;
    u * 2.0 - 1.0
}

#[inline]
fn fade(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn value_noise3(x: f64, y: f64, z: f64, seed: i32) -> f64 {
    let xi = x.floor() as i32;
    let yi = y.floor() as i32;
    let zi = z.floor() as i32;
    let xf = fade(x - xi as f64);
    let yf = fade(y - yi as f64);
    let zf = fade(z - zi as f64);

    let c000 = hash3_signed(xi, yi, zi, seed);
    let c100 = hash3_signed(xi + 1, yi, zi, seed);
    let c010 = hash3_signed(xi, yi + 1, zi, seed);
    let c110 = hash3_signed(xi + 1, yi + 1, zi, seed);
    let c001 = hash3_signed(xi, yi, zi + 1, seed);
    let c101 = hash3_signed(xi + 1, yi, zi + 1, seed);
    let c011 = hash3_signed(xi, yi + 1, zi + 1, seed);
    let c111 = hash3_signed(xi + 1, yi + 1, zi + 1, seed);

    let x00 = c000 + (c100 - c000) * xf;
    let x10 = c010 + (c110 - c010) * xf;
    let x01 = c001 + (c101 - c001) * xf;
    let x11 = c011 + (c111 - c011) * xf;
    let y0 = x00 + (x10 - x00) * yf;
    let y1 = x01 + (x11 - x01) * yf;
    y0 + (y1 - y0) * zf
}

#[inline]
fn fbm3(x: f64, y: f64, z: f64, seed: i32) -> f64 {
    let base = value_noise3(x, y, z, seed);
    let detail = value_noise3(x * 2.2 + 13.7, y * 2.2 - 9.3, z * 1.35 + 5.1, seed ^ 0x5bd1);
    (base + 0.24 * detail) / 1.24
}
