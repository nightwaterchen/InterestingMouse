use super::CursorKind;
use std::f64::consts::{PI, TAU};
pub fn smooth(v: f64) -> f64 {
    let t = v.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
pub fn move_towards(current: f64, target: f64, delta: f64) -> f64 {
    if (target - current).abs() <= delta {
        target
    } else {
        current + (target - current).signum() * delta
    }
}
pub fn angle_delta(from: f64, to: f64) -> f64 {
    let mut d = (to - from) % TAU;
    if d <= -PI {
        d += TAU
    }
    if d > PI {
        d -= TAU
    }
    d
}
pub fn morph_duration(a: CursorKind, b: CursorKind) -> f64 {
    let d = if a.is_axis() || b.is_axis() {
        0.32
    } else if a.is_loading() || b.is_loading() {
        0.24
    } else if a.is_grab() || b.is_grab() {
        0.18
    } else {
        let k = if matches!(
            b,
            CursorKind::Cross
                | CursorKind::Help
                | CursorKind::No
                | CursorKind::UpArrow
                | CursorKind::Handwriting
                | CursorKind::LocationSelect
                | CursorKind::PersonSelect
                | CursorKind::Magnifier
        ) {
            b
        } else {
            a
        };
        match k {
            CursorKind::Cross => 0.23,
            CursorKind::Help => 0.27,
            CursorKind::No => 0.18,
            CursorKind::UpArrow => 0.22,
            CursorKind::Handwriting | CursorKind::Magnifier => 0.26,
            CursorKind::LocationSelect | CursorKind::PersonSelect => 0.30,
            _ => {
                if a.is_link() || b.is_link() {
                    0.17
                } else {
                    0.22
                }
            }
        }
    };
    if a == CursorKind::Normal || b == CursorKind::Normal {
        d * 0.78
    } else {
        d
    }
}

/// Direct translation of MotionModel: direction survives subpixel sampling gaps,
/// drag latches until release, and an underdamped angular spring supplies rebound.
pub struct MotionModel {
    last: Option<(i32, i32)>,
    velocity: (f64, f64),
    stationary: f64,
    dragging: bool,
    moving: bool,
    pub angle: f64,
    angular_velocity: f64,
}
impl Default for MotionModel {
    fn default() -> Self {
        Self {
            last: None,
            velocity: (0.0, 0.0),
            stationary: 0.0,
            dragging: false,
            moving: false,
            angle: -3.0 * PI / 4.0,
            angular_velocity: 0.0,
        }
    }
}
impl MotionModel {
    pub fn reset_position(&mut self, x: i32, y: i32) {
        self.last = Some((x, y));
        self.velocity = (0.0, 0.0);
        self.stationary = 0.0;
        self.dragging = false;
        self.moving = false;
        self.angular_velocity = 0.0;
    }
    pub fn update(&mut self, x: i32, y: i32, down: bool, seconds: f64, return_to_rest: bool) {
        let dt = seconds.clamp(0.001, 0.05);
        let old = self.last.replace((x, y)).unwrap_or((x, y));
        let dx = (x - old.0) as f64;
        let dy = (y - old.1) as f64;
        if !down {
            self.dragging = false
        } else if dx != 0.0 || dy != 0.0 {
            self.dragging = true
        }
        if dx != 0.0 || dy != 0.0 {
            let blend = 1.0 - (-dt / 0.035).exp();
            self.velocity.0 += (dx / dt - self.velocity.0) * blend;
            self.velocity.1 += (dy / dt - self.velocity.1) * blend;
            self.stationary = 0.0;
            self.moving = true;
        } else if self.moving {
            self.stationary += dt;
            if self.stationary >= 0.30 {
                self.stationary = 0.30;
                self.velocity = (0.0, 0.0);
                self.moving = false
            }
        }
        let target = if self.moving {
            self.velocity.1.atan2(self.velocity.0) + if self.dragging { PI } else { 0.0 }
        } else if return_to_rest {
            -3.0 * PI / 4.0
        } else {
            self.angle
        };
        let (stiffness, damping) = if self.moving {
            (230.0, 24.0)
        } else {
            (165.0, 15.5)
        };
        self.angular_velocity +=
            (stiffness * angle_delta(self.angle, target) - damping * self.angular_velocity) * dt;
        self.angle = angle_delta(0.0, self.angle + self.angular_velocity * dt);
    }
}
#[derive(Default)]
pub struct ReturnMotionGate {
    returning: bool,
    delay: f64,
}
impl ReturnMotionGate {
    pub fn reset_motion(&mut self, kind: CursorKind, progress: f64, seconds: f64) -> bool {
        if kind != CursorKind::Normal {
            self.returning = false;
            self.delay = 0.0;
            return false;
        }
        if progress > 0.0001 {
            self.returning = true;
            self.delay = 0.0;
            return true;
        }
        if self.returning {
            self.returning = false;
            self.delay = 0.18;
            return true;
        }
        if self.delay <= 0.0 {
            return false;
        }
        self.delay = (self.delay - seconds.max(0.0)).max(0.0);
        if self.delay <= 0.000001 {
            self.delay = 0.0
        }
        true
    }
}

pub struct HandInteraction {
    pub visual: CursorKind,
    pending: CursorKind,
    pub closure: f64,
    pub link_scale: f64,
    click_playback: bool,
    exit_pending: bool,
    primary_was_down: bool,
    link_was_pressed: bool,
    release_active: bool,
    release_elapsed: f64,
    release_start: f64,
    release_peak: f64,
}
impl Default for HandInteraction {
    fn default() -> Self {
        Self {
            visual: CursorKind::Normal,
            pending: CursorKind::Normal,
            closure: 0.0,
            link_scale: 1.0,
            click_playback: false,
            exit_pending: false,
            primary_was_down: false,
            link_was_pressed: false,
            release_active: false,
            release_elapsed: 0.0,
            release_start: 1.0,
            release_peak: 1.0,
        }
    }
}
impl HandInteraction {
    pub fn update(
        &mut self,
        kind: CursorKind,
        down: bool,
        pressed: bool,
        seconds: f64,
        animations: bool,
    ) {
        let dt = seconds.clamp(0.0, 0.05);
        let press = pressed || (down && !self.primary_was_down);
        if !animations {
            self.visual = kind;
            self.pending = kind;
            self.exit_pending = false;
            self.click_playback = false;
            self.closure = if kind.is_grab() && down { 1.0 } else { 0.0 };
            self.link_scale = if kind.responds_to_press() && down {
                0.94
            } else {
                1.0
            };
            self.link_was_pressed = kind.responds_to_press() && down;
            self.release_active = false;
            self.release_elapsed = 0.0;
            self.primary_was_down = down;
            return;
        }
        if press && kind.is_grab() {
            self.click_playback = true
        }
        if self.click_playback {
            if kind.is_grab() {
                self.visual = kind;
                self.pending = kind;
                self.exit_pending = false
            } else if self.visual.is_grab() {
                self.pending = kind;
                self.exit_pending = true
            }
            self.closure = move_towards(self.closure, 1.0, dt / 0.22);
            if self.closure >= 0.9999 {
                self.click_playback = false
            }
        } else if kind.is_grab() {
            self.visual = kind;
            self.pending = kind;
            self.exit_pending = false;
            let grip = down;
            self.closure = move_towards(
                self.closure,
                if grip { 1.0 } else { 0.0 },
                dt / if grip { 0.22 } else { 0.16 },
            );
        } else {
            if self.visual.is_grab() && self.closure > 0.0001 {
                self.pending = kind;
                self.exit_pending = true;
                self.closure = move_towards(self.closure, 0.0, dt / 0.16)
            }
            if self.closure <= 0.0001 {
                self.closure = 0.0;
                self.visual = if self.exit_pending {
                    self.pending
                } else {
                    kind
                };
                self.pending = kind;
                self.exit_pending = false;
            }
        }
        if !self.visual.responds_to_press() {
            self.link_scale = 1.0;
            self.link_was_pressed = false;
            self.release_active = false;
            self.release_elapsed = 0.0;
        } else if down {
            self.release_active = false;
            self.release_elapsed = 0.0;
            self.link_scale = move_towards(self.link_scale, 0.94, dt * 0.06 / 0.06);
            self.link_was_pressed = true;
        } else {
            if self.link_was_pressed && !self.release_active {
                let depth = ((1.0 - self.link_scale) / 0.06).clamp(0.0, 1.0);
                self.release_start = self.link_scale;
                self.release_peak = 1.0 + 0.03 * depth;
                self.release_elapsed = 0.0;
                self.release_active = true;
            }
            self.link_was_pressed = false;
            if self.release_active {
                self.release_elapsed += dt;
                let p = (self.release_elapsed / 0.09).clamp(0.0, 1.0);
                self.link_scale = if p < 0.5 {
                    self.release_start + (self.release_peak - self.release_start) * smooth(p * 2.0)
                } else {
                    self.release_peak + (1.0 - self.release_peak) * smooth((p - 0.5) * 2.0)
                };
                if p >= 1.0 {
                    self.link_scale = 1.0;
                    self.release_active = false
                }
            } else {
                self.link_scale = 1.0
            }
        }
        self.primary_was_down = down;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn brief_grab_click_completes_close_then_open() {
        let mut h = HandInteraction::default();
        h.update(CursorKind::Grab, true, true, 0.01, true);
        for _ in 0..25 {
            h.update(CursorKind::Grab, false, false, 0.01, true);
        }
        assert!(h.closure > 0.65);
        for _ in 0..30 {
            h.update(CursorKind::Grab, false, false, 0.01, true);
        }
        assert_eq!(h.closure, 0.0);
    }
    #[test]
    fn departure_waits_for_fingers_to_open() {
        let mut h = HandInteraction::default();
        for _ in 0..30 {
            h.update(CursorKind::Grab, true, false, 0.01, true);
        }
        h.update(CursorKind::Link, false, false, 0.01, true);
        assert_eq!(h.visual, CursorKind::Grab);
        for _ in 0..30 {
            h.update(CursorKind::Link, false, false, 0.01, true);
        }
        assert_eq!(h.visual, CursorKind::Link);
    }
    #[test]
    fn slow_movement_holds_direction_through_sampling_gaps() {
        let mut m = MotionModel::default();
        m.update(0, 0, false, 0.01, true);
        for i in 1..40 {
            m.update(i, 0, false, 0.01, true);
        }
        let before = m.angle;
        for _ in 0..20 {
            m.update(39, 0, false, 0.01, true);
        }
        assert!(angle_delta(before, m.angle).abs() < 0.1);
    }
    #[test]
    fn source_return_gate_ignores_border_impulse_until_180ms_after_arrow_restores() {
        let mut g = ReturnMotionGate::default();
        assert!(!g.reset_motion(CursorKind::Text, 1.0, 0.01));
        assert!(g.reset_motion(CursorKind::Normal, 0.7, 0.01));
        assert!(g.reset_motion(CursorKind::Normal, 0.0, 0.01));
        for _ in 0..18 {
            assert!(g.reset_motion(CursorKind::Normal, 0.0, 0.01));
        }
        assert!(!g.reset_motion(CursorKind::Normal, 0.0, 0.01));
    }
}
