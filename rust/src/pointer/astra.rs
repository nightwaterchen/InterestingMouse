//! Astra's original bounded visual state, translated from 0.99.28. This module
//! never moves the OS pointer. Every spring is advanced by at most 50 ms.
use super::models::smooth;
use super::{CursorKind, PointerInput};
use std::f64::consts::{PI, TAU};
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct V2 {
    pub x: f64,
    pub y: f64,
}
impl V2 {
    fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
    fn length(self) -> f64 {
        self.x.hypot(self.y)
    }
}
pub struct AstraModel {
    previous: Option<V2>,
    pub time: f64,
    pub drift: V2,
    pub stars: V2,
    pub vertical_roll: f64,
    pub horizontal_roll: f64,
    pub moving: bool,
    pub animate: bool,
    pub ambient_only: bool,
    pub orbit: f64,
    pub binary_plane: f64,
    pub binary_center: V2,
    pub binary_flow: V2,
    pub binary_lag: [V2; 2],
    binary_velocity: [V2; 2],
    center_velocity: V2,
    whip: f64,
    pub binary_presence: f64,
    pub binary_last_kind: CursorKind,
    was_busy: bool,
    pub link_press: f64,
    pub link_angle: f64,
    pub link_spin: f64,
    pub link_burst: f64,
    pub link_burst_age: f64,
    pub link_entry: f64,
    link_velocity: f64,
    link_pressed: bool,
    was_link: bool,
    pub grid_depth: f64,
    pub grid_anchor: V2,
    pub grid_flow: V2,
    pub grid_ripple: f64,
    pub grid_ripple_age: f64,
    pub grid_opacity: f64,
    grid_depth_velocity: f64,
    grid_grip: f64,
    grid_anchor_velocity: V2,
    pub lens_presence: f64,
    pub lens_kind: CursorKind,
    pub comet_flow_phase: f64,
    pub comet_amount: f64,
    pub comet_angle: f64,
    pub comet_anchor: V2,
    comet_angle_set: bool,
    comet_resting: bool,
}
impl Default for AstraModel {
    fn default() -> Self {
        Self {
            previous: None,
            time: 0.0,
            drift: V2::default(),
            stars: V2::default(),
            vertical_roll: 0.0,
            horizontal_roll: 0.0,
            moving: false,
            animate: false,
            ambient_only: false,
            orbit: 0.0,
            binary_plane: -14.0 * PI / 180.0,
            binary_center: V2::default(),
            binary_flow: V2::default(),
            binary_lag: [V2::default(); 2],
            binary_velocity: [V2::default(); 2],
            center_velocity: V2::default(),
            whip: 0.0,
            binary_presence: 1.0,
            binary_last_kind: CursorKind::None,
            was_busy: false,
            link_press: 0.0,
            link_angle: 0.0,
            link_spin: 0.0,
            link_burst: -1.0,
            link_burst_age: 0.0,
            link_entry: 0.0,
            link_velocity: 0.0,
            link_pressed: false,
            was_link: false,
            grid_depth: 0.0,
            grid_anchor: V2::default(),
            grid_flow: V2::default(),
            grid_ripple: -1.0,
            grid_ripple_age: 0.0,
            grid_opacity: 0.0,
            grid_depth_velocity: 0.0,
            grid_grip: 0.0,
            grid_anchor_velocity: V2::default(),
            lens_presence: 0.0,
            lens_kind: CursorKind::None,
            comet_flow_phase: 0.0,
            comet_amount: 0.0,
            comet_angle: 0.0,
            comet_anchor: V2::default(),
            comet_angle_set: false,
            comet_resting: false,
        }
    }
}
impl AstraModel {
    pub fn update(&mut self, kind: CursorKind, input: &PointerInput, grip: f64, seconds: f64) {
        let dt = seconds.clamp(0.0, 0.05);
        let position = V2::new(input.x as f64, input.y as f64);
        let old = self.previous.replace(position).unwrap_or(position);
        let dx = position.x - old.x;
        let dy = position.y - old.y;
        self.moving = dx != 0.0 || dy != 0.0;
        if !input.animations_enabled {
            self.drift = V2::default();
            self.grid_opacity = 0.0;
            self.reset_binary();
            self.reset_grid();
            self.reset_link(false, false);
            self.lens_presence = 0.0;
            self.lens_kind = CursorKind::None;
            self.binary_presence = if kind.is_loading() { 1.0 } else { 0.0 };
            self.was_busy = kind.is_loading();
            self.animate = false;
            self.ambient_only = false;
            self.update_comet(kind.is_wheel(), position, dt, false);
            return;
        }
        self.time += dt;
        let blend = 1.0 - (-dt / 0.09).exp();
        self.drift.x += ((-dx * 0.65).clamp(-5.0, 5.0) - self.drift.x) * blend;
        self.drift.y += ((-dy * 0.65).clamp(-5.0, 5.0) - self.drift.y) * blend;
        self.stars.x = (self.stars.x - dx * 0.035) % 64.0;
        self.stars.y = (self.stars.y - dy * 0.035) % 64.0;
        self.vertical_roll = (self.vertical_roll + dx.clamp(-80.0, 80.0) * 0.025) % TAU;
        self.horizontal_roll = (self.horizontal_roll + dy.clamp(-80.0, 80.0) * 0.025) % TAU;
        self.update_binary(kind, dx, dy, dt);
        self.update_link(kind, input.primary_down, dt);
        self.update_lens(kind, dt);
        let holding = if kind.is_grab() { grip } else { 0.0 };
        let target = if kind.is_grab() {
            if holding > 0.5 {
                1.0
            } else {
                0.3
            }
        } else {
            0.0
        };
        self.grid_opacity += (target - self.grid_opacity) * (1.0 - (-dt / 0.15).exp());
        if self.grid_opacity < 0.005 {
            self.grid_opacity = 0.0;
        }
        self.update_grid(kind, holding, dx, dy, dt);
        let grid_active = self.grid_depth > 0.005
            || self.grid_anchor.x.abs() + self.grid_anchor.y.abs() > 0.05
            || self.grid_ripple >= 0.0;
        let link_active = self.link_press.abs() > 0.005
            || self.link_velocity.abs() > 0.02
            || self.link_burst >= 0.0
            || self.link_spin > 0.01;
        let ambient_kind = matches!(
            kind,
            CursorKind::Link
                | CursorKind::CustomLink
                | CursorKind::No
                | CursorKind::Help
                | CursorKind::LocationSelect
                | CursorKind::PersonSelect
                | CursorKind::Magnifier
        );
        let drift = self.drift.x.abs() + self.drift.y.abs();
        let grid_changing = (self.grid_opacity - target).abs() > 0.005;
        let binary_changing =
            (self.binary_presence - if self.was_busy { 1.0 } else { 0.0 }).abs() > 0.005;
        self.animate = self.moving
            || drift > 0.025
            || kind.is_loading()
            || ambient_kind
            || grid_changing
            || grid_active
            || binary_changing
            || link_active
            || self.lens_presence > 0.0;
        // Lens entry/exit lives in the separate lens window, so it does not
        // prevent a stationary cursor bitmap from using the ambient cadence.
        self.ambient_only = self.animate
            && ambient_kind
            && !self.moving
            && drift <= 0.025
            && !grid_changing
            && !grid_active
            && !binary_changing
            && !link_active
            && (!kind.is_link() || self.link_gather() >= 0.995);
        self.update_comet(kind.is_wheel(), position, dt, true);
    }
    pub fn ambient_frame_due(&self, drawn_time: f64) -> bool {
        self.time - drawn_time >= 1.0 / 30.0 - 0.004
    }
    fn reset_binary(&mut self) {
        self.binary_lag = [V2::default(); 2];
        self.binary_velocity = [V2::default(); 2];
        self.binary_center = V2::default();
        self.center_velocity = V2::default();
        self.binary_flow = V2::default();
        self.whip = 0.0;
    }
    fn update_binary(&mut self, kind: CursorKind, dx: f64, dy: f64, dt: f64) {
        let speed = if dt > 0.0 { dx.hypot(dy) / dt } else { 0.0 };
        let busy = kind.is_loading();
        if busy && !self.was_busy {
            self.binary_presence = 0.0
        }
        self.was_busy = busy;
        if !busy {
            self.orbit = (self.orbit + dt * TAU / (2.8 / 1.2)) % TAU;
            self.binary_presence = (self.binary_presence - dt / 0.3).max(0.0);
            self.reset_binary();
            return;
        }
        self.binary_last_kind = kind;
        self.binary_presence += (1.0 - self.binary_presence) * (1.0 - (-dt / 0.4).exp());
        if self.binary_presence > 0.995 {
            self.binary_presence = 1.0
        }
        let flow = 1.0 - (-dt / 0.08).exp();
        let (vx, vy) = if dt > 0.0 {
            (dx / dt, dy / dt)
        } else {
            (0.0, 0.0)
        };
        self.binary_flow.x += (vx - self.binary_flow.x) * flow;
        self.binary_flow.y += (vy - self.binary_flow.y) * flow;
        self.binary_center.x -= dx * 0.75;
        self.binary_center.y -= dy * 0.75;
        bound(&mut self.binary_center, 18.0);
        spring(
            &mut self.binary_center,
            &mut self.center_velocity,
            7.5,
            0.32,
            18.0,
            dt,
        );
        let base = TAU / (2.8 / 1.2);
        let whip = if speed < 60.0 {
            (self.center_velocity.length() * 0.06).min(base * 0.35)
        } else {
            0.0
        };
        self.whip += (whip - self.whip) * (1.0 - (-dt / 0.12).exp());
        self.orbit = (self.orbit + dt * (base + self.whip)) % TAU;
        self.binary_plane = (self.binary_plane + dx.hypot(dy) * 0.0006) % TAU;
        for i in 0..2 {
            let push = if i == 0 { 0.27 } else { 0.45 };
            self.binary_lag[i].x -= dx * push;
            self.binary_lag[i].y -= dy * push;
            bound(&mut self.binary_lag[i], 10.5);
            spring(
                &mut self.binary_lag[i],
                &mut self.binary_velocity[i],
                if i == 0 { 11.0 } else { 8.0 },
                if i == 0 { 0.4 } else { 0.3 },
                10.5,
                dt,
            );
        }
    }
    pub fn binary_positions(&self, arrow: bool) -> [(V2, f64); 2] {
        let origin = if arrow {
            V2::new(10.0, 16.0)
        } else {
            V2::default()
        };
        let scale = if arrow { 1.0 } else { 0.8 } * smooth(self.binary_presence);
        let (uy, ux) = self.binary_plane.sin_cos();
        let speed = self.binary_flow.length();
        let stretch = (speed / 900.0).clamp(0.0, 1.0) * 0.375;
        std::array::from_fn(|i| {
            let a = self.orbit + i as f64 * PI - (1.0 - smooth(self.binary_presence)) * TAU * 0.75;
            let ca = a.cos() * 19.0 * scale;
            let sa = a.sin();
            let sb = sa * 8.0 * scale;
            let (mut x, mut y) = (ux * ca - uy * sb, uy * ca + ux * sb);
            if stretch > 0.0 && speed > 1.0 {
                let fx = self.binary_flow.x / speed;
                let fy = self.binary_flow.y / speed;
                let along = x * fx + y * fy;
                x += fx * along * stretch;
                y += fy * along * stretch;
            }
            (
                V2::new(
                    origin.x + self.binary_center.x + x + self.binary_lag[i].x,
                    origin.y + self.binary_center.y + y + self.binary_lag[i].y,
                ),
                sa,
            )
        })
    }
    pub fn binary_leaving(&self) -> bool {
        !self.was_busy && self.binary_presence > 0.005 && self.binary_last_kind.is_loading()
    }
    fn reset_link(&mut self, keep_angle: bool, keep_entry: bool) {
        self.link_press = 0.0;
        self.link_velocity = 0.0;
        self.link_spin = 0.0;
        self.link_burst = -1.0;
        self.link_burst_age = 0.0;
        self.link_pressed = false;
        if !keep_entry {
            self.link_entry = 0.0;
            self.was_link = false
        }
        if !keep_angle {
            self.link_angle = 0.0
        }
    }
    fn update_link(&mut self, kind: CursorKind, pressed: bool, dt: f64) {
        if !kind.is_link() {
            self.link_angle = (self.link_angle + dt * 0.12) % TAU;
            self.reset_link(true, true);
            self.was_link = false;
            return;
        }
        if !self.was_link {
            self.link_entry = 0.0;
            self.was_link = true
        }
        self.link_entry = (self.link_entry + dt).min(60.0);
        if pressed && !self.link_pressed {
            self.link_spin += 3.2
        }
        if !pressed && self.link_pressed {
            self.link_spin += 1.4;
            self.link_burst = 0.0;
            self.link_burst_age = 0.0
        }
        self.link_pressed = pressed;
        let target = if pressed { 1.0 } else { 0.0 };
        let acc = -400.0 * (self.link_press - target)
            - 2.0 * if pressed { 1.05 } else { 0.5 } * 20.0 * self.link_velocity;
        self.link_velocity += acc * dt;
        self.link_press = (self.link_press + self.link_velocity * dt).clamp(-0.6, 1.3);
        if (self.link_press - target).abs() < 0.003 && self.link_velocity.abs() < 0.02 {
            self.link_press = target;
            self.link_velocity = 0.0
        }
        self.link_spin *= (-dt / 0.45).exp();
        if self.link_spin < 0.005 {
            self.link_spin = 0.0
        }
        self.link_angle = (self.link_angle + dt * (0.12 + self.link_spin)) % TAU;
        if self.link_burst >= 0.0 {
            self.link_burst_age += dt;
            self.link_burst = self.link_burst_age * 95.0;
            if self.link_burst_age > 0.5 {
                self.link_burst = -1.0
            }
        }
    }
    pub fn link_gather(&self) -> f64 {
        1.0 - (-self.link_entry / 0.3).exp()
    }
    pub fn link_glow(&self) -> f64 {
        ((self.link_press - 0.45) / (1.0 - 0.45))
            .clamp(0.0, 1.0)
            .powi(2)
    }
    fn reset_grid(&mut self) {
        self.grid_depth = 0.0;
        self.grid_depth_velocity = 0.0;
        self.grid_anchor = V2::default();
        self.grid_anchor_velocity = V2::default();
        self.grid_flow = V2::default();
        self.grid_ripple = -1.0;
        self.grid_ripple_age = 0.0;
        self.grid_grip = 0.0;
    }
    fn update_grid(&mut self, kind: CursorKind, holding: f64, dx: f64, dy: f64, dt: f64) {
        let grab = kind.is_grab();
        if self.grid_grip > 0.5 && holding <= 0.5 && grab {
            self.grid_ripple = 0.0;
            self.grid_ripple_age = 0.0
        }
        self.grid_grip = holding;
        if self.grid_ripple >= 0.0 {
            self.grid_ripple_age += dt;
            self.grid_ripple += 140.0 * dt;
            if self.grid_ripple_age > 0.35 {
                self.grid_ripple = -1.0
            }
        }
        let target = if grab {
            if holding > 0.5 {
                1.0
            } else {
                0.3
            }
        } else {
            0.0
        };
        let acc = -256.0 * (self.grid_depth - target) - 2.0 * 0.6 * 16.0 * self.grid_depth_velocity;
        self.grid_depth_velocity += acc * dt;
        self.grid_depth += self.grid_depth_velocity * dt;
        if (self.grid_depth - target).abs() < 0.003 && self.grid_depth_velocity.abs() < 0.02 {
            self.grid_depth = target;
            self.grid_depth_velocity = 0.0;
        }
        self.grid_anchor.x -= dx * holding;
        self.grid_anchor.y -= dy * holding;
        bound(&mut self.grid_anchor, 24.0);
        spring(
            &mut self.grid_anchor,
            &mut self.grid_anchor_velocity,
            9.0 + (30.0 - 9.0) * (1.0 - holding),
            0.6 + (1.1 - 0.6) * (1.0 - holding),
            24.0,
            dt,
        );
        let blend = 1.0 - (-dt / 0.08).exp();
        let (vx, vy) = if dt > 0.0 {
            (dx / dt, dy / dt)
        } else {
            (0.0, 0.0)
        };
        self.grid_flow.x += (vx - self.grid_flow.x) * blend;
        self.grid_flow.y += (vy - self.grid_flow.y) * blend;
    }
    /// Exact gravity-sheet deformation, including teardrop flow and release wave.
    pub fn grid_warp(&self, x: f64, y: f64, depth: f64) -> (V2, f64) {
        let (mut ex, mut ey) = (x, y);
        let speed = self.grid_flow.length();
        if speed > 1.0 {
            let ux = self.grid_flow.x / speed;
            let uy = self.grid_flow.y / speed;
            let along = x * ux + y * uy;
            let k = (speed / 700.0).min(1.0) * 0.2;
            let back = if along < 0.0 { 1.0 + k } else { 1.0 - k * 0.35 };
            ex = x - ux * along + ux * along / back;
            ey = y - uy * along + uy * along / back;
        }
        let r2 = ex * ex + ey * ey;
        let well = (-r2 / (2.0 * 12.0 * 12.0)).exp() * depth;
        let pull = (-r2 / (2.0 * 18.0 * 18.0)).exp();
        let mut p = V2::new(
            x - x * well * 0.34 + self.grid_anchor.x * (1.0 - pull),
            y - y * well * 0.34 + well * 5.0 + self.grid_anchor.y * (1.0 - pull),
        );
        if self.grid_ripple >= 0.0 {
            let r = x.hypot(y).max(1.0);
            let life = 1.0 - self.grid_ripple_age / 0.35;
            let wave = 3.0 * (-((r - self.grid_ripple) / 7.0).powi(2)).exp() * life * life;
            p.x += x / r * wave;
            p.y += y / r * wave;
        }
        (p, well)
    }
    fn update_lens(&mut self, kind: CursorKind, dt: f64) {
        if matches!(
            kind,
            CursorKind::No | CursorKind::Help | CursorKind::Magnifier
        ) {
            if self.lens_kind != kind && self.lens_presence > 0.0 {
                self.lens_presence = (self.lens_presence - dt / 0.34).max(0.0);
                if self.lens_presence > 0.0 {
                    return;
                }
            }
            self.lens_kind = kind;
            self.lens_presence = (self.lens_presence + dt / 0.3).min(1.0);
        } else {
            self.lens_presence = (self.lens_presence - dt / 0.34).max(0.0);
        }
    }
    fn update_comet(&mut self, resting: bool, position: V2, dt: f64, animations: bool) {
        if resting && !self.comet_resting {
            self.comet_anchor = position;
            self.comet_angle_set = false
        }
        self.comet_resting = resting;
        if !animations || !resting {
            if !resting {
                self.comet_amount = 0.0;
                self.comet_angle_set = false
            }
            if !animations {
                self.comet_amount = 0.0
            }
            return;
        }
        let dx = self.comet_anchor.x - position.x;
        let dy = self.comet_anchor.y - position.y;
        let distance = dx.hypot(dy);
        let target = ((distance - 14.0) / (44.0 - 14.0)).clamp(0.0, 1.0);
        if distance > 1.0 {
            let desired = dy.atan2(dx);
            if !self.comet_angle_set {
                self.comet_angle = desired;
                self.comet_angle_set = true
            } else {
                self.comet_angle = super::models::angle_delta(
                    0.0,
                    self.comet_angle
                        + super::models::angle_delta(self.comet_angle, desired)
                            * (1.0 - (-dt / 0.01).exp()),
                );
            }
        }
        let ease = 1.0
            - (-dt
                / if target > self.comet_amount {
                    0.16
                } else {
                    0.14
                })
            .exp();
        self.comet_amount += (target - self.comet_amount) * ease;
        if (self.comet_amount - target).abs() < 0.01 {
            self.comet_amount = target
        }
        self.comet_flow_phase = (self.comet_flow_phase + 34.0 * self.comet_amount * dt) % 64.0;
        // The source also redraws a settled, displaced comet: its interior
        // stars continue flowing. It does not change AmbientOnly here.
        self.animate |= self.comet_amount != target || self.comet_amount > 0.01;
    }
    pub fn comet_points(&self) -> Vec<(f32, f32)> {
        let (sa, ca) = (self.comet_angle + PI).sin_cos();
        (0..64)
            .map(|i| {
                let th = i as f64 * TAU / 64.0;
                let (c, s) = (th.cos(), th.sin());
                let u = (1.0 - c) / 2.0;
                let tx = 8.5 * c - 13.0 * u * u;
                let ty = 8.5 * s * (1.0 - 0.9 * u * u);
                let x = 10.0 * c + (tx - 10.0 * c) * self.comet_amount;
                let y = 10.0 * s + (ty - 10.0 * s) * self.comet_amount;
                ((x * ca - y * sa) as f32, (x * sa + y * ca) as f32)
            })
            .collect()
    }
}
fn bound(p: &mut V2, limit: f64) {
    let n = p.length();
    if n > limit {
        p.x *= limit / n;
        p.y *= limit / n;
    }
}
fn spring(p: &mut V2, v: &mut V2, omega: f64, zeta: f64, limit: f64, dt: f64) {
    let damping = 2.0 * zeta * omega;
    v.x += (-omega * omega * p.x - damping * v.x) * dt;
    v.y += (-omega * omega * p.y - damping * v.y) * dt;
    p.x += v.x * dt;
    p.y += v.y * dt;
    bound(p, limit);
    if p.x.abs() + p.y.abs() < 0.01 && v.x.abs() + v.y.abs() < 0.05 {
        *p = V2::default();
        *v = V2::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn link_gather_motion_and_press_select_source_ambient_cadence() {
        let mut model = AstraModel::default();
        let mut input = PointerInput {
            kind: CursorKind::Link,
            ..Default::default()
        };
        for _ in 0..120 {
            model.update(input.kind, &input, 0.0, 1.0 / 120.0);
        }
        assert!(model.animate && !model.ambient_only);
        for _ in 0..120 {
            model.update(input.kind, &input, 0.0, 1.0 / 120.0);
        }
        assert!(model.animate && model.ambient_only);
        input.x = 20;
        model.update(input.kind, &input, 0.0, 1.0 / 120.0);
        assert!(model.animate && !model.ambient_only);
        for _ in 0..120 {
            model.update(input.kind, &input, 0.0, 1.0 / 120.0);
        }
        assert!(model.ambient_only);
        input.primary_down = true;
        model.update(input.kind, &input, 0.0, 1.0 / 120.0);
        assert!(model.animate && !model.ambient_only);
        input.animations_enabled = false;
        model.update(input.kind, &input, 0.0, 1.0 / 120.0);
        assert!(!model.animate && !model.ambient_only);
    }
    #[test]
    fn resting_ambient_kinds_throttle_but_binary_and_comet_keep_animating() {
        for kind in [
            CursorKind::CustomLink,
            CursorKind::No,
            CursorKind::Help,
            CursorKind::LocationSelect,
            CursorKind::PersonSelect,
            CursorKind::Magnifier,
            CursorKind::Busy,
            CursorKind::BackgroundBusy,
            CursorKind::Normal,
        ] {
            let mut model = AstraModel::default();
            let input = PointerInput {
                kind,
                ..Default::default()
            };
            for _ in 0..240 {
                model.update(kind, &input, 0.0, 1.0 / 120.0);
            }
            assert_eq!(
                model.ambient_only,
                !kind.is_loading() && kind != CursorKind::Normal,
                "{kind:?}"
            );
            assert_eq!(model.animate, kind != CursorKind::Normal, "{kind:?}");
        }
        let mut model = AstraModel::default();
        let mut input = PointerInput {
            kind: CursorKind::WheelRest,
            ..Default::default()
        };
        model.update(input.kind, &input, 0.0, 1.0 / 120.0);
        input.x = 100;
        for _ in 0..240 {
            model.update(input.kind, &input, 0.0, 1.0 / 120.0);
        }
        assert_eq!(model.comet_amount, 1.0);
        assert!(model.animate && !model.ambient_only);
    }
    #[test]
    fn ambient_clock_uses_drawn_model_time_with_four_millisecond_tolerance() {
        let mut model = AstraModel::default();
        assert!(model.ambient_frame_due(f64::NEG_INFINITY));
        let input = PointerInput::default();
        for _ in 0..3 {
            model.update(input.kind, &input, 0.0, 1.0 / 120.0);
        }
        assert!(!model.ambient_frame_due(0.0));
        model.update(input.kind, &input, 0.0, 1.0 / 120.0);
        assert!(model.ambient_frame_due(0.0));
        assert!(!model.ambient_frame_due(model.time));
        model.time = 1.0 / 30.0 - 0.004;
        assert!(model.ambient_frame_due(0.0));
        model.time -= 0.000001;
        assert!(!model.ambient_frame_due(0.0));
    }
    #[test]
    fn live_binary_lag_is_bounded_and_releases() {
        let mut s = AstraModel::default();
        let mut i = PointerInput {
            kind: CursorKind::Busy,
            ..Default::default()
        };
        for x in 0..300 {
            i.x = x * 3;
            s.update(i.kind, &i, 0.0, 0.01);
            assert!(s.binary_center.length() <= 18.000001);
            for p in s.binary_lag {
                assert!(p.length() <= 10.500001)
            }
        }
        i.kind = CursorKind::Normal;
        for _ in 0..40 {
            s.update(i.kind, &i, 0.0, 0.01)
        }
        assert_eq!(s.binary_presence, 0.0);
    }
    #[test]
    fn release_triggers_a_single_grid_ripple() {
        let mut s = AstraModel::default();
        let i = PointerInput {
            kind: CursorKind::Grab,
            ..Default::default()
        };
        for _ in 0..30 {
            s.update(i.kind, &i, 1.0, 0.01)
        }
        s.update(i.kind, &i, 0.0, 0.01);
        assert!(s.grid_ripple >= 0.0);
        for _ in 0..40 {
            s.update(i.kind, &i, 0.0, 0.01)
        }
        assert_eq!(s.grid_ripple, -1.0);
    }
    #[test]
    fn comet_nucleus_follows_pointer_and_tail_targets_fixed_anchor() {
        let mut s = AstraModel::default();
        let mut i = PointerInput {
            kind: CursorKind::WheelRest,
            ..Default::default()
        };
        s.update(i.kind, &i, 0.0, 0.01);
        i.x = 100;
        for _ in 0..50 {
            s.update(i.kind, &i, 0.0, 0.01)
        }
        assert_eq!(s.comet_anchor, V2::default());
        assert!(s.comet_amount > 0.95);
        assert!((s.comet_angle.abs() - PI).abs() < 0.000001);
    }
}
