//! Raster reuse follows AstraNeedsAnimation, independently of the model tick.
use super::{CursorKind, PointerInput};
use serde_json::Value;
pub(super) type Background = (u64, u64, (i32, i32, i32, i32));

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct State {
    input: (i32, i32, u32, CursorKind, u8, u64),
    slot: CursorKind,
    shape: CursorKind,
    geometry: [u64; 5],
    background: Background,
}
impl State {
    pub fn new(
        input: PointerInput,
        slot: CursorKind,
        shape: CursorKind,
        axis: f64,
        closure: f64,
        press: f64,
        progress: f64,
        transition: f64,
        background: Background,
    ) -> Self {
        let flags = input.primary_down as u8
            | (input.primary_pressed as u8) << 1
            | (input.typing as u8) << 2
            | (input.reveal_active as u8) << 3
            | (input.animations_enabled as u8) << 4
            | (input.visible as u8) << 5;
        Self {
            input: (
                input.x,
                input.y,
                input.dpi,
                input.kind,
                flags,
                input.typing_keys_per_second.to_bits(),
            ),
            slot,
            shape,
            geometry: [
                axis.to_bits(),
                closure.to_bits(),
                press.to_bits(),
                progress.to_bits(),
                transition.to_bits(),
            ],
            background,
        }
    }
}
pub(super) struct RasterSchedule {
    state: Option<State>,
    settings: Value,
    settings_revision: Option<u64>,
    pub drawn_time: f64,
    #[cfg(test)]
    pub renders: usize,
}
impl Default for RasterSchedule {
    fn default() -> Self {
        Self {
            state: None,
            settings: Value::Null,
            settings_revision: None,
            drawn_time: f64::NEG_INFINITY,
            #[cfg(test)]
            renders: 0,
        }
    }
}
impl RasterSchedule {
    pub fn invalidate(&mut self) {
        self.state = None;
    }
    pub fn may_reuse(
        &self,
        settings: &Value,
        revision: Option<u64>,
        state: &State,
        animate: bool,
        ambient_only: bool,
        ambient_due: bool,
    ) -> bool {
        self.state.as_ref() == Some(state)
            && if revision.is_some() {
                self.settings_revision == revision
            } else {
                self.settings_revision.is_none() && &self.settings == settings
            }
            && (!animate || ambient_only && !ambient_due)
    }
    pub fn remember(&mut self, settings: &Value, revision: Option<u64>, state: State, time: f64) {
        self.state = Some(state);
        self.settings_revision = revision;
        if revision.is_none() && &self.settings != settings {
            self.settings = settings.clone();
        }
        self.drawn_time = time;
        #[cfg(test)]
        {
            self.renders += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn state(input: PointerInput, revision: u64) -> State {
        State::new(
            input,
            input.kind,
            input.kind,
            0.,
            0.,
            1.,
            1.,
            1.,
            (revision, 0, (0, 0, 1920, 1080)),
        )
    }
    #[test]
    fn input_background_and_settings_changes_cannot_reuse_a_stale_ambient_frame() {
        let settings = serde_json::json!({"astraBackground":"Photo","astraPhotoPath":"one.jpg"});
        let input = PointerInput::default();
        let baseline = state(input, 7);
        let mut schedule = RasterSchedule::default();
        schedule.remember(&settings, None, baseline.clone(), 1.);
        assert!(schedule.may_reuse(&settings, None, &baseline, true, true, false));
        let mut moved = input;
        moved.x = 1;
        let mut dpi = input;
        dpi.dpi = 144;
        let mut pressed = input;
        pressed.primary_pressed = true;
        let mut held = input;
        held.primary_down = true;
        let mut reveal = input;
        reveal.reveal_active = true;
        let mut kind = input;
        kind.kind = CursorKind::Help;
        let mut monitor = baseline.clone();
        monitor.background.2 = (0, 0, 2560, 1440);
        for changed in [
            state(moved, 7),
            state(dpi, 7),
            state(pressed, 7),
            state(held, 7),
            state(reveal, 7),
            state(kind, 7),
            state(input, 8),
            monitor,
        ] {
            assert!(!schedule.may_reuse(&settings, None, &changed, true, true, false));
        }
        let photo = serde_json::json!({"astraBackground":"Photo","astraPhotoPath":"two.jpg"});
        assert!(!schedule.may_reuse(&photo, None, &baseline, true, true, false));
        assert!(!schedule.may_reuse(&settings, None, &baseline, true, true, true));
        assert!(!schedule.may_reuse(&settings, None, &baseline, true, false, false));
        schedule.invalidate();
        assert!(!schedule.may_reuse(&settings, None, &baseline, false, false, false));
    }
    #[test]
    fn reusing_a_frame_does_not_restart_the_original_ambient_clock() {
        let input = PointerInput::default();
        let state = state(input, 0);
        let mut schedule = RasterSchedule::default();
        schedule.remember(&Value::Null, Some(2), state.clone(), 2.);
        for _ in 0..20 {
            assert!(schedule.may_reuse(&Value::Null, Some(2), &state, true, true, false));
        }
        assert!(!schedule.may_reuse(&Value::Null, Some(3), &state, true, true, false));
        assert_eq!(schedule.drawn_time, 2.);
        assert_eq!(schedule.renders, 1);
    }
}
