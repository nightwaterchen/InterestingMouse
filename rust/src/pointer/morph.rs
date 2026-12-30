//! CursorMorphModel and its 24 ms resize-exit gate, directly from 0.99.28.
use super::{
    axis_angle,
    models::{angle_delta, morph_duration, smooth},
    CursorKind,
};
use std::f64::consts::{PI, TAU};
fn normalise(k: CursorKind) -> CursorKind {
    if k == CursorKind::None || k.is_wheel() {
        CursorKind::Normal
    } else {
        k
    }
}
fn same_axis(a: CursorKind, b: CursorKind) -> bool {
    ((9..=12).contains(&(a as u8)) && (9..=12).contains(&(b as u8)))
        || ((13..=14).contains(&(a as u8)) && (13..=14).contains(&(b as u8)))
}
pub(super) struct Gate {
    confirmed: CursorKind,
    candidate: CursorKind,
    seconds: f64,
}
impl Default for Gate {
    fn default() -> Self {
        Self {
            confirmed: CursorKind::Normal,
            candidate: CursorKind::Normal,
            seconds: 0.,
        }
    }
}
impl Gate {
    pub fn resolve(&mut self, kind: CursorKind, dt: f64, animations: bool) -> CursorKind {
        let kind = normalise(kind);
        if !animations {
            self.confirmed = kind;
            self.candidate = kind;
            self.seconds = 0.;
            return kind;
        }
        if kind == self.confirmed {
            self.candidate = kind;
            self.seconds = 0.
        } else if !(9..=12).contains(&(self.confirmed as u8)) || kind != CursorKind::Normal {
            self.confirmed = kind;
            self.candidate = kind;
            self.seconds = 0.
        } else if self.candidate != kind {
            self.candidate = kind;
            self.seconds = 0.
        } else {
            self.seconds += dt.clamp(0., 0.05);
            if self.seconds + 0.000001 >= 0.024 {
                self.confirmed = kind;
                self.candidate = kind;
                self.seconds = 0.;
            }
        }
        self.confirmed
    }
}
pub(super) struct Morph {
    pub progress: f64,
    pub arrow: f64,
    exit_angle: f64,
    exit_progress: f64,
    pub axis: f64,
    axis_from: f64,
    axis_target: f64,
    axis_progress: f64,
    pub loading: f64,
    pub direct: f64,
    duration: f64,
    pub shape: CursorKind,
    target: CursorKind,
    returning: bool,
    entered: bool,
}
impl Default for Morph {
    fn default() -> Self {
        Self {
            progress: 0.,
            arrow: 0.,
            exit_angle: 0.,
            exit_progress: 0.,
            axis: 0.,
            axis_from: 0.,
            axis_target: 0.,
            axis_progress: 1.,
            loading: 0.,
            direct: 1.,
            duration: 0.22,
            shape: CursorKind::Normal,
            target: CursorKind::Normal,
            returning: false,
            entered: false,
        }
    }
}
impl Morph {
    pub fn appearance(&mut self, seconds: f64) {
        self.duration = seconds.max(0.02);
        self.direct = 0.;
    }
    pub fn should_direct(&self, kind: CursorKind) -> bool {
        let k = normalise(kind);
        if k == CursorKind::Normal || k == self.shape {
            return false;
        }
        if self.shape == CursorKind::Normal {
            return k.is_grab();
        }
        !same_axis(self.shape, k)
            && !(self.shape.is_loading() && k.is_loading())
            && !(self.shape.is_grab() && k.is_grab())
            && !(self.shape.is_link() && k.is_link())
    }
    fn immediate(&mut self, k: CursorKind, angle: f64) {
        if k.is_loading() && !self.shape.is_loading() {
            self.loading = 0.
        }
        self.shape = k;
        self.target = k;
        self.progress = if k == CursorKind::Normal { 0. } else { 1. };
        self.arrow = angle;
        self.exit_angle = angle;
        self.exit_progress = self.progress;
        self.returning = false;
        self.entered = false;
        self.direct = 1.;
        self.duration = 0.22;
        self.axis = if k.is_axis() { axis_angle(k) } else { 0. };
        self.axis_from = self.axis;
        self.axis_target = self.axis;
        self.axis_progress = 1.;
    }
    fn axis_tick(&mut self, dt: f64) {
        if self.axis_progress >= 1. {
            return;
        }
        self.axis_progress = (self.axis_progress + dt / 0.11).min(1.);
        let mut delta = self.axis_target - self.axis_from;
        while delta <= -PI / 2. {
            delta += PI
        }
        while delta > PI / 2. {
            delta -= PI
        }
        self.axis = self.axis_from + delta * smooth(self.axis_progress);
    }
    pub fn update(&mut self, kind: CursorKind, angle: f64, seconds: f64, animations: bool) {
        let k = normalise(kind);
        if !animations {
            self.immediate(k, angle);
            return;
        }
        let dt = seconds.clamp(0., 0.05);
        if self.direct < 1. {
            self.direct = (self.direct + dt / self.duration.max(0.0001)).min(1.)
        }
        let duration = if self.entered && k == self.shape && self.progress < 0.9999 {
            morph_duration(CursorKind::Normal, k)
        } else {
            morph_duration(self.shape, k)
        };
        let step = dt / duration;
        if self.shape.is_loading() && k.is_loading() && self.progress >= 0.72 {
            self.loading = (self.loading + dt * TAU / 1.36).rem_euclid(TAU)
        }
        if same_axis(self.shape, k) {
            if self.target != k {
                self.axis_from = self.axis;
                self.axis_target = axis_angle(k);
                self.axis_progress = 0.
            }
            self.shape = k;
            self.target = k;
            self.returning = false;
            self.progress = (self.progress + step).min(1.);
            self.axis_tick(dt);
            return;
        }
        if self.shape.is_loading() && k.is_loading()
            || self.shape.is_grab() && k.is_grab()
            || self.shape.is_link() && k.is_link()
        {
            self.shape = k;
            self.target = k;
            self.returning = false;
            self.progress = (self.progress + step).min(1.);
            self.axis_tick(dt);
            return;
        }
        if k == self.shape {
            self.target = k;
            self.returning = false;
            if k == CursorKind::Normal {
                self.progress = 0.;
                self.arrow = angle
            } else {
                self.progress = (self.progress + step).min(1.)
            }
            self.axis_tick(dt);
            return;
        }
        if !(self.shape == CursorKind::Normal && k.is_grab())
            && (self.shape == CursorKind::Normal || self.progress <= 0.0001)
        {
            self.shape = k;
            self.target = k;
            self.progress = 0.;
            self.arrow = angle;
            self.exit_angle = angle;
            self.exit_progress = 0.;
            self.returning = false;
            self.entered = true;
            if k.is_loading() {
                self.loading = 0.
            }
            if k.is_axis() {
                self.axis = axis_angle(k);
                self.axis_from = self.axis;
                self.axis_target = self.axis;
                self.axis_progress = 1.
            }
            if k != CursorKind::Normal {
                self.progress = (self.progress + step).min(1.)
            }
            self.axis_tick(dt);
            return;
        }
        if k == CursorKind::Normal {
            if !self.returning || self.target != CursorKind::Normal {
                if self.progress >= 0.96 {
                    self.arrow = angle
                }
                self.exit_angle = self.arrow;
                self.exit_progress = self.progress.max(0.0001)
            }
            self.target = k;
            self.returning = true;
            self.progress = (self.progress - step).max(0.);
            let reverse = 1. - (self.progress / self.exit_progress).clamp(0., 1.);
            self.arrow = self.exit_angle + angle_delta(self.exit_angle, angle) * smooth(reverse);
            if self.progress <= 0.0001 {
                self.shape = k;
                self.target = k;
                self.progress = 0.;
                self.arrow = angle;
                self.returning = false
            }
            self.axis_tick(dt);
            return;
        }
        let previous = self.shape;
        self.duration = morph_duration(previous, k);
        self.direct = 0.;
        if k.is_loading() && !previous.is_loading() {
            self.loading = 0.
        }
        self.shape = k;
        self.target = k;
        self.progress = 1.;
        self.arrow = angle;
        self.exit_angle = angle;
        self.exit_progress = 1.;
        self.returning = false;
        self.entered = false;
        self.axis = if k.is_axis() { axis_angle(k) } else { 0. };
        self.axis_from = self.axis;
        self.axis_target = self.axis;
        self.axis_progress = 1.;
        self.axis_tick(dt);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transitions_match_original_interrupted_morph_axis_gate_and_loading_trace() {
        let data: serde_json::Value =
            serde_json::from_str(include_str!("../../assets/pointer/morph-reference.json"))
                .unwrap();
        let mut model = Morph::default();
        let mut gate = Gate::default();
        for (i, row) in data.as_array().unwrap().iter().enumerate() {
            let kind = CursorKind::from_index(row["kind"].as_u64().unwrap() as usize).unwrap();
            let dt = row["dt"].as_f64().unwrap();
            let animations = row["animations"].as_bool().unwrap();
            let target = gate.resolve(kind, dt, animations);
            assert_eq!(
                target as u64,
                row["target"].as_u64().unwrap(),
                "gate frame{i}"
            );
            assert_eq!(
                model.should_direct(target),
                row["shouldDirect"].as_bool().unwrap(),
                "direct decision frame{i}"
            );
            model.update(target, row["angle"].as_f64().unwrap(), dt, animations);
            assert_eq!(
                model.shape as u64,
                row["shape"].as_u64().unwrap(),
                "shape frame{i}"
            );
            for (name, value) in [
                ("progress", model.progress),
                ("arrow", model.arrow),
                ("axis", model.axis),
                ("loading", model.loading),
                ("direct", model.direct),
            ] {
                let expected = row[name].as_f64().unwrap();
                assert!(
                    (value - expected).abs() < 0.000001,
                    "frame {i} {name}: {value} != {expected}"
                );
            }
        }
    }
}
