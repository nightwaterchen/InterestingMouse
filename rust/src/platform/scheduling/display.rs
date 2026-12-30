//! One cache per presenting thread. Read the active paths on a desktop change,
//! never enumerate adapters or walk the display topology on a normal frame.
use super::DEFAULT_PERIOD;
use crate::platform::{monitor_dpi, Rect};
use std::time::{Duration, Instant};
use windows::{
    core::PCWSTR,
    Win32::{
        Devices::Display::{
            DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QueryDisplayConfig,
            DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_HEADER,
            DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME,
            QDC_ONLY_ACTIVE_PATHS,
        },
        Foundation::{ERROR_SUCCESS, POINT},
        Graphics::Gdi::{
            EnumDisplaySettingsW, GetMonitorInfoW, MonitorFromPoint, DEVMODEW,
            ENUM_CURRENT_SETTINGS, HMONITOR, MONITORINFOEXW, MONITOR_DEFAULTTONEAREST,
        },
    },
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Display {
    pub monitor: HMONITOR,
    pub bounds: Rect,
    pub dpi: u32,
    pub period: Duration,
}

type Device = [u16; 32];

fn period(numerator: u32, denominator: u32) -> Option<Duration> {
    let hz = numerator as f64 / denominator as f64;
    (20.0..=1000.0)
        .contains(&hz)
        .then(|| Duration::from_secs_f64(1.0 / hz))
}

fn active_rates() -> Vec<(Device, Duration)> {
    let (mut n, mut m) = (0, 0);
    let flags = QDC_ONLY_ACTIVE_PATHS;
    let mut rates = Vec::new();
    unsafe {
        if GetDisplayConfigBufferSizes(flags, &mut n, &mut m) != ERROR_SUCCESS || n == 0 {
            return rates;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); n as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); m as usize];
        if QueryDisplayConfig(
            flags,
            &mut n,
            paths.as_mut_ptr(),
            &mut m,
            modes.as_mut_ptr(),
            None,
        ) != ERROR_SUCCESS
        {
            return rates;
        }
        for path in &paths[..n as usize] {
            let rate = path.targetInfo.refreshRate;
            let Some(interval) = period(rate.Numerator, rate.Denominator) else {
                continue;
            };
            let mut name = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                    size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                    adapterId: path.sourceInfo.adapterId,
                    id: path.sourceInfo.id,
                },
                ..Default::default()
            };
            if DisplayConfigGetDeviceInfo(&mut name.header) == 0 {
                rates.push((name.viewGdiDeviceName, interval));
            }
        }
    }
    rates
}

fn source_period(rates: &[(Device, Duration)], device: &Device) -> Option<Duration> {
    // A mirrored source has one cursor. Keep up with its fastest active output.
    rates
        .iter()
        .filter(|(name, _)| name == device)
        .map(|&(_, dt)| dt)
        .min()
}

fn legacy_period(device: &Device) -> Option<Duration> {
    let mut mode = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    unsafe { EnumDisplaySettingsW(PCWSTR(device.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode) }
        .as_bool()
        .then_some(mode.dmDisplayFrequency)
        .and_then(|hz| period(hz, 1))
}

#[derive(Default)]
pub(super) struct Displays {
    revision: Option<u64>,
    retry: Option<Instant>,
    rates: Vec<(Device, Duration)>,
    screens: Vec<Display>,
}

impl Displays {
    pub(super) fn at(&mut self, point: (i32, i32), revision: u64) -> Display {
        if self.revision != Some(revision) || self.retry.is_some_and(|at| Instant::now() >= at) {
            self.rates = active_rates();
            self.screens.clear();
            self.revision = Some(revision);
            self.retry = None;
        }
        if let Some(&screen) = self
            .screens
            .iter()
            .find(|s| s.bounds.contains(point.into()))
        {
            return screen;
        }
        let (x, y) = point;
        let monitor = unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) };
        // A gap in the virtual desktop can still map to a cached monitor.
        if let Some(&screen) = self.screens.iter().find(|s| s.monitor == monitor) {
            return screen;
        }
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        let valid = unsafe { GetMonitorInfoW(monitor, &mut info.monitorInfo) }.as_bool();
        let rect = info.monitorInfo.rcMonitor;
        let dpi = monitor_dpi(monitor);
        let exact = source_period(&self.rates, &info.szDevice);
        if !valid || dpi.is_none() || exact.is_none() {
            // During a mode transition or a remote session CCD can be unavailable.
            // Keep presenting and retry only on a subsequent frame.
            self.retry = Some(Instant::now() + Duration::from_secs(2));
        }
        let screen = Display {
            monitor,
            bounds: Rect {
                left: rect.left,
                top: rect.top,
                right: rect.right,
                bottom: rect.bottom,
            },
            dpi: dpi.unwrap_or(96),
            period: if valid {
                exact
                    .or_else(|| legacy_period(&info.szDevice))
                    .unwrap_or(DEFAULT_PERIOD)
            } else {
                DEFAULT_PERIOD
            },
        };
        self.screens.push(screen);
        screen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fractional_and_mirrored_outputs_keep_their_own_timing() {
        assert_eq!(period(60_000, 1001), Some(Duration::from_nanos(16_683_333)));
        assert_eq!(period(120_000, 1001), Some(Duration::from_nanos(8_341_667)));
        for (n, d) in [(0, 0), (0, 1), (1, 0), (1, 1), (1001, 1)] {
            assert_eq!(period(n, d), None);
        }
        let a = [1; 32];
        let b = [2; 32];
        let rates = [
            (b, period(60_000, 1001).unwrap()),
            (a, DEFAULT_PERIOD),
            (a, period(144, 1).unwrap()),
        ];
        assert_eq!(source_period(&rates, &a), period(144, 1));
        assert_eq!(source_period(&rates, &b), period(60_000, 1001));
        assert_eq!(source_period(&rates, &[3; 32]), None);
    }

    #[test]
    fn revisiting_a_display_uses_the_cache_until_reconfiguration_or_retry() {
        let fake = Display {
            monitor: HMONITOR::default(),
            bounds: Rect {
                left: -240,
                top: -40,
                right: 240,
                bottom: 160,
            },
            dpi: 777,
            period: Duration::from_nanos(123),
        };
        let mut displays = Displays {
            revision: Some(9),
            screens: vec![fake],
            ..Default::default()
        };
        assert_eq!(displays.at((-100, 0), 9), fake);
        assert_ne!(displays.at((0, 0), 10), fake);
        displays.screens = vec![fake];
        displays.retry = Some(Instant::now());
        assert_ne!(displays.at((0, 0), 10), fake);
    }

    #[test]
    fn active_sources_agree_with_windows_on_each_connected_screen() {
        let mut displays = Displays::default();
        for bounds in crate::platform::display_rectangles() {
            let display = displays.at((bounds.left, bounds.top), 0);
            let mut info = MONITORINFOEXW::default();
            info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            assert!(unsafe { GetMonitorInfoW(display.monitor, &mut info.monitorInfo) }.as_bool());
            let exact = source_period(&displays.rates, &info.szDevice);
            let fallback = legacy_period(&info.szDevice);
            eprintln!("{bounds:?} active={exact:?} fallback={fallback:?}");
            assert_eq!(display.period, exact.or(fallback).unwrap_or(DEFAULT_PERIOD));
        }
    }
}
