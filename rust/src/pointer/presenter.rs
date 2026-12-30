//! The pointer owns its native windows, cursor lease, model and lens on a
//! dedicated thread. Slow tray, desktop COM, media or reveal work cannot block it.
use super::{
    lens::LensOverlay,
    surface,
    trail::{Sample, TrailLineColor, TrailOverlay, TrailStyle, DEFAULT_ENABLED, ENABLED_KEY},
    typing::{ToonTypingGate, TypingPointerHide},
    CursorKind, CursorTheme, PointerEngine, PointerFrame, PointerInput,
};
use crate::{
    audio::{AudioService, CursorMusicGate},
    diagnostics::{Metric, Timing},
    native,
    platform::{
        self,
        scheduling::{FrameWait, Target, Wake, IDLE_PERIOD},
        LayeredWindow,
    },
};
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicIsize, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

struct Shared {
    stop: AtomicBool,
    enabled: AtomicBool,
    reveal: AtomicBool,
    wants_audio: AtomicBool,
    window: AtomicIsize,
    failure: Mutex<Option<String>>,
}
pub struct PointerPresenter {
    shared: Arc<Shared>,
    worker: Option<thread::JoinHandle<()>>,
}
impl PointerPresenter {
    pub(crate) fn start(
        assets: PathBuf,
        data: PathBuf,
        settings: Arc<super::PointerSettings>,
        audio: Arc<AudioService>,
    ) -> Result<Self, String> {
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            enabled: AtomicBool::new(false),
            reveal: AtomicBool::new(false),
            wants_audio: AtomicBool::new(false),
            window: AtomicIsize::new(0),
            failure: Mutex::new(None),
        });
        let state = shared.clone();
        let ((), worker) = native::start_worker(
            "InterestingMouse pointer presenter",
            Duration::from_secs(5),
            move |tx| {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    run(assets, data, settings, audio, &state, &tx)
                }))
                .unwrap_or_else(|payload| {
                    Err(format!(
                        "Pointer presenter panicked: {}",
                        payload
                            .downcast_ref::<String>()
                            .map(String::as_str)
                            .or_else(|| payload.downcast_ref::<&str>().copied())
                            .unwrap_or("non-text panic payload")
                    ))
                });
                state.wants_audio.store(false, Ordering::Release);
                state.window.store(0, Ordering::Release);
                if let Err(error) = result {
                    if let Ok(mut f) = state.failure.lock() {
                        *f = Some(error.clone())
                    }
                    let _ = tx.send(Err(error));
                    Target::Ui.notify();
                }
            },
        )?;
        Ok(Self {
            shared,
            worker: Some(worker),
        })
    }
    pub(crate) fn enable(&self) {
        self.shared.enabled.store(true, Ordering::Release);
        Target::Pointer.notify();
    }
    pub fn set_reveal_active(&self, active: bool) {
        if self.shared.reveal.swap(active, Ordering::AcqRel) != active {
            Target::Pointer.notify();
        }
    }
    pub fn wants_audio(&self) -> bool {
        self.shared.wants_audio.load(Ordering::Acquire)
    }
    pub fn window_handle(&self) -> isize {
        self.shared.window.load(Ordering::Acquire)
    }
    pub fn failure(&self) -> Option<String> {
        self.shared.failure.lock().ok().and_then(|e| e.clone())
    }
    pub fn stop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            Target::Pointer.notify();
            let _ = worker.join();
        }
    }
}
impl Drop for PointerPresenter {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run(
    assets: PathBuf,
    data: PathBuf,
    settings: Arc<super::PointerSettings>,
    audio: Arc<AudioService>,
    shared: &Shared,
    ready: &mpsc::SyncSender<Result<(), String>>,
) -> Result<(), String> {
    native::set_responsive_thread_priority("pointer");
    let mut engine = PointerEngine::new(&assets)?;
    engine.enable_async_sky();
    let mut scope = native::CursorScope::new(&data);
    let mut window = LayeredWindow::new("InterestingMouse.Rust.Pointer", true)?;
    window.register_pointer_overlay();
    let mut lens = LensOverlay::new()?;
    let mut trail = TrailOverlay::default();
    let (mut settings_revision, mut config) = settings.snapshot();
    let mut standard =
        config.get("CursorTheme").map(CursorTheme::parse) == Some(CursorTheme::Standard);
    let mut typing = ToonTypingGate::default();
    let mut typing_hide = TypingPointerHide::default();
    let mut gate = CursorMusicGate::new(10.0);
    let mut last_frame: Option<Arc<PointerFrame>> = None;
    let mut hover = HoverDwell::default();
    let mut previous_down = false;
    let mut rest_anchor = None;
    let mut last = Instant::now();
    let epoch = last;
    let mut dance = super::music::Dance::default();
    let mut last_audio_frames = 0;
    let mut prime_loading = false;
    let mut slot_failing = false;
    let mut wait = FrameWait::new(Target::Pointer);
    let mut motion = VecDeque::with_capacity(256);
    let mut cadence = Cadence::default();
    let mut last_move = None;
    let mut animations = platform::animations_enabled();
    let mut display_revision = native::desktop_revision();
    let mut previous_point = None;
    let mut last_hook_motion: Option<((i32, i32), Instant)> = None;
    let mut fast_until = last;
    let mut follow_input = false;
    shared.window.store(window.hwnd, Ordering::Release);
    if ready.send(Ok(())).is_err() {
        return Ok(());
    }
    while !shared.stop.load(Ordering::Acquire) && platform::pump_messages() {
        wait.clear_input();
        let frame_started = Instant::now();
        let elapsed = frame_started.duration_since(last).as_secs_f64();
        let dt = elapsed.clamp(0.0001, 0.05);
        last = frame_started;
        // UI owns writes. A busy writer never stalls this display thread.
        if let Some(current) = settings.refresh(settings_revision) {
            (settings_revision, config) = current;
            standard =
                config.get("CursorTheme").map(CursorTheme::parse) == Some(CursorTheme::Standard);
            hover.pending = None;
        }
        // Drain the low-level mouse hook queue before polling GetCursorPos:
        // WH_MOUSE_LL runs before Windows updates GetCursorPos, so appending a
        // polled position after fresh hook samples folds a stale backward step
        // into every fast-motion frame.
        native::take_trail_motion(&mut motion);
        let raw_motion = motion.make_contiguous();
        let polled_point = raw_motion
            .last()
            .map_or_else(platform::cursor_position, |s| s.0);
        let had_raw_motion = !raw_motion.is_empty();
        let point = effective_pointer_position(
            raw_motion,
            polled_point,
            &mut last_hook_motion,
            frame_started,
        );
        let period = wait.refresh_period(point);
        let timing = Timing::with_period(Metric::Pointer, period);
        let previous_position = previous_point.replace(point);
        let moved = previous_position != Some(point) || had_raw_motion;
        let dpi = wait.dpi();
        let revision = native::desktop_revision();
        let display_changed = revision != display_revision;
        if display_changed {
            display_revision = revision;
            animations = platform::animations_enabled();
        }
        let primary = if unsafe { platform::GetSystemMetrics(23) } != 0 {
            2
        } else {
            1
        };
        let down = platform::key_down(primary);
        let pressed = down && !previous_down;
        let any_button = down || [3 - primary, 4, 5, 6].into_iter().any(platform::key_down);
        let now = native::now_ms() as f64 / 1000.0;
        if native::take_cursor_restored() {
            scope.resume_after_watchdog();
            hover = HoverDwell::default();
            last_frame = None;
            typing.reset();
            typing_hide.reset();
            rest_anchor = None;
            gate = CursorMusicGate::new(gate.enter_seconds);
            dance.reset();
            prime_loading = false;
            slot_failing = false;
            trail.reset();
        }
        for event in native::take_keyboard_events() {
            typing.on_key(event.key, event.down, event.shortcut_held, event.now);
        }
        let available = shared.enabled.load(Ordering::Acquire) && !native::widgets_unseen();
        let cursor_enabled = available && super::boolean(&config, "animatedCursorEnabled", true);
        let trail_style = (available && super::boolean(&config, ENABLED_KEY, DEFAULT_ENABLED))
            .then(|| TrailStyle::read(&config));
        // Games may keep a visible native cursor in their menus; yield both effects.
        let needs_pointer = cursor_enabled || trail_style.is_some();
        let clipped = needs_pointer && native::is_clipped();
        let blocked = clipped || (needs_pointer && native::foreground_fullscreen(point));
        let trail_style = trail_style.filter(|_| !blocked);
        let trail_line_color =
            trail_style.map_or(TrailLineColor::Default, |_| TrailLineColor::read(&config));
        let trail_samples = if trail_style.is_some() {
            build_trail_samples(
                raw_motion,
                point,
                epoch,
                frame_started.duration_since(epoch),
                dpi,
                wait.monitor_id(),
            )
        } else {
            Vec::new()
        };
        let reveal = shared.reveal.load(Ordering::Acquire);
        let previous_move = last_move.take();
        if !cursor_enabled || blocked {
            hover = HoverDwell::default();
            scope.show();
            scope.restore_system_slots();
            window.hide();
            lens.reset();
            typing.reset();
            typing_hide.reset();
            if shared.wants_audio.swap(false, Ordering::AcqRel) {
                Target::Ui.notify();
            }
            last_frame = None;
            rest_anchor = None;
            prime_loading = false;
            dance.reset();
            gate = CursorMusicGate::new(10.0);
            let style = trail_style;
            let visible = style.is_some() && native::cursor_is_visible();
            trail.update_portal(
                style.filter(|_| visible && !reveal),
                point,
                dt,
                settings_revision,
                &config,
                0,
            )?;
            let trail_next = trail.update_batch(
                style,
                trail_line_color,
                visible,
                &trail_samples,
                frame_started,
                period,
            );
            previous_down = down;
            drop(timing);
            if moved && style.is_some() {
                fast_until = frame_started + Duration::from_millis(180);
            }
            let fast = trail.portal_visible() || (style.is_some() && frame_started < fast_until);
            let can_wake_on_input = style.is_some() && !fast && trail.wake_on_input();
            let delay = if blocked {
                // GetClipCursor has no change notification.
                Some(IDLE_PERIOD)
            } else {
                let deadline =
                    trail_next.map(|next| next.saturating_duration_since(Instant::now()));
                if fast {
                    let frame_delay = cadence
                        .next(frame_started, period)
                        .saturating_duration_since(Instant::now());
                    Some(deadline.map_or(frame_delay, |d| d.min(frame_delay)))
                } else if can_wake_on_input && follow_input {
                    // The hook can wake us just before Windows updates GetCursorPos.
                    Some(deadline.map_or(period, |delay| delay.min(period)))
                } else {
                    deadline
                }
            };
            follow_input = wait.wait(delay, can_wake_on_input && !follow_input) == Wake::Input;
            if follow_input && style.is_some() {
                fast_until = Instant::now() + Duration::from_millis(180);
            }
            continue;
        }
        follow_input = false;
        let (observed, visible) = scope.read(standard, hover.pending.is_some());
        let mut kind = hover.resolve(observed, frame_started, standard, any_button);
        let hidden_by_typing = typing_hide.update(
            elapsed,
            !visible,
            point.0,
            point.1,
            any_button,
            native::typing_seconds_since_key(),
            !visible && native::is_over_foreground(point),
            clipped,
        );
        if kind.is_loading() {
            prime_loading = true;
        }
        if hidden_by_typing && kind == CursorKind::None {
            kind = hover.shown.unwrap_or(CursorKind::Normal)
        }
        typing.update(now, elapsed, point.0, point.1, any_button, kind);
        let input = PointerInput {
            x: point.0,
            y: point.1,
            dpi,
            kind,
            primary_down: down,
            primary_pressed: pressed,
            typing: typing.typing,
            typing_keys_per_second: typing.keys_per_second,
            reveal_active: reveal,
            animations_enabled: animations,
            visible: visible || hidden_by_typing,
        };
        // Pointer rest is independent of keyboard activity. Keep the source's
        // 2-pixel anchor tolerance and minimum 300 ms confirmation for "立即".
        let travelled = rest_anchor.is_none_or(|(x, y): (i32, i32)| {
            (point.0 as i64 - x as i64).abs() + (point.1 as i64 - y as i64).abs() > 2
        });
        if travelled && input.visible {
            rest_anchor = Some(point)
        }
        let music_enabled = super::boolean(&config, "astraMusicEnabled", true);
        let spectrum = if music_enabled && input.visible {
            let mut spectrum = audio.snapshot();
            if spectrum.pulse_revision == last_audio_frames {
                spectrum.hits.fill(0.0);
                spectrum.beat = 0.0;
                spectrum.onset = 0.0
            } else {
                last_audio_frames = spectrum.pulse_revision
            }
            gate.enter_seconds = super::number(&config, "astraMusicIdleSeconds", 10.0).max(0.3);
            // Fullscreen and clipping were checked above. Reuse the native
            // visibility sample even when typing keeps the themed cursor shown.
            gate.update(
                elapsed,
                travelled || any_button,
                !kind.is_wheel() && visible && !reveal,
                spectrum.audible,
                !visible,
            );
            dance.update(gate.active, &mut spectrum, dt, input.animations_enabled);
            Some(spectrum)
        } else {
            if !music_enabled {
                dance.reset();
                gate = CursorMusicGate::new(gate.enter_seconds);
            }
            None
        };
        let wants_audio = music_enabled && input.visible && gate.wants_capture();
        if shared.wants_audio.swap(wants_audio, Ordering::AcqRel) != wants_audio {
            Target::Ui.notify();
        }
        engine.set_music_showing(dance.presence > 0.0001);
        let pointer = engine.update_frame(&config, Some(settings_revision), input, dt)?;
        let frame = if let Some(spectrum) = spectrum.filter(|_| dance.presence > 0.0001) {
            let music =
                engine.render_music_shape(&config, input, &spectrum, dance.shape(), dance.time)?;
            if let Some(pointer) = pointer {
                Some(Arc::new(super::music::compose(
                    &pointer,
                    &music,
                    dance.shape(),
                )?))
            } else {
                None
            }
        } else {
            pointer
        };
        let changed = frame.as_ref().is_some_and(|frame| {
            last_frame
                .as_ref()
                .is_none_or(|previous| !Arc::ptr_eq(previous, frame))
        });
        let lens_request = if dance.presence <= 0.0001 {
            engine.lens_request(dpi, &config)
        } else {
            None
        };
        let attached_effect = lens_request.is_some() || trail_style.is_some();
        if moved
            || changed
            || hover.pending.is_some()
            || lens_request.is_some()
            || trail.portal_visible()
        {
            fast_until = frame_started + Duration::from_millis(180);
        }
        let fast = frame_started < fast_until;
        let deadline = if fast {
            cadence.next(frame_started, period)
        } else {
            frame_started + IDLE_PERIOD
        };
        if let Some(frame) = frame {
            if scope.shell_surface_at(point, window.hwnd) {
                scope.show();
                window.hide();
                lens.reset();
                let shape = engine.shape_kind();
                let prime = prime_loading && !kind.is_loading() && !shape.is_loading();
                // The active shell slot may already be the new kind while we
                // still need to display the previous shape during a sweep.
                match scope.update_system_cursor(observed, shape, prime, &frame, dpi, dt) {
                    Ok(true) => {
                        slot_failing = false;
                        if prime {
                            prime_loading = false;
                        }
                    }
                    Ok(false) => {}
                    Err(error) => {
                        if !slot_failing {
                            crate::diagnostics::line(&format!("cursor-system-slot: {error}"));
                            slot_failing = true;
                        }
                    }
                }
            } else {
                let system_arrow = kind == CursorKind::Normal
                    && engine.last_theme == CursorTheme::Standard
                    && engine.shape_kind() == CursorKind::Normal
                    && visible
                    && !reveal
                    && lens_request.is_none()
                    && matches!(trail_style, None | Some(TrailStyle::Sparks))
                    && dance.presence <= 0.0001
                    && match scope.follow_standard_arrow(
                        &frame,
                        dpi,
                        changed || display_changed || window.visible,
                    ) {
                        Ok(installed) => {
                            slot_failing = false;
                            installed
                        }
                        Err(error) => {
                            if !slot_failing {
                                crate::diagnostics::line(&format!("cursor-arrow: {error}"));
                                slot_failing = true;
                            }
                            false
                        }
                    };
                if system_arrow {
                    scope.show();
                    window.hide();
                } else {
                    let relocated = previous_position != Some(point);
                    let was_visible = window.visible;
                    if changed || relocated || !was_visible || display_changed {
                        surface::present(&mut window, &frame, point, changed || display_changed)?;
                    }
                    if was_visible && relocated {
                        last_move = Some(record_move(
                            previous_move,
                            raw_motion.last().map(|s| s.1),
                            period,
                        ));
                    }
                    // Never hide the native shape until the replacement is on screen.
                    scope.hide()?;
                }
                lens.update(lens_request, point.0, point.1, window.hwnd, dt)?;
                if !system_arrow {
                    window.raise();
                }
            }
            last_frame = Some(frame);
        } else {
            window.hide();
            lens.reset();
            scope.show();
            last_frame = None;
        }
        trail.update_portal(
            trail_style.filter(|_| visible && !reveal),
            point,
            dt,
            settings_revision,
            &config,
            if window.visible { window.hwnd } else { 0 },
        )?;
        // Submit the tip first. Painting a long trail must not delay this frame.
        let trail_next = trail.update_batch(
            trail_style,
            trail_line_color,
            visible,
            &trail_samples,
            frame_started,
            period,
        );
        let deadline = trail_next.map_or(deadline, |next| deadline.min(next));
        // If a motion tick just reused the previous tip, wake once on the next
        // report instead of leaving that position on screen for two periods.
        let missed = previous_move.is_some()
            && previous_position == Some(point)
            && (allow_position_slot(period) || elapsed >= period.as_secs_f64() * 1.5);
        let wake_on_input = (!fast || missed) && trail.wake_on_input();
        previous_down = down;
        drop(timing);
        // When several reports arrive per refresh, an unsynchronised compositor
        // can otherwise pick up the same position twice. Only refresh position
        // in spare time. Leave all samples for the next full animation tick.
        if let (Some(previous), Some(frame)) = (last_move, &last_frame) {
            let now = Instant::now();
            if !attached_effect
                && !reveal
                && position_slot(
                    period,
                    deadline.saturating_duration_since(now),
                    raw_motion.len(),
                )
            {
                let slot = deadline - period / 2;
                if wait.wait(Some(slot.saturating_duration_since(now)), false) != Wake::Timer {
                    continue;
                }
                if let Some((tip, at)) = native::latest_motion() {
                    if !wait.bounds().contains(tip.into()) {
                        // Select the destination DPI and cadence immediately.
                        // The next full tick will drain this same input batch.
                        continue;
                    }
                    if tip != point
                        && deadline.saturating_duration_since(Instant::now()) >= period / 4
                    {
                        surface::present(&mut window, frame, tip, false)?;
                        last_move = Some(record_move(Some(previous), Some(at), period));
                        previous_point = Some(tip);
                    }
                }
            }
        }
        if wait.wait(
            Some(deadline.saturating_duration_since(Instant::now())),
            wake_on_input,
        ) == Wake::Input
        {
            fast_until = Instant::now() + Duration::from_millis(180);
        }
    }
    lens.reset();
    trail.reset();
    scope.show();
    window.hide();
    Ok(())
}

fn allow_position_slot(period: Duration) -> bool {
    // Use the nominal class only for this work limit. Keep the exact cadence
    // for animation and treat e.g. 119.88 and 120 Hz alike.
    period.as_secs_f64().recip().round() < 120.0
}

fn position_slot(period: Duration, remaining: Duration, samples: usize) -> bool {
    samples >= 2 && remaining >= period * 3 / 4 && allow_position_slot(period)
}

fn record_move(previous: Option<Instant>, sample: Option<Instant>, period: Duration) -> Instant {
    let presented = Instant::now();
    let interval = previous.map(|at| presented.saturating_duration_since(at));
    let age = sample.map(|at| presented.saturating_duration_since(at));
    if let Some(interval) = interval {
        Metric::PointerInterval.record_with_period(interval, Some(period));
    }
    if let Some(age) = age {
        Metric::PointerAge.record_with_period(age, Some(period));
    }
    crate::diagnostics::pointer_move(interval, age);
    presented
}

/// Buffer only the requested shape, never the hotspot, motion or animation clock.
/// The first sample starts the timer: the interval before it belonged to another shape.
#[derive(Default)]
struct HoverDwell {
    shown: Option<CursorKind>,
    pending: Option<(CursorKind, Instant)>,
}

impl HoverDwell {
    const DWELL: Duration = Duration::from_millis(45);

    fn resolve(
        &mut self,
        kind: CursorKind,
        now: Instant,
        standard: bool,
        button: bool,
    ) -> CursorKind {
        use CursorKind::{
            Cross, Grab, Help, LocationSelect, Magnifier, Move, Normal, PersonSelect, SplitNs,
            SplitWe, Text,
        };
        if kind == CursorKind::None {
            self.pending = None;
            return kind;
        }
        let splitter = |k| matches!(k, SplitWe | SplitNs);
        let hoverable = |k: CursorKind| {
            k.is_axis()
                || k.is_link()
                || matches!(
                    k,
                    Text | Cross | Help | Move | Grab | Magnifier | LocationSelect | PersonSelect
                )
        };
        if let Some(shown) = self.shown {
            let same_family = shown == kind
                || (shown.is_link() && kind.is_link())
                || (shown.is_axis() && kind.is_axis() && splitter(shown) == splitter(kind));
            if !button
                && !same_family
                && (shown == Normal || hoverable(shown))
                && (splitter(kind) || (standard && hoverable(kind)))
            {
                let since = match self.pending {
                    Some((candidate, since))
                        if candidate == kind || (candidate.is_link() && kind.is_link()) =>
                    {
                        since
                    }
                    _ => now,
                };
                if now.saturating_duration_since(since) < Self::DWELL {
                    self.pending = Some((kind, since));
                    return shown;
                }
            }
        }
        self.pending = None;
        self.shown = Some(kind);
        kind
    }
}

/// Account for normal timer overshoot without accumulating it every frame.
/// After a stall, monitor change or early input wake, start a fresh period.
#[derive(Default)]
struct Cadence(Option<(Instant, Duration)>);

impl Cadence {
    fn next(&mut self, start: Instant, period: Duration) -> Instant {
        let base = match self.0 {
            Some((due, previous))
                if previous == period && start >= due && start - due < period / 2 =>
            {
                due
            }
            _ => start,
        };
        let next = base + period;
        self.0 = Some((next, period));
        next
    }
}

/// Resolves the freshest desktop pointer coordinate without letting a lagging
/// `GetCursorPos` snapshot pull the tip backward right after `WH_MOUSE_LL`.
pub(super) fn effective_pointer_position(
    raw_motion: &[((i32, i32), Instant)],
    polled_point: (i32, i32),
    last_hook_motion: &mut Option<((i32, i32), Instant)>,
    frame_started: Instant,
) -> (i32, i32) {
    const HOOK_SETTLE_WINDOW: Duration = Duration::from_millis(32);

    if let Some(&(hook_point, hook_at)) = raw_motion.last() {
        *last_hook_motion = Some((hook_point, hook_at));
        return hook_point;
    }
    if let Some((hook_point, hook_at)) = *last_hook_motion {
        if polled_point == hook_point {
            *last_hook_motion = None;
            return polled_point;
        }
        if frame_started.saturating_duration_since(hook_at) < HOOK_SETTLE_WINDOW {
            return hook_point;
        }
        *last_hook_motion = None;
    }
    polled_point
}

pub(super) fn build_trail_samples(
    raw_motion: &[((i32, i32), Instant)],
    point: (i32, i32),
    epoch: Instant,
    frame_at: Duration,
    dpi: u32,
    monitor: isize,
) -> Vec<Sample> {
    let mut trail_samples = Vec::with_capacity(raw_motion.len().max(1));
    let mut last_at = Duration::ZERO;
    let mut last_pt = None;
    for &(p, at) in raw_motion {
        let t = at
            .saturating_duration_since(epoch)
            .min(frame_at)
            .max(last_at);
        if last_pt == Some(p) {
            continue;
        }
        last_pt = Some(p);
        last_at = t;
        trail_samples.push(Sample::desktop(p, dpi, monitor, t));
    }
    if trail_samples.is_empty() {
        trail_samples.push(Sample::desktop(point, dpi, monitor, frame_at.max(last_at)));
    }
    trail_samples
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_hover_never_starts_a_morph_and_dwell_uses_real_time() {
        use CursorKind::{
            CustomLink, Grab, Link, Magnifier, Move, Normal, ResizeNeSw, ResizeNs, ResizeNwSe,
            ResizeWe, SplitNs, SplitWe, Text,
        };
        let start = Instant::now();
        for hz in [30, 60, 90, 120, 144, 160, 240] {
            let tick = Duration::from_secs_f64(1.0 / hz as f64);
            for target in [
                Text, Link, CustomLink, ResizeWe, ResizeNs, ResizeNeSw, ResizeNwSe, SplitWe,
                SplitNs, Magnifier, Move, Grab,
            ] {
                let mut gate = HoverDwell::default();
                let mut now = start;
                assert_eq!(gate.resolve(Normal, now, true, false), Normal);
                // A long idle interval before the first observation counts for nothing.
                now += Duration::from_secs(1);
                for _ in 0..4 {
                    let entered = now;
                    while now - entered < HoverDwell::DWELL {
                        assert_eq!(gate.resolve(target, now, true, false), Normal);
                        now += tick;
                    }
                    assert_eq!(gate.resolve(Normal, now, true, false), Normal);
                    assert!(gate.pending.is_none());
                    now += tick;
                }
                assert_eq!(gate.resolve(target, now, true, false), Normal);
                assert_eq!(
                    gate.resolve(target, now + Duration::from_millis(44), true, false),
                    Normal
                );
                assert_eq!(
                    gate.resolve(target, now + Duration::from_millis(45), true, false),
                    target
                );
                assert!(gate.pending.is_none());
            }
        }
    }

    #[test]
    fn hover_resets_on_interrupt_and_never_delays_clicks_drag_or_status() {
        use CursorKind::{
            Busy, CustomLink, Grabbing, Link, No, Normal, ResizeNs, ResizeWe, SplitNs, SplitWe,
            Text, WheelRest,
        };
        let start = Instant::now();
        let mut gate = HoverDwell::default();
        let mut read = |ms, shape, pressed| {
            gate.resolve(shape, start + Duration::from_millis(ms), true, pressed)
        };
        assert_eq!(read(0, SplitWe, false), SplitWe);
        assert_eq!(read(1, SplitNs, false), SplitNs);
        assert_eq!(read(2, Normal, false), Normal);
        assert_eq!(read(3, Text, false), Normal);
        assert_eq!(read(43, Link, false), Normal);
        assert_eq!(read(48, CustomLink, false), Normal);
        assert_eq!(read(88, Link, false), Link);
        assert_eq!(read(90, Text, false), Link);
        assert_eq!(read(130, CursorKind::None, false), CursorKind::None);
        assert_eq!(read(220, Text, false), Link);
        assert_eq!(read(221, Text, true), Text);
        assert_eq!(read(222, ResizeWe, true), ResizeWe);
        assert_eq!(read(223, ResizeNs, false), ResizeNs);
        for (ms, status) in [(225, Busy), (230, No), (235, Grabbing), (240, WheelRest)] {
            assert_eq!(read(ms, Normal, false), Normal);
            assert_eq!(read(ms + 1, Text, false), Normal);
            assert_eq!(read(ms + 2, status, false), status);
        }
        let now = start + Duration::from_secs(1);
        assert_eq!(gate.resolve(Normal, now, false, false), Normal);
        assert_eq!(gate.resolve(Text, now, false, false), Text);
        assert_eq!(gate.resolve(Link, now, false, false), Link);
        assert_eq!(gate.resolve(SplitWe, now, false, false), Link);
        assert_eq!(gate.resolve(SplitWe, now, false, true), SplitWe);
    }

    #[test]
    fn hover_keeps_the_moving_arrow_pixels_and_plays_the_complete_entry() {
        use CursorKind::{Link, Normal, ResizeWe, SplitWe, Text};
        let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets");
        let settings = serde_json::json!({"CursorTheme":"Standard","CursorScalePercent":70});
        let mut actual = PointerEngine::new(&assets).unwrap();
        let mut expected = PointerEngine::new(&assets).unwrap();
        let mut gate = HoverDwell::default();
        let start = Instant::now();
        let mut intermediate = 0;
        for i in 0..100 {
            let observed = match i {
                2..=5 => Link,
                6..=11 => Text,
                12..=15 => ResizeWe,
                16..=20 => SplitWe,
                25.. => Text,
                _ => Normal,
            };
            let now = start + Duration::from_micros(6250 * i);
            let input = PointerInput {
                x: 100 + (i.min(40) as i32) * 14,
                y: 100 + (i.min(30) as i32) * 3,
                dpi: 192,
                kind: gate.resolve(observed, now, true, false),
                ..Default::default()
            };
            // At 160 Hz, the eighth interval after entry is the first >= 45 ms.
            let reference = PointerInput {
                kind: if i < 33 { Normal } else { Text },
                ..input
            };
            let frame = actual
                .update(&settings, input, 1.0 / 160.0)
                .unwrap()
                .unwrap();
            let other = expected
                .update(&settings, reference, 1.0 / 160.0)
                .unwrap()
                .unwrap();
            assert_eq!(
                (frame.hotspot_x, frame.hotspot_y, frame.width, frame.height),
                (other.hotspot_x, other.hotspot_y, other.width, other.height)
            );
            assert!(frame.pixels == other.pixels, "frame {i}");
            if i < 33 {
                assert_eq!(actual.shape_kind(), Normal);
            } else if actual.progress > 0.0 && actual.progress < 1.0 {
                intermediate += 1;
            }
        }
        assert!(intermediate > 20);
        assert_eq!(actual.shape_kind(), Text);
        assert_eq!(actual.progress, 1.0);
    }

    #[test]
    fn a_position_only_slot_requires_fast_input_and_render_headroom() {
        assert!(!allow_position_slot(Duration::from_nanos(8_341_667)));
        assert!(allow_position_slot(Duration::from_nanos(16_683_333)));
        for hz in [30, 50, 60, 75, 90, 100, 120, 144, 240] {
            let period = Duration::from_secs_f64(1.0 / hz as f64);
            assert_eq!(position_slot(period, period, 2), hz < 120);
            assert!(!position_slot(period, period, 1));
            assert!(!position_slot(period, period / 2, 20));
        }
    }

    #[test]
    fn pacing_does_not_accumulate_overshoot_or_replay_stalled_frames() {
        let mut cadence = Cadence::default();
        let epoch = Instant::now();
        let frame = Duration::from_micros(6250);
        let mut due = cadence.next(epoch, frame);
        for i in 2..=160 {
            due = cadence.next(due + Duration::from_micros(700), frame);
            assert_eq!(due, epoch + frame * i);
        }
        let late = due + Duration::from_millis(150);
        assert_eq!(cadence.next(late, frame), late + frame);
        let early = late + Duration::from_millis(2);
        assert_eq!(cadence.next(early, frame), early + frame);
        let switched = early + frame + Duration::from_millis(1);
        let slow = Duration::from_nanos(16_666_667);
        assert_eq!(cadence.next(switched, slow), switched + slow);
    }
}
