//! Kuwo 9.3.9 desktop fallback. The default Windows skin publishes a caption
//! and a playback bar, but no SMTC session. No global media keys or cursor input.
use super::{favorite, Artwork, Favorite, FavoriteState, MediaCommand, MusicState};
use crate::reveal::native::{process_name, Dib};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, OnceLock,
    },
    time::{Duration, Instant},
};
use windows::{
    core::w,
    Win32::{
        Foundation::{HWND, LPARAM, RECT, WPARAM},
        UI::{
            HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_UNAWARE},
            WindowsAndMessaging::*,
        },
    },
};

pub(super) const SOURCE: &str = "KwMusic.exe";

// The client stores a URL and its 70px JPEG in separate .dat files. Use
// only the album path, never the scheme or destination from a cache file.
fn album_path(url: &str) -> Option<String> {
    let tail = url
        .trim()
        .strip_prefix("http://img1.kwcdn.kuwo.cn/star/albumcover/70/")?;
    let stem = tail.strip_suffix(".jpg")?;
    let mut parts = stem.split('/');
    let first = parts.next()?;
    let decimal = |v: &str| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit());
    if !(decimal(first)
        || first
            .strip_prefix('s')
            .and_then(|p| p.split_once('s'))
            .is_some_and(|(a, b)| decimal(a) && decimal(b)))
        || !decimal(parts.next()?)
        || !decimal(parts.next()?)
        || parts.next().is_some()
    {
        return None;
    }
    Some(format!("/star/albumcover/800/{tail}"))
}

pub(super) fn large_cover(reference: &[f32], wanted: &impl Fn() -> bool) -> Option<Artwork> {
    use std::{fs, path::PathBuf};
    if reference.is_empty() {
        return None;
    }
    let folder = PathBuf::from(std::env::var_os("PROGRAMDATA")?)
        .join("kuwodata/kwmusic2013/Res/cache/DOWNLOAD_ALBUM_PIC");
    let mut files = Vec::new();
    for entry in fs::read_dir(folder).ok()?.flatten().take(8192) {
        if !wanted() {
            return None;
        }
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "dat") {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if meta.is_file() && (1..=128 * 1024).contains(&meta.len()) {
            if let Ok(time) = meta.modified() {
                files.push((time, meta.len(), path));
            }
        }
    }
    files.sort_unstable_by_key(|(time, _, _)| std::cmp::Reverse(*time));
    let mut paths = Vec::new();
    for (time, size, path) in files.iter().take(256) {
        if !wanted() {
            return None;
        }
        if *size <= 256 {
            if let Some(url) = fs::read_to_string(path).ok().and_then(|s| album_path(&s)) {
                paths.push((*time, url));
            }
        }
    }
    for (time, _, path) in files.iter().take(256).filter(|(_, size, _)| *size > 256) {
        if !wanted() {
            return None;
        }
        let Ok(bytes) = fs::read(path) else { continue };
        if !bytes.starts_with(&[0xff, 0xd8, 0xff]) {
            continue;
        }
        let Some(thumb) = Artwork::decode(&bytes) else {
            continue;
        };
        if (thumb.width, thumb.height) != (70, 70) {
            continue;
        }
        let signature = thumb.signature();
        if signature.len() != reference.len()
            || super::cover_difference(&signature, reference) > 12.0
        {
            continue;
        }
        // Time is only a pairing hint. Reject ambiguous pairs and compare
        // the returned image against both the local file and the player bar.
        let mut candidates = paths.iter().filter(|(at, _)| {
            at.duration_since(*time)
                .or_else(|_| time.duration_since(*at))
                .is_ok_and(|d| d <= Duration::from_secs(3))
        });
        let Some((_, url)) = candidates.next() else {
            continue;
        };
        if candidates.next().is_some() {
            continue;
        }
        if !wanted() {
            return None;
        }
        let large = Artwork::decode(&super::http::get("img1.kuwo.cn", url, 8 * 1024 * 1024)?)?;
        let sig = large.signature();
        return (large.width == large.height
            && large.width > 70
            && sig.len() == reference.len()
            && super::cover_difference(&sig, &signature) <= 12.0
            && super::cover_difference(&sig, reference) <= 12.0)
            .then_some(large);
    }
    None
}

fn caption(value: &str) -> Option<(&str, &str)> {
    let (title, artist) = value.trim().strip_suffix("-酷我音乐")?.split_once('-')?;
    // An ambiguous delimiter must not silently turn part of a title into a singer.
    (!title.trim().is_empty() && !artist.trim().is_empty() && !artist.contains('-'))
        .then_some((title.trim(), artist.trim()))
}

// 7 x 9 digit masks sampled on the client at its own 96-DPI rendering scale.
// Read both clocks and both colons. A different font or layout returns no time.
const DIGITS: [u64; 10] = [
    0x1c64891e3468911c,
    0x0c783060c183060c,
    0x1c440810430c103e,
    0x1c4c0831c0c0933c,
    0x061c38b364dfc306,
    0x3e6081e06040833c,
    0x0e2081f22468d91c,
    0x7f04102081060810,
    0x1c448993e458d11c,
    0x1c44891223c0833c,
];

// Default playback bar at the client's own scale. A tooltip, a different
// layout or an intermediate animation must not be interpreted as a button.
const HEART_OUTLINE: [u16; 13] = [
    0x3c3c, 0x6246, 0xc183, 0x8001, 0x8001, 0x8001, 0x4002, 0x2004, 0x1008, 0x0810, 0x0420, 0x0240,
    0x0180,
];
const HEART_FILLED: [u16; 13] = [
    0x1818, 0x7e7e, 0xffff, 0xffff, 0xffff, 0x7ffe, 0x7ffe, 0x3ffc, 0x1ff8, 0x0ff0, 0x07e0, 0x03c0,
    0x0180,
];
const HEART_RIGHT: usize = 116;

struct Bar<'a> {
    pixels: &'a [u8],
    width: usize,
}
impl Bar<'_> {
    fn mask(&self, x: usize, y: usize, width: usize, height: usize, step: usize) -> u64 {
        let mut mask = 0;
        for j in 0..height {
            for i in 0..width {
                let offset = ((y + j * step) * self.width + x + i * step) * 4;
                mask = (mask << 1) | u64::from(self.pixels[offset + 1] > 105);
            }
        }
        mask
    }
    fn time(&self) -> Option<(u32, u32)> {
        let clock = |x| {
            let digit = |at| {
                DIGITS
                    .iter()
                    .position(|&v| v == self.mask(at, 26, 7, 9, 1))
                    .map(|n| n as u32)
            };
            let sec = digit(x + 17)? * 10 + digit(x + 24)?;
            let min = digit(x)? * 10 + digit(x + 7)?;
            (sec < 60).then_some(min * 60 + sec)
        };
        for x in 287..self.width - 73 {
            if self.mask(x + 14, 26, 3, 9, 1) != 0x12012
                || self.mask(x + 56, 26, 3, 9, 1) != 0x12012
            {
                continue;
            }
            if let (Some(at), Some(end)) = (clock(x), clock(x + 42)) {
                if end > 0 && at <= end {
                    return Some((at, end));
                }
            }
        }
        None
    }
    fn playing(&self) -> Option<bool> {
        let control = |cx: usize| self.mask(cx - 9, 27, 7, 7, 3);
        if control(56) != 0x2478b1000 || control(168) != 0x3070c1000 {
            return None;
        }
        match control(112) {
            0x1ff7e3c38f7ff => Some(false),
            0x1fe5cb972e5ff => Some(true),
            _ => None,
        }
    }
    fn liked(&self) -> Option<bool> {
        let mut outline = [0u16; 13];
        let mut filled = [0u16; 13];
        for row in 0..13 {
            let start = ((30 + row) * self.width + self.width - HEART_RIGHT - 8) * 4;
            for p in self.pixels[start..start + 64].chunks_exact(4) {
                outline[row] = (outline[row] << 1) | u16::from(p[1] > 105);
                filled[row] =
                    (filled[row] << 1) | u16::from(p[2] > 182 && p[1] < 138 && p[0] < 138);
            }
        }
        match (outline == HEART_OUTLINE, filled == HEART_FILLED) {
            (true, false) => Some(false),
            (false, true) => Some(true),
            _ => None,
        }
    }
    fn cover(&self) -> Artwork {
        let mut rgba = Vec::with_capacity(60 * 60 * 4);
        for y in 6..66 {
            let start = (y * self.width + 212) * 4;
            for p in self.pixels[start..start + 240].chunks_exact(4) {
                rgba.extend([p[2], p[1], p[0], 255]);
            }
        }
        Artwork {
            width: 60,
            height: 60,
            rgba,
        }
    }
}

pub(super) struct Frame {
    pub state: MusicState,
    pub artwork: Artwork,
    pub time: Option<(u32, u32)>,
    pub liked: Option<bool>,
    heart_x: i32,
    window: isize,
    y: i32,
}

fn title(hwnd: HWND) -> Option<String> {
    let mut buf = [0u16; 512];
    let n = unsafe { GetWindowTextW(hwnd, &mut buf) } as usize;
    (n > 0 && n < buf.len() - 1).then(|| String::from_utf16_lossy(&buf[..n]))
}
fn window() -> Option<HWND> {
    unsafe {
        let hwnd = FindWindowW(w!("kwmusicmaindlg"), None).ok()?;
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        (IsWindowVisible(hwnd).as_bool()
            && !IsIconic(hwnd).as_bool()
            && GetLastActivePopup(hwnd) == hwnd
            && crate::reveal::native::IsWindowEnabled(hwnd.0 as isize) != 0
            && process_name(pid).as_deref() == Some("kwmusic"))
        .then_some(hwnd)
    }
}
fn capture() -> Option<Frame> {
    let hwnd = window()?;
    let label = title(hwnd)?;
    let (song, artist) = caption(&label)?;
    let mut rect = RECT::default();
    unsafe {
        GetClientRect(hwnd, &mut rect).ok()?;
    }
    let (width, height) = (rect.right, rect.bottom);
    if width < 720 || height < 220 || width as i64 * height as i64 > 4_000_000 {
        return None;
    }
    let mut dib = Dib::new(width as u32, height as u32).ok()?;
    if !dib.capture(hwnd.0 as isize) || title(hwnd)? != label {
        return None;
    }
    let bar = Bar {
        pixels: &dib.bytes()[((height - 78) * width * 4) as usize..],
        width: width as usize,
    };
    let playing = bar.playing()?;
    Some(Frame {
        state: MusicState {
            title: song.to_owned(),
            artist: artist.to_owned(),
            source: SOURCE.into(),
            playing,
            can_toggle: true,
            can_previous: true,
            can_next: true,
            is_music: true,
            nothing: false,
            ..Default::default()
        },
        artwork: bar.cover(),
        time: bar.time(),
        liked: bar.liked(),
        heart_x: width - HEART_RIGHT as i32,
        window: hwnd.0 as isize,
        y: height - 42,
    })
}

pub(super) fn read() -> Option<Frame> {
    window()?;
    // PrintWindow runs on a dedicated thread. A stalled client cannot block
    // other players, and commands never run on the capture thread.
    type Request = mpsc::Sender<Option<Frame>>;
    static REQUEST: OnceLock<mpsc::SyncSender<Request>> = OnceLock::new();
    let worker = REQUEST.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel::<Request>(1);
        std::thread::spawn(move || {
            unsafe {
                let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_UNAWARE);
            }
            for reply in rx {
                let _ = reply.send(capture());
            }
        });
        tx
    });
    let (tx, rx) = mpsc::channel();
    worker.try_send(tx).ok()?;
    rx.recv_timeout(Duration::from_millis(200)).ok()?
}

impl Frame {
    pub fn favorite(&self) -> Option<Favorite> {
        Some(Favorite {
            track: favorite::Track::current(&self.state, None)?,
            state: FavoriteState::Known(self.liked?),
        })
    }
}

pub(super) fn command(expected: &MusicState, command: &MediaCommand) -> bool {
    let Some(frame) = read() else { return false };
    let x = match command {
        MediaCommand::Previous => 56,
        MediaCommand::Toggle => 112,
        MediaCommand::Next => 168,
        MediaCommand::ToggleFavorite(was) if frame.favorite().as_ref() == Some(was) => {
            frame.heart_x
        }
        _ => return false,
    };
    let hwnd = HWND(frame.window as _);
    if frame.state.title != expected.title
        || frame.state.artist != expected.artist
        || frame.state.playing != expected.playing
        || window() != Some(hwnd)
    {
        return false;
    }
    let point = LPARAM(((frame.y << 16) | x) as isize);
    unsafe {
        // Post in the same logical pixel space used by the capture worker.
        let previous = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_UNAWARE);
        let sent = PostMessageW(Some(hwnd), WM_LBUTTONDOWN, WPARAM(1), point).is_ok()
            && PostMessageW(Some(hwnd), WM_LBUTTONUP, WPARAM(0), point).is_ok();
        let _ = SetThreadDpiAwarenessContext(previous);
        sent
    }
}

pub(super) enum Backtrack {
    Reached,
    Interrupted,
    WrongPath,
}

// A changed caption confirms each Previous step. Do not drive through
// membership dialogs, invalid layouts or an unexpected change in the queue.
pub(super) fn backtrack(
    mut shown: MusicState,
    path: &[super::trail::Footprint],
    stop: &AtomicBool,
) -> Backtrack {
    for (index, target) in path.iter().enumerate() {
        if stop.load(Ordering::Acquire) || !command(&shown, &MediaCommand::Previous) {
            return Backtrack::Interrupted;
        }
        let started = Instant::now();
        let mut observed = None;
        loop {
            std::thread::sleep(Duration::from_millis(100));
            if stop.load(Ordering::Acquire) {
                return Backtrack::Interrupted;
            }
            let Some(next) = read() else {
                // The bar can be blank for one frame. Only sample again
                // while the main window is still enabled and unobstructed.
                if window().is_some() && started.elapsed() < Duration::from_millis(750) {
                    continue;
                }
                return Backtrack::Interrupted;
            };
            if next.state.title == shown.title && next.state.artist == shown.artist {
                if started.elapsed() > Duration::from_millis(2500) {
                    return Backtrack::WrongPath;
                }
                continue;
            }
            if next.state.title != target.title || next.state.artist != target.artist {
                return Backtrack::WrongPath;
            }
            // The caption changes before the transport finishes loading.
            // Wait for the intermediate row to settle before another click.
            if index + 1 < path.len() && observed != Some(next.state.playing) {
                if started.elapsed() > Duration::from_millis(2500) {
                    return Backtrack::Interrupted;
                }
                observed = Some(next.state.playing);
                continue;
            }
            shown = next.state;
            break;
        }
    }
    Backtrack::Reached
}

#[cfg(test)]
mod tests {
    use super::super::lyrics;
    use super::*;
    #[test]
    fn album_urls_are_limited_to_the_client_album_cache() {
        let base = "http://img1.kwcdn.kuwo.cn/star/albumcover/70/";
        for suffix in ["s4s36/50/4041997395.jpg", "53/56/102245125.jpg"] {
            assert_eq!(
                album_path(&format!("{base}{suffix}")),
                Some(format!("/star/albumcover/800/{suffix}"))
            );
        }
        for suffix in [
            "../50/1.jpg",
            "s4s36//1.jpg",
            "1/2/3.jpg?x=2",
            "2/4/5/6.jpg",
            "1/2/a.jpg",
            "s/s/3.png",
        ] {
            assert!(album_path(&format!("{base}{suffix}")).is_none());
        }
        assert!(album_path("http://other.example/star/albumcover/70/1/2/3.jpg").is_none());
        assert!(large_cover(&[], &|| true).is_none());
    }
    #[test]
    fn skin_heart_requires_complete_outline_or_red_fill_at_right_edge() {
        for width in [918, 1224] {
            for (rows, color, liked) in [
                (HEART_OUTLINE, [165, 165, 165, 255], false),
                (HEART_FILLED, [97, 97, 255, 255], true),
            ] {
                let mut pixels = vec![0u8; width * 78 * 4];
                for (y, row) in rows.iter().enumerate() {
                    for x in 0..16 {
                        if row & (0x8000 >> x) != 0 {
                            let offset = ((y + 30) * width + width - 124 + x) * 4;
                            pixels[offset..offset + 4].copy_from_slice(&color);
                        }
                    }
                }
                assert_eq!(
                    Bar {
                        pixels: &pixels,
                        width
                    }
                    .liked(),
                    Some(liked)
                );
                let last = (42 * width + width - 117) * 4;
                pixels[last..last + 4].fill(0);
                assert_eq!(
                    Bar {
                        pixels: &pixels,
                        width
                    }
                    .liked(),
                    None
                );
            }
        }
    }
    // Some previews show the full track length but skip after about 30 s.
    fn safe_play_sample((pos, end): (u32, u32)) -> bool {
        end.min(30).saturating_sub(pos) > 15
    }
    #[test]
    fn transport_probe_stays_clear_of_preview_cutoff() {
        assert!(safe_play_sample((3, 274)));
        assert!(!safe_play_sample((3, 16)));
        assert!(!safe_play_sample((26, 274)));
        assert!(!safe_play_sample((56, 274)));
    }
    #[test]
    fn exact_transport_controls_distinguish_play_and_pause() {
        let width = 900;
        let mut pixels = vec![0; width * 78 * 4];
        for (cx, rows) in [
            (56, [0, 0, 0x24, 0x3c, 0x2c, 0x20, 0]),
            (168, [0, 0, 0x30, 0x38, 0x30, 0x20, 0]),
            (112, [0x7f, 0x6f, 0x63, 0x61, 0x63, 0x6f, 0x7f]),
            (112, [0x7f, 0x4b, 0x4b, 0x4b, 0x4b, 0x4b, 0x7f]),
        ] {
            for (y, bits) in rows.into_iter().enumerate() {
                for x in 0..7 {
                    pixels[((27 + y * 3) * width + cx - 9 + x * 3) * 4 + 1] =
                        if bits & (64 >> x) != 0 { 255 } else { 0 };
                }
            }
            if cx == 112 {
                assert_eq!(
                    Bar {
                        pixels: &pixels,
                        width
                    }
                    .playing(),
                    Some(rows[1] == 0x4b)
                );
            }
        }
        pixels[(27 * width + 103) * 4 + 1] = 0;
        assert_eq!(
            Bar {
                pixels: &pixels,
                width
            }
            .playing(),
            None
        );
    }
    #[test]
    fn caption_rejects_ambiguous_identity() {
        assert_eq!(caption("歌手 - 酷我音乐"), None);
        assert_eq!(caption("Song-A&B-酷我音乐 "), Some(("Song", "A&B")));
        assert_eq!(caption("Song-A-Other-酷我音乐"), None);
    }
    #[test]
    fn client_clock_needs_two_valid_timestamps_and_a_matching_bar() {
        let width = 950;
        let mut pixels = vec![0; width * 78 * 4];
        let draw = |pixels: &mut [u8], x: usize, w: usize, mask: u64| {
            for bit in 0..w * 9 {
                pixels[((26 + bit / w) * width + x + bit % w) * 4 + 1] =
                    if mask & (1 << (w * 9 - 1 - bit)) != 0 {
                        255
                    } else {
                        0
                    };
            }
        };
        let clock = |pixels: &[u8]| Bar { pixels, width }.time();
        for (x, n) in [
            (0, 0),
            (7, 0),
            (17, 1),
            (24, 9),
            (42, 0),
            (49, 4),
            (59, 3),
            (66, 4),
        ] {
            draw(&mut pixels, x + 310, 7, DIGITS[n]);
        }
        assert_eq!(clock(&pixels), None);
        draw(&mut pixels, 324, 3, 0x12012);
        draw(&mut pixels, 366, 3, 0x12012);
        assert_eq!(clock(&pixels), Some((19, 274)));
        draw(&mut pixels, 327, 7, DIGITS[6]);
        assert_eq!(clock(&pixels), None);
        assert_eq!(
            Bar {
                pixels: &pixels,
                width
            }
            .playing(),
            None
        );
    }
    fn live_widget() -> super::super::MediaService {
        // Exercise the same DPI boundary as the installed application.
        unsafe {
            use windows::Win32::UI::HiDpi::*;
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        let expected = read().expect("matching Kuwo window and skin");
        let dir = std::env::temp_dir().join(format!("kw-widget-{}", super::super::windows_ticks()));
        let mut resume = super::super::resume::PlayerResume::new(&dir);
        resume.remember(SOURCE);
        assert!(resume.available());
        let media = super::super::MediaService::start(&dir);
        std::thread::sleep(Duration::from_millis(2800));
        let result = media.snapshot();
        println!(
            "Kuwo source={} playing={} timing={} position={:.2} artwork={:?} lyrics={} favorite={:?}",
            result.state.source == SOURCE,
            result.state.playing,
            result.timing_source,
            result.lyrics.position_seconds,
            result.artwork.as_ref().map(|a| (a.width, a.height)),
            result.lyrics.lines.len(),result.favorite.as_ref().map(|f|f.state)
        );
        assert!(
            result.state.source == SOURCE
                && result.state.title == expected.state.title
                && result.state.artist == expected.state.artist
        );
        assert!(result.state.can_toggle && result.state.can_previous && result.state.can_next);
        assert_eq!(result.timing_source, "kuwo-playback-bar");
        assert!(!result.lyrics.lines.is_empty() && result.artwork.is_some());
        media
    }
    #[test]
    #[ignore = "requires a visible Kuwo desktop playback bar with timed lyrics; read-only"]
    fn live_kuwo_widget() {
        live_widget();
    }
    #[test]
    #[ignore = "requires explicit permission to play the paused Kuwo track briefly"]
    fn live_kuwo_transport() {
        assert_eq!(
            std::env::var("INTERESTINGMOUSE_KUWO_PLAY_TEST").as_deref(),
            Ok("1")
        );
        let media = live_widget();
        let before = media.snapshot();
        let same = |s: &MusicState| {
            s.source == SOURCE && s.title == before.state.title && s.artist == before.state.artist
        };
        let frame = read().unwrap();
        assert!(same(&frame.state) && !frame.state.playing && !before.state.playing);
        assert!(frame.time.is_some_and(safe_play_sample));
        let mut previous = before.lyrics.position_seconds;
        let mut backstep = 0f64;
        let mut samples = 0;
        media.command(MediaCommand::Toggle);
        for _ in 0..34 {
            std::thread::sleep(Duration::from_millis(200));
            let sample = media.snapshot();
            if !same(&sample.state) {
                break;
            }
            if sample.lyrics.playing && !sample.lyrics.lines.is_empty() {
                samples += 1;
                backstep = backstep.max(previous - sample.lyrics.position_seconds);
                previous = sample.lyrics.position_seconds;
            }
        }
        let live = read();
        // A preview can advance itself. Still stop the client we started.
        let needs_pause = |f: &&Frame| f.window == frame.window && f.state.playing;
        if let Some(f) = live.as_ref().filter(needs_pause) {
            if same(&f.state) && same(&media.snapshot().state) {
                media.command(MediaCommand::Toggle);
            } else {
                command(&f.state, &MediaCommand::Toggle);
            }
            std::thread::sleep(Duration::from_millis(1400));
        }
        let settled = read();
        if let Some(f) = settled.as_ref().filter(needs_pause) {
            command(&f.state, &MediaCommand::Toggle);
            std::thread::sleep(Duration::from_millis(900));
        }
        let after = media.snapshot();
        let line = |s: &super::super::MediaSnapshot| {
            lyrics::current_line(&s.lyrics.lines, s.lyrics.position_seconds)
        };
        println!("Kuwo samples={samples} backstep={backstep:.3} position={previous:.2} paused={} lines={} index={}->{}",
            !after.state.playing, after.lyrics.lines.len(), line(&before), line(&after));
        assert!(live.is_some_and(|f| same(&f.state) && f.state.playing));
        assert!(settled.is_some_and(|f| same(&f.state) && !f.state.playing));
        assert!(same(&after.state) && !after.state.playing && !after.lyrics.playing);
        assert!(samples >= 20 && previous > before.lyrics.position_seconds + 3.0);
    }
}
