use super::atlas::{Atlas, Layer};
use super::models::{move_towards, smooth};
use super::{CursorKind, PointerInput};
use serde_json::Value;
use std::collections::HashMap;

const SPEED: f64 = 1.75;
const HOOK_PRESS: f64 = 0.14 / SPEED;
const HOOK_HOLD: f64 = 0.06 / SPEED;
const HOOK_RELEASE: f64 = 0.20 / SPEED;
#[derive(Clone, Debug, PartialEq)]
struct Entry {
    kind: CursorKind,
    group: String,
    rotation: f64,
    rest: String,
    mode: String,
    loop_clip: String,
    scrub: String,
    taps: f64,
}
impl Entry {
    fn read(kind: CursorKind, v: &Value) -> Result<Self, String> {
        let text = |key: &str| v[key].as_str().unwrap_or_default().to_owned();
        let e = Self {
            kind,
            group: text("group"),
            rotation: v["rot"].as_f64().unwrap_or(0.0),
            rest: text("rest"),
            mode: text("mode"),
            loop_clip: text("loop"),
            scrub: text("scrub"),
            taps: v["taps"].as_f64().unwrap_or(0.0),
        };
        if e.group.is_empty() || e.rest.is_empty() {
            return Err(format!("Invalid cartoon-hand entry {}", kind.name()));
        }
        Ok(e)
    }
    fn same_behavior(&self, b: &Self) -> bool {
        self.mode == b.mode
            && self.rest == b.rest
            && self.loop_clip == b.loop_clip
            && self.scrub == b.scrub
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Behavior,
    Transition,
    Rotate,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hook {
    Idle,
    Down,
    Hold,
    Up,
}
pub struct ToonPlayer {
    kinds: HashMap<CursorKind, Entry>,
    typing: Option<Entry>,
    reveal: Option<Entry>,
    entry: Entry,
    phase: Phase,
    transition: String,
    transition_time: f64,
    reverse: bool,
    rotate_group: String,
    rotation: f64,
    rotation_from: f64,
    rotation_delta: f64,
    rotation_time: f64,
    rotation_duration: f64,
    loop_time: f64,
    hook: Hook,
    hook_time: f64,
    hook_held: f64,
    hook_amount: f64,
    hook_latched: bool,
    mag: f64,
    grab: f64,
    grab_target: f64,
    grab_previous: f64,
    pen: bool,
    pen_time: f64,
    fade: Option<Layer>,
    fade_time: f64,
    fade_duration: f64,
    primary_was_down: bool,
    reduced: bool,
    initialized: bool,
    follow_grab: bool,
}
impl ToonPlayer {
    pub fn new(atlas: &Atlas) -> Result<Self, String> {
        let mut kinds = HashMap::new();
        for kind in super::KINDS.into_iter().skip(1) {
            let e = Entry::read(kind, &atlas.manifest["kinds"][kind.name()])?;
            atlas.clip(&e.rest)?;
            kinds.insert(kind, e);
        }
        let normal = kinds[&CursorKind::Normal].clone();
        let typing = if atlas.manifest["typing"].is_object() {
            Some(Entry::read(CursorKind::Normal, &atlas.manifest["typing"])?)
        } else {
            None
        };
        let reveal = if atlas.manifest["reveal"].is_object() {
            Some(Entry::read(CursorKind::Normal, &atlas.manifest["reveal"])?)
        } else {
            None
        };
        Ok(Self {
            kinds,
            typing,
            reveal,
            entry: normal,
            phase: Phase::Behavior,
            transition: String::new(),
            transition_time: 0.0,
            reverse: false,
            rotate_group: String::new(),
            rotation: 0.0,
            rotation_from: 0.0,
            rotation_delta: 0.0,
            rotation_time: 0.0,
            rotation_duration: 0.0,
            loop_time: 0.0,
            hook: Hook::Idle,
            hook_time: 0.0,
            hook_held: 0.0,
            hook_amount: 0.0,
            hook_latched: false,
            mag: 0.0,
            grab: 0.0,
            grab_target: 0.0,
            grab_previous: 0.0,
            pen: false,
            pen_time: 0.0,
            fade: None,
            fade_time: 0.0,
            fade_duration: 0.0,
            primary_was_down: false,
            reduced: false,
            initialized: false,
            follow_grab: false,
        })
    }
    pub fn update(
        &mut self,
        atlas: &Atlas,
        kind: CursorKind,
        input: &PointerInput,
        grab: f64,
        dt: f64,
    ) -> Result<Vec<Layer>, String> {
        let mut entry = if input.reveal_active {
            self.reveal.clone()
        } else {
            None
        }
        .or_else(|| {
            if input.typing {
                self.typing.clone()
            } else {
                None
            }
        })
        .unwrap_or_else(|| {
            self.kinds
                .get(&kind)
                .unwrap_or(&self.kinds[&CursorKind::Normal])
                .clone()
        });
        entry.kind = kind;
        let press = input.primary_pressed || (input.primary_down && !self.primary_was_down);
        self.primary_was_down = input.primary_down;
        self.grab_previous = self.grab_target;
        self.grab_target = grab.clamp(0.0, 1.0);
        if !self.initialized {
            self.entry = entry.clone();
            self.snap(entry.rotation);
            self.reset_behavior();
            self.initialized = true;
        }
        if !input.animations_enabled {
            self.entry = entry;
            self.phase = Phase::Behavior;
            self.transition.clear();
            self.reverse = false;
            self.fade = None;
            self.reduced = true;
            self.follow_grab = false;
            self.snap(self.entry.rotation);
            self.loop_time = 0.0;
            self.pen = false;
            self.hook = Hook::Idle;
            self.hook_amount = if self.entry.mode == "hook" && input.primary_down {
                1.0
            } else {
                0.0
            };
            self.mag = if self.entry.mode == "mag" && input.primary_down {
                1.0
            } else {
                0.0
            };
            self.grab = if self.entry.mode == "grab" {
                self.grab_target
            } else {
                0.0
            };
        } else {
            if self.reduced {
                self.reduced = false;
                if self.hook_amount > 0.0 && self.hook == Hook::Idle {
                    self.hook = Hook::Hold;
                    self.hook_time = 0.0;
                    self.hook_held = 0.0
                }
            }
            if entry != self.entry {
                self.retarget(atlas, entry)?;
            }
            if press && self.entry.mode == "hook" && self.phase != Phase::Behavior {
                self.hook_latched = true;
            }
            self.advance(
                atlas,
                dt,
                input.primary_down,
                press,
                input.typing_keys_per_second,
            )?;
        }
        let mut main = self.base(atlas)?;
        let weight = if self.fade.is_some() {
            1.0 - smooth(self.fade_time / self.fade_duration)
        } else {
            0.0
        };
        main.weight = 1.0 - weight;
        let mut layers = vec![main];
        if let Some(f) = &self.fade {
            if weight > 0.0 {
                let mut l = f.clone();
                l.weight = weight;
                layers.push(l)
            }
        }
        Ok(layers)
    }
    fn reset_behavior(&mut self) {
        self.loop_time = 0.0;
        self.hook = Hook::Idle;
        self.hook_time = 0.0;
        self.hook_held = 0.0;
        self.hook_amount = 0.0;
        self.mag = 0.0;
        self.grab = 0.0;
        self.pen = false;
        self.pen_time = 0.0;
        if self.hook_latched && self.entry.mode == "hook" {
            self.hook = Hook::Down
        }
        self.hook_latched = false;
    }
    fn snap(&mut self, angle: f64) {
        self.rotation = normalize(angle);
        self.rotation_from = self.rotation;
        self.rotation_delta = 0.0;
        self.rotation_time = 0.0;
        self.rotation_duration = 0.0;
    }
    fn rotate_to(&mut self, angle: f64, seconds: f64) {
        let delta = shortest(self.rotation, angle);
        if delta.abs() <= 0.01 || seconds <= 0.0 {
            self.snap(angle)
        } else {
            self.rotation_from = self.rotation;
            self.rotation_delta = delta;
            self.rotation_time = 0.0;
            self.rotation_duration = seconds;
        }
    }
    fn fade_from(&mut self, layer: Layer, seconds: f64) {
        self.fade = Some(layer);
        self.fade_time = 0.0;
        self.fade_duration = seconds.max(0.01);
    }
    fn dominant(&self, atlas: &Atlas) -> Result<Layer, String> {
        if let Some(f) = &self.fade {
            if 1.0 - smooth(self.fade_time / self.fade_duration) > 0.5 {
                return Ok(f.clone());
            }
        }
        self.base(atlas)
    }
    fn current_group(&self, atlas: &Atlas) -> String {
        if self.phase == Phase::Transition {
            if let Ok(c) = atlas.clip(&self.transition) {
                return if (self.transition_time >= c.duration / 2.0) != self.reverse {
                    c.to.clone()
                } else {
                    c.from.clone()
                };
            }
        }
        if self.phase == Phase::Rotate {
            return self.rotate_group.clone();
        }
        if self.entry.mode == "grab" && self.grab >= 0.5 {
            if let Ok(c) = atlas.clip(&self.entry.scrub) {
                if !c.to.is_empty() {
                    return c.to.clone();
                }
            }
        }
        self.entry.group.clone()
    }
    fn group_rest(&self, atlas: &Atlas, group: &str) -> String {
        let id = format!("rest.{group}");
        if atlas.clips.contains_key(&id) {
            return id;
        }
        self.kinds
            .values()
            .find(|k| k.group == group)
            .map(|k| k.rest.clone())
            .unwrap_or_else(|| "rest.N".into())
    }
    fn retarget(&mut self, atlas: &Atlas, entry: Entry) -> Result<(), String> {
        let rotation_target = if self.rotation_time < self.rotation_duration {
            normalize(self.rotation_from + self.rotation_delta)
        } else {
            self.rotation
        };
        if self.phase == Phase::Behavior
            && self.entry.same_behavior(&entry)
            && shortest(rotation_target, entry.rotation).abs() <= 0.01
        {
            self.entry = entry;
            return Ok(());
        }
        let current = self.dominant(atlas)?;
        let fade_seconds = if (self.entry.kind == CursorKind::No && self.phase == Phase::Behavior)
            || (self.entry.kind.is_loading() && entry.kind.is_loading())
        {
            0.14 / SPEED
        } else {
            0.12 / SPEED
        };
        let target = entry.group.clone();
        let start = self.current_group(atlas);
        self.hook_latched = false;
        let previous_follow = self.follow_grab;
        self.follow_grab = false;
        if self.phase == Phase::Transition && self.reverse {
            let c = atlas.clip(&self.transition)?;
            if c.to == target {
                self.reverse = false;
                self.transition_time = (c.duration - self.transition_time).max(0.0);
                self.entry = entry;
                self.rotate_to(
                    self.entry.rotation,
                    (c.duration - self.transition_time).max(rotation_seconds(shortest(
                        self.rotation,
                        self.entry.rotation,
                    ))),
                );
                return Ok(());
            }
        }
        let shown = if self.phase == Phase::Transition && !self.reverse {
            Some(self.transition.clone())
        } else if self.phase == Phase::Behavior && self.entry.mode == "grab" {
            Some(self.entry.scrub.clone())
        } else {
            None
        };
        if let Some(shown) = shown {
            if let Some(clip) = atlas.clips.get(&shown) {
                if !clip.to.is_empty() && clip.to == target {
                    if self.phase != Phase::Transition {
                        self.transition = shown;
                        self.transition_time = self.grab * clip.duration;
                        self.reverse = false;
                        self.phase = Phase::Transition;
                        self.follow_grab = true
                    } else {
                        self.follow_grab = previous_follow
                    }
                    self.entry = entry;
                    self.rotate_to(
                        self.entry.rotation,
                        (clip.duration - self.transition_time).max(rotation_seconds(shortest(
                            self.rotation,
                            self.entry.rotation,
                        ))),
                    );
                    return Ok(());
                }
            }
        }
        // Reveal exits retrace the same baked transition, including interruption
        // before halfway and a second press while that transition is reversing.
        let reveal_group = self
            .reveal
            .as_ref()
            .map(|r| r.group.clone())
            .unwrap_or_default();
        let entering_from_target = self.phase == Phase::Transition
            && !self.reverse
            && atlas
                .clip(&self.transition)
                .is_ok_and(|c| c.to == reveal_group && c.from == target);
        if !reveal_group.is_empty()
            && target != reveal_group
            && target != "P"
            && (start == reveal_group || entering_from_target)
        {
            let back = format!("tr.{target}>{reveal_group}");
            if let Some(c) = atlas.clips.get(&back) {
                let progress = if self.phase == Phase::Transition {
                    atlas
                        .clip(&self.transition)
                        .map(|old| {
                            if old.to == reveal_group && old.duration > 0.0 {
                                if self.reverse {
                                    1.0 - self.transition_time / old.duration
                                } else {
                                    self.transition_time / old.duration
                                }
                            } else {
                                1.0
                            }
                        })
                        .unwrap_or(1.0)
                } else {
                    1.0
                };
                let same = self.phase == Phase::Transition && self.transition == back;
                self.entry = entry;
                self.phase = Phase::Transition;
                self.transition = back;
                self.reverse = true;
                self.transition_time = (1.0 - progress.clamp(0.0, 1.0)) * c.duration;
                if !same && !atlas.same_picture(&current, &self.base(atlas)?) {
                    self.fade_from(current, fade_seconds)
                }
                self.rotate_to(
                    self.entry.rotation,
                    (c.duration - self.transition_time).max(rotation_seconds(shortest(
                        self.rotation,
                        self.entry.rotation,
                    ))),
                );
                return Ok(());
            }
        }
        self.entry = entry;
        if start != target {
            if start == "P" || target == "P" {
                self.cross_fade(current, 0.35 / SPEED);
                return Ok(());
            }
            if self.entry.mode == "grab" && self.grab > 0.0001 {
                if let Some(scrub) = atlas.clips.get(&self.entry.scrub) {
                    if scrub.kind == "transition" && scrub.to == start {
                        self.phase = Phase::Behavior;
                        self.transition.clear();
                        self.reverse = false;
                        let shown = self.grab;
                        self.reset_behavior();
                        self.grab = shown;
                        let continuous = current.clip == self.entry.scrub
                            || atlas.same_picture(
                                &current,
                                &Layer::new(
                                    self.entry.scrub.clone(),
                                    scrub.frames.len() - 1,
                                    self.rotation,
                                    1.0,
                                ),
                            );
                        if !continuous && !atlas.same_picture(&current, &self.base(atlas)?) {
                            self.fade_from(current, fade_seconds)
                        }
                        self.rotate_to(
                            self.entry.rotation,
                            rotation_seconds(shortest(self.rotation, self.entry.rotation)),
                        );
                        return Ok(());
                    }
                }
            }
            let transition = format!("tr.{start}>{target}");
            if let Some(c) = atlas.clips.get(&transition) {
                self.phase = Phase::Transition;
                self.transition = transition;
                self.transition_time = 0.0;
                self.reverse = false;
                if !atlas.same_picture(
                    &current,
                    &Layer::new(self.transition.clone(), 0, self.rotation, 1.0),
                ) {
                    self.fade_from(current, fade_seconds)
                }
                self.rotate_to(self.entry.rotation, c.duration);
                return Ok(());
            }
            self.cross_fade(current, 0.25 / SPEED);
            return Ok(());
        }
        if self.phase == Phase::Rotate {
            self.rotate_to(
                self.entry.rotation,
                rotation_seconds(shortest(self.rotation, self.entry.rotation)),
            );
            return Ok(());
        }
        if shortest(rotation_target, self.entry.rotation).abs() > 0.01 {
            self.phase = Phase::Rotate;
            self.reverse = false;
            self.rotate_group = target;
            self.fade_from(current, fade_seconds);
            self.rotate_to(
                self.entry.rotation,
                rotation_seconds(shortest(self.rotation, self.entry.rotation)),
            );
            return Ok(());
        }
        self.phase = Phase::Behavior;
        self.transition.clear();
        self.reverse = false;
        self.reset_behavior();
        if !atlas.same_picture(&current, &self.base(atlas)?) {
            self.fade_from(current, fade_seconds)
        }
        self.rotate_to(
            self.entry.rotation,
            rotation_seconds(shortest(self.rotation, self.entry.rotation)),
        );
        Ok(())
    }
    fn cross_fade(&mut self, current: Layer, seconds: f64) {
        self.phase = Phase::Behavior;
        self.transition.clear();
        self.reverse = false;
        self.reset_behavior();
        self.snap(self.entry.rotation);
        self.fade_from(current, seconds);
    }
    fn advance(
        &mut self,
        atlas: &Atlas,
        dt: f64,
        down: bool,
        pressed: bool,
        keys_per_second: f64,
    ) -> Result<(), String> {
        if self.fade.is_some() {
            self.fade_time += dt;
            if self.fade_time >= self.fade_duration {
                self.fade = None
            }
        }
        if self.rotation_time < self.rotation_duration {
            self.rotation_time = (self.rotation_time + dt).min(self.rotation_duration);
            self.rotation = normalize(
                self.rotation_from
                    + self.rotation_delta * smooth(self.rotation_time / self.rotation_duration),
            );
            if self.rotation_time >= self.rotation_duration {
                self.snap(self.rotation_from + self.rotation_delta)
            }
        }
        if self.phase == Phase::Transition {
            self.transition_time += dt;
            let c = atlas.clip(&self.transition)?;
            if self.follow_grab {
                self.transition_time = self.transition_time.max(self.grab_target * c.duration)
            }
            if self.transition_time >= c.duration {
                let last = Layer::new(
                    self.transition.clone(),
                    if self.reverse { 0 } else { c.frames.len() - 1 },
                    self.rotation,
                    1.0,
                );
                self.phase = Phase::Behavior;
                self.transition.clear();
                self.reverse = false;
                self.follow_grab = false;
                self.reset_behavior();
                let behavior = self.base(atlas)?;
                if !atlas.same_picture(&last, &behavior) {
                    self.fade_from(last, 0.15 / SPEED)
                }
            }
            return Ok(());
        }
        if self.phase == Phase::Rotate {
            if self.rotation_time >= self.rotation_duration {
                let last = Layer::new(
                    self.group_rest(atlas, &self.rotate_group),
                    0,
                    self.rotation,
                    1.0,
                );
                self.phase = Phase::Behavior;
                self.reset_behavior();
                self.fade_from(last, 0.15 / SPEED)
            }
            return Ok(());
        }
        match self.entry.mode.as_str() {
            "loop" => {
                let c = atlas.clip(&self.entry.loop_clip)?;
                let speed = if self.entry.taps > 0.0 && keys_per_second.is_finite() {
                    (keys_per_second * c.cycle / self.entry.taps).clamp(0.0, 1.5)
                } else {
                    1.0
                };
                if c.cycle > 0.0 {
                    self.loop_time = (self.loop_time + dt * speed).rem_euclid(c.cycle)
                }
            }
            "hook" => self.advance_hook(dt, down, pressed),
            "grab" => {
                let goal = if self.grab_target >= 0.9999
                    || self.grab_target > self.grab_previous + 0.00001
                {
                    1.0
                } else if self.grab_target <= 0.0001
                    || self.grab_target < self.grab_previous - 0.00001
                {
                    0.0
                } else {
                    self.grab
                };
                self.grab = move_towards(
                    self.grab,
                    goal,
                    dt / if goal > self.grab {
                        0.22 / SPEED
                    } else {
                        0.16 / SPEED
                    },
                );
            }
            "mag" => {
                self.mag = move_towards(self.mag, if down { 1.0 } else { 0.0 }, dt / (0.30 / SPEED))
            }
            "pen" => {
                if down {
                    if !self.pen {
                        self.pen = true;
                        self.pen_time = 0.0
                    } else {
                        let c = atlas.clip(&self.entry.loop_clip)?;
                        if c.cycle > 0.0 {
                            self.pen_time = (self.pen_time + dt).rem_euclid(c.cycle)
                        }
                    }
                } else if self.pen {
                    let writing = self.base(atlas)?;
                    self.pen = false;
                    self.fade_from(writing, 0.15 / SPEED)
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn advance_hook(&mut self, dt: f64, down: bool, pressed: bool) {
        if pressed && matches!(self.hook, Hook::Idle | Hook::Up) {
            self.hook = Hook::Down;
            self.hook_time = HOOK_PRESS
                * (0.5 - ((1.0 - 2.0 * self.hook_amount.clamp(0.0, 1.0)).asin() / 3.0).sin());
        }
        let mut time = dt;
        loop {
            match self.hook {
                Hook::Idle => return,
                Hook::Down => {
                    self.hook_time += time;
                    if self.hook_time < HOOK_PRESS {
                        self.hook_amount = smooth(self.hook_time / HOOK_PRESS);
                        return;
                    }
                    time = self.hook_time - HOOK_PRESS;
                    self.hook_amount = 1.0;
                    self.hook = Hook::Hold;
                    self.hook_time = 0.0;
                    self.hook_held = 0.0;
                }
                Hook::Hold => {
                    self.hook_time += time;
                    if down {
                        self.hook_held = self.hook_time;
                        return;
                    }
                    let up = self.hook_held.max(HOOK_HOLD);
                    if self.hook_time < up {
                        return;
                    }
                    time = self.hook_time - up;
                    self.hook = Hook::Up;
                    self.hook_time = 0.0;
                }
                Hook::Up => {
                    self.hook_time += time;
                    if self.hook_time < HOOK_RELEASE {
                        self.hook_amount = 1.0 - smooth(self.hook_time / HOOK_RELEASE);
                        return;
                    }
                    self.hook_amount = 0.0;
                    self.hook = Hook::Idle;
                    self.hook_time = 0.0;
                    return;
                }
            }
        }
    }
    fn base(&self, atlas: &Atlas) -> Result<Layer, String> {
        if self.phase == Phase::Transition {
            let c = atlas.clip(&self.transition)?;
            let p = if c.duration > 0.0 {
                self.transition_time / c.duration
            } else {
                1.0
            };
            return Ok(Layer::new(
                self.transition.clone(),
                atlas.progress_index(&self.transition, if self.reverse { 1.0 - p } else { p }),
                self.rotation,
                1.0,
            ));
        }
        if self.phase == Phase::Rotate {
            return Ok(Layer::new(
                self.group_rest(atlas, &self.rotate_group),
                0,
                self.rotation,
                1.0,
            ));
        }
        let (id, index) = match self.entry.mode.as_str() {
            "loop" if !self.reduced => (
                self.entry.loop_clip.clone(),
                atlas.loop_index(&self.entry.loop_clip, self.loop_time),
            ),
            "hook" if self.hook_amount > 0.0 => (
                self.entry.scrub.clone(),
                atlas.progress_index(&self.entry.scrub, self.hook_amount),
            ),
            "grab" if self.grab > 0.0001 => (
                self.entry.scrub.clone(),
                atlas.progress_index(&self.entry.scrub, self.grab),
            ),
            "mag" if self.mag > 0.0 => (
                self.entry.scrub.clone(),
                atlas.progress_index(&self.entry.scrub, smooth(self.mag)),
            ),
            "pen" if self.pen => (
                self.entry.loop_clip.clone(),
                atlas.loop_index(&self.entry.loop_clip, self.pen_time),
            ),
            _ => (self.entry.rest.clone(), 0),
        };
        Ok(Layer::new(id, index, self.rotation, 1.0))
    }
}
fn normalize(degrees: f64) -> f64 {
    let mut d = degrees % 360.0;
    if d > 180.0 {
        d -= 360.0
    }
    if d <= -180.0 {
        d += 360.0
    }
    d
}
pub(super) fn shortest(a: f64, b: f64) -> f64 {
    normalize(b - a)
}
fn rotation_seconds(delta: f64) -> f64 {
    0.12 / SPEED + delta.abs() / 360.0 / SPEED
}

#[cfg(test)]
mod tests {
    use super::*;
    fn atlas() -> Atlas {
        Atlas::load(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/toonhand"),
            "toonhand.json",
        )
        .unwrap()
    }
    #[test]
    fn short_link_click_reaches_bottom_before_releasing() {
        let a = atlas();
        let mut p = ToonPlayer::new(&a).unwrap();
        let mut input = PointerInput {
            kind: CursorKind::Link,
            ..Default::default()
        };
        p.update(&a, CursorKind::Link, &input, 0.0, 0.01).unwrap();
        input.primary_pressed = true;
        let mut max = 0.0_f64;
        for _ in 0..40 {
            p.update(&a, CursorKind::Link, &input, 0.0, 0.01).unwrap();
            input.primary_pressed = false;
            max = max.max(p.hook_amount);
        }
        assert_eq!(max, 1.0);
        assert_eq!(p.hook_amount, 0.0);
    }
    #[test]
    fn reveal_release_reverses_same_baked_clip() {
        let a = atlas();
        let mut p = ToonPlayer::new(&a).unwrap();
        let mut input = PointerInput::default();
        p.update(&a, CursorKind::Normal, &input, 0.0, 0.01).unwrap();
        input.reveal_active = true;
        for _ in 0..5 {
            p.update(&a, CursorKind::Normal, &input, 0.0, 0.01).unwrap();
        }
        let clip = p.transition.clone();
        input.reveal_active = false;
        p.update(&a, CursorKind::Normal, &input, 0.0, 0.01).unwrap();
        assert_eq!(p.transition, clip);
        assert!(p.reverse);
    }
    #[test]
    fn all_original_kinds_have_a_manifest_entry() {
        let a = atlas();
        let p = ToonPlayer::new(&a).unwrap();
        assert_eq!(p.kinds.len(), 32);
    }
    #[test]
    fn grab_fingertip_offsets_are_authoritative() {
        let a = atlas();
        let rest = &a.clips["rest.G"].frames[0];
        assert_eq!(rest.offset, [-22.0, -11.0]);
    }
    #[test]
    fn retargeting_a_closed_grab_back_to_open_scrubs_the_same_fingers() {
        let a = atlas();
        let mut p = ToonPlayer::new(&a).unwrap();
        let mut input = PointerInput {
            kind: CursorKind::Grab,
            primary_down: true,
            ..Default::default()
        };
        for _ in 0..25 {
            p.update(&a, CursorKind::Grab, &input, 1.0, 0.01).unwrap();
        }
        assert_eq!(p.grab, 1.0);
        input.kind = CursorKind::Normal;
        input.primary_down = false;
        p.update(&a, CursorKind::Normal, &input, 0.95, 0.0).unwrap();
        assert_eq!(p.phase, Phase::Transition);
        input.kind = CursorKind::Grab;
        p.update(&a, CursorKind::Grab, &input, 0.90, 0.0).unwrap();
        assert_eq!(p.phase, Phase::Behavior);
        assert_eq!(p.grab, 1.0);
        let f = p.base(&a).unwrap();
        assert_eq!(f.clip, "tr.G>F");
    }
}
