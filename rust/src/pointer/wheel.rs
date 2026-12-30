//! Source autoscroll direction easing, trailing spring and final-DPI renderer.
use super::{
    models::{angle_delta, smooth},
    CursorKind, PointerFrame,
};
use crate::platform::Canvas;
use std::f64::consts::PI;
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Frame {
    pub activity: f64,
    pub x: f64,
    pub y: f64,
    pub sway: f64,
}
pub(super) struct Wheel {
    kind: CursorKind,
    start: f64,
    target: f64,
    from: f64,
    to: f64,
    sway: f64,
    impulse: f64,
    elapsed: f64,
    progress: f64,
    duration: f64,
}
impl Default for Wheel {
    fn default() -> Self {
        let mut wheel = Self {
            kind: CursorKind::WheelRest,
            start: 0.,
            target: 0.,
            from: -PI / 2.,
            to: -PI / 2.,
            sway: 0.,
            impulse: 0.,
            elapsed: 0.32,
            progress: 1.,
            duration: 0.09,
        };
        wheel.reset(CursorKind::WheelRest);
        wheel
    }
}
fn angle(k: CursorKind) -> f64 {
    match k {
        CursorKind::WheelPanNorth => -PI / 2.,
        CursorKind::WheelPanNorthEast => -PI / 4.,
        CursorKind::WheelPanEast => 0.,
        CursorKind::WheelPanSouthEast => PI / 4.,
        CursorKind::WheelPanSouth => PI / 2.,
        CursorKind::WheelPanSouthWest => PI * 3. / 4.,
        CursorKind::WheelPanWest => PI,
        CursorKind::WheelPanNorthWest => -PI * 3. / 4.,
        _ => -PI / 2.,
    }
}
impl Wheel {
    pub fn reset(&mut self, kind: CursorKind) {
        self.kind = kind;
        self.start = if kind == CursorKind::WheelRest {
            0.
        } else {
            1.
        };
        self.target = self.start;
        self.from = angle(kind);
        self.to = self.from;
        self.sway = 0.;
        self.impulse = 0.;
        self.elapsed = 0.32;
        self.progress = 1.;
        self.duration = 0.09;
    }
    pub fn frame(&self) -> Frame {
        let direction = smooth(self.progress);
        let activity = if self.target > self.start {
            1. - (1. - self.progress).powi(2)
        } else {
            direction
        };
        let angle = self.from + (self.to - self.from) * direction;
        let sway = if self.target < 0.5 {
            self.sway * (1. - direction)
        } else {
            let p = (self.elapsed / 0.32).clamp(0., 1.);
            ((self.sway + self.impulse * (p * PI * 3.).sin()) * (1. - smooth(p))).clamp(-1., 1.)
        };
        Frame {
            activity: self.start + (self.target - self.start) * activity,
            x: angle.cos(),
            y: angle.sin(),
            sway,
        }
    }
    pub fn update(&mut self, kind: CursorKind, dt: f64, animations: bool) {
        if kind != self.kind {
            let current = self.frame();
            self.kind = kind;
            self.start = current.activity;
            self.target = if kind == CursorKind::WheelRest {
                0.
            } else {
                1.
            };
            self.from = current.y.atan2(current.x);
            self.to = self.from;
            self.sway = current.sway;
            self.impulse = 0.;
            self.elapsed = 0.32;
            if self.target < 0.5 {
                self.duration = 0.1
            } else if current.activity < 0.01 {
                self.from = angle(kind);
                self.to = self.from;
                self.duration = 0.09;
                self.impulse = 1.;
                self.elapsed = 0.
            } else {
                let mut delta = angle_delta(self.from, angle(kind));
                if (delta.abs() - PI).abs() < 0.0001 {
                    delta = -PI
                }
                self.to = self.from + delta;
                self.duration = 0.12;
                self.impulse = -delta.signum() * (delta.abs() / (PI / 2.)).clamp(0.55, 1.);
                self.elapsed = 0.
            }
            self.progress = if animations { 0. } else { 1. };
        }
        if !animations {
            let angle = if kind == CursorKind::WheelRest {
                self.to
            } else {
                angle(kind)
            };
            self.reset(kind);
            self.from = angle;
            self.to = angle;
            return;
        }
        let trail = self.target >= 0.5 && self.elapsed < 0.32 - 0.000001;
        if self.progress >= 1. && !trail {
            return;
        }
        let dt = dt.clamp(0., 0.05);
        if self.progress < 1. {
            self.progress = (self.progress + dt / self.duration.max(0.0001)).min(1.)
        }
        if trail {
            self.elapsed = (self.elapsed + dt).min(0.32);
        }
    }
}
type Path = Vec<f32>;
fn arc(p: &mut Path, cx: f64, cy: f64, r: f64, start: f64, sweep: f64) {
    let n = (sweep.abs() / 90.).ceil() as usize;
    for i in 0..n {
        let a = (start + sweep * i as f64 / n as f64).to_radians();
        let b = (start + sweep * (i + 1) as f64 / n as f64).to_radians();
        let k = 4. / 3. * ((b - a) / 4.).tan();
        let (s, c) = a.sin_cos();
        let (t, d) = b.sin_cos();
        if i == 0 {
            p.extend([
                if p.is_empty() { 0. } else { 1. },
                (cx + r * c) as f32,
                (cy + r * s) as f32,
            ]);
        }
        p.extend([
            2.,
            (cx + r * (c - k * s)) as f32,
            (cy + r * (s + k * c)) as f32,
            (cx + r * (d + k * t)) as f32,
            (cy + r * (t - k * d)) as f32,
            (cx + r * d) as f32,
            (cy + r * t) as f32,
        ]);
    }
}
fn rounded(x: f64, y: f64, w: f64, h: f64, r: f64) -> Path {
    let r = r.min(w / 2.).min(h / 2.);
    let mut path = vec![];
    for (cx, cy, start) in [
        (x + r, y + r, 180.),
        (x + w - r, y + r, 270.),
        (x + w - r, y + h - r, 0.),
        (x + r, y + h - r, 90.),
    ] {
        arc(&mut path, cx, cy, r, start, 90.);
    }
    path.push(3.);
    path
}
fn color(rgb: u32, a: f64) -> u32 {
    ((255. * a.clamp(0., 1.)).round_ties_even() as u32) << 24 | rgb & 0xffffff
}
fn triangle(x: f64, y: f64, scale: f64, distance: f64) -> Vec<(f32, f32)> {
    [(13., 0.), (-6.5, 11.25833), (-6.5, -11.25833)]
        .map(|(forward, side)| {
            (
                (x * distance + x * forward * scale - y * side * scale) as f32,
                (y * distance + y * forward * scale + x * side * scale) as f32,
            )
        })
        .to_vec()
}
pub(super) fn render(frame: Frame, scale: f64, palette: [u32; 3]) -> Result<PointerFrame, String> {
    let hot = (23. * scale + 3.).ceil() as i32;
    let side = (2 * hot + 1) as u32;
    let mut c = Canvas::new(side, side)?;
    c.set_pen_unit(0);
    c.set_compositing_quality(2);
    c.with_transform(hot as f32, hot as f32, scale as f32, scale as f32, |c| {
        let activity = frame.activity.clamp(0., 1.);
        let amount = 1. - (1. - activity).powi(2);
        let length = frame.x.hypot(frame.y);
        let (x, y) = if length <= 0.0001 {
            (0., -1.)
        } else {
            (frame.x / length, frame.y / length)
        };
        let r = 15.5 + (4.6 - 15.5) * amount;
        let sway = 0.38 * frame.sway.clamp(-1., 1.);
        let forward = 6.2 - 18.6 * sway.cos();
        let sideways = 18.6 * sway.sin();
        let cx = (x * forward - y * sideways) * amount.sqrt();
        let cy = (y * forward + x * sideways) * amount.sqrt();
        let ellipse = |c: &mut Canvas, cx: f64, cy: f64, r: f64, color, width| {
            c.ellipse(
                (cx - r) as f32,
                (cy - r) as f32,
                (r * 2.) as f32,
                (r * 2.) as f32,
                color,
                width,
            )
        };
        ellipse(c, cx + 1.2, cy + 1.8, r, 0x34000000, None);
        ellipse(c, cx, cy, r, 0xff000000 | palette[0], None);
        ellipse(c, cx, cy, r, 0xff000000 | palette[1], Some(2.15));
        if amount > 0.001 {
            ellipse(
                c,
                cx,
                cy,
                0.8 + (2.45 - 0.8) * amount,
                color(palette[2], amount),
                None,
            )
        }
        let visibility = 1. - amount;
        if visibility > 0. {
            for sign in [-1., 1.] {
                c.polyline(
                    &[(-4., 9.2 * sign), (0., 12.6 * sign), (4., 9.2 * sign)],
                    color(palette[1], visibility),
                    2.15,
                    true,
                );
            }
            let pill = rounded(-4.5, -7.3, 9., 14.6, 4.2);
            c.path(&pill, 0., 0., 1., color(palette[0], visibility), None);
            c.path(&pill, 0., 0., 1., color(palette[1], visibility), Some(2.));
            c.path(
                &rounded(-2., -4.9, 4., 9.8, 1.9),
                0.,
                0.,
                1.,
                color(palette[2], visibility),
                None,
            );
        }
        if activity > 0.001 {
            let scale = 0.3 + 0.7 * activity;
            let distance = 6.2 * activity.sqrt();
            let outer = triangle(x, y, scale, distance);
            let shadow: Vec<_> = outer.iter().map(|&(x, y)| (x + 1.2, y + 1.8)).collect();
            c.polygon(&shadow, color(0, 52. / 255. * activity), None);
            c.polygon(&outer, color(palette[0], activity), None);
            c.polygon(&outer, color(palette[1], activity), Some(2.15));
            c.polygon(
                &triangle(x, y, scale * 0.73, distance),
                color(palette[2], activity),
                None,
            );
        }
    });
    Ok(PointerFrame {
        width: side,
        height: side,
        pixels: c.into_pixels(),
        hotspot_x: hot,
        hotspot_y: hot,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wheel_reversal_trailing_spring_and_pixels_match_original_trace() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/pointer");
        let trace: serde_json::Value =
            serde_json::from_str(include_str!("../../assets/pointer/wheel-reference.json"))
                .unwrap();
        let mut wheel = Wheel::default();
        for (i, row) in trace.as_array().unwrap().iter().enumerate() {
            let kind = CursorKind::from_index(row["kind"].as_u64().unwrap() as usize).unwrap();
            wheel.update(
                kind,
                row["dt"].as_f64().unwrap(),
                row["animations"].as_bool().unwrap(),
            );
            let frame = wheel.frame();
            for (name, value) in [
                ("activity", frame.activity),
                ("x", frame.x),
                ("y", frame.y),
                ("sway", frame.sway),
            ] {
                let expected = row[name].as_f64().unwrap();
                assert!(
                    (value - expected).abs() < 0.00001,
                    "frame{i} {name} {value} != {expected}"
                );
            }
            if let Some(file) = row["file"].as_str() {
                let reference = Canvas::load(&root.join(file)).unwrap();
                reference.flush();
                let actual = render(
                    frame,
                    row["scale"].as_f64().unwrap(),
                    [0xffffff, 0, 0x336ab6],
                )
                .unwrap();
                assert_eq!(
                    (actual.width, actual.height, actual.hotspot_x),
                    (
                        reference.width,
                        reference.height,
                        row["hot"].as_i64().unwrap() as i32
                    )
                );
                let error = actual
                    .pixels
                    .iter()
                    .zip(&reference.pixels)
                    .map(|(a, b)| a.abs_diff(*b) as u64)
                    .sum::<u64>() as f64
                    / actual.pixels.len() as f64;
                assert!(error < 1., "{file}: {error}");
            }
        }
    }
}
