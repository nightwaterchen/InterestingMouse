use super::CursorKind;
/// Original typing-hand latch and rhythm. Holds only one virtual key currently
/// down plus timestamps; no text or keystroke history is retained.
pub struct ToonTypingGate {
    sampled: bool,
    position: (i32, i32),
    since_mouse: f64,
    text_rest: f64,
    last_key: f64,
    rhythm: f64,
    held: u16,
    pub typing: bool,
    pub keys_per_second: f64,
}
impl Default for ToonTypingGate {
    fn default() -> Self {
        Self {
            sampled: false,
            position: (0, 0),
            since_mouse: f64::INFINITY,
            text_rest: 0.0,
            last_key: f64::NEG_INFINITY,
            rhythm: 0.0,
            held: 0,
            typing: false,
            keys_per_second: 0.0,
        }
    }
}
impl ToonTypingGate {
    pub fn on_key(&mut self, key: u16, down: bool, shortcut_held: bool, now: f64) {
        if !down {
            if key == self.held {
                self.held = 0
            }
            return;
        }
        if key == self.held || !Self::counts_as_typing(key, down, shortcut_held) {
            return;
        }
        self.held = key;
        let interval = now - self.last_key;
        if interval >= 2.0 || !interval.is_finite() || self.rhythm <= 0.0 {
            self.rhythm = 4.0
        } else {
            self.rhythm += (1.0 / interval.max(0.04) - self.rhythm) * 0.35
        }
        self.last_key = now;
    }
    pub fn counts_as_typing(key: u16, down: bool, shortcut_held: bool) -> bool {
        down && !shortcut_held
            && !matches!(
                key,
                0 | 0xff
                    | 0x10
                    | 0x11
                    | 0x12
                    | 0xa0
                    | 0xa1
                    | 0xa2
                    | 0xa3
                    | 0xa4
                    | 0xa5
                    | 0x5b
                    | 0x5c
                    | 0x5d
                    | 0x14
                    | 0x90
                    | 0x91
            )
    }
    pub fn update(
        &mut self,
        now: f64,
        seconds: f64,
        x: i32,
        y: i32,
        button: bool,
        kind: CursorKind,
    ) -> bool {
        let dt = if seconds.is_finite() {
            seconds.max(0.0)
        } else {
            0.0
        };
        let moved = !self.sampled || self.position != (x, y);
        self.position = (x, y);
        self.sampled = true;
        let used = moved || button;
        self.since_mouse = if used { 0.0 } else { self.since_mouse + dt };
        self.text_rest = if kind == CursorKind::Text && !used {
            self.text_rest + dt
        } else {
            0.0
        };
        let since_key = now - self.last_key;
        if used || kind == CursorKind::None || kind.is_wheel() {
            self.typing = false
        } else if !self.typing
            && since_key <= 1.5
            && since_key + 0.05 < self.since_mouse
            && (kind != CursorKind::Text || self.text_rest >= 3.0)
        {
            self.typing = true
        }
        if !self.typing {
            self.keys_per_second = 0.0;
            return false;
        }
        let target = if self.rhythm > 0.0 {
            let interval = 1.0 / self.rhythm;
            let pause = ((since_key - interval) / (1.5 * interval)).clamp(0.0, 1.0);
            self.rhythm * (1.0 - pause * pause * (3.0 - 2.0 * pause))
        } else {
            0.0
        };
        let tc = if target > self.keys_per_second {
            0.12
        } else {
            0.2
        };
        self.keys_per_second += (target - self.keys_per_second) * (1.0 - (-dt / tc).exp());
        if target == 0.0 && self.keys_per_second < 0.05 {
            self.keys_per_second = 0.0
        }
        true
    }
    pub fn reset(&mut self) {
        self.sampled = false;
        self.since_mouse = f64::INFINITY;
        self.text_rest = 0.0;
        self.held = 0;
        self.typing = false;
        self.keys_per_second = 0.0;
    }
}
#[derive(Default)]
pub struct TypingPointerHide {
    hidden: bool,
    sampled: bool,
    position: (i32, i32),
    since_mouse: f64,
    pub typing: bool,
}
impl TypingPointerHide {
    pub fn update(
        &mut self,
        seconds: f64,
        hidden: bool,
        x: i32,
        y: i32,
        button: bool,
        seconds_since_key: f64,
        over_foreground: bool,
        clipped: bool,
    ) -> bool {
        let moved = !self.sampled || self.position != (x, y);
        self.position = (x, y);
        self.sampled = true;
        self.since_mouse = if moved || button {
            0.0
        } else {
            self.since_mouse + seconds.max(0.0)
        };
        if !hidden {
            self.hidden = false;
            self.typing = false;
            return false;
        }
        if !self.hidden {
            self.hidden = true;
            self.typing = over_foreground
                && seconds_since_key <= 0.5
                && seconds_since_key + 0.05 < self.since_mouse
        }
        if clipped {
            self.typing = false
        }
        self.typing
    }
    pub fn reset(&mut self) {
        self.hidden = false;
        self.sampled = false;
        self.since_mouse = f64::INFINITY;
        self.typing = false;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paused_typing_hand_stays_latched_until_mouse_use() {
        let mut g = ToonTypingGate::default();
        g.update(0.0, 0.1, 0, 0, false, CursorKind::Normal);
        g.on_key(65, true, false, 1.0);
        g.update(1.1, 1.1, 0, 0, false, CursorKind::Normal);
        assert!(g.typing);
        for i in 0..100 {
            g.update(1.2 + i as f64 * 0.05, 0.05, 0, 0, false, CursorKind::Normal);
        }
        assert!(g.typing);
        assert_eq!(g.keys_per_second, 0.0);
        g.update(6.3, 0.05, 1, 0, false, CursorKind::Normal);
        assert!(!g.typing);
    }
    #[test]
    fn held_autorepeat_does_not_inflate_rhythm() {
        let mut g = ToonTypingGate::default();
        g.on_key(65, true, false, 0.0);
        for i in 0..20 {
            g.on_key(65, true, false, i as f64 * 0.05)
        }
        assert_eq!(g.rhythm, 4.0);
        g.on_key(65, false, false, 1.0);
        g.on_key(65, true, false, 1.1);
        assert!(g.rhythm < 4.0);
    }
    #[test]
    fn later_key_cannot_reclassify_player_timeout_as_typing() {
        let mut h = TypingPointerHide::default();
        h.update(0.1, false, 0, 0, false, 100.0, true, false);
        h.update(2.0, true, 0, 0, false, 100.0, true, false);
        assert!(!h.typing);
        h.update(0.1, true, 0, 0, false, 0.01, true, false);
        assert!(!h.typing);
    }
}
