//! Mouse motion and the lifetime of the ink left on the virtual desktop.
pub(crate) mod paint;
pub(crate) mod path;
mod preview;
#[cfg(test)]
mod tests;

use crate::platform::{FrameDamage, LayeredWindow, Rect};
#[cfg(test)]
use crate::platform::Canvas;
use path::{Builder, Piece};
pub(crate) use preview::write_previews;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

pub(crate) use crate::settings::trail_schema::{
    TrailLineColor, TrailStyle, DEFAULT_ENABLED, ENABLED_KEY, LINE_COLOR_KEY, STYLE_KEY,
};
const PAUSE: Duration = Duration::from_millis(56);
const RETRACT_TIME: Duration = Duration::from_millis(320);
const LONG_SAMPLE_GAP: Duration = Duration::from_millis(250);
const MAX_PIECES: usize = 960;
const MAX_SPAN: i32 = 2400;
// Maximum flight plus the ember halo, in logical pixels.
const SPARK_PAD: f32 = 48.0;

impl TrailStyle {

    fn moving_history(self) -> Duration {
        Duration::from_millis(match self {
            Self::Line => 520,
            Self::Circuit | Self::Sparks => 790,
        })
    }

    /// Arc length of one motif at 96 DPI; lines have none.
    fn motif_spacing(self) -> Option<f32> {
        match self {
            Self::Line => None,
            Self::Circuit => Some(30.0),
            Self::Sparks => Some(24.0),
        }
    }
}

type Point = (f32, f32);

fn distance(a: Point, b: Point) -> f32 {
    (b.0 - a.0).hypot(b.1 - a.1)
}

fn lerp(a: Point, b: Point, t: f32) -> Point {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

/// Smoothstep: the cut sets off gently and settles into the pointer.
fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[derive(Clone, Copy)]
pub(crate) struct Sample {
    point: Point,
    at: Duration,
    monitor: isize,
    scale: f32,
}

impl Sample {
    pub(crate) fn desktop(point: (i32, i32), dpi: u32, monitor: isize, at: Duration) -> Self {
        Self {
            point: (point.0 as f32, point.1 as f32),
            at,
            monitor,
            scale: (dpi as f32 / 96.0).clamp(1.0, 3.0),
        }
    }
}

struct Retraction {
    length: f32,
    distance: f32,
}

pub(crate) struct Stroke {
    builder: Option<Builder>,
    pub(crate) pieces: VecDeque<Piece>,
    provisional: usize,
    last_motion: Duration,
    pub(crate) cut: Option<f32>,
    retraction: Option<Retraction>,
}

impl Stroke {
    fn new(style: TrailStyle, from: Point, at: Duration, scale: f32) -> Self {
        Self {
            builder: Some(Builder::new(style, from, at, scale)),
            pieces: VecDeque::new(),
            provisional: 0,
            last_motion: at,
            cut: None,
            retraction: None,
        }
    }

    fn add_motion(&mut self, to: Point, at: Duration, sequence: &mut u32) {
        let from_at = self.last_motion;
        self.pieces.truncate(self.pieces.len() - self.provisional);
        let builder = self.builder.as_mut().unwrap();
        builder.extend(to, from_at, at, sequence, &mut self.pieces);
        let stable = self.pieces.len();
        builder.tip(at, &mut self.pieces);
        self.provisional = self.pieces.len() - stable;
        self.last_motion = at;
    }

    fn discard_front(&mut self) {
        if self.pieces.len() <= self.provisional {
            self.provisional = self.provisional.saturating_sub(1);
        }
        self.pieces.pop_front();
        self.cut = Some(0.0);
    }

    fn retraction_starts_at(&self) -> Duration {
        self.last_motion + PAUSE
    }

    fn retract(&mut self, now: Duration) -> bool {
        let elapsed = now.saturating_sub(self.retraction_starts_at());
        if elapsed.is_zero() {
            return false;
        }
        self.builder = None;
        self.provisional = 0;
        if elapsed >= RETRACT_TIME {
            self.pieces.clear();
            return true;
        }
        let cut = self.retraction.get_or_insert_with(|| Retraction {
            length: self.pieces.iter().map(Piece::length).sum::<f32>()
                - self.cut.unwrap_or_default(),
            distance: 0.0,
        });
        let position = cut.length * ease(elapsed.as_secs_f32() / RETRACT_TIME.as_secs_f32());
        let mut remove = position - cut.distance;
        if remove <= 0.0 {
            return false;
        }
        cut.distance = position;
        while let Some(piece) = self.pieces.front() {
            let offset = self.cut.unwrap_or_default();
            let remaining = piece.length() - offset;
            if remove < remaining {
                self.cut = Some(offset + remove);
                break;
            }
            remove -= remaining;
            self.discard_front();
        }
        true
    }
}

#[derive(Clone, Copy)]
pub(crate) struct TrailFrame {
    pub(crate) bounds: Rect,
    revision: u64,
    next_transition: Duration,
    pub(crate) retracting: bool,
}

#[derive(Default)]
pub(crate) struct Trail {
    style: Option<TrailStyle>,
    previous: Option<Sample>,
    last_sample_at: Option<Duration>,
    pub(crate) strokes: VecDeque<Stroke>,
    bounds: Option<Rect>,
    sequence: u32,
    revision: u64,
}

impl Trail {
    pub(crate) fn reset(&mut self) {
        self.style = None;
        self.previous = None;
        self.last_sample_at = None;
        self.strokes.clear();
        self.bounds = None;
        self.revision = self.revision.wrapping_add(1);
    }

    pub(crate) fn update(&mut self, style: TrailStyle, sample: Sample, visible: bool) -> Option<TrailFrame> {
        self.update_batch(style, &[sample], visible)
    }

    pub(crate) fn update_batch(
        &mut self,
        style: TrailStyle,
        samples: &[Sample],
        visible: bool,
    ) -> Option<TrailFrame> {
        let last_sample = *samples.last()?;
        if self.style != Some(style) {
            self.reset();
            self.style = Some(style);
        }
        let mut changed = false;
        if visible {
            for &sample in samples {
                let sample_gap = self
                    .last_sample_at
                    .replace(sample.at)
                    .map_or(Duration::ZERO, |last| sample.at.saturating_sub(last));
                for stroke in &mut self.strokes {
                    changed |= stroke.retract(sample.at);
                }
                self.strokes.retain(|stroke| !stroke.pieces.is_empty());
                changed |= self.record_motion(style, sample, sample_gap);
            }
        } else {
            self.last_sample_at = Some(last_sample.at);
            for stroke in &mut self.strokes {
                changed |= stroke.retract(last_sample.at);
            }
            self.strokes.retain(|stroke| !stroke.pieces.is_empty());
            if self.previous.take().is_some() {
                self.finish_stroke();
            }
        }
        if changed {
            self.bound_visible_ink(style);
            self.revision = self.revision.wrapping_add(1);
        }
        let bounds = self.bounds?;
        let mut next_transition = Duration::MAX;
        let mut retracting = false;
        for stroke in &self.strokes {
            let starts = stroke.retraction_starts_at();
            if last_sample.at < starts {
                next_transition = next_transition.min(starts);
            } else {
                retracting = true;
                next_transition = next_transition.min(starts + RETRACT_TIME);
            }
        }
        Some(TrailFrame {
            bounds,
            revision: self.revision,
            next_transition,
            retracting,
        })
    }

    fn finish_stroke(&mut self) {
        if let Some(stroke) = self.strokes.back_mut() {
            stroke.builder = None;
            stroke.provisional = 0;
        }
    }

    fn record_motion(&mut self, style: TrailStyle, sample: Sample, sample_gap: Duration) -> bool {
        let Some(previous) = self.previous.replace(sample) else {
            return false;
        };
        let length = distance(previous.point, sample.point);
        let scale = previous.scale.max(sample.scale);
        let jumped = length > 240.0 * scale
            || ((previous.monitor != sample.monitor || sample_gap >= LONG_SAMPLE_GAP)
                && length > 48.0 * scale);
        if jumped || previous.scale != sample.scale {
            self.finish_stroke();
        }
        if jumped || length == 0.0 {
            return false;
        }
        if self
            .strokes
            .back()
            .is_none_or(|stroke| stroke.builder.is_none())
        {
            self.strokes
                .push_back(Stroke::new(style, previous.point, previous.at, sample.scale));
        }
        let stroke = self.strokes.back_mut().unwrap();
        stroke.add_motion(sample.point, sample.at, &mut self.sequence);
        let history = style.moving_history();
        if sample.at >= history {
            let cutoff = sample.at - history;
            while stroke
                .pieces
                .front()
                .is_some_and(|piece| piece.end_at <= cutoff)
            {
                stroke.discard_front();
            }
            if let Some(front) = stroke.pieces.front() {
                if cutoff > front.born {
                    let span = front.end_at.saturating_sub(front.born).as_secs_f32();
                    if span > 1e-6 {
                        let ratio = ((cutoff - front.born).as_secs_f32() / span).clamp(0.0, 1.0);
                        let target_cut = ratio * front.length();
                        stroke.cut = Some(stroke.cut.unwrap_or(0.0).max(target_cut));
                    }
                }
            }
        }
        true
    }

    fn bound_visible_ink(&mut self, style: TrailStyle) {
        let mut bounds = None;
        let mut count = 0;
        'newest: for stroke in self.strokes.iter().rev() {
            for piece in stroke.pieces.iter().rev() {
                let rect = piece.bounds(style);
                let union = bounds.map_or(rect, |previous: Rect| Rect {
                    left: previous.left.min(rect.left),
                    top: previous.top.min(rect.top),
                    right: previous.right.max(rect.right),
                    bottom: previous.bottom.max(rect.bottom),
                });
                if count == MAX_PIECES
                    || union.right - union.left > MAX_SPAN
                    || union.bottom - union.top > MAX_SPAN
                {
                    break 'newest;
                }
                bounds = Some(union);
                count += 1;
            }
        }
        let mut remove = self
            .strokes
            .iter()
            .map(|stroke| stroke.pieces.len())
            .sum::<usize>()
            - count;
        while remove != 0 {
            let oldest = self.strokes.front_mut().unwrap();
            if remove >= oldest.pieces.len() {
                remove -= oldest.pieces.len();
                self.strokes.pop_front();
            } else {
                for _ in 0..remove {
                    oldest.discard_front();
                }
                break;
            }
        }
        self.bounds = bounds;
    }
}

#[derive(Default)]
pub(super) struct TrailOverlay {
    portal: Option<super::portal::PortalOverlay>,
    trail: Trail,
    window: Option<LayeredWindow>,
    surface: Option<Rect>,
    previous_dirty: Option<Rect>,
    painter: paint::Painter,
    drawn_revision: Option<u64>,
    coalesce_input: bool,
    failed: bool,
}

impl TrailOverlay {
    pub(super) fn portal_visible(&self) -> bool {
        self.portal.as_ref().is_some_and(|p| p.is_visible())
    }

    pub(super) fn update_portal(
        &mut self,
        style: Option<TrailStyle>,
        point: (i32, i32),
        dt: f64,
        revision: u64,
        settings: &serde_json::Value,
        cursor: crate::platform::Handle,
    ) -> Result<(), String> {
        if style != Some(TrailStyle::Sparks) {
            // Discard partial turns too. A later activation starts a fresh gesture.
            self.portal = None;
            return Ok(());
        }
        let portal = match &mut self.portal {
            Some(active) => active,
            None => self.portal.insert(super::portal::PortalOverlay::new()?),
        };
        portal.update(point.0, point.1, dt, revision, settings, cursor)
    }

    pub(super) fn reset(&mut self) {
        self.portal = None;
        self.trail.reset();
        self.hide();
    }

    fn hide(&mut self) {
        if let Some(window) = &mut self.window {
            window.hide();
            window.release_bitmap();
        }
        self.surface = None;
        self.previous_dirty = None;
        self.drawn_revision = None;
        self.coalesce_input = false;
    }

    pub(super) fn wake_on_input(&self) -> bool {
        !self.coalesce_input
    }

    #[cfg(test)]
    pub(super) fn update(
        &mut self,
        style: Option<TrailStyle>,
        visible: bool,
        sample: Sample,
        frame: Instant,
        period: Duration,
    ) -> Option<Instant> {
        self.update_batch(
            style,
            TrailLineColor::Default,
            visible,
            &[sample],
            frame,
            period,
        )
    }

    pub(super) fn update_batch(
        &mut self,
        style: Option<TrailStyle>,
        line_color: TrailLineColor,
        visible: bool,
        samples: &[Sample],
        frame: Instant,
        period: Duration,
    ) -> Option<Instant> {
        let Some(style) = style else {
            self.reset();
            return None;
        };
        let color_changed = self.painter.set_line_color(line_color);
        if color_changed && style == TrailStyle::Line {
            self.drawn_revision = None;
        }
        let last_sample = *samples.last()?;
        let Some(presentation) = self.trail.update_batch(style, samples, visible) else {
            self.hide();
            return None;
        };
        if self.drawn_revision != Some(presentation.revision) {
            if let Err(error) = self.present(style, presentation) {
                self.reset();
                if !self.failed {
                    crate::diagnostics::line(&format!("mouse-trail: {error}"));
                }
                self.failed = true;
                return None;
            }
            self.failed = false;
        }
        self.coalesce_input = presentation.retracting;
        let transition = frame + presentation.next_transition.saturating_sub(last_sample.at);
        let paced = if presentation.retracting {
            frame + period
        } else {
            transition
        };
        Some(transition.min(paced))
    }

    /// Picks a stationary window rectangle so DWM never shifts the window origin
    /// mid-swipe while historical ink stays pinned on the desktop.
    fn choose_surface(current: Option<Rect>, bounds: Rect) -> Option<Rect> {
        const GRID: i32 = 512;
        const MAX_DESKTOP_DIM: i32 = 8192;

        if bounds.is_empty() {
            return None;
        }
        let vscreen = crate::platform::virtual_screen();
        let target = if !vscreen.is_empty() && bounds.intersects(vscreen) {
            let visible = bounds.intersect(vscreen);
            if visible.is_empty() {
                return None;
            }
            if let Some(existing) = current.filter(|s| s.contains_rect(visible)) {
                return Some(existing);
            }
            let center = (
                visible.left + (visible.right - visible.left) / 2,
                visible.top + (visible.bottom - visible.top) / 2,
            );
            let mon = crate::platform::monitor_bounds(center);
            if mon.contains_rect(visible) {
                return Some(mon);
            }
            if vscreen.width() <= MAX_DESKTOP_DIM && vscreen.height() <= MAX_DESKTOP_DIM {
                return Some(vscreen);
            }
            visible
        } else {
            // Offscreen synthetic coordinates (used by unit tests).
            if let Some(existing) = current.filter(|s| s.contains_rect(bounds)) {
                return Some(existing);
            }
            bounds
        };
        Some(Rect {
            left: target.left.div_euclid(GRID) * GRID,
            top: target.top.div_euclid(GRID) * GRID,
            right: (target.right + GRID - 1).div_euclid(GRID) * GRID,
            bottom: (target.bottom + GRID - 1).div_euclid(GRID) * GRID,
        })
    }

    fn present(&mut self, style: TrailStyle, frame: TrailFrame) -> Result<(), String> {
        let Some(surface) = Self::choose_surface(self.surface, frame.bounds) else {
            self.hide();
            return Ok(());
        };
        let surface_changed = self.surface != Some(surface);
        if surface_changed {
            self.surface = Some(surface);
        }
        let width = surface.width().max(1) as u32;
        let height = surface.height().max(1) as u32;
        let local_bounds = Rect {
            left: (frame.bounds.left - surface.left).clamp(0, width as i32),
            top: (frame.bounds.top - surface.top).clamp(0, height as i32),
            right: (frame.bounds.right - surface.left).clamp(0, width as i32),
            bottom: (frame.bounds.bottom - surface.top).clamp(0, height as i32),
        };
        if self.window.is_none() {
            self.window = Some(LayeredWindow::new("InterestingMouse.Rust.Trail", true)?);
        }
        let previous_dirty = if surface_changed {
            None
        } else {
            self.previous_dirty
        };
        let painter = &mut self.painter;
        let trail = &self.trail;
        self.window.as_mut().unwrap().paint_retained(
            width,
            height,
            surface.left,
            surface.top,
            255,
            |pixels, recreated| {
                let full_clear = recreated || surface_changed;
                let clear_rect = if recreated {
                    None
                } else if surface_changed {
                    Some(Rect {
                        left: 0,
                        top: 0,
                        right: width as i32,
                        bottom: height as i32,
                    })
                } else {
                    previous_dirty
                };
                painter.draw_into(
                    pixels,
                    width,
                    height,
                    clear_rect,
                    (surface.left, surface.top),
                    trail,
                    style,
                )?;
                let damage = if full_clear {
                    FrameDamage::Full
                } else {
                    let dirty = previous_dirty.map_or(local_bounds, |prev| prev.union(local_bounds));
                    if dirty.is_empty() {
                        FrameDamage::Unchanged
                    } else {
                        FrameDamage::Partial(dirty)
                    }
                };
                Ok(damage)
            },
        )?;
        self.previous_dirty = Some(local_bounds);
        self.drawn_revision = Some(frame.revision);
        Ok(())
    }
}
