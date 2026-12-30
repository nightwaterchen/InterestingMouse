//! Keep a button's release with the receiver of its physical press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MouseRoute {
    Menu,
    Reveal,
}

#[derive(Default)]
pub(crate) struct MenuMouseRouting {
    menu_buttons: u8,
    reveal_buttons: u8,
}

impl MenuMouseRouting {
    pub(crate) const fn new() -> Self {
        Self {
            menu_buttons: 0,
            reveal_buttons: 0,
        }
    }

    pub(crate) fn menu_has_press(&self) -> bool {
        self.menu_buttons != 0
    }

    // A release can also disappear without a session notification. Probe only
    // while the menu owns a press. A delivered up must still go to its owner.
    pub(crate) fn reconcile(&mut self, message: u32, data: u32, held: impl Fn(i32) -> bool) {
        if self.menu_buttons == 0 {
            return;
        }
        let (current, down) = button(message, data);
        for (mask, key) in [(1, 1), (2, 2), (4, 4), (8, 5), (16, 6)] {
            if self.menu_buttons & mask != 0 && (mask != current || down) && !held(key) {
                self.menu_buttons &= !mask;
            }
        }
    }

    pub(crate) fn route(
        &mut self,
        message: u32,
        data: u32,
        menu_hit: bool,
        menu_capture: bool,
    ) -> MouseRoute {
        let (button, down) = button(message, data);
        // Reveal may have swallowed a trigger, resize or left press before a
        // menu appeared. Its release must still reach the reveal state machine.
        if button != 0 && self.reveal_buttons & button != 0 {
            return MouseRoute::Reveal;
        }
        let menu = (button != 0 && self.menu_buttons & button != 0)
            || menu_hit
            || menu_capture
            || self.menu_buttons != 0;
        if menu {
            if down {
                self.menu_buttons |= button;
            } else {
                self.menu_buttons &= !button;
            }
            MouseRoute::Menu
        } else {
            MouseRoute::Reveal
        }
    }

    pub(crate) fn revealed(&mut self, message: u32, data: u32, swallowed: bool) {
        let (button, down) = button(message, data);
        if down && swallowed {
            self.reveal_buttons |= button;
        } else if !down {
            self.reveal_buttons &= !button;
        }
    }
}

fn button(message: u32, data: u32) -> (u8, bool) {
    match message {
        0x201 => (1, true),
        0x202 => (1, false),
        0x204 => (2, true),
        0x205 => (2, false),
        0x207 => (4, true),
        0x208 => (4, false),
        0x20b | 0x20c => (
            match data >> 16 {
                1 => 8,
                2 => 16,
                _ => 0,
            },
            message == 0x20b,
        ),
        _ => (0, false),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MenuMouseRouting,
        MouseRoute::{Menu, Reveal},
    };

    #[test]
    fn menu_drag_keeps_move_wheel_and_release_after_leaving_menu() {
        let mut routing = MenuMouseRouting::new();
        assert_eq!(routing.route(0x201, 0, true, false), Menu);
        assert_eq!(routing.route(0x200, 0, false, false), Menu);
        assert_eq!(routing.route(0x20a, 120 << 16, false, false), Menu);
        assert_eq!(routing.route(0x202, 0, false, false), Menu);
        assert_eq!(routing.route(0x20a, 120 << 16, false, false), Reveal);
    }

    #[test]
    fn reveal_release_is_not_lost_when_menu_opens_under_pointer() {
        let mut routing = MenuMouseRouting::new();
        for (down, up) in [(0x201, 0x202), (0x204, 0x205), (0x207, 0x208)] {
            assert_eq!(routing.route(down, 0, false, false), Reveal);
            routing.revealed(down, 0, true);
            assert_eq!(routing.route(up, 0, true, true), Reveal);
            routing.revealed(up, 0, true);
            assert_eq!(routing.route(down, 0, true, false), Menu);
            assert_eq!(routing.route(up, 0, false, false), Menu);
        }
    }

    #[test]
    fn menu_left_press_and_reveal_trigger_release_have_separate_owners() {
        let mut routing = MenuMouseRouting::new();
        routing.revealed(0x207, 0, true);
        assert_eq!(routing.route(0x201, 0, true, false), Menu);
        assert_eq!(routing.route(0x208, 0, true, false), Reveal);
        routing.revealed(0x208, 0, true);
        assert_eq!(routing.route(0x202, 0, false, false), Menu);
        assert_eq!(routing.route(0x200, 0, false, false), Reveal);
    }

    #[test]
    fn menu_capture_and_extra_buttons_end_without_stale_ownership() {
        let mut routing = MenuMouseRouting::new();
        assert_eq!(routing.route(0x200, 0, false, true), Menu);
        for button in 1..=2 {
            assert_eq!(routing.route(0x20b, button << 16, true, false), Menu);
        }
        assert_eq!(routing.route(0x20c, 1 << 16, false, false), Menu);
        assert_eq!(routing.route(0x200, 0, false, false), Menu);
        assert_eq!(routing.route(0x20c, 2 << 16, false, false), Menu);
        assert_eq!(routing.route(0x200, 0, false, false), Reveal);
        routing.revealed(0x201, 0, false);
        assert_eq!(routing.route(0x202, 0, true, false), Menu);
    }
}

#[cfg(test)]
#[test]
fn dropped_menu_release_cannot_claim_an_unrelated_shortcut() {
    let mut r = MenuMouseRouting::new();
    r.route(0x201, 0, true, false);
    r.reconcile(0x200, 0, |vk| vk == 1);
    assert!(r.menu_has_press());
    r.reconcile(0x207, 0, |_| false);
    assert_eq!(r.route(0x207, 0, false, false), MouseRoute::Reveal);
    r.route(0x201, 0, true, false);
    r.reconcile(0x202, 0, |_| false);
    assert_eq!(r.route(0x202, 0, false, false), MouseRoute::Menu);
}
