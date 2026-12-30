//! Turns pointer samples into a smooth spine and lays the trail's ink along it.
//!
//! Every style shares the same spine: control points are thinned by distance,
//! nudged against pixel jitter, and joined with a centripetal Catmull-Rom
//! spline that is flattened adaptively. Lines follow the spine directly; the
//! patterned styles bend each motif along it and fall back to a plain wire
//! only where the spine turns too tightly for a motif to keep its shape.
use super::{distance, lerp, Point, TrailStyle};
use crate::platform::Rect;
use std::{collections::VecDeque, sync::Arc, time::Duration};

/// Minimum travel between spline control points at 96 DPI.
const CONTROL_STEP: f32 = 5.0;
/// Upper bound for the jitter correction applied to one control point.
const SMOOTH_LIMIT: f32 = 2.0;
/// Maximum step between spline control points so low-rate swipes never whip a long provisional tip.
const MAX_CONTROL_STEP: f32 = 30.0;
/// Largest deviation of a flattened piece from the spline.
const FLATNESS: f32 = 0.08;
/// Longest flattened piece, which keeps age trimming and cuts fine-grained.
const MAX_PIECE: f32 = 6.0;
/// Tightest bend a motif is bent around before a plain wire takes over.
const MOTIF_RADIUS: f32 = 18.0;
/// Most a single motif may turn in total, in radians.
const MOTIF_TURN: f32 = 1.3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Stroke,
    Motif(u32),
}

#[derive(Clone, Debug)]
pub(crate) struct Piece {
    pub from: Point,
    pub to: Point,
    pub scale: f32,
    pub born: Duration,
    pub(super) end_at: Duration,
    pub kind: Kind,
    /// The spine a motif bends along, from `from` to `to`.
    pub spine: Option<Arc<[Point]>>,
    length: f32,
}

impl Piece {
    /// Distance along the piece; a motif measures along its spine.
    pub(super) fn length(&self) -> f32 {
        self.length
    }

    pub(super) fn bounds(&self, style: TrailStyle) -> Rect {
        let pad = match self.kind {
            Kind::Stroke => 4.0,
            Kind::Motif(_) if style == TrailStyle::Sparks => super::SPARK_PAD,
            Kind::Motif(_) => 23.0,
        } * self.scale;
        let (mut left, mut top) = (self.from.0.min(self.to.0), self.from.1.min(self.to.1));
        let (mut right, mut bottom) = (self.from.0.max(self.to.0), self.from.1.max(self.to.1));
        for &(x, y) in self.spine.iter().flat_map(|spine| spine.iter()) {
            left = left.min(x);
            top = top.min(y);
            right = right.max(x);
            bottom = bottom.max(y);
        }
        Rect {
            left: (left - pad).floor() as i32,
            top: (top - pad).floor() as i32,
            right: (right + pad).ceil() as i32,
            bottom: (bottom + pad).ceil() as i32,
        }
    }

    /// The point `along` the piece and the direction of travel there.
    pub(super) fn point_at(&self, along: f32) -> (Point, Point) {
        let chord = (self.to.0 - self.from.0, self.to.1 - self.from.1);
        let Some(spine) = &self.spine else {
            return (lerp(self.from, self.to, along / self.length.max(0.001)), chord);
        };
        let mut walked = 0.0;
        for pair in spine.windows(2) {
            let step = distance(pair[0], pair[1]);
            if step > 0.0 && walked + step >= along {
                let direction = (pair[1].0 - pair[0].0, pair[1].1 - pair[0].1);
                return (lerp(pair[0], pair[1], (along - walked) / step), direction);
            }
            walked += step;
        }
        (self.to, chord)
    }
}

/// The smoothed centre line of a stroke. Points become stable two control
/// points behind the pointer; `tip` bridges the rest of the way each frame.
struct Spine {
    scale: f32,
    /// The two most recent raw control points.
    raw: [Point; 2],
    raw_count: usize,
    /// The last few smoothed control points.
    smooth: VecDeque<Point>,
    smooth_count: usize,
    end: Point,
}

impl Spine {
    fn new(from: Point, scale: f32) -> Self {
        Self {
            scale,
            raw: [from, from],
            raw_count: 1,
            smooth: VecDeque::from([from]),
            smooth_count: 1,
            end: from,
        }
    }

    fn push(&mut self, to: Point, out: &mut Vec<Point>) {
        if distance(self.raw[1], to) < CONTROL_STEP * self.scale {
            return;
        }
        if self.raw_count >= 2 {
            // Pull only perpendicular to the chord (before -> to). Clamping
            // the full [1,2,1] vector lets unequal step lengths consume the
            // budget tangentially and leaves lateral jitter unsuppressed.
            let [before, at] = self.raw;
            let chord = (to.0 - before.0, to.1 - before.1);
            let chord_len = chord.0.hypot(chord.1);
            let smoothed = if chord_len > 1e-3 {
                let normal = (-chord.1 / chord_len, chord.0 / chord_len);
                let perp = (at.0 - before.0) * normal.0 + (at.1 - before.1) * normal.1;
                let limit = SMOOTH_LIMIT * self.scale;
                let pull = (-perp * 0.5).clamp(-limit, limit);
                (at.0 + normal.0 * pull, at.1 + normal.1 * pull)
            } else {
                at
            };
            self.smooth.push_back(smoothed);
            self.smooth_count += 1;
            if self.smooth.len() > 4 {
                self.smooth.pop_front();
            }
            self.settle(out);
        }
        self.raw = [self.raw[1], to];
        self.raw_count += 1;
    }

    /// Emits the spline segment that the newest control point has fixed.
    fn settle(&mut self, out: &mut Vec<Point>) {
        if self.smooth_count < 3 {
            return;
        }
        let n = self.smooth.len();
        let (p1, p2, p3) = (self.smooth[n - 3], self.smooth[n - 2], self.smooth[n - 1]);
        let p0 = if self.smooth_count > 3 {
            self.smooth[n - 4]
        } else {
            mirror(p1, p2)
        };
        catmull_rom(out, p0, p1, p2, p3, self.scale);
        self.end = p2;
    }

    /// The provisional curve from the stable end to the pointer.
    fn tip(&self, pointer: Point, out: &mut Vec<Point>) {
        let n = self.smooth.len();
        let mut rest: Vec<Point> = Vec::with_capacity(3);
        let before = if self.smooth_count >= 3 {
            rest.extend([self.smooth[n - 2], self.smooth[n - 1]]);
            Some(self.smooth[n - 3])
        } else {
            rest.extend(self.smooth.iter().copied());
            None
        };
        if distance(*rest.last().unwrap(), pointer) < 0.01 {
            if rest.len() > 1 {
                *rest.last_mut().unwrap() = pointer;
            }
        } else {
            rest.push(pointer);
        }
        for i in 0..rest.len().saturating_sub(1) {
            let (p1, p2) = (rest[i], rest[i + 1]);
            let p0 = if i > 0 {
                rest[i - 1]
            } else {
                before.unwrap_or_else(|| mirror(p1, p2))
            };
            let p3 = rest.get(i + 2).copied().unwrap_or_else(|| mirror(p2, p1));
            catmull_rom(out, p0, p1, p2, p3, self.scale);
        }
    }
}

fn mirror(point: Point, about: Point) -> Point {
    (2.0 * point.0 - about.0, 2.0 * point.1 - about.1)
}

/// Appends the centripetal Catmull-Rom segment from `p1` to `p2`, excluding `p1`.
fn catmull_rom(out: &mut Vec<Point>, p0: Point, p1: Point, p2: Point, p3: Point, scale: f32) {
    let span = |a: Point, b: Point| distance(a, b).sqrt().max(1e-3);
    let (d0, d1, d2) = (span(p0, p1), span(p1, p2), span(p2, p3));
    let m1 = tangent(p0, p1, p2, d0, d1, d1);
    let m2 = tangent(p1, p2, p3, d1, d2, d1);
    let c1 = (p1.0 + m1.0 / 3.0, p1.1 + m1.1 / 3.0);
    let c2 = (p2.0 - m2.0 / 3.0, p2.1 - m2.1 / 3.0);
    flatten(out, p1, c1, c2, p2, MAX_PIECE * scale, 0);
}

/// The spline's tangent at `b`, rescaled to a segment whose knot span is `span`.
/// Neighbouring segments share its direction, so the spine never kinks.
fn tangent(a: Point, b: Point, c: Point, ab: f32, bc: f32, span: f32) -> Point {
    let axis = |a: f32, b: f32, c: f32| ((b - a) / ab - (c - a) / (ab + bc) + (c - b) / bc) * span;
    (axis(a.0, b.0, c.0), axis(a.1, b.1, c.1))
}

fn flatten(out: &mut Vec<Point>, a: Point, b: Point, c: Point, d: Point, longest: f32, depth: u8) {
    let chord = distance(a, d);
    let deviation = |p: Point| {
        if chord < 1e-4 {
            distance(a, p)
        } else {
            ((p.0 - a.0) * (d.1 - a.1) - (p.1 - a.1) * (d.0 - a.0)).abs() / chord
        }
    };
    if depth >= 10 || (deviation(b).max(deviation(c)) <= FLATNESS && chord <= longest) {
        if chord > 1e-3 {
            out.push(d);
        }
        return;
    }
    let ab = lerp(a, b, 0.5);
    let bc = lerp(b, c, 0.5);
    let cd = lerp(c, d, 0.5);
    let abc = lerp(ab, bc, 0.5);
    let bcd = lerp(bc, cd, 0.5);
    let middle = lerp(abc, bcd, 0.5);
    flatten(out, a, ab, abc, middle, longest, depth + 1);
    flatten(out, middle, bcd, cd, d, longest, depth + 1);
}

/// Spine points not yet covered by a motif.
struct Decor {
    spacing: f32,
    window: Vec<Point>,
    window_born: Duration,
}

impl Decor {
    fn length(&self) -> f32 {
        self.window.windows(2).map(|p| distance(p[0], p[1])).sum()
    }

    fn split_time(&mut self, piece_len: f32, total_len: f32, now: Duration) -> (Duration, Duration) {
        let start = self.window_born;
        let end = if now <= start || total_len <= 1e-4 {
            now.max(start)
        } else {
            let span = now.saturating_sub(start).as_nanos();
            let ratio = (piece_len / total_len).clamp(0.0, 1.0) as f64;
            (start + Duration::from_nanos(((span as f64) * ratio).round() as u64))
                .min(now)
                .max(start)
        };
        self.window_born = end;
        (start, end)
    }

    fn lay(&mut self, point: Point, ink: &mut Ink<'_>, sequence: &mut u32) {
        self.window.push(point);
        loop {
            let total_len = self.length();
            if total_len < self.spacing {
                break;
            }
            let mut walked = 0.0;
            let mut motif = vec![self.window[0]];
            let mut split = (self.window.len() - 1, *self.window.last().unwrap());
            for i in 1..self.window.len() {
                let step = distance(self.window[i - 1], self.window[i]);
                if walked + step >= self.spacing {
                    let t = ((self.spacing - walked) / step).clamp(0.0, 1.0);
                    split = (i, lerp(self.window[i - 1], self.window[i], t));
                    motif.push(split.1);
                    break;
                }
                walked += step;
                motif.push(self.window[i]);
            }
            if keeps_shape(&motif, ink.scale) {
                let (born, end_at) = self.split_time(self.spacing, total_len, ink.at);
                *sequence = sequence.wrapping_add(1);
                ink.motif(
                    motif,
                    sequence.wrapping_mul(0x9e37_79b9).rotate_left(13),
                    born,
                    end_at,
                );
                let (index, point) = split;
                let mut rest = vec![point];
                rest.extend(
                    self.window[index..]
                        .iter()
                        .copied()
                        .skip_while(|&p| distance(p, point) < 1e-3),
                );
                self.window = rest;
            } else {
                // Too tight for a motif here: run a wire along the spine and
                // try again a little further on.
                let wire_len = distance(self.window[0], self.window[1]);
                let (born, end_at) = self.split_time(wire_len, total_len, ink.at);
                ink.push_span(self.window[0], self.window[1], Kind::Stroke, born, end_at);
                self.window.remove(0);
            }
        }
    }
}

/// Whether a motif bent along `points` stays recognisable.
fn keeps_shape(points: &[Point], scale: f32) -> bool {
    let radius = MOTIF_RADIUS * scale;
    let mut previous: Option<(Point, f32)> = None;
    let mut turned = 0.0f32;
    for pair in points.windows(2) {
        let step = distance(pair[0], pair[1]);
        if step < 0.3 {
            continue;
        }
        let direction = ((pair[1].0 - pair[0].0) / step, (pair[1].1 - pair[0].1) / step);
        if let Some((before, before_step)) = previous {
            let cross = before.0 * direction.1 - before.1 * direction.0;
            let dot = before.0 * direction.0 + before.1 * direction.1;
            let angle = cross.atan2(dot);
            if angle.abs() * radius > (before_step + step) * 0.5 {
                return false;
            }
            // Net turning, so residual jitter on a gentle arc does not add up.
            turned += angle;
        }
        previous = Some((direction, step));
    }
    turned.abs() <= MOTIF_TURN
}

pub(super) struct Builder {
    scale: f32,
    spine: Spine,
    decor: Option<Decor>,
    pointer: Point,
    settled_at: Duration,
    scratch: Vec<Point>,
}

impl Builder {
    pub(super) fn new(style: TrailStyle, from: Point, at: Duration, scale: f32) -> Self {
        Self {
            scale,
            spine: Spine::new(from, scale),
            decor: style.motif_spacing().map(|spacing| Decor {
                spacing: spacing * scale,
                window: vec![from],
                window_born: at,
            }),
            pointer: from,
            settled_at: at,
            scratch: Vec::new(),
        }
    }

    pub(super) fn extend(
        &mut self,
        to: Point,
        from_at: Duration,
        at: Duration,
        sequence: &mut u32,
        out: &mut VecDeque<Piece>,
    ) {
        let from = self.pointer;
        let step = distance(from, to);
        let max_step = MAX_CONTROL_STEP * self.scale;
        let substeps = if step > max_step {
            ((step / max_step).ceil() as usize).clamp(1, 16)
        } else {
            1
        };
        let dt_nanos = at.saturating_sub(from_at).as_nanos();
        let mut points = std::mem::take(&mut self.scratch);
        for substep in 1..=substeps {
            let t = substep as f32 / substeps as f32;
            let target = if substep == substeps {
                to
            } else {
                lerp(from, to, t)
            };
            let stamp = if substep == substeps || dt_nanos == 0 {
                at
            } else {
                from_at + Duration::from_nanos((dt_nanos * substep as u128 / substeps as u128) as u64)
            };
            self.pointer = target;
            points.clear();
            let start = self.spine.end;
            self.spine.push(target, &mut points);
            let mut ink = Ink {
                scale: self.scale,
                at: stamp,
                out,
            };
            if let Some(decor) = &mut self.decor {
                for &point in &points {
                    decor.lay(point, &mut ink, sequence);
                }
            } else if !points.is_empty() {
                let base_at = self.settled_at.min(stamp);
                let span_nanos = stamp.saturating_sub(base_at).as_nanos();
                let mut total_len = 0.0f32;
                let mut prev = start;
                for &point in &points {
                    total_len += distance(prev, point);
                    prev = point;
                }
                let mut walked = 0.0f32;
                let mut seg_start_at = base_at;
                let mut last = start;
                for &point in &points {
                    walked += distance(last, point);
                    let seg_end_at = if total_len <= 1e-4 || span_nanos == 0 {
                        stamp
                    } else {
                        let ratio = (walked / total_len).clamp(0.0, 1.0) as f64;
                        (base_at + Duration::from_nanos(((span_nanos as f64) * ratio).round() as u64))
                            .min(stamp)
                            .max(seg_start_at)
                    };
                    ink.push_span(last, point, Kind::Stroke, seg_start_at, seg_end_at);
                    seg_start_at = seg_end_at;
                    last = point;
                }
                self.settled_at = stamp;
            }
        }
        self.scratch = points;
    }

    pub(super) fn tip(&self, at: Duration, out: &mut VecDeque<Piece>) {
        let base_at = match &self.decor {
            Some(decor) => decor.window_born.min(at),
            None => self.settled_at.min(at),
        };
        let mut ink = Ink {
            scale: self.scale,
            at,
            out,
        };
        let mut points = match &self.decor {
            Some(decor) => decor.window.clone(),
            None => vec![self.spine.end],
        };
        self.spine.tip(self.pointer, &mut points);
        let total_len: f32 = points.windows(2).map(|p| distance(p[0], p[1])).sum();
        let span_nanos = at.saturating_sub(base_at).as_nanos();
        let mut walked = 0.0f32;
        let mut seg_start = base_at;
        for pair in points.windows(2) {
            walked += distance(pair[0], pair[1]);
            let seg_end = if total_len <= 1e-4 || span_nanos == 0 {
                at
            } else {
                let ratio = (walked / total_len).clamp(0.0, 1.0) as f64;
                (base_at + Duration::from_nanos(((span_nanos as f64) * ratio).round() as u64))
                    .min(at)
                    .max(seg_start)
            };
            ink.push_span(pair[0], pair[1], Kind::Stroke, seg_start, seg_end);
            seg_start = seg_end;
        }
    }
}

struct Ink<'a> {
    scale: f32,
    at: Duration,
    out: &'a mut VecDeque<Piece>,
}

impl Ink<'_> {
    fn push_span(&mut self, from: Point, to: Point, kind: Kind, born: Duration, end_at: Duration) {
        let length = distance(from, to);
        if length > 0.001 {
            self.out.push_back(Piece {
                from,
                to,
                kind,
                scale: self.scale,
                born,
                end_at: end_at.max(born),
                spine: None,
                length,
            });
        }
    }

    fn motif(&mut self, spine: Vec<Point>, seed: u32, born: Duration, end_at: Duration) {
        let length = spine.windows(2).map(|p| distance(p[0], p[1])).sum();
        self.out.push_back(Piece {
            from: spine[0],
            to: *spine.last().unwrap(),
            kind: Kind::Motif(seed),
            scale: self.scale,
            born,
            end_at: end_at.max(born),
            spine: Some(spine.into()),
            length,
        });
    }
}
