//! Desktop reveal implementation, migrated against InterestingMouse 0.99.28.
//! The host owns per-monitor layered windows and the global input hooks.
pub(crate) mod capture;
pub(crate) mod desktop_changes;
mod hold;
mod hover;
pub mod input;
mod interaction;
pub(crate) mod native;
pub mod openings;
mod passthrough;
mod pixel_lens;
mod preview;
mod wgc;
#[cfg(feature = "full")]
pub use preview::write_opening_previews;
#[cfg(test)]
mod benchmark_tests;
pub(crate) mod desktop_icons;
mod desktop_scene;
#[cfg(test)]
pub(crate) use desktop_scene::private_test_desktop;
mod glass_painter;
#[cfg(test)]
mod model_tests;
#[cfg(test)]
mod stage_tests;
mod uia;
use capture::{CaptureWorker, Captured, DesktopResponse, Request, Response};
pub use input::RevealInput;
use interaction::{Interaction, WindowEntry};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

pub use crate::platform::{Point, Rect};
pub struct RevealFrame {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    pub x: i32,
    pub y: i32,
    /// Pixels outside this screen-space rectangle are transparent.
    pub active_bounds: Option<crate::platform::Rect>,
}
#[derive(Clone)]
pub struct WidgetSurface {
    pub handle: isize,
    pub width: u32,
    pub height: u32,
    pub pixels: std::sync::Arc<Vec<u8>>,
    pub x: i32,
    pub y: i32,
    pub above_reveal: bool,
    pub revision: u64,
}
impl WidgetSurface {
    fn bounds(&self) -> Rect {
        Rect {
            left: self.x,
            top: self.y,
            right: self.x + self.width as i32,
            bottom: self.y + self.height as i32,
        }
    }
}
impl RevealFrame {
    pub fn bounds(&self) -> Rect {
        Rect {
            left: self.x,
            top: self.y,
            right: self.x + self.width as i32,
            bottom: self.y + self.height as i32,
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Opening {
    Ring,
    Glass,
    PixelLens,
    SoftBlob,
}
#[derive(Clone)]
struct Config {
    key: u32,
    right_trigger: bool,
    radius: i32,
    whitelist: HashSet<String>,
    process_keys: HashMap<String, u32>,
    opening: Opening,
    hold: bool,
    animations: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            key: 0xa2,
            right_trigger: false,
            radius: 160,
            whitelist: HashSet::new(),
            process_keys: HashMap::new(),
            opening: Opening::Ring,
            hold: false,
            animations: crate::platform::animations_enabled(),
        }
    }
}
use crate::settings::get_ci as value;
fn integer(s: &Value, k: &str, d: i64) -> i64 {
    value(s, k).and_then(Value::as_i64).unwrap_or(d)
}
fn boolean(s: &Value, k: &str, d: bool) -> bool {
    value(s, k).and_then(Value::as_bool).unwrap_or(d)
}
pub fn valid_key(k: u32) -> bool {
    matches!(k,0xa0..=0xa5|0x20|0x09|0x41..=0x5a|0x30..=0x39|0x70..=0x87)
}
pub fn normalize_name(name: &str) -> String {
    let name = name.trim();
    let n = if name.to_ascii_lowercase().ends_with(".exe") {
        &name[..name.len() - 4]
    } else {
        name
    };
    if n.is_empty() || n.chars().any(|c| c < ' ' || "<>:\"/\\|?*".contains(c)) {
        String::new()
    } else {
        n.to_lowercase()
    }
}
pub fn normalize_executable_path(path: &str) -> String {
    normalize_name(path.rsplit(['\\', '/']).next().unwrap_or(path))
}
fn enum_number(s: &Value, key: &str, names: &[&str], default: i64) -> i64 {
    match value(s, key) {
        Some(Value::String(text)) => names
            .iter()
            .position(|n| n.eq_ignore_ascii_case(text))
            .map(|n| n as i64)
            .unwrap_or(default),
        Some(v) => v.as_i64().unwrap_or(default),
        None => default,
    }
}
impl Config {
    fn read(s: &Value) -> Self {
        let custom = integer(s, "DesktopRevealCustomKey", 0) as u32;
        let key = if valid_key(custom) {
            custom
        } else {
            match enum_number(
                s,
                "DesktopRevealActivationKey",
                &["LeftControl", "LeftAlt", "LeftShift"],
                0,
            ) {
                1 => 0xa4,
                2 => 0xa0,
                _ => 0xa2,
            }
        };
        let opening = match value(s, "DesktopRevealOpening") {
            Some(Value::String(text))
                if text.eq_ignore_ascii_case("PixelLens")
                    || text.eq_ignore_ascii_case("VoxelPortal") =>
            {
                3
            }
            _ => enum_number(
                s,
                "DesktopRevealOpening",
                &[
                    "Ring",
                    "GlassShatter",
                    "HoldToFront",
                    "PixelLens",
                    "SoftBlob",
                ],
                0,
            ),
        };
        let mut keys = HashMap::new();
        for rule in value(s, "DesktopRevealProcessKeys")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let name = value(rule, "ProcessName")
                .and_then(Value::as_str)
                .map(normalize_name)
                .unwrap_or_default();
            let key = integer(rule, "Key", 0) as u32;
            if !name.is_empty() && valid_key(key) {
                keys.insert(name, key);
            }
        }
        let whitelist = value(s, "DesktopRevealWhitelist")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(normalize_name)
            .filter(|s| !s.is_empty())
            .collect();
        Self {
            key,
            right_trigger: enum_number(s, "DesktopRevealTriggerButton", &["Middle", "Right"], 0)
                == 1,
            radius: (integer(s, "DesktopRevealRadius", 160) as i32).clamp(72, 640),
            whitelist,
            process_keys: keys,
            #[cfg(not(feature = "full"))]
            opening: Opening::Ring,
            #[cfg(feature = "full")]
            opening: match opening {
                1 => Opening::Glass,
                3 => Opening::PixelLens,
                4 => Opening::SoftBlob,
                _ => Opening::Ring,
            },
            hold: boolean(s, "DesktopRevealHoldToFront", false) || opening == 2,
            animations: crate::platform::animations_enabled(),
        }
    }
}

pub struct RevealEngine {
    input: RevealInput,
    config: Config,
    english: bool,
    worker: CaptureWorker,
    compatibility: passthrough::Passthrough,
    desktop_scene: std::sync::Arc<desktop_scene::DesktopScene>,
    interaction: Interaction,
    hold: hold::HoldToFront,
    active: bool,
    presented: bool,
    frame: Option<RevealFrame>,
    desktop: Option<Captured>,
    captures: HashMap<isize, Captured>,
    windows: Vec<WindowEntry>,
    widgets: Vec<isize>,
    widget_surfaces: HashMap<isize, WidgetSurface>,
    process_names: HashMap<u32, String>,
    generation: u64,
    next_scan: u64,
    next_capture: u64,
    desktop_dirty: bool,
    desktop_retry_full: bool,
    last_point: Point,
    motion_until: u64,
    last_frozen_at: u64,
    hover_until: u64,
    next_hover: u64,
    managed_hover_pending: bool,
    frame_revision: u64,
    sequence: u64,
    opened_at: Option<u64>,
    released_at: u64,
    last_failure: Option<String>,
    radius_change: Option<i32>,
    last_config_radius: i32,
    blob: openings::SoftBlob,
    glass: Option<openings::Glass>,
    glass_painter: Option<glass_painter::GlassPainter>,
    pixel_lens: Option<pixel_lens::PixelLens>,
    last_holes: u64,
    compatibility_requested: bool,
    native_target: Option<(native::DesktopTarget, Rect)>,
    last_scene_revision: u64,
    last_present_point: Point,
    last_present_radius: i32,
    last_present_opening: Opening,
    desktop_changes: Option<desktop_changes::DesktopChanges>,
    next_desktop_fallback: u64,
    retained_refreshed: bool,
    retain_windows: bool,
    shutting_down: bool,
    suspended: bool,
    force_ring: bool,
}
impl RevealEngine {
    pub fn new(data_dir: &Path) -> Result<Self, String> {
        Ok(Self {
            input: RevealInput::default(),
            config: Config::default(),
            english: std::fs::read_to_string(data_dir.join("language.txt"))
                .is_ok_and(|s| s.trim() == "en"),
            worker: CaptureWorker::new()?,
            compatibility: passthrough::Passthrough::new(data_dir)?,
            desktop_scene: Default::default(),
            interaction: Interaction::default(),
            hold: hold::HoldToFront::new(data_dir),
            active: false,
            presented: false,
            frame: None,
            desktop: None,
            captures: HashMap::new(),
            windows: Vec::new(),
            widgets: Vec::new(),
            widget_surfaces: HashMap::new(),
            process_names: HashMap::new(),
            generation: 0,
            next_scan: 0,
            next_capture: 0,
            desktop_dirty: true,
            desktop_retry_full: false,
            last_point: Point::default(),
            motion_until: 0,
            last_frozen_at: 0,
            hover_until: 0,
            next_hover: 0,
            managed_hover_pending: false,
            frame_revision: 0,
            sequence: 0,
            opened_at: None,
            released_at: 0,
            last_failure: None,
            radius_change: None,
            last_config_radius: 160,
            blob: openings::SoftBlob::default(),
            glass: None,
            glass_painter: None,
            pixel_lens: None,
            last_holes: 0,
            compatibility_requested: false,
            native_target: None,
            last_scene_revision: 0,
            last_present_point: Point::default(),
            last_present_radius: 0,
            last_present_opening: Opening::Ring,
            desktop_changes: None,
            next_desktop_fallback: 0,
            retained_refreshed: false,
            retain_windows: false,
            shutting_down: false,
            suspended: false,
            force_ring: false,
        })
    }
    pub fn set_force_ring(&mut self, force: bool) {
        self.force_ring = force;
    }
    pub fn input_handle(&self) -> RevealInput {
        self.input.clone()
    }
    pub fn is_active(&self) -> bool {
        self.active
    }
    pub fn is_presented(&self) -> bool {
        self.presented
    }
    pub fn render(&self) -> Option<&RevealFrame> {
        if self.presented {
            self.frame.as_ref()
        } else {
            None
        }
    }
    pub fn frame_revision(&self) -> u64 {
        self.frame_revision
    }
    pub fn take_radius_change(&mut self) -> Option<i32> {
        self.radius_change.take()
    }
    /// Include every open app widget; their plain-desktop pin state does not filter the reveal.
    pub fn set_widget_windows(&mut self, windows: &[isize]) {
        if self.widgets != windows {
            self.widgets = windows.to_vec();
            self.next_scan = 0;
        }
    }
    /// Supply the actual premultiplied layered surfaces; cloaked widgets need no capture round trip.
    /// `above_reveal` is true only when the true widget is visibly above the stage.
    pub fn set_widget_surfaces(&mut self, surfaces: Vec<WidgetSurface>) {
        let handles: Vec<_> = surfaces.iter().map(|s| s.handle).collect();
        self.set_widget_windows(&handles);
        self.widget_surfaces = surfaces
            .into_iter()
            .filter(|s| {
                s.width > 0
                    && s.height > 0
                    && s.pixels.len() == s.width as usize * s.height as usize * 4
            })
            .map(|s| (s.handle, s))
            .collect();
        for w in &mut self.windows {
            if let Some(s) = self.widget_surfaces.get(&w.handle) {
                w.bounds = s.bounds();
                w.ready = true;
            }
        }
    }
    pub fn is_holding_windows(&self) -> bool {
        self.hold.active()
    }
    pub fn is_trigger_key_down(&self) -> bool {
        self.input.is_trigger_key_down()
    }
    pub fn invalidate_desktop(&mut self) {
        self.desktop_dirty = true;
    }
    pub fn update(&mut self, settings: &Value, cursor: (i32, i32), dt: f64) -> Result<(), String> {
        if self.shutting_down || self.suspended {
            return Ok(());
        }
        let now = native::tick();
        let point = Point::from(cursor);
        let mut config = Config::read(settings);
        if self.force_ring {
            config.opening = Opening::Ring;
        }
        if config.radius == self.last_config_radius {
            config.radius = self.config.radius;
        } else {
            self.last_config_radius = config.radius;
        }
        if config.whitelist != self.config.whitelist {
            self.next_scan = 0;
        }
        self.config = config;
        self.interaction
            .set_desktop_revision(self.desktop.as_ref().map_or(0, |c| c.revision));
        let events = self.input.take_events();
        for event in events {
            match event {
                input::Event::Activate => self.activate(point, now),
                input::Event::Deactivate { .. } => self.deactivate(now),
                input::Event::Wheel(detents, p, resize) => {
                    if self.active {
                        if resize || !self.interaction.wheel(detents, p, &self.windows) {
                            self.config.radius = openings::step_radius(self.config.radius, detents);
                            self.radius_change = Some(self.config.radius);
                        }
                        self.next_capture = 0;
                    }
                }
                input::Event::NativeDesktopRelease => {
                    self.desktop_dirty = true;
                    self.next_capture = 0;
                    self.hover_until = now + 1000;
                }
                input::Event::NativePress(target, stamp) => {
                    if self.active {
                        self.interaction.native_press(target, stamp);
                    }
                }
                input::Event::Click(action, stamp) => {
                    if self.active || action == 2 {
                        self.interaction.pointer(
                            action,
                            stamp,
                            &mut self.windows,
                            &mut self.sequence,
                            self.desktop_scene.target_at(stamp.point),
                        );
                        if self.interaction.rescan {
                            self.interaction.rescan = false;
                            self.next_scan = 0;
                        }
                        self.desktop_dirty = true;
                        self.next_capture = now + 50;
                    }
                }
            }
        }
        if !self.input.is_active() && self.active {
            self.deactivate(now);
        }
        if !self.active {
            self.consume_capture_responses(false);
            if !self.retained_refreshed
                && self.desktop.is_some()
                && now.saturating_sub(self.released_at) >= 200
            {
                self.retained_refreshed = true;
                let desktop = self.desktop_scene.capture_host;
                if let Some(bounds) = native::raw_bounds(desktop) {
                    self.worker.request(Request {
                        desktop,
                        desktop_bounds: bounds,
                        windows: if self.retain_windows {
                            self.windows
                                .iter()
                                .filter(|w| !self.widget_surfaces.contains_key(&w.handle))
                                .map(|w| (w.handle, w.pid, w.bounds))
                                .collect()
                        } else {
                            Vec::new()
                        },
                        generation: self.generation,
                        capture_desktop: true,
                        requested_at: now,
                        desktop_update: None,
                    });
                }
            }
            if now.saturating_sub(self.released_at) > 3000 && self.desktop.is_some() {
                self.desktop = None;
                self.retain_windows = false;
                self.captures.clear();
                self.worker.release_all();
                self.generation = self.generation.wrapping_add(1);
                self.desktop_changes = None;
            }
            self.configure_input();
            return Ok(());
        }
        for detents in self.interaction.take_wheel_resizes() {
            self.config.radius = openings::step_radius(self.config.radius, detents);
            self.radius_change = Some(self.config.radius);
        }
        if point != self.last_point {
            self.motion_until = now + 120;
        }
        let moving = now < self.motion_until;
        self.last_point = point;
        self.scan_windows(now);
        self.hold.tick();
        let desktop_target = self.desktop_scene.target_at(point);
        let native_drag = self.input.native_drag();
        let pointer_over = if native_drag {
            false
        } else if crate::native::menu_owns_pointer(cursor) && !self.interaction.is_pressed() {
            self.interaction.clear_hover();
            true
        } else {
            self.interaction
                .move_pointer(point, &self.windows, desktop_target)
        };
        if self.interaction.rescan {
            self.interaction.rescan = false;
            self.next_scan = 0;
            self.scan_windows(now);
            self.next_scan = 0;
        }
        let follow_desktop_drag = native_drag || self.interaction.follows_desktop_drag();
        let managed_hover =
            !pointer_over && desktop_target.is_some_and(|t| self.desktop_scene.needs_native(t));
        let freeze_desktop =
            self.update_desktop_freeze(now, moving, follow_desktop_drag, managed_hover);
        if self.interaction.changed {
            self.interaction.changed = false;
            self.hover_until = now + 1000;
            self.next_hover = self.next_hover.min(now + 33);
        }
        if now < self.hover_until && now >= self.next_hover {
            self.next_hover = now + 33;
            self.desktop_dirty = true;
        }
        let desktop_window = self.desktop_scene.capture_host;
        if desktop_window != 0
            && self.desktop_changes.as_ref().is_none_or(|c| {
                c.desktop != desktop_window || c.providers != self.desktop_scene.providers
            })
        {
            self.desktop_changes = Some(desktop_changes::DesktopChanges::with_providers(
                desktop_window,
                &self.desktop_scene.providers,
            ));
            self.desktop_dirty = true;
        }
        if self.desktop_changes.as_ref().is_some_and(|m| m.is_due(now))
            || now >= self.next_desktop_fallback
        {
            if let Some(changes) = &self.desktop_changes {
                changes.acknowledge();
            }
            self.desktop_dirty = true;
            self.next_desktop_fallback = now + 30000;
        }
        self.consume_capture_responses(freeze_desktop);
        self.interaction
            .set_desktop_revision(self.desktop.as_ref().map_or(0, |c| c.revision));
        if now >= self.next_capture {
            let desktop = self.desktop_scene.capture_host;
            if let Some(bounds) = native::raw_bounds(desktop) {
                let matching_desktop = self
                    .desktop
                    .as_ref()
                    .is_some_and(|d| d.window == desktop && d.bounds == bounds);
                let capture_desktop = !matching_desktop || self.desktop_dirty && !freeze_desktop;
                self.worker.request(Request {
                    desktop,
                    desktop_bounds: bounds,
                    windows: self
                        .windows
                        .iter()
                        .filter(|w| !self.widget_surfaces.contains_key(&w.handle))
                        .map(|w| (w.handle, w.pid, w.bounds))
                        .chain(
                            self.desktop_scene
                                .panels
                                .iter()
                                .copied()
                                .filter(|(h, _, _)| !self.windows.iter().any(|w| w.handle == *h)),
                        )
                        .collect(),
                    generation: self.generation,
                    capture_desktop,
                    requested_at: now,
                    desktop_update: if follow_desktop_drag
                        && !self.desktop_retry_full
                        && self.last_present_radius == self.config.radius
                        && matching_desktop
                    {
                        self.frame.as_ref().map(|f| {
                            Rect::from_center(point, f.width as i32 / 2, f.height as i32 / 2)
                                .intersect(bounds)
                        })
                    } else {
                        None
                    },
                });
                if capture_desktop {
                    self.desktop_dirty = false;
                }
                let awaiting_exact_window = self.windows.iter().any(|w| {
                    if self.widget_surfaces.contains_key(&w.handle) {
                        return false;
                    }
                    match self.captures.get(&w.handle).filter(|c| c.pid == w.pid) {
                        None => true,
                        Some(c) if c.failure.is_none() => !matching_capture(c, w.pid, w.bounds),
                        Some(c) => c.failure.as_deref() == Some("Capturing window…"),
                    }
                });
                self.next_capture = now
                    + if awaiting_exact_window {
                        16
                    } else if self.interaction.is_pressed() || now < self.hover_until {
                        33
                    } else {
                        125
                    };
            } else {
                self.last_failure = Some("desktop-window".into());
            }
        }
        for w in &mut self.windows {
            w.ready = self.widget_surfaces.contains_key(&w.handle)
                || self
                    .captures
                    .get(&w.handle)
                    .is_some_and(|c| usable_capture(c, w.pid));
        }
        if self.desktop.is_some() {
            if self.opened_at.is_none() {
                self.opened_at = Some(now);
            }
            let elapsed = now.saturating_sub(self.opened_at.unwrap_or(now)) as f64 / 1000.0;
            let progress = if self.config.animations {
                openings::opening_progress(elapsed)
            } else {
                1.0
            };
            let radius = self.config.radius;
            let bounds = match self.config.opening {
                Opening::Ring => Rect::from_center(point, radius, radius),
                Opening::SoftBlob => {
                    let r = (radius as f64 * 1.4).ceil() as i32 + 2;
                    Rect::from_center(point, r, r)
                }
                Opening::Glass => Rect::from_center(point, radius + 150, radius + 150),
                Opening::PixelLens => {
                    if self.pixel_lens.is_none() {
                        self.pixel_lens = Some(pixel_lens::PixelLens::new(
                            point, radius, now as f64, now as i32,
                        ));
                    }
                    if let Some(lens) = self.pixel_lens.as_mut() {
                        lens.update(
                            point,
                            radius,
                            now as f64,
                            dt.max(0.001) * 1000.0,
                            self.config.animations,
                        );
                    }
                    pixel_lens::PixelLens::bounds(point, radius)
                }
            };
            let scene_revision = self.scene_revision();
            let stationary = self.presented
                && self.last_present_point == point
                && self.last_present_radius == radius
                && self.last_present_opening == self.config.opening
                && self.last_scene_revision == scene_revision;
            let glass_settled = self.config.opening == Opening::Glass
                && self
                    .glass
                    .as_ref()
                    .is_some_and(|g| g.is_settled(now as f64));
            let redraw = !(stationary
                && ((self.config.opening == Opening::Ring && progress >= 1.0) || glass_settled));
            if redraw {
                self.compose_frame(bounds, now);
                if let Some(frame) = self.frame.as_mut() {
                    match self.config.opening {
                        Opening::Ring => openings::circular(frame, radius, progress),
                        Opening::SoftBlob => {
                            self.blob
                                .update(point, radius, now as f64, self.config.animations);
                            self.blob.apply(frame, progress, self.config.animations);
                        }
                        Opening::Glass => {
                            if self.glass.is_none() {
                                self.glass_painter = Some(glass_painter::GlassPainter::new(point));
                                self.glass = Some(openings::Glass::new(
                                    point, radius, now as f64, now, None,
                                ));
                            } else if self
                                .glass
                                .as_ref()
                                .is_some_and(|g| !g.extent.contains_rect(bounds))
                            {
                                self.glass
                                    .as_mut()
                                    .unwrap()
                                    .rebase(point, radius, now as f64);
                                if let Some(p) = self.glass_painter.as_mut() {
                                    p.ensure_monitor(point);
                                    p.rebase();
                                }
                            }
                            if let Some(g) = self.glass.as_mut() {
                                g.update(point, radius, now as f64, dt.max(0.001) * 1000.0);
                                g.apply(frame, now as f64);
                                if let Some(p) = self.glass_painter.as_mut() {
                                    p.draw(frame, g, now as f64);
                                }
                                g.draw_dust(frame, now as f64);
                                g.draw_flash(frame, now as f64);
                            }
                        }
                        Opening::PixelLens => {
                            if let Some(lens) = self.pixel_lens.as_ref() {
                                lens.apply(frame);
                            }
                        }
                    }
                    self.presented = true;
                    self.frame_revision = self.frame_revision.wrapping_add(1);
                    self.last_scene_revision = scene_revision;
                    self.last_present_point = point;
                    self.last_present_radius = radius;
                    self.last_present_opening = self.config.opening;
                }
            }
        }
        let managed = desktop_target.filter(|target| {
            self.desktop_scene.needs_native(*target)
                && !pointer_over
                && !self.hold.active()
                && self.presented
        });
        if let Some(target) = managed {
            if now.saturating_sub(self.last_holes) >= 33 {
                self.last_holes = now;
                if let Some(frame) = &self.frame {
                    let spans =
                        passthrough::opaque_near(frame, point, native::monitor_bounds(point));
                    self.native_target = spans
                        .iter()
                        .find(|r| r.contains(point))
                        .map(|r| (target, *r));
                    self.compatibility_requested = true;
                    self.compatibility.update(
                        target.window,
                        self.desktop_scene.clone(),
                        spans,
                        self.windows.iter().map(|w| w.handle).collect(),
                    );
                }
            } else if self.native_target.is_some_and(|(old, _)| old != target) {
                self.native_target = None;
            }
        } else if self.compatibility_requested {
            self.native_target = None;
            self.compatibility.clear();
            self.compatibility_requested = false;
        }
        self.configure_input();
        Ok(())
    }
    fn update_desktop_freeze(
        &mut self,
        now: u64,
        moving: bool,
        follow_desktop_drag: bool,
        managed_hover: bool,
    ) -> bool {
        let freeze_desktop =
            moving && !follow_desktop_drag || self.interaction.freezes_desktop_updates();
        if freeze_desktop && self.desktop.is_some() {
            self.last_frozen_at = now;
        }
        if follow_desktop_drag {
            self.desktop_dirty = true;
            self.managed_hover_pending = false;
        } else if managed_hover {
            if moving {
                self.managed_hover_pending = true;
            } else if self.managed_hover_pending {
                self.managed_hover_pending = false;
                self.desktop_dirty = true;
            }
        } else {
            self.managed_hover_pending = false;
        }
        freeze_desktop
    }
    fn configure_input(&self) {
        self.input.configure(
            input::InputConfig {
                key: self.config.key,
                right_trigger: self.config.right_trigger,
                process_keys: self.config.process_keys.clone(),
            },
            self.windows.iter().map(|w| w.bounds).collect(),
            self.native_target,
        );
    }
    fn scene_revision(&self) -> u64 {
        let mut h = self.desktop.as_ref().map(|d| d.revision).unwrap_or(0);
        for &(handle, pid, bounds) in &self.desktop_scene.panels {
            if let Some(c) = self
                .captures
                .get(&handle)
                .filter(|c| usable_capture(c, pid))
            {
                for v in [
                    handle as u64,
                    bounds.left as u64,
                    bounds.top as u64,
                    c.bounds.width() as u64,
                    c.bounds.height() as u64,
                    c.revision,
                ] {
                    h = (h ^ v).wrapping_mul(1099511628211);
                }
            }
        }
        for w in &self.windows {
            let capture = self
                .captures
                .get(&w.handle)
                .filter(|c| usable_capture(c, w.pid));
            for v in [
                w.handle as u64,
                w.bounds.left as u64,
                w.bounds.top as u64,
                w.bounds.right as u64,
                w.bounds.bottom as u64,
                self.widget_surfaces
                    .get(&w.handle)
                    .map(|s| s.revision)
                    .or_else(|| capture.map(|c| c.revision))
                    .unwrap_or(0),
                capture.map_or(0, |c| {
                    ((c.bounds.width() as u64) << 32) ^ (c.bounds.height() as u64)
                }),
                self.widget_surfaces
                    .get(&w.handle)
                    .map_or(0, |s| s.above_reveal as u64),
            ] {
                h = (h ^ v).wrapping_mul(1099511628211);
            }
        }
        h
    }
    fn activate(&mut self, point: Point, now: u64) {
        if self.active {
            return;
        }
        self.active = true;
        self.presented = false;
        self.opened_at = None;
        self.last_point = point;
        self.glass = None;
        self.glass_painter = None;
        self.pixel_lens = None;
        self.blob = openings::SoftBlob::default();
        self.next_scan = 0;
        self.next_capture = 0;
        self.last_failure = None;
        self.desktop_dirty = true;
        self.managed_hover_pending = false;
        self.scan_windows(now);
        if self.config.hold {
            let windows = self.hold_windows();
            self.hold.begin(&windows);
        }
    }
    fn hold_windows(&mut self) -> Vec<WindowEntry> {
        let mut windows = self.windows.clone();
        for handle in native::windows() {
            if windows.iter().any(|w| w.handle == handle)
                || unsafe { native::IsWindowVisible(handle) == 0 }
                || native::is_desktop(handle)
            {
                continue;
            }
            let pid = native::process_id(handle);
            if pid == unsafe { native::GetCurrentProcessId() } {
                continue;
            }
            let name = self
                .process_names
                .entry(pid)
                .or_insert_with(|| {
                    native::process_name(pid)
                        .map(|s| normalize_name(&s))
                        .unwrap_or_default()
                })
                .clone();
            if !self.config.whitelist.contains(&name) {
                continue;
            }
            if let Some(bounds) = native::raw_bounds(handle) {
                windows.push(WindowEntry {
                    handle,
                    pid,
                    name,
                    bounds,
                    activated: 0,
                    first_seen: 0,
                    widget: false,
                    ready: false,
                });
            }
        }
        windows
    }
    fn store_window_capture(&mut self, capture: Captured) {
        if capture.pixels.is_empty()
            && capture.failure.as_deref() == Some("Capturing window…")
            && self.captures.get(&capture.window).is_some_and(|old| {
                old.pid == capture.pid && old.failure.is_none() && !old.pixels.is_empty()
            })
        {
            return;
        }
        self.captures.insert(capture.window, capture);
    }
    fn consume_capture_responses(&mut self, freeze_desktop: bool) {
        while let Some(response) = self.worker.next_response() {
            let bounds = response
                .desktop
                .as_ref()
                .and_then(|_| native::raw_bounds(self.desktop_scene.capture_host));
            self.accept_capture_response(response, bounds, freeze_desktop);
        }
    }
    fn accept_capture_response(
        &mut self,
        response: Response,
        bounds: Option<Rect>,
        freeze_desktop: bool,
    ) {
        if response.generation != self.generation {
            return;
        }
        if let Some(desktop) = response.desktop {
            self.accept_desktop_response(desktop, bounds, freeze_desktop);
        }
        for frame in response.windows {
            self.store_window_capture(frame);
        }
    }
    fn accept_desktop_response(
        &mut self,
        response: DesktopResponse,
        bounds: Option<Rect>,
        freeze_desktop: bool,
    ) {
        if response.window != self.desktop_scene.capture_host || Some(response.bounds) != bounds {
            self.desktop_dirty = true;
            self.desktop_retry_full = true;
            return;
        }
        let matching_snapshot = self
            .desktop
            .as_ref()
            .is_some_and(|d| d.window == response.window && d.bounds == response.bounds);
        if self.active
            && matching_snapshot
            && (freeze_desktop || response.requested_at <= self.last_frozen_at)
        {
            self.desktop_dirty = true;
            self.desktop_retry_full |= !response.is_patch;
            return;
        }
        if let Some(image) = response.capture {
            if image.window == response.window
                && usable_capture(&image, image.pid)
                && if response.is_patch {
                    matching_snapshot
                        && self.desktop.as_ref().is_some_and(|d| {
                            d.pid == image.pid && d.bounds.contains_rect(image.bounds)
                        })
                } else {
                    image.bounds == response.bounds
                }
            {
                publish_desktop(&mut self.desktop, image, response.is_patch);
                if !response.is_patch {
                    self.desktop_retry_full = false;
                    self.last_failure = None;
                }
                return;
            }
            self.last_failure = image.failure.or_else(|| Some("desktop-image".into()));
        } else {
            self.last_failure = Some("desktop-image".into());
        }
        // A later successful patch cannot satisfy a missing full refresh.
        self.desktop_dirty = true;
        self.desktop_retry_full = true;
    }
    fn deactivate(&mut self, now: u64) {
        let was_presented = self.presented;
        self.active = false;
        self.native_target = None;
        self.presented = false;
        self.retain_windows = was_presented && self.desktop.is_some();
        self.managed_hover_pending = false;
        self.released_at = now;
        self.retained_refreshed = false;
        self.interaction.cancel();
        self.hold.end();
        if self.compatibility_requested {
            self.compatibility.clear_wait(50);
            self.compatibility_requested = false;
        }
        self.glass = None;
        self.glass_painter = None;
        self.pixel_lens = None;
        self.opened_at = None;
        if !self.retain_windows {
            self.worker.release_windows();
            self.generation = self.generation.wrapping_add(1);
        }
    }
    fn scan_windows(&mut self, now: u64) {
        if now < self.next_scan {
            return;
        }
        self.next_scan = now + 50;
        let mut next = Vec::new();
        let pid = unsafe { native::GetCurrentProcessId() };
        let z_order = native::windows();
        self.desktop_scene = std::sync::Arc::new(desktop_scene::DesktopScene::scan(&z_order));
        for handle in z_order {
            let process = native::process_id(handle);
            let widget = self.widgets.contains(&handle)
                || self.widgets.iter().any(|w| {
                    let mut owner = handle;
                    for _ in 0..16 {
                        owner = unsafe { native::GetWindow(owner, 4) };
                        if owner == *w {
                            return true;
                        }
                        if owner == 0 {
                            break;
                        }
                    }
                    false
                });
            if process == pid && !widget {
                continue;
            }
            let name = if widget {
                "InterestingMouse".to_string()
            } else {
                if self.config.whitelist.is_empty() {
                    continue;
                }
                if !self.process_names.contains_key(&process) {
                    if let Some(n) = native::process_name(process) {
                        self.process_names.insert(process, normalize_name(&n));
                    }
                }
                let Some(name) = self.process_names.get(&process) else {
                    continue;
                };
                if !self.config.whitelist.contains(name) {
                    continue;
                }
                name.clone()
            };
            if native::is_desktop(handle)
                || name == "wps" && native::class(handle) == "KLiteMainWindowShadowBorder"
            {
                continue;
            }
            let Some(bounds) = self
                .widget_surfaces
                .get(&handle)
                .map(WidgetSurface::bounds)
                .or_else(|| native::bounds(handle))
            else {
                continue;
            };
            let previous = self
                .windows
                .iter()
                .find(|w| w.handle == handle && w.pid == process);
            next.push(WindowEntry {
                handle,
                pid: process,
                name,
                bounds,
                activated: previous.map(|w| w.activated).unwrap_or(0),
                first_seen: previous.map(|w| w.first_seen).unwrap_or(now),
                widget,
                ready: self.widget_surfaces.contains_key(&handle)
                    || self
                        .captures
                        .get(&handle)
                        .is_some_and(|c| usable_capture(c, process)),
            });
        }
        next.sort_by(|a, b| b.widget.cmp(&a.widget).then(b.activated.cmp(&a.activated)));
        let live: HashSet<_> = next.iter().map(|w| w.handle).collect();
        self.captures.retain(|h, _| {
            live.contains(h)
                || self
                    .desktop_scene
                    .panels
                    .iter()
                    .any(|(panel, _, _)| h == panel)
        });
        self.windows = next;
    }
    fn compose_frame(&mut self, bounds: Rect, now: u64) {
        let active = match self.config.opening {
            Opening::PixelLens => self.pixel_lens.as_ref().map(|v| v.active_bounds(bounds)),
            _ => None,
        };
        let clip = active.unwrap_or(bounds).intersect(bounds);
        let w = bounds.width() as u32;
        let h = bounds.height() as u32;
        if w == 0 || h == 0 {
            return;
        }
        let mut frame = self
            .frame
            .take()
            .filter(|f| f.width == w && f.height == h)
            .unwrap_or_else(|| RevealFrame {
                width: w,
                height: h,
                pixels: vec![0; w as usize * h as usize * 4],
                x: bounds.left,
                y: bounds.top,
                active_bounds: None,
            });
        let old_active = frame
            .active_bounds
            .map(|r| Rect {
                left: r.left,
                top: r.top,
                right: r.right,
                bottom: r.bottom,
            })
            .unwrap_or(frame.bounds());
        clear_frame_rect(&mut frame, old_active);
        frame.x = bounds.left;
        frame.y = bounds.top;
        frame.active_bounds = active.map(|r| crate::platform::Rect {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        });
        if let Some(desktop) = &self.desktop {
            copy_capture(&mut frame, desktop, desktop.bounds, false);
        }
        for &(panel, pid, bounds) in self.desktop_scene.panels.iter().rev() {
            if self.windows.iter().any(|w| w.handle == panel) {
                continue;
            }
            if let Some(image) = self.captures.get(&panel).filter(|c| usable_capture(c, pid)) {
                copy_capture(&mut frame, image, bounds, image.premultiplied);
            }
        }
        for e in self.windows.iter().rev() {
            if !e.bounds.intersects(clip) {
                continue;
            }
            if let Some(surface) = self.widget_surfaces.get(&e.handle) {
                if !surface.above_reveal {
                    let capture = Captured {
                        window: e.handle,
                        pid: e.pid,
                        bounds: surface.bounds(),
                        pixels: surface.pixels.clone(),
                        revision: surface.revision,
                        failure: None,
                        premultiplied: true,
                    };
                    copy_capture(&mut frame, &capture, capture.bounds, true);
                }
                continue;
            }
            if let Some(c) = self
                .captures
                .get(&e.handle)
                .filter(|c| usable_capture(c, e.pid))
            {
                copy_capture(&mut frame, c, e.bounds, c.premultiplied);
            } else {
                let raw_failure = self
                    .captures
                    .get(&e.handle)
                    .filter(|c| c.pid == e.pid)
                    .and_then(|c| c.failure.as_deref());
                if raw_failure.is_none_or(|msg| msg == "Capturing window…")
                    && now.saturating_sub(e.first_seen) < 250
                {
                    continue;
                }
                let r = e.bounds.intersect(clip);
                for y in r.top..r.bottom {
                    for x in r.left..r.right {
                        let i =
                            (((y - bounds.top) as u32 * w + (x - bounds.left) as u32) * 4) as usize;
                        frame.pixels[i..i + 4].copy_from_slice(&[242, 242, 242, 255]);
                    }
                }
                let failure = raw_failure.unwrap_or("Capturing window…");
                let failure = if self.english {
                    failure.to_string()
                } else {
                    failure
                        .replace("Window capture unavailable", "窗口捕获不可用")
                        .replace("Window image unavailable", "窗口画面暂不可用")
                        .replace("Capturing window…", "正在获取窗口画面…")
                };
                if let Ok(mut label) =
                    crate::platform::Canvas::new(r.width() as u32, r.height() as u32)
                {
                    label.clear(0xfff2f2f2);
                    let (font, size, bold) = native::message_font(Point {
                        x: r.left,
                        y: r.top,
                    });
                    label.text_layout(
                        0.0,
                        0.0,
                        r.width() as f32,
                        r.height() as f32,
                        &format!("{}\n{}", e.name, failure),
                        size,
                        0xff464646,
                        bold,
                        &font,
                        0,
                        0,
                        0,
                        0,
                    );
                    label.flush();
                    for y in 0..r.height() as usize {
                        let target = (((r.top - bounds.top) as usize + y) * w as usize
                            + (r.left - bounds.left) as usize)
                            * 4;
                        let source = y * r.width() as usize * 4;
                        frame.pixels[target..target + r.width() as usize * 4].copy_from_slice(
                            &label.pixels[source..source + r.width() as usize * 4],
                        );
                    }
                }
            }
        }
        if !matches!(self.config.opening, Opening::Glass | Opening::PixelLens) {
            self.interaction.draw_ghost(&mut frame);
        }
        self.frame = Some(frame);
    }
    pub fn cancel(&mut self) {
        self.input.cancel();
        self.retain_windows = false;
        self.deactivate(native::tick());
        self.worker.release_windows();
        self.generation = self.generation.wrapping_add(1);
    }
    pub fn set_suspended(&mut self, suspended: bool) {
        if self.suspended == suspended {
            return;
        }
        self.suspended = suspended;
        self.input.set_suspended(suspended);
        if suspended {
            self.cancel();
            self.worker.release_all();
            self.frame = None;
            self.desktop = None;
            self.retain_windows = false;
            self.captures.clear();
            self.desktop_changes = None;
        } else {
            self.desktop_dirty = true;
            self.next_capture = 0;
            self.next_scan = 0;
        }
    }
    pub fn shutdown(&mut self) {
        if self.shutting_down {
            return;
        }
        self.cancel();
        // The host still owns the hook while its pointer presenter is stopping.
        // Do not accept a fresh gesture after the final rendering update.
        self.input.set_suspended(true);
        self.shutting_down = true;
        self.worker.release_all();
        self.frame = None;
        self.desktop = None;
        self.retain_windows = false;
        self.captures.clear();
    }
    pub fn recover_compatibility(data_dir: &Path) -> usize {
        passthrough::recover(&data_dir.join("rust-desktop-passthrough-ledger.json"))
            + hold::recover(&data_dir.join("rust-desktop-hold-ledger.json"))
    }
}
impl Drop for RevealEngine {
    fn drop(&mut self) {
        self.shutdown();
    }
}
fn matches_hung_owner(doc: &Value, (pid, start): (u32, u64)) -> bool {
    doc["owner"].as_u64() == Some(pid as u64) && doc["start"].as_u64() == Some(start)
}

/// Only the watchdog for this exact process may restore its still-live windows.
pub(crate) fn restore_hung_windows(data_dir: &Path, parent: u32) -> usize {
    let Some(start) = native::process_start(parent) else {
        return 0;
    };
    let owner = Some((parent, start));
    passthrough::recover_for(
        &data_dir.join("rust-desktop-passthrough-ledger.json"),
        owner,
    ) + hold::recover_for(&data_dir.join("rust-desktop-hold-ledger.json"), owner)
}

pub fn restore_orphaned_windows(data_dir: &Path) -> usize {
    RevealEngine::recover_compatibility(data_dir)
}
fn clear_frame_rect(frame: &mut RevealFrame, rect: Rect) {
    let rect = rect.intersect(frame.bounds());
    if rect.is_empty() {
        return;
    }
    for y in rect.top..rect.bottom {
        let at =
            (((y - frame.y) as usize) * frame.width as usize + (rect.left - frame.x) as usize) * 4;
        frame.pixels[at..at + rect.width() as usize * 4].fill(0);
    }
}
fn publish_desktop(snapshot: &mut Option<Captured>, mut next: Captured, patch: bool) -> bool {
    if next.pixels.len() != next.bounds.width() as usize * next.bounds.height() as usize * 4 {
        return false;
    }
    let revision = snapshot.as_ref().map_or(0, |s| s.revision);
    if patch {
        let Some(previous) = snapshot.as_mut().filter(|p| {
            p.window == next.window && p.pid == next.pid && p.bounds.contains_rect(next.bounds)
        }) else {
            return false;
        };
        let row_bytes = next.bounds.width() as usize * 4;
        let stride = previous.bounds.width() as usize * 4;
        let start = (next.bounds.top - previous.bounds.top) as usize * stride
            + (next.bounds.left - previous.bounds.left) as usize * 4;
        let changed = (0..next.bounds.height() as usize).any(|y| {
            previous.pixels[start + y * stride..start + y * stride + row_bytes]
                != next.pixels[y * row_bytes..(y + 1) * row_bytes]
        });
        if !changed {
            return false;
        }
        let pixels = std::sync::Arc::make_mut(&mut previous.pixels);
        for y in 0..next.bounds.height() as usize {
            pixels[start + y * stride..start + y * stride + row_bytes]
                .copy_from_slice(&next.pixels[y * row_bytes..(y + 1) * row_bytes]);
        }
        previous.revision = revision.wrapping_add(1);
        true
    } else {
        if snapshot.as_ref().is_some_and(|p| {
            p.window == next.window
                && p.pid == next.pid
                && p.bounds == next.bounds
                && p.pixels == next.pixels
        }) {
            return false;
        }
        next.revision = revision.wrapping_add(1);
        *snapshot = Some(next);
        true
    }
}
fn usable_capture(c: &Captured, pid: u32) -> bool {
    c.pid == pid
        && c.failure.is_none()
        && c.bounds.width() > 0
        && c.bounds.height() > 0
        && c.pixels.len() == c.bounds.width() as usize * c.bounds.height() as usize * 4
}
fn matching_capture(c: &Captured, pid: u32, bounds: Rect) -> bool {
    usable_capture(c, pid)
        && c.bounds.width() == bounds.width()
        && c.bounds.height() == bounds.height()
}
fn copy_capture(frame: &mut RevealFrame, c: &Captured, bounds: Rect, alpha: bool) {
    let active = frame
        .active_bounds
        .map(|r| Rect {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        })
        .unwrap_or(frame.bounds());
    let clip = frame.bounds().intersect(bounds).intersect(active);
    let sw = c.bounds.width();
    let sh = c.bounds.height();
    let dw = bounds.width();
    let dh = bounds.height();
    if clip.is_empty()
        || sw <= 0
        || sh <= 0
        || dw <= 0
        || dh <= 0
        || c.pixels.len() != sw as usize * sh as usize * 4
    {
        return;
    }
    let fw = frame.width as usize;
    let sw_usize = sw as usize;
    if sw == dw && sh == dh {
        if !alpha {
            let row_bytes = clip.width() as usize * 4;
            for y in clip.top..clip.bottom {
                let source =
                    ((y - bounds.top) as usize * sw_usize + (clip.left - bounds.left) as usize) * 4;
                let dest = ((y - frame.y) as usize * fw + (clip.left - frame.x) as usize) * 4;
                let dst_row = &mut frame.pixels[dest..dest + row_bytes];
                dst_row.copy_from_slice(&c.pixels[source..source + row_bytes]);
                for d in dst_row.chunks_exact_mut(4) {
                    d[3] = 255;
                }
            }
            return;
        }
        for y in clip.top..clip.bottom {
            for x in clip.left..clip.right {
                let source =
                    ((y - bounds.top) as usize * sw_usize + (x - bounds.left) as usize) * 4;
                let dest = ((y - frame.y) as usize * fw + (x - frame.x) as usize) * 4;
                let s = &c.pixels[source..source + 4];
                let d = &mut frame.pixels[dest..dest + 4];
                let a = s[3] as u32;
                for i in 0..3 {
                    d[i] = (s[i] as u32 + (d[i] as u32 * (255 - a) + 127) / 255).min(255) as u8;
                }
                d[3] = (a + (d[3] as u32 * (255 - a) + 127) / 255).min(255) as u8;
            }
        }
        return;
    }
    for y in clip.top..clip.bottom {
        let sy =
            (((y - bounds.top) as i64 * sh as i64) / dh as i64).clamp(0, (sh - 1) as i64) as usize;
        for x in clip.left..clip.right {
            let sx = (((x - bounds.left) as i64 * sw as i64) / dw as i64).clamp(0, (sw - 1) as i64)
                as usize;
            let source = (sy * sw_usize + sx) * 4;
            let dest = ((y - frame.y) as usize * fw + (x - frame.x) as usize) * 4;
            let s = &c.pixels[source..source + 4];
            let d = &mut frame.pixels[dest..dest + 4];
            if !alpha {
                d[..3].copy_from_slice(&s[..3]);
                d[3] = 255;
            } else {
                let a = s[3] as u32;
                for i in 0..3 {
                    d[i] = (s[i] as u32 + (d[i] as u32 * (255 - a) + 127) / 255).min(255) as u8;
                }
                d[3] = (a + (d[3] as u32 * (255 - a) + 127) / 255).min(255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn new_profile_uses_left_control_and_right_button() {
        let config = Config::read(&crate::settings::defaults());
        assert_eq!(config.key, 0xa2);
        assert!(config.right_trigger);
    }

    #[test]
    fn settings_preserve_key_rules_and_old_hold_migration() {
        let c = Config::read(
            &serde_json::json!({"DesktopRevealOpening":"HoldToFront","DesktopRevealCustomKey":65,"DesktopRevealWhitelist":[" Explorer.EXE ","wps","bad/name"],"DesktopRevealProcessKeys":[{"ProcessName":"a.exe","Key":66},{"ProcessName":"A","Key":67}]}),
        );
        assert_eq!(c.key, 65);
        assert!(c.hold);
        assert_eq!(c.opening, Opening::Ring);
        assert_eq!(c.whitelist.len(), 2);
        assert_eq!(c.process_keys["a"], 67);
    }
    #[test]
    fn negative_screen_coordinate_pack() {
        let p = Point { x: -1900, y: -500 };
        let packed = native::pack(p) as u32;
        assert_eq!(packed as u16 as i16 as i32, p.x);
        assert_eq!((packed >> 16) as u16 as i16 as i32, p.y);
    }
}

#[cfg(all(test, not(feature = "full")))]
mod lite_tests {
    use super::*;
    #[test]
    fn lite_retains_full_settings_after_radius_save() {
        let home = std::env::temp_dir().join(format!("im-lite-save-{}", std::process::id()));
        let mut s = crate::settings::Settings::load(home.clone()).unwrap();
        s.data["desktopRevealOpening"] = serde_json::json!(4);
        s.data["desktopRevealRadius"] = serde_json::json!(234);
        s.data["desktopRevealCustomKey"] = serde_json::json!(65);
        s.data["desktopRevealWhitelist"] = serde_json::json!(["explorer"]);
        s.data["desktopNote"]["text"] = serde_json::json!("synthetic note");
        s.save().unwrap();
        let mut reopened = crate::settings::Settings::load(home.clone()).unwrap();
        let c = Config::read(&reopened.data);
        assert_eq!(c.opening, Opening::Ring);
        assert_eq!(c.radius, 234);
        assert_eq!(c.key, 65);
        assert!(c.whitelist.contains(&"explorer".to_string()));
        let mut expected = reopened.data.clone();
        expected["desktopRevealRadius"] = serde_json::json!(244);
        reopened.data["desktopRevealRadius"] = serde_json::json!(244);
        reopened.save().unwrap();
        let saved = crate::settings::Settings::load(home.clone()).unwrap();
        assert_eq!(saved.data["desktopRevealOpening"], "SoftBlob");
        assert_eq!(saved.data["desktopNote"]["text"], "synthetic note");
        assert_eq!(saved.data, expected);
        std::fs::remove_file(home.join("settings.json")).unwrap();
        let last_good = home.join("settings.json.last-good");
        if last_good.exists() {
            std::fs::remove_file(last_good).unwrap();
        }
        std::fs::remove_dir(home).unwrap();
    }
}
