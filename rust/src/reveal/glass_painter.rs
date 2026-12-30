use super::{
    native,
    openings::{self, coverage_spans, glass_pose, Glass, GlassCell, GlassState, Vec2},
    Point, Rect, RevealFrame,
};
use std::collections::HashMap;
struct Shard {
    bounds: Rect,
    pixels: Vec<u8>,
}
pub struct GlassPainter {
    texture: Option<(Rect, Vec<u8>)>,
    shards: HashMap<u64, Shard>,
    live_capture: bool,
}
impl GlassPainter {
    pub fn from_surface(bounds: Rect, pixels: Vec<u8>) -> Self {
        Self {
            texture: Some((bounds, pixels)),
            shards: HashMap::new(),
            live_capture: false,
        }
    }
    pub fn new(point: Point) -> Self {
        Self {
            texture: native::capture_screen(point),
            shards: HashMap::new(),
            live_capture: true,
        }
    }
    pub fn rebase(&mut self) {
        if self.shards.len() > 256 {
            self.shards.clear();
        }
    }
    pub fn ensure_monitor(&mut self, point: Point) {
        if self.live_capture
            && self
                .texture
                .as_ref()
                .is_none_or(|(bounds, _)| !bounds.contains(point))
        {
            if let Some(captured) = native::capture_screen(point) {
                self.texture = Some(captured);
            }
        }
    }
    fn create_shard(&self, c: &GlassCell) -> Option<Shard> {
        let (texture_bounds, texture) = self.texture.as_ref()?;
        let left = c
            .polygon
            .iter()
            .map(|p| p.x)
            .fold(f64::INFINITY, f64::min)
            .floor() as i32
            - 2;
        let top = c
            .polygon
            .iter()
            .map(|p| p.y)
            .fold(f64::INFINITY, f64::min)
            .floor() as i32
            - 2;
        let right = c
            .polygon
            .iter()
            .map(|p| p.x)
            .fold(f64::NEG_INFINITY, f64::max)
            .ceil() as i32
            + 2;
        let bottom = c
            .polygon
            .iter()
            .map(|p| p.y)
            .fold(f64::NEG_INFINITY, f64::max)
            .ceil() as i32
            + 2;
        let bounds = Rect {
            left,
            top,
            right,
            bottom,
        };
        if bounds.is_empty() || !bounds.intersects(*texture_bounds) {
            return None;
        }
        let width = bounds.width() as u32;
        let height = bounds.height() as u32;
        let mut mask = vec![0u8; width as usize * height as usize];
        let poly: Vec<_> = c
            .polygon
            .iter()
            .map(|p| Vec2 {
                x: p.x - left as f64,
                y: p.y - top as f64,
            })
            .collect();
        coverage_spans(width, height, &poly, |x, y, a| {
            mask[y * width as usize + x] = a
        });
        let mut frame = RevealFrame {
            width,
            height,
            pixels: vec![0; width as usize * height as usize * 4],
            x: left,
            y: top,
            active_bounds: None,
        };
        let k = ((c.seed * 6.0).sin() + 1.0) / 2.0;
        let sheen_top = 0.55 * 0.35 * k;
        let sheen_bottom = 0.35 * 0.35 * (1.0 - k);
        let diagonal = (width + height).max(1) as f64;
        for y in 0..height {
            for x in 0..width {
                let alpha = mask[(y * width + x) as usize];
                if alpha == 0 {
                    continue;
                }
                let sx = left + x as i32;
                let sy = top + y as i32;
                if !texture_bounds.contains(Point { x: sx, y: sy }) {
                    continue;
                }
                let source = (((sy - texture_bounds.top) * texture_bounds.width() + sx
                    - texture_bounds.left)
                    * 4) as usize;
                let t = (x + y) as f64 / diagonal;
                let white = sheen_top * (1.0 - t) + 0.08 * 0.35 * t;
                let blue = sheen_bottom * t;
                let mut bgr = [
                    texture[source] as f64,
                    texture[source + 1] as f64,
                    texture[source + 2] as f64,
                ];
                for v in &mut bgr {
                    *v += (255.0 - *v) * white;
                }
                bgr[0] += (255.0 - bgr[0]) * blue;
                bgr[1] += (220.0 - bgr[1]) * blue;
                bgr[2] += (160.0 - bgr[2]) * blue;
                let dest = ((y * width + x) * 4) as usize;
                for n in 0..3 {
                    frame.pixels[dest + n] =
                        (bgr[n] * alpha as f64 / 255.0).clamp(0.0, 255.0) as u8;
                }
                frame.pixels[dest + 3] = alpha;
            }
        }
        for i in 0..c.polygon.len() {
            wu_line(
                &mut frame,
                c.polygon[i],
                c.polygon[(i + 1) % c.polygon.len()],
                [255; 3],
                0.5 + 0.4 * 0.7,
            );
        }
        Some(Shard {
            bounds,
            pixels: frame.pixels,
        })
    }
    pub fn draw(&mut self, frame: &mut RevealFrame, model: &Glass, now: f64) {
        for c in &model.cells {
            let key = c.id;
            let Some(pose) = glass_pose(c, now).filter(|p| p[5] > 0.0) else {
                self.shards.remove(&key);
                continue;
            };
            if !self.shards.contains_key(&key) {
                if let Some(shard) = self.create_shard(c) {
                    self.shards.insert(key, shard);
                }
            }
            let Some(shard) = self.shards.get(&key) else {
                continue;
            };
            let (cos, sin) = (pose[2].cos(), pose[2].sin());
            let sx = (pose[3] * pose[4]).max(0.02);
            let sy = pose[3].max(0.02);
            let center = Vec2 {
                x: c.center.x + pose[0],
                y: c.center.y + pose[1],
            };
            let mut dest = Rect {
                left: i32::MAX,
                top: i32::MAX,
                right: i32::MIN,
                bottom: i32::MIN,
            };
            for (x, y) in [
                (shard.bounds.left, shard.bounds.top),
                (shard.bounds.right, shard.bounds.top),
                (shard.bounds.left, shard.bounds.bottom),
                (shard.bounds.right, shard.bounds.bottom),
            ] {
                let dx = (x as f64 - c.center.x) * sx;
                let dy = (y as f64 - c.center.y) * sy;
                let px = center.x + cos * dx - sin * dy;
                let py = center.y + sin * dx + cos * dy;
                dest.left = dest.left.min(px.floor() as i32 - 1);
                dest.top = dest.top.min(py.floor() as i32 - 1);
                dest.right = dest.right.max(px.ceil() as i32 + 1);
                dest.bottom = dest.bottom.max(py.ceil() as i32 + 1);
            }
            dest = dest.intersect(frame.bounds());
            if dest.is_empty() {
                continue;
            }
            let sw = shard.bounds.width();
            let sh = shard.bounds.height();
            for y in dest.top..dest.bottom {
                let py = y as f64 + 0.5 - center.y;
                let px = dest.left as f64 + 0.5 - center.x;
                let mut u =
                    (cos * px + sin * py) / sx + c.center.x - shard.bounds.left as f64 - 0.5;
                let mut v =
                    (-sin * px + cos * py) / sy + c.center.y - shard.bounds.top as f64 - 0.5;
                for x in dest.left..dest.right {
                    if u > -1.0 && v > -1.0 && u < sw as f64 && v < sh as f64 {
                        let ix = u.floor() as i32;
                        let iy = v.floor() as i32;
                        let fx = u - ix as f64;
                        let fy = v - iy as f64;
                        let mut sample = [0.0; 4];
                        for k in 0..4 {
                            let xx = ix + (k & 1);
                            let yy = iy + (k >> 1);
                            if xx < 0 || yy < 0 || xx >= sw || yy >= sh {
                                continue;
                            }
                            let weight = if k & 1 == 0 { 1.0 - fx } else { fx }
                                * if k >> 1 == 0 { 1.0 - fy } else { fy };
                            let at = ((yy * sw + xx) * 4) as usize;
                            for n in 0..4 {
                                sample[n] += shard.pixels[at + n] as f64 * weight;
                            }
                        }
                        if sample[3] > 1.0 {
                            let i = (((y - frame.y) as u32 * frame.width + (x - frame.x) as u32)
                                * 4) as usize;
                            let p = &mut frame.pixels[i..i + 4];
                            let keep = 1.0 - sample[3] * pose[5] / 255.0;
                            for k in 0..4 {
                                p[k] = (sample[k] * pose[5] + p[k] as f64 * keep + 0.5)
                                    .clamp(0.0, 255.0) as u8;
                            }
                        }
                    }
                    u += cos / sx;
                    v += -sin / sy;
                }
            }
        }
    }
}
pub(super) fn draw_cracks(frame: &mut RevealFrame, model: &Glass, now: f64, pointer: Point) {
    let radius = model.smoothed_radius();
    let reach = (radius * 0.40).clamp(24.0, 100.0);
    let max_dist = radius + Glass::radial_jitter_amp(radius) + reach + 8.0;
    let front = model.crack_front(now);
    let speed_fade = ((1050.0 - model.speed) / 500.0).clamp(0.0, 1.0);
    let outer_fade = speed_fade * speed_fade;
    let frame_bounds = frame.bounds();
    let holed = |c: &GlassCell| {
        matches!(
            c.state,
            GlassState::Flying | GlassState::Broken | GlassState::Restoring
        )
    };
    let px = pointer.x as f64;
    let py = pointer.y as f64;
    let ix = model.impact.x as f64;
    let iy = model.impact.y as f64;
    for edge in &model.edges {
        let first = holed(&model.cells[edge.first]);
        let second = holed(&model.cells[edge.second]);
        if first && second {
            continue;
        }
        let m = edge.mid;
        let distance = (m.x - px).hypot(m.y - py);
        if distance > max_dist || (front.is_finite() && (m.x - ix).hypot(m.y - iy) > front) {
            continue;
        }
        let (a, b) = (edge.a, edge.b);
        let safe_l = (frame_bounds.left + 4) as f64;
        let safe_t = (frame_bounds.top + 4) as f64;
        let safe_r = (frame_bounds.right - 4) as f64;
        let safe_b = (frame_bounds.bottom - 4) as f64;
        if a.x < safe_l
            || b.x < safe_l
            || a.x > safe_r
            || b.x > safe_r
            || a.y < safe_t
            || b.y < safe_t
            || a.y > safe_b
            || b.y > safe_b
        {
            continue;
        }
        if first != second {
            thick_line(frame, a, b, [60, 40, 20], 0.4 * 0.7, 2.0);
            thick_line(frame, a, b, [255, 235, 190], 0.3 * 0.7, 3.0);
            wu_line(frame, a, b, [255; 3], 0.95 * 0.7);
        } else if outer_fade > 0.01 {
            let factor = (1.0 - (distance - radius) / reach).clamp(0.0, 1.0);
            let alpha = 0.8 * factor * factor * outer_fade;
            if alpha <= 0.01 {
                continue;
            }
            wu_line(
                frame,
                Vec2 {
                    x: a.x + 0.7,
                    y: a.y + 0.7,
                },
                Vec2 {
                    x: b.x + 0.7,
                    y: b.y + 0.7,
                },
                [0; 3],
                0.45 * alpha,
            );
            wu_line(frame, a, b, [255; 3], 0.85 * alpha);
        }
    }
}
fn thick_line(
    frame: &mut RevealFrame,
    a: Vec2,
    b: Vec2,
    color: [u8; 3],
    alpha: f64,
    thickness: f64,
) {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len = dx.hypot(dy);
    if len < 0.01 {
        return;
    }
    let nx = -dy / len;
    let ny = dx / len;
    let passes = thickness.round_ties_even().max(1.0) as usize;
    let start = -(passes as f64 - 1.0) / 2.0;
    for i in 0..passes {
        let o = start + i as f64;
        wu_line(
            frame,
            Vec2 {
                x: a.x + nx * o,
                y: a.y + ny * o,
            },
            Vec2 {
                x: b.x + nx * o,
                y: b.y + ny * o,
            },
            color,
            alpha,
        );
    }
}
pub(super) fn wu_line(frame: &mut RevealFrame, a: Vec2, b: Vec2, color: [u8; 3], alpha: f64) {
    if alpha <= 0.003 {
        return;
    }
    let (mut x0, mut y0, mut x1, mut y1) = (a.x, a.y, b.x, b.y);
    let steep = (y1 - y0).abs() > (x1 - x0).abs();
    if steep {
        std::mem::swap(&mut x0, &mut y0);
        std::mem::swap(&mut x1, &mut y1);
    }
    if x0 > x1 {
        std::mem::swap(&mut x0, &mut x1);
        std::mem::swap(&mut y0, &mut y1);
    }
    let dx = x1 - x0;
    let gradient = if dx == 0.0 { 1.0 } else { (y1 - y0) / dx };
    let x_end = x0.round_ties_even();
    let y_end = y0 + gradient * (x_end - x0);
    let gap = 1.0 - (x0 + 0.5 - (x0 + 0.5).floor());
    let first = x_end as i32;
    let first_y = y_end.floor() as i32;
    let mut plot = |x: i32, y: i32, a: f64| {
        let (x, y) = if steep { (y, x) } else { (x, y) };
        if a <= 0.003 || !frame.bounds().contains(Point { x, y }) {
            return;
        }
        let i = (((y - frame.y) as u32 * frame.width + (x - frame.x) as u32) * 4) as usize;
        openings::blend(&mut frame.pixels[i..i + 4], color, a);
    };
    plot(
        first,
        first_y,
        (1.0 - (y_end - y_end.floor())) * gap * alpha,
    );
    plot(first, first_y + 1, (y_end - y_end.floor()) * gap * alpha);
    let mut iy = y_end + gradient;
    let x_end = x1.round_ties_even();
    let y_end = y1 + gradient * (x_end - x1);
    let gap = x1 + 0.5 - (x1 + 0.5).floor();
    let last = x_end as i32;
    let last_y = y_end.floor() as i32;
    let frac = y_end - y_end.floor();
    plot(last, last_y, (1.0 - frac) * gap * alpha);
    plot(last, last_y + 1, frac * gap * alpha);
    for x in first + 1..last {
        let y = iy.floor() as i32;
        let frac = iy - iy.floor();
        plot(x, y, (1.0 - frac) * alpha);
        plot(x, y + 1, frac * alpha);
        iy += gradient;
    }
}
