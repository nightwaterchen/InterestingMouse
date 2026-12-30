//! A frame deadline, process state notifications, and the Win32 message queue.
mod display;
use display::{Display, Displays};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        OnceLock,
    },
    time::Duration,
};
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::{CloseHandle, HANDLE, WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT},
        System::Threading::{
            CreateEventW, CreateWaitableTimerExW, SetEvent, SetWaitableTimer, WaitForSingleObject,
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, INFINITE, TIMER_ALL_ACCESS,
        },
        UI::WindowsAndMessaging::{MsgWaitForMultipleObjectsEx, MWMO_INPUTAVAILABLE, QS_ALLINPUT},
    },
};

pub(crate) const IDLE_PERIOD: Duration = Duration::from_millis(100);
const MIN_UI_PERIOD: Duration = Duration::from_nanos(8_333_333);
const DEFAULT_PERIOD: Duration = Duration::from_nanos(16_666_667);

struct OwnedHandle(isize);

impl OwnedHandle {
    fn handle(&self) -> HANDLE {
        HANDLE(self.0 as *mut _)
    }
}

impl From<HANDLE> for OwnedHandle {
    fn from(handle: HANDLE) -> Self {
        Self(handle.0 as isize)
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.handle()) };
    }
}

struct Signals {
    state: Option<OwnedHandle>,
    input: Option<OwnedHandle>,
    input_pending: AtomicBool,
}

impl Signals {
    fn new() -> Self {
        let event = || unsafe { CreateEventW(None, false, false, PCWSTR::null()) };
        Self {
            state: event().ok().map(OwnedHandle::from),
            input: event().ok().map(OwnedHandle::from),
            input_pending: AtomicBool::new(false),
        }
    }

    fn notify_input(&self) {
        // One wake covers every sample until this consumer starts its next
        // frame. The motion queue and button routing remain authoritative.
        if let Some(input) = &self.input {
            if !self.input_pending.swap(true, Ordering::AcqRel) {
                let _ = unsafe { SetEvent(input.handle()) };
            }
        }
    }

    fn clear_input(&self) {
        if !self.input_pending.load(Ordering::Acquire) {
            return;
        }
        if let Some(event) = &self.input {
            let _ = unsafe { WaitForSingleObject(event.handle(), 0) };
            // Re-arm before reading input, after discarding the prior signal.
            self.input_pending.store(false, Ordering::Release);
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Target {
    Ui,
    Pointer,
}

impl Target {
    fn signals(self) -> &'static Signals {
        static UI: OnceLock<Signals> = OnceLock::new();
        static POINTER: OnceLock<Signals> = OnceLock::new();
        match self {
            Self::Ui => UI.get_or_init(Signals::new),
            Self::Pointer => POINTER.get_or_init(Signals::new),
        }
    }

    pub(crate) fn notify(self) {
        if let Some(event) = &self.signals().state {
            let _ = unsafe { SetEvent(event.handle()) };
        }
    }

    pub(crate) fn notify_input(self) {
        self.signals().notify_input();
    }
}

pub(crate) struct FrameWait {
    target: Target,
    signals: &'static Signals,
    timer: Option<OwnedHandle>,
    displays: Displays,
    current: Option<Display>,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Wake {
    Input,
    Timer,
    Other,
}

impl FrameWait {
    pub(crate) fn new(target: Target) -> Self {
        let timer = |flags| unsafe {
            CreateWaitableTimerExW(None, PCWSTR::null(), flags, TIMER_ALL_ACCESS.0)
        };
        Self {
            target,
            signals: target.signals(),
            timer: timer(CREATE_WAITABLE_TIMER_HIGH_RESOLUTION)
                .or_else(|_| timer(0))
                .ok()
                .map(OwnedHandle::from),
            displays: Displays::default(),
            current: None,
        }
    }

    pub(crate) fn refresh_period(&mut self, point: (i32, i32)) -> Duration {
        let display = self.displays.at(point, crate::native::desktop_revision());
        self.current = Some(display);
        frame_period(self.target, display.period)
    }

    pub(crate) fn monitor_id(&self) -> isize {
        self.current.map_or(0, |s| s.monitor.0 as isize)
    }

    #[cfg(feature = "full")]
    pub(crate) fn bounds(&self) -> super::Rect {
        self.current.map(|s| s.bounds).unwrap_or_default()
    }

    pub(crate) fn dpi(&self) -> u32 {
        self.current.map_or(96, |s| s.dpi)
    }

    pub(crate) fn clear_input(&self) {
        self.signals.clear_input();
    }

    /// During paced animation, the next refresh deadline coalesces input.
    /// An idle frame can be interrupted immediately by physical input.
    pub(crate) fn wait(&self, delay: Option<Duration>, wake_on_input: bool) -> Wake {
        if delay == Some(Duration::ZERO) {
            return Wake::Timer;
        }
        let mut handles = [HANDLE::default(); 3];
        let mut count = 0;
        if let Some(event) = &self.signals.state {
            handles[count] = event.handle();
            count += 1;
        }
        let input_index = count;
        let input = self.signals.input.as_ref().filter(|_| wake_on_input);
        if let Some(event) = input {
            handles[count] = event.handle();
            count += 1;
        }
        let mut timeout = if self.signals.state.is_none() {
            IDLE_PERIOD.as_millis() as u32
        } else {
            INFINITE
        };
        let timer_index = count;
        if let Some(delay) = delay {
            let ticks = delay.as_nanos().div_ceil(100).clamp(1, i64::MAX as u128) as i64;
            if let Some(timer) = self.timer.as_ref().filter(|timer| {
                unsafe { SetWaitableTimer(timer.handle(), &-ticks, 0, None, None, false) }.is_ok()
            }) {
                handles[count] = timer.handle();
                count += 1;
            } else {
                timeout = delay
                    .as_nanos()
                    .div_ceil(1_000_000)
                    .min(u32::MAX as u128 - 1) as u32;
            }
        }
        let result = unsafe {
            MsgWaitForMultipleObjectsEx(
                Some(&handles[..count]),
                timeout,
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            )
        };
        if result == WAIT_FAILED {
            std::thread::sleep(delay.unwrap_or(IDLE_PERIOD).min(IDLE_PERIOD));
        }
        if input.is_some() && result.0 == WAIT_OBJECT_0.0 + input_index as u32 {
            Wake::Input
        } else if (timer_index < count && result.0 == WAIT_OBJECT_0.0 + timer_index as u32)
            || (timer_index == count && delay.is_some() && result == WAIT_TIMEOUT)
        {
            Wake::Timer
        } else {
            Wake::Other
        }
    }
}

fn frame_period(target: Target, display: Duration) -> Duration {
    match target {
        Target::Pointer => display,
        Target::Ui => display.max(MIN_UI_PERIOD),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;
    use windows::Win32::{
        Foundation::POINT,
        Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONEAREST},
    };

    #[test]
    fn pointer_follows_each_display_without_speeding_up_the_ui() {
        for hz in [60, 120, 144, 160, 240, 360] {
            let frame = Duration::from_secs_f64(1.0 / hz as f64);
            assert_eq!(frame_period(Target::Pointer, frame), frame);
            assert_eq!(frame_period(Target::Ui, frame), frame.max(MIN_UI_PERIOD));
        }
    }

    #[test]
    fn changing_monitors_selects_their_physical_bounds_dpi_and_period_together() {
        use windows::Win32::UI::HiDpi::{
            SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        };
        // The test binary does not embed the application's PerMonitorV2 manifest.
        let previous =
            unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        assert!(!previous.0.is_null());
        let mut wait = FrameWait::new(Target::Pointer);
        let displays = crate::platform::display_rectangles();
        assert!(!displays.is_empty());
        for screen in displays.iter().chain(displays.iter().rev()) {
            let x = screen.left + screen.width() / 2;
            let y = screen.top + screen.height() / 2;
            let monitor = unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) };
            let period = wait.refresh_period((x, y));
            assert!(period >= Duration::from_millis(1) && period <= Duration::from_millis(50));
            assert_eq!(wait.current.unwrap().bounds, *screen);
            eprintln!("display {screen:?} dpi={} period={period:?}", wait.dpi());
            assert_eq!(wait.dpi(), crate::platform::dpi_at((x, y)));
            assert_eq!(wait.monitor_id(), monitor.0 as isize);
        }
        unsafe {
            let _ = SetThreadDpiAwarenessContext(previous);
        }
    }

    #[test]
    fn bursts_wake_once_per_frame_and_the_next_sample_can_wake_again() {
        let signals = Signals::new();
        let event = signals.input.as_ref().unwrap().handle();
        for _ in 0..4 {
            signals.clear_input();
            signals.notify_input();
            assert_eq!(unsafe { WaitForSingleObject(event, 0) }, WAIT_OBJECT_0);
            for _ in 0..1000 {
                signals.notify_input();
            }
            assert_eq!(unsafe { WaitForSingleObject(event, 0) }, WAIT_TIMEOUT);
        }
    }

    #[test]
    fn queued_notifications_release_a_wait_without_consuming_the_other_target() {
        let ui = FrameWait::new(Target::Ui);
        let pointer = FrameWait::new(Target::Pointer);
        pointer.clear_input();
        Target::Ui.notify();
        Target::Pointer.notify_input();
        let started = Instant::now();
        assert_eq!(ui.wait(Some(Duration::from_secs(2)), false), Wake::Other);
        assert_eq!(
            pointer.wait(Some(Duration::from_secs(2)), true),
            Wake::Input
        );
        assert!(started.elapsed() < Duration::from_secs(1));

        Target::Ui.notify_input();
        ui.clear_input();
        assert_ne!(ui.wait(Some(Duration::from_millis(1)), true), Wake::Input);
    }
}
