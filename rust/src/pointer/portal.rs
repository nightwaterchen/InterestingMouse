//! Circle gesture for the spark trail, ported from PortalGestureModel and
//! PortalEffectWindow.Drawing in 0.99.28. No guessed circle or canned animation.
pub(crate) mod paint;
use super::models::{move_towards, smooth};
use crate::platform::{self, Canvas, Handle, LayeredWindow};
use serde_json::Value;
use std::f64::consts::TAU;

const MAX_SAMPLES: usize = 1600;
const MAX_UNMATCHED_PATH: f64 = 5200.0;

#[derive(Clone, Copy, Default, Debug)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}
impl Point {
    fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
    fn distance(self, b: Self) -> f64 {
        (self.x - b.x).hypot(self.y - b.y)
    }
}
#[derive(Clone, Copy, Default, Debug)]
pub struct Snapshot {
    pub center: Point,
    pub radius: f64,
    pub spark: f64,
    pub circle: f64,
    pub ring: f64,
    pub opacity: f64,
    pub direction: i32,
    pub arc_start: f64,
    pub current_angle: f64,
    pub time: f64,
    pub formation: f64,
    pub reveal: f64,
}
impl Snapshot {
    pub fn visible(&self) -> bool {
        self.direction != 0 && self.radius > 0.0 && self.spark > 0.001 && self.opacity > 0.001
    }
}
#[derive(Clone)]
pub struct Settings {
    spark_start: f64,
    complete: f64,
    spark_ready: f64,
    ring_start: f64,
    spark_lead: f64,
    fade_in: f64,
    ring_amount: f64,
    flying_amount: f64,
    motion: f64,
    scale: f64,
    min_render: f64,
    max_render: f64,
    thickness: f64,
    ring_brightness: f64,
    spark_brightness: f64,
    flying_life: f64,
    tip_life: f64,
    tip_arc: f64,
    fade_in_percent: f64,
    fade_out_percent: f64,
    hold: f64,
    fade_out: f64,
    min_turns: f64,
    consistency: f64,
    pre_spark_gap: f64,
    gap: f64,
    invalid: f64,
    min_radius: f64,
    max_radius: f64,
    radial_tolerance: f64,
    max_corner: f64,
    response: f64,
    formed_response: f64,
    opacity_rise: f64,
}
impl Settings {
    pub fn read(v: &Value) -> Self {
        Self::parse(v, true)
    }

    #[cfg(test)]
    fn read_legacy_v7(v: &Value) -> Self {
        Self::parse(v, false)
    }

    fn parse(v: &Value, upgrade_factory_gesture: bool) -> Self {
        let n = |key: &str, d: f64| super::number(v, key, d);
        let is_factory_v7_gesture = upgrade_factory_gesture
            && [
                ("SparkStartTurns", 1.0),
                ("PortalCompleteTurns", 2.05),
                ("MinimumFitTurns", 0.48),
                ("DirectionConsistencyPercent", 72.0),
                ("RadialTolerancePercent", 32.0),
                ("MinimumGestureRadius", 22.0),
                ("MovementGapSeconds", 0.45),
            ]
            .into_iter()
            .all(|(key, factory)| {
                super::field(v, key)
                    .and_then(Value::as_f64)
                    .filter(|val| val.is_finite())
                    .is_none_or(|val| (val - factory).abs() < 1e-6)
            });

        let raw_start = if is_factory_v7_gesture {
            2.2
        } else {
            n("SparkStartTurns", 1.0)
        };
        let raw_complete = if is_factory_v7_gesture {
            3.4
        } else {
            n("PortalCompleteTurns", 2.05)
        };
        let start = raw_start.clamp(0.05, 10.0);
        let complete = raw_complete.clamp(0.10, 20.0).max(start + 0.05);
        let span = complete - start;
        let min_render = n("MinimumRenderedRadius", 34.0).clamp(4.0, 2000.0);
        let max_render = n("MaximumRenderedRadius", 160.0)
            .clamp(4.0, 2000.0)
            .max(min_render);
        let raw_min_radius = if is_factory_v7_gesture {
            40.0
        } else {
            n("MinimumGestureRadius", 22.0)
        };
        let min_radius = raw_min_radius.clamp(2.0, 4000.0);
        let max_radius = n("MaximumGestureRadius", 220.0)
            .clamp(2.0, 4000.0)
            .max(min_radius);
        let fade_in_pct = (n("SparkFadeInPercent", 6.0) / 100.0).clamp(0.0, 0.95);
        let fade_out_pct = (n("SparkFadeOutStartPercent", 32.0) / 100.0).clamp(fade_in_pct, 0.99);
        let gap = n("MovementGapSeconds", 0.45).clamp(0.001, 30.0);
        let pre_spark_gap = if is_factory_v7_gesture {
            0.22
        } else {
            gap
        };
        let min_turns = if is_factory_v7_gesture {
            1.2
        } else {
            n("MinimumFitTurns", 0.48)
        }
        .clamp(0.05, 20.0);
        let consistency = (if is_factory_v7_gesture {
            86.0
        } else {
            n("DirectionConsistencyPercent", 72.0)
        } / 100.0)
            .clamp(0.0, 1.0);
        let radial_tolerance = (if is_factory_v7_gesture {
            24.0
        } else {
            n("RadialTolerancePercent", 32.0)
        } / 100.0)
            .clamp(0.01, 5.0);

        Self {
            spark_start: start,
            complete,
            spark_ready: start + span * (n("SparkReadyPercent", 37.0).clamp(1.0, 100.0) / 100.0),
            ring_start: start + span * (n("RingStartPercent", 29.0).clamp(0.0, 99.0) / 100.0),
            spark_lead: n("SparkLeadSeconds", 1.45).clamp(0.0, 30.0),
            fade_in: n("PortalFadeInSeconds", 1.05).clamp(0.001, 30.0),
            ring_amount: n("RingSparkAmountPercent", 300.0).clamp(0.0, 1000.0),
            flying_amount: n("FlyingSparkAmountPercent", 90.0).clamp(0.0, 1000.0),
            motion: (n("ParticleMotionPercent", 235.0) / 100.0).clamp(0.0, 20.0),
            scale: (n("PortalScalePercent", 100.0) / 100.0).clamp(0.05, 10.0),
            min_render,
            max_render,
            thickness: (n("RingThicknessPercent", 100.0) / 100.0).clamp(0.05, 10.0),
            ring_brightness: (n("RingBrightnessPercent", 100.0) / 100.0).clamp(0.0, 10.0),
            spark_brightness: (n("SparkBrightnessPercent", 100.0) / 100.0).clamp(0.0, 10.0),
            flying_life: (n("FlyingSparkLifetimePercent", 175.0) / 100.0).clamp(0.05, 20.0),
            tip_life: (n("TipSparkLifetimePercent", 200.0) / 100.0).clamp(0.05, 20.0),
            tip_arc: n("TipSparkArcDegrees", 46.0).clamp(0.0, 360.0),
            fade_in_percent: fade_in_pct,
            fade_out_percent: fade_out_pct,
            hold: n("PortalHoldSeconds", 1.60).clamp(0.0, 60.0),
            fade_out: n("PortalFadeOutSeconds", 1.18).clamp(0.001, 30.0),
            min_turns,
            consistency,
            pre_spark_gap,
            gap,
            invalid: n("InvalidTrailSeconds", 0.18).clamp(0.0, 30.0),
            min_radius,
            max_radius,
            radial_tolerance,
            max_corner: n("MaximumStrokeCornerDegrees", 72.0).clamp(1.0, 179.0).to_radians(),
            response: n("GeometryResponseSeconds", 0.12).clamp(0.001, 10.0),
            formed_response: n("FormedGeometryResponseSeconds", 0.48).clamp(0.001, 10.0),
            opacity_rise: n("OpacityRiseSeconds", 0.12).clamp(0.001, 10.0),
        }
    }
}
#[derive(Clone, Copy)]
struct Trail {
    start: usize,
    center: Point,
    radius: f64,
    signed: f64,
    turns: f64,
    score: f64,
}
pub struct Gesture {
    samples: Vec<Point>,
    last: Point,
    has_position: bool,
    geometry: bool,
    arc_captured: bool,
    fading: bool,
    snapshot: Snapshot,
    signed: f64,
    path: f64,
    still: f64,
    invalid: f64,
    pending_analysis: f64,
    preferred: Option<usize>,
}
impl Default for Gesture {
    fn default() -> Self {
        Self {
            samples: Vec::with_capacity(MAX_SAMPLES),
            last: Point::default(),
            has_position: false,
            geometry: false,
            arc_captured: false,
            fading: false,
            snapshot: Snapshot::default(),
            signed: 0.0,
            path: 0.0,
            still: 0.0,
            invalid: 0.0,
            pending_analysis: 0.0,
            preferred: None,
        }
    }
}
impl Gesture {
    #[cfg(test)]
    pub fn reset(&mut self, x: i32, y: i32) {
        self.track(Point::new(x as f64, y as f64));
        self.snapshot.time = 0.0;
    }
    fn track(&mut self, p: Point) {
        let time = self.snapshot.time;
        self.samples.clear();
        self.samples.push(p);
        self.last = p;
        self.has_position = true;
        self.geometry = false;
        self.arc_captured = false;
        self.fading = false;
        self.snapshot = Snapshot {
            time,
            ..Default::default()
        };
        self.signed = 0.0;
        self.path = 0.0;
        self.still = 0.0;
        self.invalid = 0.0;
        self.pending_analysis = 0.0;
        self.preferred = None;
    }
    fn interrupt(&mut self, p: Point) {
        if self.geometry && self.snapshot.spark > 0.001 && self.snapshot.opacity > 0.001 {
            self.fading = true
        } else {
            self.track(p)
        }
    }
    pub fn update(&mut self, x: i32, y: i32, seconds: f64, settings: &Settings) -> Snapshot {
        let dt = seconds.clamp(0.001, 0.05);
        self.snapshot.time += dt;
        let p = Point::new(x as f64, y as f64);
        if !self.has_position {
            self.track(p)
        }
        if self.fading {
            self.snapshot.opacity = move_towards(
                self.snapshot.opacity,
                0.0,
                dt / settings.fade_out.max(0.001),
            );
            if self.snapshot.opacity <= 0.001 {
                self.track(p)
            }
            return self.current();
        }
        if self.snapshot.spark > 0.001 {
            self.snapshot.formation += dt
        }
        if self.snapshot.circle >= 0.999
            && self.snapshot.ring >= 0.999
            && self.snapshot.formation >= settings.spark_lead
        {
            self.snapshot.reveal += dt
        }
        let distance = p.distance(self.last);
        self.last = p;
        let active_gap = if self.snapshot.spark > 0.001 {
            settings.gap
        } else {
            settings.pre_spark_gap
        };
        if distance >= 1.25 {
            if self.still > active_gap || distance / dt > 5200.0 {
                self.interrupt(p);
                return self.current();
            }
            self.still = 0.0;
            self.path += distance;
            self.pending_analysis += dt;
            if p.distance(*self.samples.last().unwrap()) >= 3.5 {
                if self.samples.len() == MAX_SAMPLES {
                    self.samples.remove(0);
                    self.preferred = self.preferred.map(|i| i.saturating_sub(1))
                }
                self.samples.push(p);
                let analysis = self.pending_analysis;
                self.pending_analysis = 0.0;
                self.analyze(p, analysis, settings)
            }
        } else {
            self.still += dt;
            let grace = if self.snapshot.ring >= 0.95 {
                settings.hold
            } else {
                active_gap
            };
            if self.still > grace {
                self.interrupt(p)
            }
        }
        self.current()
    }
    fn current(&self) -> Snapshot {
        let mut s = self.snapshot;
        s.current_angle = if self.geometry {
            (self.last.y - s.center.y).atan2(self.last.x - s.center.x)
        } else {
            0.0
        };
        s
    }
    fn analyze(&mut self, p: Point, dt: f64, s: &Settings) {
        if self.samples.len() < 14 || self.path < 56.0 {
            return;
        }
        let Some(trail) = self.best(s) else {
            if self.snapshot.spark > 0.001 {
                self.invalid += dt;
                if self.invalid > s.invalid {
                    self.interrupt(p)
                }
            } else if self.path > MAX_UNMATCHED_PATH {
                self.track(p)
            }
            return;
        };
        let direction = if trail.signed > 0.0 {
            1
        } else if trail.signed < 0.0 {
            -1
        } else {
            0
        };
        if self.snapshot.direction != 0 && direction != self.snapshot.direction {
            self.invalid += dt;
            if self.invalid > s.invalid {
                self.interrupt(p)
            }
            return;
        }
        self.invalid = 0.0;
        self.signed = trail.signed;
        self.snapshot.direction = direction;
        let radius = (trail.radius * s.scale).clamp(s.min_render, s.max_render);
        if !self.geometry {
            self.snapshot.center = trail.center;
            self.snapshot.radius = radius;
            self.geometry = true
        } else {
            let response = if self.snapshot.ring <= 0.001 {
                s.response
            } else {
                s.formed_response
            };
            let blend = 1.0 - (-dt / response.max(0.001)).exp();
            self.snapshot.center.x += (trail.center.x - self.snapshot.center.x) * blend;
            self.snapshot.center.y += (trail.center.y - self.snapshot.center.y) * blend;
            self.snapshot.radius += (radius - self.snapshot.radius) * blend;
        }
        let spark_span = (s.spark_ready - s.spark_start).max(0.0001);
        let ring_span = (s.complete - s.ring_start).max(0.0001);
        let spark = smooth((trail.turns - s.spark_start) / spark_span);
        let ring = smooth((trail.turns - s.ring_start) / ring_span);
        let circle = (trail.turns - s.spark_start).clamp(0.0, 1.0);
        self.snapshot.spark = self.snapshot.spark.max(spark);
        self.snapshot.circle = self.snapshot.circle.max(circle);
        self.snapshot.ring = self.snapshot.ring.max(ring);
        if spark > 0.001 && trail.start > 0 {
            self.samples.drain(..trail.start);
            self.path = path_length(&self.samples, 0);
            self.preferred = Some(0);
        }
        if spark > 0.001 && !self.arc_captured {
            self.snapshot.arc_start = (p.y - self.snapshot.center.y)
                .atan2(p.x - self.snapshot.center.x)
                - direction as f64 * TAU * circle;
            self.arc_captured = true;
        }
        if self.snapshot.spark > 0.001 {
            self.snapshot.opacity =
                move_towards(self.snapshot.opacity, 1.0, dt / s.opacity_rise.max(0.001));
        }
    }
    fn best(&mut self, s: &Settings) -> Option<Trail> {
        let latest = self.samples.len().checked_sub(14)?;
        let min = continuous_start(&self.samples, s.max_corner);
        if let Some(i) = self.preferred {
            if i >= min && i <= latest {
                if let Some(t) = evaluate(&self.samples, i, path_length(&self.samples, i), s) {
                    return Some(t);
                }
            }
        }
        self.preferred = None;
        if min > latest {
            return None;
        }
        let stride = ((latest - min + 31) / 32).max(1);
        let mut remaining = path_length(&self.samples, min);
        let mut previous = min;
        let mut best: Option<Trail> = None;
        for i in (min..=latest).step_by(stride) {
            for j in previous + 1..=i {
                remaining -= self.samples[j - 1].distance(self.samples[j])
            }
            previous = i;
            if remaining < 56.0 {
                break;
            }
            if let Some(t) = evaluate(&self.samples, i, remaining, s) {
                if best.is_none_or(|b| t.score > b.score) {
                    best = Some(t)
                }
            }
        }
        if let Some(best) = best {
            self.preferred = Some(best.start)
        }
        best
    }
}
fn continuous_start(samples: &[Point], maximum: f64) -> usize {
    let mut first = 0;
    let minimum = maximum.cos();
    for i in 2..samples.len() {
        let a = Point::new(
            samples[i - 1].x - samples[i - 2].x,
            samples[i - 1].y - samples[i - 2].y,
        );
        let b = Point::new(
            samples[i].x - samples[i - 1].x,
            samples[i].y - samples[i - 1].y,
        );
        let d = a.x.hypot(a.y) * b.x.hypot(b.y);
        if d > 0.001 && ((a.x * b.x + a.y * b.y) / d).clamp(-1.0, 1.0) < minimum {
            first = i - 1
        }
    }
    first
}
fn path_length(p: &[Point], start: usize) -> f64 {
    p[start..].windows(2).map(|p| p[0].distance(p[1])).sum()
}
fn fit(p: &[Point], start: usize) -> Option<(Point, f64, f64)> {
    let n = p.len() - start;
    if n < 14 {
        return None;
    }
    let stride = ((n + 63) / 64).max(1);
    let mut selected = [Point::default(); 64];
    let mut len = 0usize;
    let (mut sum_x, mut sum_y) = (0.0, 0.0);
    for &pt in p[start..].iter().step_by(stride).take(64) {
        selected[len] = pt;
        sum_x += pt.x;
        sum_y += pt.y;
        len += 1;
    }
    let selected = &selected[..len];
    let inv_len = 1.0 / len as f64;
    let mean = Point::new(sum_x * inv_len, sum_y * inv_len);
    let (mut uu, mut uv, mut vv, mut ur, mut vr) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for p in selected {
        let u = p.x - mean.x;
        let v = p.y - mean.y;
        let r = u * u + v * v;
        uu += u * u;
        uv += u * v;
        vv += v * v;
        ur += u * r;
        vr += v * r;
    }
    let det = uu * vv - uv * uv;
    if det.abs() < 0.001 {
        return None;
    }
    let center = Point::new(
        mean.x + 0.5 * (ur * vv - vr * uv) / det,
        mean.y + 0.5 * (vr * uu - ur * uv) / det,
    );
    let radius = selected.iter().map(|p| p.distance(center)).sum::<f64>() * inv_len;
    if !radius.is_finite() || radius <= 0.0 {
        return None;
    }
    let error = (selected
        .iter()
        .map(|p| (p.distance(center) - radius).powi(2))
        .sum::<f64>()
        * inv_len)
        .sqrt()
        / radius;
    if !error.is_finite() {
        return None;
    }
    Some((center, radius, error))
}
fn evaluate(p: &[Point], start: usize, path: f64, s: &Settings) -> Option<Trail> {
    if path < 56.0 {
        return None;
    }
    let (center, radius, error) = fit(p, start)?;
    if radius < s.min_radius || radius > s.max_radius || error > s.radial_tolerance {
        return None;
    }
    let mut bounds = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    let mut quadrants = 0_u32;
    for point in &p[start..] {
        bounds[0] = bounds[0].min(point.x);
        bounds[1] = bounds[1].min(point.y);
        bounds[2] = bounds[2].max(point.x);
        bounds[3] = bounds[3].max(point.y);
        let q = usize::from(point.x >= center.x) | usize::from(point.y >= center.y) * 2;
        quadrants |= 1 << q;
    }
    if center.x < bounds[0] - radius * 0.1
        || center.x > bounds[2] + radius * 0.1
        || center.y < bounds[1] - radius * 0.1
        || center.y > bounds[3] + radius * 0.1
        || bounds[2] - bounds[0] < radius * 0.90
        || bounds[3] - bounds[1] < radius * 0.90
        || quadrants.count_ones() < 3
    {
        return None;
    }
    let (mut signed, mut absolute) = (0.0, 0.0);
    for pair in p[start..].windows(2) {
        let (a, b) = (
            Point::new(pair[0].x - center.x, pair[0].y - center.y),
            Point::new(pair[1].x - center.x, pair[1].y - center.y),
        );
        let angle = (a.x * b.y - a.y * b.x).atan2(a.x * b.x + a.y * b.y);
        if angle.abs() > 0.85 {
            return None;
        }
        signed += angle;
        absolute += angle.abs();
    }
    if absolute <= 0.10 {
        return None;
    }
    let turns = signed.abs() / TAU;
    let consistency = if absolute <= 0.0001 {
        0.0
    } else {
        signed.abs() / absolute
    };
    if turns < s.min_turns || consistency < s.consistency {
        return None;
    }
    Some(Trail {
        start,
        center,
        radius,
        signed,
        turns,
        score: turns + consistency * 0.35 - error * 1.20,
    })
}

pub struct PortalOverlay {
    window: LayeredWindow,
    model: Gesture,
    cached_settings: Option<(u64, Settings)>,
    canvas: Option<Canvas>,
    next: f64,
    shown: bool,
}
impl PortalOverlay {
    pub(super) fn is_visible(&self) -> bool {
        self.shown
    }

    pub fn new() -> Result<Self, String> {
        Ok(Self {
            window: LayeredWindow::new("InterestingMouse Rust circle portal", true)?,
            model: Gesture::default(),
            cached_settings: None,
            canvas: None,
            next: f64::NEG_INFINITY,
            shown: false,
        })
    }

    fn conceal(&mut self) {
        if self.shown || self.window.visible || self.window.dimensions().0 != 0 {
            self.window.hide();
            self.window.release_bitmap();
        }
        self.canvas = None;
        self.shown = false;
        self.next = f64::NEG_INFINITY;
    }

    #[cfg(test)]
    pub fn reset(&mut self, x: i32, y: i32) {
        self.model.reset(x, y);
        self.conceal();
    }

    pub fn update(
        &mut self,
        x: i32,
        y: i32,
        dt: f64,
        settings_revision: u64,
        settings_json: &Value,
        cursor: Handle,
    ) -> Result<(), String> {
        if self
            .cached_settings
            .as_ref()
            .is_none_or(|(rev, _)| *rev != settings_revision)
        {
            self.cached_settings = Some((settings_revision, Settings::read(settings_json)));
        }
        let settings = &self.cached_settings.as_ref().unwrap().1;
        let snapshot = self.model.update(x, y, dt, settings);
        if !snapshot.visible() {
            self.conceal();
            return Ok(());
        }
        if self.shown && self.next.is_finite() && snapshot.time + 1e-9 < self.next {
            return Ok(());
        }
        let next = if !self.shown
            || !self.next.is_finite()
            || (snapshot.time - self.next).abs() > 4.0 / 60.0
        {
            snapshot.time + 1.0 / 60.0
        } else {
            self.next + 1.0 / 60.0
        };
        let hot = (snapshot.radius.max(1.0) + 78.0 * settings.motion.max(1.0)).ceil() as i32;
        let min_side = (hot * 2 + 1) as u32;
        let side = min_side.div_ceil(32) * 32;
        let center = (side / 2) as f32;
        let win_x = (snapshot.center.x - center as f64).round() as i32;
        let win_y = (snapshot.center.y - center as f64).round() as i32;
        if self.canvas.as_ref().is_none_or(|c| c.width != side) {
            self.canvas = Some(Canvas::new(side, side)?);
        }
        let c = self.canvas.as_mut().unwrap();
        c.clear(0);
        paint::draw(c, center, snapshot, settings);
        self.window
            .present(&c.pixels, side, side, win_x, win_y, 255)?;

        let was_shown = self.shown;
        let anchor = if cursor != 0 { cursor } else { -1 };
        let needs_restack = !was_shown || {
            use windows::Win32::{
                Foundation::HWND,
                UI::WindowsAndMessaging::{GetWindow, GW_HWNDPREV},
            };
            let prev = unsafe { GetWindow(HWND(self.window.hwnd as _), GW_HWNDPREV) }
                .unwrap_or_default()
                .0 as Handle;
            prev != if anchor == -1 { 0 } else { anchor }
        };
        if needs_restack {
            let flags = 1 | 2 | 0x10 | if was_shown { 0 } else { 0x40 };
            unsafe {
                platform::SetWindowPos(self.window.hwnd, anchor, 0, 0, 0, 0, flags);
            }
        }
        self.next = next;
        self.shown = true;
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gesture_clock_tracks_elapsed_time_on_fast_displays() {
        let settings = Settings::read(&serde_json::json!({}));
        for hz in [60, 120, 160, 240, 360, 500] {
            let mut gesture = Gesture::default();
            for i in 0..hz {
                let frame = gesture.update(i, 300, 1.0 / hz as f64, &settings);
                assert!(!frame.visible());
            }
            assert!((gesture.snapshot.time - 1.0).abs() < 1e-8, "{hz} Hz");
        }
    }

    #[test]
    fn deliberate_extended_circle_forms_across_radii_without_false_triggers() {
        let default_json = crate::settings::normalize_settings(&serde_json::json!({})).unwrap();
        let s = Settings::read(&default_json);

        // 1. Casual 1.9-turn circle must NOT trigger (prevents accidental 1-turn sparks).
        let mut g = Gesture::default();
        for i in 0..266 {
            let a = i as f64 * TAU / 140.0;
            let snap = g.update(
                (400.0 + a.cos() * 85.0).round() as i32,
                (300.0 + a.sin() * 85.0).round() as i32,
                1.0 / 120.0,
                &s,
            );
            assert!(
                !snap.visible(),
                "false trigger before 2.2 turns at step {i}"
            );
        }

        // 2. Small wrist jitter circles (r = 28 < 40) must NOT trigger even after 6 turns.
        let mut g = Gesture::default();
        for i in 0..720 {
            let a = i as f64 * TAU / 100.0;
            assert!(!g
                .update(
                    (400.0 + a.cos() * 28.0).round() as i32,
                    (300.0 + a.sin() * 28.0).round() as i32,
                    1.0 / 120.0,
                    &s,
                )
                .visible());
        }

        // 3. Flattened oval scrubbing (rx = 120, ry = 48) must NOT trigger.
        let mut g = Gesture::default();
        for i in 0..800 {
            let a = i as f64 * TAU / 130.0;
            assert!(!g
                .update(
                    (400.0 + a.cos() * 120.0).round() as i32,
                    (300.0 + a.sin() * 48.0).round() as i32,
                    1.0 / 120.0,
                    &s,
                )
                .visible());
        }

        // 4. Two separate 1.5-turn arcs separated by a 250ms pause must NOT concatenate.
        let mut g = Gesture::default();
        for i in 0..210 {
            let a = i as f64 * TAU / 140.0;
            assert!(!g
                .update(
                    (400.0 + a.cos() * 85.0).round() as i32,
                    (300.0 + a.sin() * 85.0).round() as i32,
                    1.0 / 120.0,
                    &s,
                )
                .visible());
        }
        for _ in 0..32 {
            assert!(!g.update(315, 300, 1.0 / 120.0, &s).visible());
        }
        for i in 0..210 {
            let a = (210 + i) as f64 * TAU / 140.0;
            assert!(!g
                .update(
                    (400.0 + a.cos() * 85.0).round() as i32,
                    (300.0 + a.sin() * 85.0).round() as i32,
                    1.0 / 120.0,
                    &s,
                )
                .visible());
        }

        // 5. Deliberate continuous circles (medium r=85 and large r=200) reliably form & reveal.
        for radius in [50.0, 85.0, 200.0] {
            let mut g = Gesture::default();
            let mut snap = Snapshot::default();
            for i in 0..900 {
                let a = i as f64 * TAU / 140.0;
                snap = g.update(
                    (500.0 + a.cos() * radius).round() as i32,
                    (400.0 + a.sin() * radius).round() as i32,
                    1.0 / 120.0,
                    &s,
                );
            }
            assert_eq!(snap.direction, 1, "radius={radius}");
            let expected_r = radius.clamp(s.min_render, s.max_render);
            assert!(
                (snap.radius - expected_r).abs() < 1.5,
                "radius={radius} actual={}",
                snap.radius
            );
            assert!(snap.ring >= 0.999, "radius={radius} ring={}", snap.ring);
            assert!(snap.reveal > 0.0, "radius={radius} reveal={}", snap.reveal);
        }
    }

    #[test]
    fn straight_motion_cannot_trigger_the_portal() {
        let s = Settings::read(&serde_json::json!({}));
        let mut g = Gesture::default();
        for i in 0..500 {
            assert!(!g.update(i * 2, 200, 1.0 / 120.0, &s).visible());
        }
    }

    #[test]
    fn circle_model_matches_original_source_trace() {
        let trace: Value = serde_json::from_str(include_str!(
            "../../assets/pointer/portal-model-reference.json"
        ))
        .unwrap();
        let settings = Settings::read_legacy_v7(&serde_json::json!({}));
        let mut model = Gesture::default();
        let mut checkpoint = 0;
        for frame in 0..700 {
            let angle = frame as f64 * TAU / 140.0;
            let snapshot = model.update(
                (400.0 + angle.cos() * 85.0).round() as i32,
                (300.0 + angle.sin() * 85.0).round() as i32,
                1.0 / 120.0,
                &settings,
            );
            if frame % 50 != 49 {
                continue;
            }
            let expected = &trace[checkpoint];
            checkpoint += 1;
            assert_eq!(frame, expected["frame"].as_u64().unwrap() as usize);
            assert_eq!(
                snapshot.direction,
                expected["direction"].as_i64().unwrap() as i32
            );
            for (name, value, tolerance) in [
                ("radius", snapshot.radius, 0.02),
                ("spark", snapshot.spark, 0.002),
                ("circle", snapshot.circle, 0.002),
                ("ring", snapshot.ring, 0.002),
                ("opacity", snapshot.opacity, 0.002),
                ("formation", snapshot.formation, 0.001),
                ("reveal", snapshot.reveal, 0.001),
            ] {
                let source = expected[name].as_f64().unwrap();
                assert!(
                    (value - source).abs() < tolerance,
                    "frame {frame} {name}: Rust {value}, source {source}"
                );
            }
        }
    }

    #[test]
    fn portal_rim_matches_the_original_and_the_center_is_clear() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/pointer");
        let states: Value =
            serde_json::from_slice(&std::fs::read(root.join("portal-reference.json")).unwrap())
                .unwrap();
        let settings = Settings::read(&serde_json::json!({}));
        for state in states.as_array().unwrap() {
            let p = Snapshot {
                center: Point::default(),
                radius: 85.0,
                spark: state["spark"].as_f64().unwrap(),
                circle: state["circle"].as_f64().unwrap(),
                ring: state["ring"].as_f64().unwrap(),
                opacity: state["opacity"].as_f64().unwrap(),
                direction: 1,
                arc_start: 0.0,
                current_angle: 2.0,
                time: state["time"].as_f64().unwrap(),
                formation: state["formation"].as_f64().unwrap(),
                reveal: state["reveal"].as_f64().unwrap(),
            };
            let hot = (85.0 + 78.0 * settings.motion.max(1.0)).ceil() as u32;
            let mut native = Canvas::new(hot * 2 + 1, hot * 2 + 1).unwrap();
            paint::draw(&mut native, hot as f32, p, &settings);
            let name = state["name"].as_str().unwrap();
            if let Some(dir) = std::env::var_os("INTERESTINGMOUSE_TRAIL_PREVIEW_DIR") {
                let path = std::path::PathBuf::from(dir);
                std::fs::create_dir_all(&path).unwrap();
                native
                    .save_png(&path.join(format!("portal-{name}.png")))
                    .unwrap();
            }
            let reference = image::open(root.join(format!("portal-{name}.png")))
                .unwrap()
                .to_rgba8();
            assert_eq!(
                (native.width, native.height),
                (reference.width(), reference.height())
            );
            let (mut error, mut count) = (0_u64, 0_u64);
            for (i, (a, b)) in reference
                .as_raw()
                .chunks_exact(4)
                .zip(native.pixels.chunks_exact(4))
                .enumerate()
            {
                let x = (i % native.width as usize) as f64 + 0.5 - hot as f64;
                let y = (i / native.width as usize) as f64 + 0.5 - hot as f64;
                let distance = x.hypot(y);
                if distance < p.radius * 0.50 {
                    assert_eq!(b[3], 0, "{name}: center must be transparent");
                }
                if a[3] == 0 && b[3] == 0 {
                    continue;
                }
                // Inside the legacy disc, blue pixels belonged to its gradient
                // and swirls. Expect transparency there, retaining warm sparks.
                let inside = distance < p.radius * 0.88;
                if inside {
                    assert!(b[0] <= b[2], "{name}: unexpected blue interior");
                }
                let alpha = if inside && a[2] > a[0] {
                    0
                } else {
                    a[3] as u32
                };
                let original = [
                    (a[2] as u32 * alpha / 255) as u8,
                    (a[1] as u32 * alpha / 255) as u8,
                    (a[0] as u32 * alpha / 255) as u8,
                    alpha as u8,
                ];
                for channel in 0..4 {
                    error += original[channel].abs_diff(b[channel]) as u64;
                }
                count += 4;
            }
            assert!(count > 0);
            let mean = error as f64 / count as f64;
            assert!(
                mean < 3.0,
                "{name} source reference mean channel error: {mean}"
            );
        }
    }

    #[test]
    #[ignore = "Explicit real-window whole-process CPU benchmark; run in release mode"]
    fn circle_portal_real_window_cpu_benchmark() {
        use std::time::Instant;
        extern "system" {
            fn GetCurrentProcess() -> isize;
            fn GetProcessTimes(
                process: isize,
                created: *mut u64,
                exited: *mut u64,
                kernel: *mut u64,
                user: *mut u64,
            ) -> i32;
        }
        fn proc_cpu_ms() -> f64 {
            let (mut c, mut e, mut k, mut u) = (0u64, 0u64, 0u64, 0u64);
            unsafe {
                GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u);
            }
            (k + u) as f64 / 10_000.0
        }
        fn pct(v: &mut [f64], p: usize) -> f64 {
            v.sort_by(f64::total_cmp);
            if v.is_empty() {
                0.0
            } else {
                v[(v.len() * p / 100).min(v.len() - 1)]
            }
        }

        assert!(!cfg!(debug_assertions), "must run with --release");
        let full_cfg = crate::settings::normalize_settings(&serde_json::json!({})).unwrap();
        let mut overlay = PortalOverlay::new().unwrap();

        // 1. Idle stationary @ 120Hz
        let cpu0 = proc_cpu_ms();
        let t0 = Instant::now();
        for _ in 0..2400 {
            overlay.update(500, 500, 1.0 / 120.0, 1, &full_cfg, 0).unwrap();
        }
        let idle_wall_us = t0.elapsed().as_secs_f64() * 1e6 / 2400.0;
        let idle_cpu_us = (proc_cpu_ms() - cpu0) * 1000.0 / 2400.0;
        println!(
            "Idle stationary @120Hz: wall={idle_wall_us:.2} us/tick, proc_cpu={idle_cpu_us:.2} us/tick"
        );
        assert_eq!(overlay.window.dimensions(), (0, 0));

        // 2. Non-circle smooth movement @ 120Hz
        overlay.reset(100, 100);
        let mut non_circle_us = Vec::new();
        let cpu0 = proc_cpu_ms();
        for i in 0..2400 {
            let t = i as f64 * 0.06;
            let x = (200.0 + (i % 480) as f64 * 3.8).round() as i32;
            let y = (400.0 + (t.sin() * 90.0)).round() as i32;
            let s0 = Instant::now();
            overlay.update(x, y, 1.0 / 120.0, 1, &full_cfg, 0).unwrap();
            non_circle_us.push(s0.elapsed().as_secs_f64() * 1e6);
        }
        let move_cpu_us = (proc_cpu_ms() - cpu0) * 1000.0 / 2400.0;
        println!(
            "Non-circle smooth movement @120Hz: p50={:.2} us, p95={:.2} us, max={:.2} us, proc_cpu={:.2} us/tick ({:.2} ms/sec)",
            pct(&mut non_circle_us.clone(), 50),
            pct(&mut non_circle_us.clone(), 95),
            pct(&mut non_circle_us, 100),
            move_cpu_us,
            move_cpu_us * 120.0 / 1000.0
        );
        assert_eq!(overlay.window.dimensions(), (0, 0));

        // 3. Real LayeredWindow formed rendering (r=85 and r=160)
        for (label, target_r) in [("r=85", 85.0), ("r=160", 160.0)] {
            overlay.reset(600, 500);
            let s = Settings::read(&full_cfg);
            let mut step = 0usize;
            while overlay.model.snapshot.reveal < s.fade_in {
                let a = step as f64 * TAU / 140.0;
                let x = (600.0 + a.cos() * target_r).round() as i32;
                let y = (500.0 + a.sin() * target_r).round() as i32;
                overlay.update(x, y, 1.0 / 120.0, 1, &full_cfg, 0).unwrap();
                platform::pump_messages();
                step += 1;
            }
            let mut render_frames = 0usize;
            let mut frame_wall_ms = Vec::new();
            let cpu0 = proc_cpu_ms();
            let wall0 = Instant::now();
            for k in 0..360 {
                let a = (step + k) as f64 * TAU / 140.0;
                let x = (600.0 + a.cos() * target_r).round() as i32;
                let y = (500.0 + a.sin() * target_r).round() as i32;
                let before_next = overlay.next;
                let f0 = Instant::now();
                overlay.update(x, y, 1.0 / 120.0, 1, &full_cfg, 0).unwrap();
                platform::pump_messages();
                let elapsed_ms = f0.elapsed().as_secs_f64() * 1000.0;
                if overlay.next != before_next {
                    render_frames += 1;
                    frame_wall_ms.push(elapsed_ms);
                }
            }
            let cpu_total = proc_cpu_ms() - cpu0;
            let wall_total = wall0.elapsed().as_secs_f64() * 1000.0;
            let (w, h) = overlay.window.dimensions();
            println!(
                "Real Window Formed [{label}] dim={w}x{h} frames={render_frames}: proc_cpu={:.3} ms/frame ({:.1} ms/sec @60Hz), wall p50={:.3} ms, p95={:.3} ms, max={:.3} ms (total_cpu={cpu_total:.2}ms, total_wall={wall_total:.2}ms)",
                cpu_total / render_frames as f64,
                (cpu_total / render_frames as f64) * 60.0,
                pct(&mut frame_wall_ms.clone(), 50),
                pct(&mut frame_wall_ms.clone(), 95),
                pct(&mut frame_wall_ms, 100),
            );
        }

        // 4. Expanding radius (60 -> 155)
        overlay.reset(600, 500);
        let mut render_frames = 0usize;
        let mut frame_wall_ms = Vec::new();
        let cpu0 = proc_cpu_ms();
        for step in 0..640 {
            let a = step as f64 * TAU / 110.0;
            let r = 60.0 + (step as f64 / 640.0) * 95.0;
            let x = (600.0 + a.cos() * r).round() as i32;
            let y = (500.0 + a.sin() * r).round() as i32;
            let before_next = overlay.next;
            let f0 = Instant::now();
            overlay.update(x, y, 1.0 / 120.0, 1, &full_cfg, 0).unwrap();
            platform::pump_messages();
            let elapsed_ms = f0.elapsed().as_secs_f64() * 1000.0;
            if overlay.shown && overlay.next != before_next {
                render_frames += 1;
                frame_wall_ms.push(elapsed_ms);
            }
        }
        let cpu_total = proc_cpu_ms() - cpu0;
        println!(
            "Real Window Expanding Radius (60->155) frames={render_frames}: proc_cpu={:.3} ms/frame, wall p50={:.3} ms, p95={:.3} ms, max={:.3} ms",
            cpu_total / render_frames.max(1) as f64,
            pct(&mut frame_wall_ms.clone(), 50),
            pct(&mut frame_wall_ms.clone(), 95),
            pct(&mut frame_wall_ms, 100),
        );
        overlay.reset(0, 0);
        assert_eq!(overlay.window.dimensions(), (0, 0));
    }
}
