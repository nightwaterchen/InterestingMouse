//! Hook-facing state: no image rendering or cross-process message waits here.
use super::{native, Point, Rect};
use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
};

#[derive(Clone, Debug, Default)]
pub struct Decision {
    pub suppress: bool,
    pub activated: bool,
    pub deactivated: bool,
    pub detents: i32,
    pub resize: bool,
    pub click: u32,
    pub release_key: bool,
}
#[derive(Default)]
pub struct InputState {
    pub active: bool,
    pub activation_key: u32,
    pub isolated_key: u32,
    pub trigger_suppressed: bool,
    pub left_suppressed: bool,
    native_left: bool,
    resize_suppressed: bool,
    resize_down: bool,
    wheel_resize: bool,
    remainder: i32,
}
impl InputState {
    pub fn trigger_down(
        &mut self,
        key_down: bool,
        key: u32,
        input_blocked: impl FnOnce() -> bool,
    ) -> Decision {
        if self.trigger_suppressed {
            return Decision {
                suppress: true,
                ..Default::default()
            };
        }
        // Probe only a fresh shortcut, before swallowing input or releasing its key.
        // An existing gesture still owns its matching button/key releases.
        if !key_down || input_blocked() {
            return Decision::default();
        }
        self.active = true;
        self.activation_key = key;
        self.trigger_suppressed = true;
        self.remainder = 0;
        let release = key != 0 && self.isolated_key != key;
        if release {
            self.isolated_key = key;
        }
        Decision {
            suppress: true,
            activated: true,
            release_key: release,
            ..Default::default()
        }
    }
    pub fn trigger_up(&mut self) -> Decision {
        if !self.trigger_suppressed {
            return Decision::default();
        }
        let active = self.active;
        self.active = false;
        self.trigger_suppressed = false;
        self.remainder = 0;
        Decision {
            suppress: true,
            deactivated: active,
            ..Default::default()
        }
    }
    pub fn resize_button(&mut self, down: bool) -> Decision {
        self.resize_down = down;
        if down {
            if self.active {
                self.resize_suppressed = true;
            }
            Decision {
                suppress: self.resize_suppressed,
                ..Default::default()
            }
        } else {
            let suppress = self.resize_suppressed;
            self.resize_suppressed = false;
            Decision {
                suppress,
                ..Default::default()
            }
        }
    }
    pub fn wheel(&mut self, delta: i32, physical_resize: bool) -> Decision {
        if !self.active {
            return Decision::default();
        }
        let resize = self.resize_down || physical_resize;
        if resize != self.wheel_resize {
            self.remainder = 0;
        }
        self.wheel_resize = resize;
        self.remainder += delta;
        let detents = self.remainder / 120;
        self.remainder %= 120;
        Decision {
            suppress: true,
            detents,
            resize,
            ..Default::default()
        }
    }
    pub fn left_down(&mut self, pass: bool) -> Decision {
        if self.left_suppressed {
            return Decision {
                suppress: true,
                ..Default::default()
            };
        }
        if self.native_left {
            return Decision::default();
        }
        self.native_left = self.active && pass;
        if !self.active || pass {
            return Decision::default();
        }
        self.left_suppressed = true;
        Decision {
            suppress: true,
            click: 1,
            ..Default::default()
        }
    }
    pub fn left_up(&mut self) -> Decision {
        self.native_left = false;
        if !self.left_suppressed {
            return Decision::default();
        }
        self.left_suppressed = false;
        Decision {
            suppress: true,
            click: 2,
            ..Default::default()
        }
    }
    pub fn key(&mut self, vk: u32, down: bool, own: bool) -> bool {
        if own || vk == 0 || vk != self.isolated_key {
            return false;
        }
        if !down {
            self.isolated_key = 0;
        }
        true
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ClickStamp {
    pub point: Point,
    pub time: u64,
}
impl ClickStamp {
    fn now(point: Point) -> Self {
        Self {
            point,
            time: native::tick(),
        }
    }
    pub fn follows(self, previous: Self) -> bool {
        self.time.saturating_sub(previous.time) <= unsafe { native::GetDoubleClickTime() } as u64
            && self.point.x.abs_diff(previous.point.x)
                <= (unsafe { native::GetSystemMetrics(36) }.max(2) / 2) as u32
            && self.point.y.abs_diff(previous.point.y)
                <= (unsafe { native::GetSystemMetrics(37) }.max(2) / 2) as u32
    }
}
#[derive(Clone, Debug)]
pub enum Event {
    Activate,
    Deactivate {
        #[cfg_attr(not(test), allow(dead_code))]
        aborted: bool,
    },
    Wheel(i32, Point, bool),
    Click(u32, ClickStamp),
    NativePress(native::DesktopTarget, ClickStamp),
    NativeDesktopRelease,
}
#[derive(Clone)]
pub struct InputConfig {
    pub key: u32,
    pub right_trigger: bool,
    pub process_keys: HashMap<String, u32>,
}
impl Default for InputConfig {
    fn default() -> Self {
        Self {
            key: 0xa2,
            right_trigger: false,
            process_keys: HashMap::new(),
        }
    }
}
#[derive(Default)]
struct Shared {
    state: InputState,
    config: InputConfig,
    events: VecDeque<Event>,
    gesture_right: bool,
    last_forwarded: Option<ClickStamp>,
    processes: HashMap<u32, String>,
    protected: Vec<Rect>,
    native_target: Option<(native::DesktopTarget, Rect)>,
    suspended: bool,
}
impl Shared {
    fn cancel(&mut self) {
        // The engine may already own a forwarded press even after the hook
        // has received the trigger release. Let it cancel that interaction.
        let interrupted = self.state.active || !self.events.is_empty();
        self.state.active = false;
        self.state.remainder = 0;
        self.events.clear();
        self.last_forwarded = None;
        self.native_target = None;
        if interrupted {
            self.events.push_back(Event::Deactivate { aborted: true });
        }
    }
    fn left_press(
        &mut self,
        point: Point,
        hit: impl FnOnce(native::DesktopTarget) -> bool,
    ) -> Decision {
        if !self.state.active || self.state.left_suppressed || self.state.native_left {
            return self.state.left_down(false);
        }
        let stamp = ClickStamp::now(point);
        // Windows cannot join a physical press to a down message we forwarded.
        let follow_forwarded = self
            .last_forwarded
            .is_some_and(|first| stamp.follows(first));
        let native = self.native_target.filter(|(target, opaque)| {
            !follow_forwarded
                && opaque.contains(point)
                && !self.protected.iter().any(|r| r.contains(point))
                && hit(*target)
        });
        let decision = self.state.left_down(native.is_some());
        if let Some((target, _)) = native {
            self.last_forwarded = None;
            self.events.push_back(Event::NativePress(target, stamp));
        } else {
            self.last_forwarded = Some(stamp);
            self.events.push_back(Event::Click(decision.click, stamp));
        }
        decision
    }
}
/// Clone this for the input thread. Its methods only hold a small state lock.
#[derive(Clone, Default)]
pub struct RevealInput {
    shared: Arc<Mutex<Shared>>,
}
impl RevealInput {
    pub fn is_trigger_key_down(&self) -> bool {
        let Ok(mut s) = self.shared.lock() else {
            return false;
        };
        if s.suspended {
            return false;
        }
        let global_key = s.config.key;
        let effective = if s.state.trigger_suppressed && s.state.activation_key != 0 {
            s.state.activation_key
        } else if s.config.process_keys.is_empty() {
            global_key
        } else {
            let pid = native::process_id(unsafe { native::GetForegroundWindow() });
            if !s.processes.contains_key(&pid) {
                if let Some(name) = native::process_name(pid) {
                    s.processes.insert(pid, name.to_lowercase());
                }
            }
            s.processes
                .get(&pid)
                .and_then(|name| s.config.process_keys.get(name))
                .copied()
                .unwrap_or(global_key)
        };
        let check = |k: u32| k != 0 && (s.state.isolated_key == k || native::key_down(k as i32));
        check(effective) || (effective != global_key && check(global_key))
    }
    pub fn handle_mouse(
        &self,
        message: u32,
        flags: u32,
        mouse_data: u32,
        point: (i32, i32),
    ) -> bool {
        if flags & 1 != 0 {
            return false;
        }
        let point = Point::from(point);
        let Ok(mut s) = self.shared.lock() else {
            return false;
        };
        if s.suspended {
            return false;
        }
        let trigger = if s.state.trigger_suppressed || s.state.resize_suppressed {
            s.gesture_right
        } else {
            s.config.right_trigger
        };
        let trigger_message = if trigger { 0x204 } else { 0x207 };
        let d = match message {
            0x204 | 0x207 => {
                if message == trigger_message {
                    let key = if s.state.trigger_suppressed {
                        s.state.activation_key
                    } else if s.config.process_keys.is_empty() {
                        s.config.key
                    } else {
                        let pid = native::process_id(unsafe { native::GetForegroundWindow() });
                        if !s.processes.contains_key(&pid) {
                            if let Some(name) = native::process_name(pid) {
                                s.processes.insert(pid, name.to_lowercase());
                            }
                        }
                        s.processes
                            .get(&pid)
                            .and_then(|name| s.config.process_keys.get(name))
                            .copied()
                            .unwrap_or(s.config.key)
                    };
                    let down = s.state.isolated_key == key || native::key_down(key as i32);
                    let d = s
                        .state
                        .trigger_down(down, key, crate::native::reveal_input_blocked);
                    if d.activated {
                        s.gesture_right = trigger;
                        s.native_target = None;
                        s.last_forwarded = None;
                    }
                    d
                } else {
                    s.state.resize_button(true)
                }
            }
            0x205 | 0x208 => {
                if message == trigger_message + 1 {
                    s.state.trigger_up()
                } else {
                    s.state.resize_button(false)
                }
            }
            0x201 => s.left_press(point, |target| {
                (unsafe { native::WindowFromPoint(point) } == target.window)
                    && native::process_id(target.window) == target.pid
            }),
            0x202 => {
                if s.state.active && s.state.native_left {
                    s.events.push_back(Event::NativeDesktopRelease);
                }
                s.state.left_up()
            }
            0x20a => {
                let resize = native::key_down(if trigger { 4 } else { 2 });
                s.state.wheel((mouse_data >> 16) as i16 as i32, resize)
            }
            _ => return false,
        };
        if d.activated {
            s.events.push_back(Event::Activate);
        }
        if d.deactivated {
            s.events.push_back(Event::Deactivate { aborted: false });
        }
        if d.detents != 0 {
            s.events.push_back(Event::Wheel(d.detents, point, d.resize));
        }
        if d.click == 2 {
            s.events
                .push_back(Event::Click(d.click, ClickStamp::now(point)));
        }
        let key = s.state.activation_key;
        drop(s);
        if d.release_key && !native::release_key(key) {
            if let Ok(mut s) = self.shared.lock() {
                if s.state.isolated_key == key {
                    s.state.isolated_key = 0;
                }
            }
        }
        d.suppress
    }
    pub fn handle_key(&self, vk: u32, down: bool, injected: bool) -> bool {
        let Ok(mut s) = self.shared.lock() else {
            return false;
        };
        let suppress = s.state.key(vk, down, injected);
        if !injected && !down && s.state.active && vk == s.state.activation_key {
            s.state.active = false;
            s.events.push_back(Event::Deactivate { aborted: false });
        }
        suppress
    }
    pub(super) fn native_drag(&self) -> bool {
        self.shared
            .lock()
            .is_ok_and(|s| s.state.active && s.state.native_left)
    }
    pub fn is_active(&self) -> bool {
        self.shared.lock().map(|s| s.state.active).unwrap_or(false)
    }
    // The hook only needs a wake hint for motion. Presses and releases
    // still use the authoritative state under the lock.
    pub(crate) fn wants_mouse_move(&self) -> bool {
        self.shared.try_lock().map_or(true, |s| s.state.active)
    }
    pub fn set_suspended(&self, suspended: bool) {
        if let Ok(mut s) = self.shared.lock() {
            s.suspended = suspended;
            if suspended {
                s.state = InputState::default();
                s.events.clear();
                s.last_forwarded = None;
                s.native_target = None;
            }
        }
    }
    pub fn cancel(&self) {
        if let Ok(mut s) = self.shared.lock() {
            s.cancel();
        }
    }
    pub(super) fn take_events(&self) -> Vec<Event> {
        self.take_checked_events(
            native::input_accessible,
            crate::native::reveal_input_blocked,
        )
    }
    pub(super) fn configure(
        &self,
        config: InputConfig,
        protected: Vec<Rect>,
        native_target: Option<(native::DesktopTarget, Rect)>,
    ) {
        if let Ok(mut s) = self.shared.lock() {
            s.config = config;
            s.protected = protected;
            s.native_target = native_target;
        }
    }
    fn take_checked_events(
        &self,
        accessible: impl FnOnce() -> bool,
        input_blocked: impl FnOnce() -> bool,
    ) -> Vec<Event> {
        let Ok(mut s) = self.shared.lock() else {
            return Vec::new();
        };
        let work = s.state.active || !s.events.is_empty();
        let watching = work
            || s.state.isolated_key != 0
            || s.state.trigger_suppressed
            || s.state.left_suppressed
            || s.state.resize_suppressed;
        // Check and drain under the same lock so a newly queued gesture
        // cannot bypass the context check. Keep swallowed releases paired.
        if (watching && !accessible()) || (work && input_blocked()) {
            s.cancel();
        }
        s.events.drain(..).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn move_does_not_wait_for_a_busy_reveal_thread() {
        let input = RevealInput::default();
        assert!(!input.wants_mouse_move());
        let mut state = input.shared.lock().unwrap();
        assert!(input.wants_mouse_move());
        state.state.active = true;
        drop(state);
        assert!(input.wants_mouse_move());
    }

    #[test]
    fn lost_pointer_ownership_discards_queued_work_and_pairs_owned_releases() {
        let input = RevealInput::default();
        assert!(input
            .take_checked_events(|| panic!("idle"), || panic!("idle"))
            .is_empty());
        {
            let mut s = input.shared.lock().unwrap();
            s.state.trigger_down(true, 0xa2, || false);
            s.state.left_down(false);
            s.state.resize_button(true);
            s.events.push_back(Event::Activate);
            s.events.push_back(Event::Wheel(1, Point::default(), false));
            s.events
                .push_back(Event::Click(1, ClickStamp::now(Point::default())));
            s.native_target = Some((
                native::DesktopTarget {
                    window: 1,
                    pid: 2,
                    shell_list: false,
                },
                Rect::default(),
            ));
        }
        let events = input.take_checked_events(|| true, || true);
        assert!(!input.is_active());
        assert!(matches!(
            events.as_slice(),
            [Event::Deactivate { aborted: true }]
        ));
        assert!(input.shared.lock().unwrap().native_target.is_none());
        assert!(!input.handle_mouse(0x20a, 0, 120 << 16, (0, 0)));
        assert!(input.handle_mouse(0x208, 0, 0, (0, 0)));
        assert!(input.handle_mouse(0x205, 0, 0, (0, 0)));
        assert!(input.handle_mouse(0x202, 0, 0, (0, 0)));
        assert!(input.handle_key(0xa2, false, false));
        assert!(!input.handle_mouse(0x208, 0, 0, (0, 0)));
        assert!(!input.handle_key(0xa2, false, false));
    }
    #[test]
    fn completed_gesture_is_checked_before_dispatch() {
        for (accessible, blocked) in [(false, false), (true, true), (true, false)] {
            let input = RevealInput::default();
            {
                let mut s = input.shared.lock().unwrap();
                assert!(s.state.trigger_down(true, 0xa2, || false).activated);
                s.events.push_back(Event::Activate);
                s.events.push_back(Event::Wheel(1, Point::default(), true));
            }
            assert!(input.handle_mouse(0x201, 0, 0, (1, 2)));
            assert!(input.handle_mouse(0x202, 0, 0, (1, 2)));
            assert!(input.handle_mouse(0x208, 0, 0, (1, 2)));
            assert!(input.handle_key(0xa2, false, false));
            assert!(!input.is_active());
            let checks = std::cell::Cell::new(0);
            let events = input.take_checked_events(
                || {
                    checks.set(checks.get() + 1);
                    accessible
                },
                || {
                    checks.set(checks.get() + 1);
                    blocked
                },
            );
            assert_eq!(checks.get(), if accessible { 2 } else { 1 });
            if accessible && !blocked {
                assert!(matches!(
                    events.as_slice(),
                    [
                        Event::Activate,
                        Event::Wheel(..),
                        Event::Click(1, _),
                        Event::Click(2, _),
                        Event::Deactivate { aborted: false }
                    ]
                ));
            } else {
                assert!(matches!(
                    events.as_slice(),
                    [Event::Deactivate { aborted: true }]
                ));
            }
        }
    }
    #[test]
    fn session_suspension_discards_activation_and_blocks_fresh_trigger() {
        let input = RevealInput::default();
        {
            let mut shared = input.shared.lock().unwrap();
            shared.state.trigger_down(true, 0xa2, || false);
            shared.events.push_back(Event::Activate);
        }
        input.set_suspended(true);
        assert!(!input.is_active());
        assert!(input.take_events().is_empty());
        assert!(!input.handle_mouse(0x207, 0, 0, (0, 0)));
        assert!(!input.handle_key(0xa2, false, false));
        input.set_suspended(false);
        assert!(!input.is_active());
        assert!(!input.shared.lock().unwrap().state.trigger_suppressed);
    }
    #[test]
    fn isolate_only_activation_key_and_pair_buttons() {
        let mut s = InputState::default();
        assert!(
            !s.trigger_down(false, 0xa2, || panic!("no shortcut"))
                .suppress
        );
        let d = s.trigger_down(true, 0xa2, || false);
        assert!(d.activated && d.release_key && d.suppress);
        assert!(!s.key(0x41, true, false));
        assert!(s.key(0xa2, true, false));
        assert!(s.left_down(false).suppress);
        assert!(s.trigger_up().deactivated);
        assert!(s.left_up().suppress);
        assert!(s.key(0xa2, false, false));
        assert!(!s.key(0xa2, false, false));
    }
    #[test]
    fn fullscreen_passes_game_input_through_and_allows_next_desktop_gesture() {
        for key in [0xa2, 0x41] {
            let mut s = InputState::default();
            let d = s.trigger_down(true, key, || true);
            assert!(!d.suppress && !d.activated && !d.release_key);
            assert!(!s.active);
            assert_eq!(s.activation_key, 0);
            assert_eq!(s.isolated_key, 0);
            assert!(!s.trigger_suppressed);
            assert!(!s.key(key, true, false));
            assert!(!s.left_down(false).suppress);
            assert!(!s.left_up().suppress);
            assert!(!s.resize_button(true).suppress);
            assert!(!s.wheel(120, true).suppress);
            assert!(!s.resize_button(false).suppress);
            assert!(!s.trigger_up().suppress);
            assert!(!s.key(key, false, false));

            let d = s.trigger_down(true, key, || false);
            assert!(d.suppress && d.activated && d.release_key);
            assert!(s.trigger_up().deactivated);
            assert!(s.key(key, false, false));
        }
    }
    #[test]
    fn managed_clicks_require_a_matching_hit_and_keep_forwarded_double_clicks_together() {
        let point = Point::default();
        let opaque = Rect::from_center(point, 8, 8);
        let target = native::DesktopTarget {
            window: 1,
            pid: 2,
            shell_list: false,
        };
        let mut shared = Shared::default();
        shared.state.trigger_down(true, 0xa2, || false);
        shared.native_target = Some((target, opaque));
        assert_eq!(shared.left_press(point, |_| false).click, 1);
        assert!(shared.state.left_up().suppress);
        assert_eq!(shared.left_press(point, |_| true).click, 1);
        assert!(shared.state.left_up().suppress);
        shared.last_forwarded = None; // Start a separate physical click sequence.
        assert!(!shared.left_press(point, |hit| hit == target).suppress);
        assert!(!shared.state.left_up().suppress);
        assert!(!shared.left_press(point, |_| true).suppress);
        assert!(!shared.state.left_up().suppress);
        shared.protected.push(opaque);
        assert!(shared.left_press(point, |_| panic!("protected")).suppress);
        shared.state.left_up();
        assert!(
            shared
                .left_press(Point { x: 50, y: 0 }, |_| panic!("outside aperture"))
                .suppress
        );
    }
    #[test]
    fn native_desktop_press_keeps_its_release_across_route_changes() {
        let mut state = InputState::default();
        state.trigger_down(true, 0xa2, || false);
        assert!(!state.left_down(true).suppress);
        assert!(state.native_left);
        assert!(!state.left_down(false).suppress);
        assert!(state.trigger_up().deactivated);
        assert!(!state.left_up().suppress);
        assert!(!state.native_left);
        state.trigger_down(true, 0xa2, || false);
        assert!(state.left_down(false).suppress);
        assert!(state.left_down(true).suppress);
        assert_eq!(state.left_up().click, 2);
    }
    #[test]
    fn fullscreen_change_preserves_owned_button_and_key_releases() {
        let mut s = InputState::default();
        s.trigger_down(true, 0xa2, || false);
        assert!(s.left_down(false).suppress);
        assert!(s.resize_button(true).suppress);
        let d = s.trigger_down(true, 0xa2, || panic!("gesture already owns input"));
        assert!(d.suppress && !d.activated && !d.release_key);
        // Cancellation or a key release may end the reveal before the buttons rise.
        s.active = false;
        assert!(s.trigger_up().suppress);
        assert!(s.left_up().suppress);
        assert!(s.resize_button(false).suppress);
        assert!(s.key(0xa2, false, false));
        assert!(!s.trigger_up().suppress);
        assert!(!s.left_up().suppress);
        assert!(!s.resize_button(false).suppress);
        assert!(!s.key(0xa2, false, false));
    }
    #[test]
    fn fractional_wheel_does_not_leak_between_resize_and_scroll() {
        let mut s = InputState::default();
        s.trigger_down(true, 0xa2, || false);
        assert_eq!(s.wheel(60, false).detents, 0);
        assert_eq!(s.wheel(60, true).detents, 0);
        assert_eq!(s.wheel(60, true).detents, 1);
        assert_eq!(s.wheel(120, false).detents, 1);
    }
    #[test]
    fn trigger_release_remains_paired_after_abort() {
        let mut s = InputState::default();
        s.trigger_down(true, 0xa2, || false);
        s.active = false;
        assert!(s.trigger_up().suppress);
        assert!(!s.trigger_up().suppress);
    }
    #[test]
    fn changing_trigger_setting_does_not_orphan_held_resize_release() {
        let input = RevealInput::default();
        {
            let mut shared = input.shared.lock().unwrap();
            shared.state.trigger_down(true, 0, || false);
            shared.state.resize_button(true);
            shared.state.trigger_up();
            // The original middle gesture has ended, but its right resize
            // press still owns a release even if settings now select right.
            shared.config.right_trigger = true;
        }
        assert!(input.handle_mouse(0x205, 0, 0, (0, 0)));
        assert!(!input.shared.lock().unwrap().state.resize_suppressed);
        assert!(!input.handle_mouse(0x205, 0, 0, (0, 0)));
    }
}
