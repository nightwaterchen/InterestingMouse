//! The standard QQ and KuGou skins draw the playback bar in their main window.
//! Only accept the observed heart at its DPI-scaled location. Other layouts
//! and transient frames have no actionable control.
use super::{window_process, MusicPlayer};
use crate::reveal::native::Dib;
use std::{
    sync::{mpsc, OnceLock},
    thread,
    time::Duration,
};
use windows::{
    core::Result,
    Win32::{
        Foundation::{HWND, LPARAM, POINT, RECT, WPARAM},
        Graphics::Gdi::ScreenToClient,
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    },
};

// Samples at two-DIP intervals, from top to bottom, least significant bit
// on the left. KuGou prints a changing like count over the upper right.
const QQ_OUTLINE: [u16; 11] = [0, 0, 0x354, 0x222, 2, 0x202, 0x204, 0x108, 0x90, 0x20, 0];
const QQ_SOLID: [u16; 11] = [
    0, 0, 0x3fc, 0x3fe, 0x3fe, 0x3fe, 0x3fc, 0x1fc, 0xf8, 0x20, 0,
];
const KG_OUTLINE: [u16; 11] = [0, 0x58, 4, 2, 0x402, 2, 0x204, 0x88, 0x50, 0, 0];
const KG_SOLID: [u16; 11] = [0, 0x58, 0x7c, 0x7e, 0x7fe, 0x3fe, 0x3fc, 0xf8, 0x70, 0, 0];

impl Button {
    fn identify(player: MusicPlayer, hwnd: HWND) -> Option<Self> {
        let (process, class, left, bottom) = match player {
            MusicPlayer::QqMusic => ("qqmusic", "TXGuiFoundation", 316, 39),
            MusicPlayer::Kugou => ("kugou", "kugou_ui", 102, 24),
            _ => return None,
        };
        unsafe {
            if IsIconic(hwnd).as_bool()
                || !IsWindowVisible(hwnd).as_bool()
                || GetWindow(hwnd, GW_OWNER).is_ok()
                || (GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_DISABLED.0) != 0
            {
                return None;
            }
            let popup = GetLastActivePopup(hwnd);
            if popup != hwnd && IsWindowVisible(popup).as_bool() {
                return None;
            }
            let mut name = [0u16; 64];
            let count = GetClassNameW(hwnd, &mut name) as usize;
            if !name[..count].iter().copied().eq(class.encode_utf16())
                || window_process(hwnd).as_deref() != Some(process)
            {
                return None;
            }
            let mut bounds = RECT::default();
            GetWindowRect(hwnd, &mut bounds).ok()?;
            let dpi = GetDpiForWindow(hwnd) as i32;
            if !(96..=384).contains(&dpi) {
                return None;
            }
            let scaled = |dip| (dip * dpi + 48) / 96;
            if bounds.right - bounds.left < scaled(500) || bounds.bottom - bounds.top < scaled(220)
            {
                return None;
            }
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            Some(Self {
                hwnd: hwnd.0 as isize,
                player,
                pid,
                bounds,
                dpi,
                x: scaled(left),
                y: bounds.bottom - bounds.top - scaled(bottom),
            })
        }
    }

    fn handle(&self) -> HWND {
        HWND(self.hwnd as _)
    }

    pub(super) fn click(self) -> Result<()> {
        let hwnd = self.handle();
        if Self::identify(self.player, hwnd) != Some(self) {
            return Ok(());
        }
        unsafe {
            let mut p = POINT {
                x: self.bounds.left + self.x,
                y: self.bounds.top + self.y,
            };
            if !ScreenToClient(hwnd, &mut p).as_bool()
                || !(0..=32767).contains(&p.x)
                || !(0..=32767).contains(&p.y)
            {
                return Ok(());
            }
            let at = LPARAM(((p.y << 16) | p.x) as isize);
            PostMessageW(Some(hwnd), WM_LBUTTONDOWN, WPARAM(1), at)?;
            PostMessageW(Some(hwnd), WM_LBUTTONUP, WPARAM(0), at)
        }
    }

    fn read(self, progress: &mut Option<f64>) -> Option<bool> {
        if Self::identify(self.player, self.handle()) != Some(self) {
            return None;
        }
        let margin = (12 * self.dpi + 48) / 96;
        let full_width = (self.bounds.right - self.bounds.left) as u32;
        let height = (self.y + margin + 1) as u32;
        let sample_bar =
            self.player == MusicPlayer::Kugou && full_width as u64 * height as u64 <= 4_000_000;
        let width = if sample_bar {
            full_width
        } else {
            (self.x + margin + 1) as u32
        };
        if width as u64 * height as u64 > 4_000_000 {
            return None;
        }
        let mut dib = Dib::new(width, height).ok()?;
        if !dib.capture(self.hwnd) {
            return None;
        }
        if sample_bar {
            let y = self.bounds.bottom - self.bounds.top - (76 * self.dpi + 48) / 96;
            let stride = width as usize * 4;
            let start = y as usize * stride;
            *progress = dib
                .bytes()
                .get(start..start + stride)
                .and_then(kugou_progress);
        }
        let pixel = |dx: i32, dy: i32| -> [u8; 3] {
            let scaled = |dip: i32| (dip * self.dpi).signum() * ((dip.abs() * self.dpi + 48) / 96);
            let x = (self.x + scaled(dx)) as usize;
            let y = (self.y + scaled(dy)) as usize;
            let offset = 4 * (y * width as usize + x);
            dib.bytes()[offset..offset + 3].try_into().unwrap()
        };
        let bg = pixel(-12, -12);
        let mut rows = [0; 11];
        for (row, y) in rows.iter_mut().zip((-10..=10).step_by(2)) {
            for (bit, x) in (-10..=10).step_by(2).enumerate() {
                if self.player == MusicPlayer::Kugou && x >= 4 && y <= -4 {
                    continue;
                }
                if pixel(x, y)
                    .iter()
                    .zip(bg)
                    .any(|(&a, b)| a.abs_diff(b) >= 50)
                {
                    *row |= 1 << bit;
                }
            }
        }
        let [blue, green, red] = pixel(0, 0);
        let solid = red.saturating_sub(blue) > 35 && red.saturating_sub(green) > 45;
        classify(self.player, rows, solid)
    }
}

// KuGou 20's default skin draws a solid blue played section followed by a
// pale track. A short marker may be painted over the unplayed section.
fn kugou_progress(row: &[u8]) -> Option<f64> {
    let pixels = row.chunks_exact(4);
    let width = pixels.len();
    let played = pixels
        .clone()
        .take_while(|p| p[..3] == [255, 119, 0])
        .count();
    if played == 0 || played == width {
        return None;
    }
    let mut rest = pixels.skip(played);
    if let Some(first) = rest.position(|p| p[..3] != [244, 231, 226]) {
        // KuGou 20 at 200% draws one 6px #1177F4 tick. A second blue
        // progress segment, unknown colours or a wide gap invalidate the row.
        let marker = (played + first) * 4;
        let mut remaining = row[marker..].chunks_exact(4);
        if first == 0
            || remaining.len() <= 6
            || !remaining.by_ref().take(6).all(|p| p[..3] == [244, 119, 17])
            || !remaining.all(|p| p[..3] == [244, 231, 226])
        {
            return None;
        }
    }
    Some(played as f64 / width as f64)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Button {
    hwnd: isize,
    player: MusicPlayer,
    pid: u32,
    bounds: RECT,
    dpi: i32,
    x: i32,
    y: i32,
}

fn classify(player: MusicPlayer, rows: [u16; 11], solid: bool) -> Option<bool> {
    let reference = match (player, solid) {
        (MusicPlayer::QqMusic, false) => QQ_OUTLINE,
        (MusicPlayer::QqMusic, true) => QQ_SOLID,
        (MusicPlayer::Kugou, false) => KG_OUTLINE,
        (MusicPlayer::Kugou, true) => KG_SOLID,
        _ => return None,
    };
    let difference: u32 = rows
        .iter()
        .zip(reference)
        .map(|(a, b)| (a ^ b).count_ones())
        .sum();
    (difference <= 4).then_some(solid)
}

pub(super) fn find(
    player: MusicPlayer,
    windows: &[HWND],
    progress: &mut Option<f64>,
) -> Option<(bool, Button)> {
    let mut buttons = windows
        .iter()
        .filter_map(|&hwnd| Button::identify(player, hwnd));
    let button = buttons.next()?;
    if buttons.next().is_some() {
        return None;
    }
    // Allow one request while the capture thread starts. PrintWindow can block
    // in another process, so all subsequent sends remain non-blocking.
    type Request = (Button, mpsc::Sender<(Option<bool>, Option<f64>)>);
    static CAPTURE: OnceLock<mpsc::SyncSender<Request>> = OnceLock::new();
    let worker = CAPTURE.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel::<Request>(1);
        thread::spawn(move || {
            let _dpi = crate::reveal::native::DpiContext::physical();
            for (button, reply) in rx {
                let mut progress = None;
                let liked = button.read(&mut progress);
                let _ = reply.send((liked, progress));
            }
        });
        tx
    });
    let (tx, rx) = mpsc::channel();
    worker.try_send((button, tx)).ok()?;
    let (liked, position) = rx.recv_timeout(Duration::from_millis(350)).ok()?;
    *progress = position;
    Some((liked?, button))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn kugou_progress_requires_a_continuous_two_colour_track() {
        let mut bar = [255, 119, 0, 0].repeat(1328);
        assert_eq!(kugou_progress(&bar), None);
        bar.extend([244, 231, 226, 255].repeat(792));
        let seconds = kugou_progress(&bar).unwrap() * 320.026;
        assert!((seconds - 201.0).abs() < 0.6);
        bar[200] = 30;
        assert_eq!(kugou_progress(&bar), None);
        assert_eq!(kugou_progress(&[244, 231, 226, 0].repeat(2120)), None);
    }
    #[test]
    fn kugou_progress_ignores_one_verified_unplayed_marker() {
        let mut bar = [255, 119, 0, 255].repeat(24);
        bar.extend([244, 231, 226, 255].repeat(550));
        bar.extend([244, 119, 17, 255].repeat(6));
        bar.extend([244, 231, 226, 255].repeat(1540));
        assert_eq!(kugou_progress(&bar), Some(24.0 / 2120.0));
        bar[574 * 4 + 2] = 0;
        assert_eq!(kugou_progress(&bar), None);
        bar[574 * 4 + 2] = 17;
        bar.extend([244, 119, 17, 255].repeat(6));
        bar.extend([244, 231, 226, 255].repeat(40));
        assert_eq!(kugou_progress(&bar), None);
    }
    #[test]
    fn skin_needs_both_the_heart_contour_and_fill() {
        for (player, outline, solid) in [
            (MusicPlayer::QqMusic, QQ_OUTLINE, QQ_SOLID),
            (MusicPlayer::Kugou, KG_OUTLINE, KG_SOLID),
        ] {
            assert_eq!(classify(player, outline, false), Some(false));
            assert_eq!(classify(player, solid, true), Some(true));
            assert_eq!(classify(player, solid, false), None);
            assert_eq!(classify(player, [0; 11], false), None);
            assert_eq!(classify(player, [0x7ff; 11], true), None);
        }
    }
}
