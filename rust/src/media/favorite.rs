//! The widget mirrors controls owned by the active desktop player.
mod skin;
use super::{display_artist, music_player, netease, Candidate, MusicPlayer, MusicState};
use std::{
    path::PathBuf,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use windows::{
    core::{Interface, Result, PCWSTR},
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
            COINIT_MULTITHREADED,
        },
        UI::{Accessibility::*, Shell::THBN_CLICKED, WindowsAndMessaging::*},
    },
};

#[derive(Clone, Debug, PartialEq)]
pub struct Favorite {
    pub(super) track: Track,
    pub state: FavoriteState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FavoriteState {
    Known(bool),
    Unknown,
}

impl FavoriteState {
    pub(super) fn toggled(self) -> Self {
        match self {
            Self::Known(liked) => Self::Known(!liked),
            Self::Unknown => Self::Unknown,
        }
    }
}
use FavoriteState::{Known, Unknown};

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Track {
    source: String,
    title: String,
    artist: String,
    player: MusicPlayer,
    song_id: Option<i64>,
}
impl Track {
    pub(super) fn same_song(&self, other: &Track) -> bool {
        self.source == other.source
            && self.title == other.title
            && self.artist == other.artist
            && !matches!((self.song_id, other.song_id), (Some(a), Some(b)) if a != b)
    }
    pub(super) fn current(state: &MusicState, song_id: Option<i64>) -> Option<Self> {
        let player = music_player(&state.source)?;
        if state.nothing || state.waiting || state.untitled || state.title.trim().is_empty() {
            return None;
        }
        Some(Self {
            source: state.source.clone(),
            title: state.title.clone(),
            artist: state.artist.clone(),
            player,
            song_id,
        })
    }

    fn matches(&self, source: &str, title: &str, artist: &str) -> bool {
        self.source == source
            && self.title == title
            && self.artist == display_artist(source, artist)
    }

    fn control(&self) -> Option<(FavoriteState, Control)> {
        self.read_bar(&mut None)
    }
    fn read_bar(&self, progress: &mut Option<f64>) -> Option<(FavoriteState, Control)> {
        if self.player == MusicPlayer::NetEase {
            let hwnd = netease_taskbar_window()?;
            let state = self.song_id.and_then(netease_liked).map_or(Unknown, Known);
            return Some((state, Control::NetEase(hwnd)));
        }
        playback_bar_control(self, progress)
    }
}

fn netease_liked(id: i64) -> Option<bool> {
    let db = PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
        .join("NetEase/CloudMusic/Library/webdb.dat");
    let rows = netease::sqlite::query(&db, &netease_favorite_query(id));
    match rows.first()?.first()?.as_str() {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    }
}

// hostResource identifies the account's favorites playlist. Its own likeTrackIds
// snapshot can lag behind both the playback bar and the playlist membership.
fn netease_favorite_query(id: i64) -> String {
    format!("SELECT EXISTS (
                SELECT 1 FROM json_each(p.jsonStr, '$.trackIds') t
                WHERE json_extract(t.value, '$.id') IN ({id}, '{id}')
            )
            FROM persistentModel r
            JOIN persistentModel h ON h.uniKey='host'
            JOIN playlistTrackIds p ON p.id=CAST(json_extract(r.jsonStr,'$.data.starPlaylistId') AS TEXT)
            WHERE r.uniKey='async:hostResource'
              AND json_extract(h.jsonStr,'$.data.isAnonymous')=0
              AND CAST(p.id AS INTEGER)>0
              AND json_type(p.jsonStr,'$.trackIds')='array'")
}

// The main browser window and the thumbnail toolbar have different window
// procedures. Only the hidden top-level "icon" window handles THBN_CLICKED.
fn netease_taskbar_window() -> Option<HWND> {
    unsafe {
        let mut after = None;
        let mut target = None;
        while let Ok(window) = FindWindowExW(None, after, windows::core::w!("icon"), PCWSTR::null())
        {
            if window_process(window).as_deref() == Some("cloudmusic") {
                if target.is_some() {
                    return None;
                }
                target = Some(window);
            }
            after = Some(window);
        }
        target
    }
}

enum Control {
    NetEase(HWND),
    Skin(skin::Button),
    Toggle(IUIAutomationTogglePattern),
    Invoke(IUIAutomationInvokePattern),
    Expand(IUIAutomationExpandCollapsePattern),
    SpotifyPicker(
        IUIAutomation,
        IUIAutomationElement,
        IUIAutomationExpandCollapsePattern,
    ),
    Legacy(IUIAutomationLegacyIAccessiblePattern),
}
impl Control {
    fn activate(self) -> Result<()> {
        unsafe {
            match self {
                Self::Skin(button) => button.click(),
                // NetEase's taskbar thumbnail command 303 dispatches setLike on curPlaying.
                Self::NetEase(hwnd) => PostMessageW(
                    Some(hwnd),
                    WM_COMMAND,
                    WPARAM(((THBN_CLICKED as usize) << 16) | 303),
                    LPARAM(0),
                ),
                Self::Toggle(pattern) => pattern.Toggle(),
                Self::Invoke(pattern) => pattern.Invoke(),
                Self::Expand(pattern) => pattern.Expand(),
                Self::SpotifyPicker(_, _, pattern) => pattern.Expand(),
                Self::Legacy(pattern) => pattern.DoDefaultAction(),
            }
        }
    }
}

// The green playlist button alone cannot establish Liked Songs membership.
// Only the checkbox in the client's current popover has that information.
fn spotify_playlist_button(name: &str, class: &str) -> bool {
    name == "加入歌单"
        && class
            .split_ascii_whitespace()
            .any(|s| s == "encore-internal-color-text-bright-accent")
}

fn checked(check: &IUIAutomationTogglePattern) -> Option<bool> {
    let state = unsafe { check.CurrentToggleState().ok()? };
    (state == ToggleState_On || state == ToggleState_Off).then_some(state == ToggleState_On)
}

fn spotify_row(
    uia: &IUIAutomation,
    root: &IUIAutomationElement,
) -> Option<(IUIAutomationTogglePattern, IUIAutomationElement)> {
    unsafe {
        let name = uia
            .CreatePropertyCondition(UIA_NamePropertyId, &"已点赞的歌曲".into())
            .ok()?;
        let checkbox = uia
            .CreatePropertyCondition(
                UIA_ControlTypePropertyId,
                &UIA_CheckBoxControlTypeId.0.into(),
            )
            .ok()?;
        let items = root
            .FindAll(
                TreeScope_Descendants,
                &uia.CreateAndCondition(&name, &checkbox).ok()?,
            )
            .ok()?;
        if items.Length().ok()? != 1 {
            return None;
        }
        let item = items.GetElement(0).ok()?;
        if !item.CurrentIsEnabled().ok()?.as_bool() || item.CurrentIsOffscreen().ok()?.as_bool() {
            return None;
        }
        let walker = uia.ControlViewWalker().ok()?;
        let menu = walker
            .GetParentElement(&walker.GetParentElement(&item).ok()?)
            .ok()?;
        if menu.CurrentControlType().ok()? != UIA_MenuControlTypeId {
            return None;
        }
        let panel = walker.GetParentElement(&menu).ok()?;
        Some((item.GetCurrentPatternAs(UIA_TogglePatternId).ok()?, panel))
    }
}

fn window_process(hwnd: HWND) -> Option<String> {
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    crate::reveal::native::process_name(pid)
}

struct WindowsForPlayer {
    executable: &'static str,
    windows: Vec<HWND>,
}
unsafe extern "system" fn collect_window(hwnd: HWND, param: LPARAM) -> windows::core::BOOL {
    let search = unsafe { &mut *(param.0 as *mut WindowsForPlayer) };
    if unsafe { IsWindowVisible(hwnd).as_bool() }
        && window_process(hwnd).as_deref() == Some(search.executable)
    {
        search.windows.push(hwnd);
    }
    true.into()
}

fn action_label(s: &str) -> Option<bool> {
    match s.trim().to_ascii_lowercase().as_str() {
        "取消喜欢"
        | "取消喜歡"
        | "取消收藏"
        | "移除收藏"
        | "取消喜爱"
        | "取消喜愛"
        | "已喜爱"
        | "已加入喜好項目"
        | "favorited"
        | "从个人收藏中移除"
        | "unfavorite"
        | "undo favorite"
        | "remove from favorites"
        | "remove from your liked songs"
        | "remove from liked songs"
        | "remove from my collection"
        | "remove from collection"
        | "取消点赞"
        | "从我的收藏中移除"
        | "取消赞"
        | "从喜欢的歌曲中移除"
        | "从已点赞的歌曲中移除"
        | "从“已点赞的歌曲”中移除"
        | "unlike"
        | "unlove" => Some(true),
        "喜爱"
        | "喜好項目"
        | "喜欢"
        | "喜歡"
        | "收藏"
        | "加入收藏"
        | "添加到个人收藏"
        | "加到喜好项目"
        | "favorite"
        | "add to favorites"
        | "add to liked songs"
        | "save to your liked songs"
        | "add to my collection"
        | "add to collection"
        | "添加到我的收藏"
        | "like this song"
        | "添加到喜欢的歌曲"
        | "保存到已点赞的歌曲"
        | "添加至“已点赞的歌曲”"
        | "love" => Some(false),
        _ => None,
    }
}

fn apple_star(glyph: &str) -> Option<bool> {
    match glyph {
        "\u{1002c2}" => Some(false),
        "\u{1002c3}" => Some(true),
        _ => None,
    }
}

// Web playback bars can publish a fixed button name with aria-pressed,
// without implementing the native UIA Toggle pattern.
fn aria_pressed(properties: &str) -> Option<bool> {
    properties.split(';').find_map(|property| {
        let (name, value) = property.trim().split_once('=')?;
        (name == "pressed")
            .then(|| value.parse::<bool>().ok())
            .flatten()
    })
}

fn favorite_name(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "like" | "thumbs up" | "点赞" | "讚好" | "我喜欢" | "我喜歡"
    )
}

fn button(
    uia: &IUIAutomation,
    root: &IUIAutomationElement,
    player: MusicPlayer,
    element: &IUIAutomationElement,
) -> Option<(FavoriteState, Control)> {
    unsafe {
        if !element.CurrentIsEnabled().ok()?.as_bool() {
            return None;
        }
        let id = element
            .CurrentAutomationId()
            .unwrap_or_default()
            .to_string()
            .to_ascii_lowercase();
        let name = element.CurrentName().unwrap_or_default().to_string();
        let help = element.CurrentHelpText().unwrap_or_default().to_string();
        if player == MusicPlayer::Spotify {
            if let Ok(expand) = element.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(
                UIA_ExpandCollapsePatternId,
            ) {
                if name == "添加至“已点赞的歌曲”" {
                    return Some((Known(false), Control::Expand(expand)));
                }
                if spotify_playlist_button(
                    &name,
                    &element.CurrentClassName().unwrap_or_default().to_string(),
                ) {
                    let state = if expand.CurrentExpandCollapseState().ok()?
                        == ExpandCollapseState_Expanded
                    {
                        spotify_row(uia, root)
                            .and_then(|(check, _)| checked(&check))
                            .map_or(Unknown, Known)
                    } else {
                        Unknown
                    };
                    return Some((
                        state,
                        Control::SpotifyPicker(uia.clone(), root.clone(), expand),
                    ));
                }
            }
        }
        // The WinUI playback star has a constant name and exposes its current
        // symbol through a TextBlock in the raw accessibility tree.
        if player == MusicPlayer::AppleMusic {
            if let Ok(icon) = uia
                .RawViewWalker()
                .and_then(|walker| walker.GetFirstChildElement(element))
            {
                if icon.CurrentClassName().unwrap_or_default().to_string() == "TextBlock" {
                    if let (Some(liked), Ok(invoke)) = (
                        apple_star(&icon.CurrentName().unwrap_or_default().to_string()),
                        element.GetCurrentPatternAs(UIA_InvokePatternId),
                    ) {
                        return Some((Known(liked), Control::Invoke(invoke)));
                    }
                }
            }
        }
        let label = match (action_label(&help), action_label(&name)) {
            (Some(true), _) | (_, Some(true)) => Some(true),
            (help, name) => help.or(name),
        };
        if label.is_none()
            && !favorite_name(&name)
            && !favorite_name(&help)
            && !matches!(
                id.as_str(),
                "favoritebutton"
                    | "favoritedbutton"
                    | "likebutton"
                    | "button_ilike"
                    | "ilikebutton"
            )
        {
            return None;
        }
        if let Ok(toggle) =
            element.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
        {
            let state = match toggle.CurrentToggleState() {
                Ok(on) if on == ToggleState_On || on == ToggleState_Off => {
                    Known(on == ToggleState_On)
                }
                _ => Unknown,
            };
            return Some((state, Control::Toggle(toggle)));
        }
        let legacy = element
            .GetCurrentPatternAs::<IUIAutomationLegacyIAccessiblePattern>(
                UIA_LegacyIAccessiblePatternId,
            )
            .ok();
        if let Some(pattern) = &legacy {
            if pattern.CurrentRole().ok() == Some(ROLE_SYSTEM_CHECKBUTTON) {
                if let Ok(flags) = pattern.CurrentState() {
                    if flags & 0x01 != 0 {
                        return None;
                    }
                    let state = if flags & 0x20 != 0 {
                        Unknown
                    } else {
                        Known(flags & 0x10 != 0)
                    };
                    return Some((state, Control::Legacy(pattern.clone())));
                }
            }
        }
        // A generic "Favorite" button name alone can be constant in both states.
        let status = element
            .CurrentItemStatus()
            .ok()
            .and_then(|s| action_label(&s.to_string()));
        let pressed = element
            .CurrentAriaProperties()
            .ok()
            .and_then(|p| aria_pressed(&p.to_string()));
        let state = button_state(pressed.or(status), &help, &name);
        let action = element
            .GetCurrentPatternAs(UIA_InvokePatternId)
            .ok()
            .map(Control::Invoke)
            .or_else(|| {
                legacy
                    .filter(|p| p.CurrentDefaultAction().is_ok_and(|a| !a.is_empty()))
                    .map(Control::Legacy)
            })?;
        Some((state, action))
    }
}

fn button_state(reported: Option<bool>, help: &str, name: &str) -> FavoriteState {
    let explicit = |s: &str| match s.trim().to_ascii_lowercase().as_str() {
        "favorite" | "收藏" | "喜爱" | "喜好項目" | "喜欢" | "喜歡" => None,
        _ => action_label(s),
    };
    reported
        .or_else(|| explicit(help))
        .or_else(|| explicit(name))
        .map_or(Unknown, Known)
}

fn transport_button(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "previous"
            | "previous track"
            | "previous song"
            | "上一首"
            | "上一曲"
            | "next"
            | "next track"
            | "next song"
            | "下一首"
            | "下一曲"
            | "play"
            | "pause"
            | "play/pause"
            | "播放"
            | "暂停"
            | "暫停"
    )
}

// Some versions expose a toolbar without giving it a stable name or ID.
// Only consider it if the current title and a playback control
// are inside that same toolbar.
fn current_toolbar(
    uia: &IUIAutomation,
    root: &IUIAutomationElement,
    buttons: &IUIAutomationCondition,
    title: &str,
) -> Option<IUIAutomationElement> {
    unsafe {
        let toolbar = uia
            .CreatePropertyCondition(
                UIA_ControlTypePropertyId,
                &UIA_ToolBarControlTypeId.0.into(),
            )
            .ok()?;
        let title = uia
            .CreatePropertyCondition(UIA_NamePropertyId, &title.into())
            .ok()?;
        let bars = root.FindAll(TreeScope_Descendants, &toolbar).ok()?;
        let mut found = None;
        for i in 0..bars.Length().ok()? {
            let Ok(bar) = bars.GetElement(i) else {
                continue;
            };
            if bar.FindFirst(TreeScope_Descendants, &title).is_err() {
                continue;
            }
            let Ok(controls) = bar.FindAll(TreeScope_Descendants, buttons) else {
                continue;
            };
            if (0..controls.Length().unwrap_or(0)).any(|i| {
                controls
                    .GetElement(i)
                    .and_then(|e| e.CurrentName())
                    .is_ok_and(|name| transport_button(&name.to_string()))
            }) {
                if found.is_some() {
                    return None;
                }
                found = Some(bar);
            }
        }
        found
    }
}

fn playback_bar_control(
    track: &Track,
    progress: &mut Option<f64>,
) -> Option<(FavoriteState, Control)> {
    let player = track.player;
    let (executable, bars): (_, &[&str]) = match player {
        MusicPlayer::AppleMusic => (
            "applemusic",
            &[
                "NowPlayingControl",
                "LCD",
                "TransportBar",
                "MiniNowPlayingControl",
            ],
        ),
        MusicPlayer::QqMusic => ("qqmusic", &["PlayZone", "PlayerBar", "PlayBar"]),
        MusicPlayer::Kugou => ("kugou", &["PlayBar", "SmallPlayBar", "playpanel"]),
        MusicPlayer::Kuwo => ("kwmusic", &["PlayBar", "PlayerBar", "playControlBar"]),
        MusicPlayer::Spotify => (
            "spotify",
            &[
                "now-playing-bar",
                "Now playing bar",
                "当前播放栏",
                "正在播放栏",
                "現正播放列",
            ],
        ),
        MusicPlayer::AmazonMusic => (
            "amazon music",
            &[
                "transport",
                "transport-controls",
                "Now Playing Bar",
                "Playback controls",
                "播放控件",
            ],
        ),
        MusicPlayer::Tidal => (
            "tidal",
            &[
                "player-controls",
                "playback-controls",
                "Now playing bar",
                "Playback controls",
                "播放控件",
            ],
        ),
        MusicPlayer::NetEase => return None,
    };
    unsafe {
        let mut search = WindowsForPlayer {
            executable,
            windows: vec![],
        };
        EnumWindows(Some(collect_window), LPARAM(&mut search as *mut _ as isize)).ok()?;
        if search.windows.is_empty() {
            return None;
        }
        let uia: IUIAutomation2 =
            CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
        uia.SetConnectionTimeout(350).ok()?;
        uia.SetTransactionTimeout(500).ok()?;
        let uia: IUIAutomation = uia.cast().ok()?;
        let buttons = uia
            .CreatePropertyCondition(UIA_ControlTypePropertyId, &UIA_ButtonControlTypeId.0.into())
            .ok()?;
        let checks = uia
            .CreatePropertyCondition(
                UIA_ControlTypePropertyId,
                &UIA_CheckBoxControlTypeId.0.into(),
            )
            .ok()?;
        let buttons = uia.CreateOrCondition(&buttons, &checks).ok()?;
        let mut found = None;
        for &hwnd in &search.windows {
            // Spotify accepts actions while minimized but leaves the accessibility
            // tree frozen. A second click could act on the previous song.
            if player == MusicPlayer::Spotify && IsIconic(hwnd).as_bool() {
                continue;
            }
            let Ok(root) = uia.ElementFromHandle(hwnd) else {
                continue;
            };
            let mut window_match = None;
            let by_name = matches!(
                player,
                MusicPlayer::Spotify | MusicPlayer::AmazonMusic | MusicPlayer::Tidal
            );
            let named = bars.iter().filter_map(|&bar| {
                let by_id = uia
                    .CreatePropertyCondition(UIA_AutomationIdPropertyId, &bar.into())
                    .ok()?;
                let by_class = uia
                    .CreatePropertyCondition(UIA_ClassNamePropertyId, &bar.into())
                    .ok()?;
                let scope = uia.CreateOrCondition(&by_id, &by_class).ok()?;
                // Web-based clients often expose the playback toolbar as a named landmark.
                let scope = if by_name {
                    let name = uia
                        .CreatePropertyCondition(UIA_NamePropertyId, &bar.into())
                        .ok()?;
                    uia.CreateOrCondition(&scope, &name).ok()?
                } else {
                    scope
                };
                root.FindFirst(TreeScope_Descendants, &scope).ok()
            });
            let fallback =
                std::iter::once_with(|| current_toolbar(&uia, &root, &buttons, &track.title))
                    .flatten();
            for container in named.chain(fallback) {
                let Ok(elements) = container.FindAll(TreeScope_Descendants, &buttons) else {
                    continue;
                };
                for i in 0..elements.Length().unwrap_or(0) {
                    let Ok(element) = elements.GetElement(i) else {
                        continue;
                    };
                    if let Some(control) = button(&uia, &root, player, &element) {
                        if window_match.is_some() {
                            return None;
                        }
                        window_match = Some(control);
                    }
                }
                if window_match.is_some() {
                    break;
                }
            }
            if window_match.is_some() {
                if found.is_some() {
                    return None;
                }
                found = window_match;
            }
        }
        found.or_else(|| {
            skin::find(player, &search.windows, progress)
                .map(|(liked, b)| (Known(liked), Control::Skin(b)))
        })
    }
}

// UI Automation calls a separate application's provider. Keep one probe in flight
// outside the SMTC worker, and invalidate late replies on disconnect or a track change.
pub(super) const CONFIRM_TIMEOUT: Duration = Duration::from_secs(4);

type BarReply = (u64, Option<FavoriteState>, Option<(f64, Instant)>);
pub(super) struct Service {
    requests: mpsc::Sender<(u64, Track)>,
    results: mpsc::Receiver<BarReply>,
    pub(super) progress: Option<(f64, Instant)>,
    generation: u64,
    track: Option<Track>,
    state: Option<FavoriteState>,
    busy: bool,
    next: Instant,
    pending: Option<(bool, Instant)>,
}
impl Default for Service {
    fn default() -> Self {
        let (requests, jobs) = mpsc::channel::<(u64, Track)>();
        let (tx, results) = mpsc::channel();
        thread::spawn(move || {
            let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let _dpi = crate::reveal::native::DpiContext::physical();
            for (generation, track) in jobs {
                let mut progress = None;
                let liked = track.read_bar(&mut progress).map(|(liked, _)| liked);
                if tx
                    .send((generation, liked, progress.map(|p| (p, Instant::now()))))
                    .is_err()
                {
                    break;
                }
            }
            if com.is_ok() {
                unsafe { CoUninitialize() };
            }
        });
        Self {
            requests,
            results,
            progress: None,
            generation: 0,
            track: None,
            state: None,
            busy: false,
            next: Instant::now(),
            pending: None,
        }
    }
}
impl Service {
    pub(super) fn refresh_progress(&mut self) {
        self.progress = None;
        self.next = Instant::now();
    }
    pub(super) fn confirming(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn clear(&mut self) {
        self.generation += 1;
        self.track = None;
        self.state = None;
        self.progress = None;
        self.pending = None;
        self.next = Instant::now();
    }

    pub(super) fn poll(&mut self, track: Option<Track>) -> Option<Favorite> {
        if self.track != track {
            self.clear();
            self.track = track;
        }
        if let Ok((generation, liked, progress)) = self.results.try_recv() {
            self.busy = false;
            if generation == self.generation {
                // Spotify changes the explicit "add to liked songs" action to
                // a generic playlist menu after a successful add. Keep that
                // observation only for this track, never infer it on first sight.
                self.state = if liked == Some(Unknown)
                    && self
                        .track
                        .as_ref()
                        .is_some_and(|t| t.player == MusicPlayer::Spotify)
                    && (self.pending.is_some_and(|(before, _)| !before)
                        || self.state == Some(Known(true)))
                {
                    Some(Known(true))
                } else {
                    liked
                };
                self.progress = progress;
            }
        }
        let track = self.track.as_ref()?;
        let now = Instant::now();
        if self
            .pending
            .is_some_and(|(before, until)| self.state == Some(Known(!before)) || now >= until)
        {
            self.pending = None;
        }
        if !self.busy && now >= self.next {
            self.busy = self.requests.send((self.generation, track.clone())).is_ok();
            self.next = now
                + if self.pending.is_some() {
                    Duration::from_millis(400)
                } else {
                    Duration::from_secs(2)
                };
        }
        Some(Favorite {
            track: track.clone(),
            state: self
                .pending
                .map(|(before, _)| Known(!before))
                .or(self.state)?,
        })
    }

    pub(super) fn toggle(
        &mut self,
        expected: &Favorite,
        candidate: &Candidate,
        queue: &[netease::NetEaseTrack],
    ) -> Result<()> {
        let track = &expected.track;
        if self.pending.is_some()
            || !self
                .track
                .as_ref()
                .is_some_and(|active| active.same_song(track))
            || candidate.source != track.source
        {
            return Ok(());
        }
        self.next = Instant::now();
        // A changed queue may no longer identify this recording. The player's
        // command still targets its current song; discard the stale database ID.
        let mut current = track.clone();
        if current.player == MusicPlayer::NetEase {
            current.song_id =
                netease::exact_track(queue, &track.title, &track.artist).map(|t| t.id);
            if !current.same_song(track) {
                return Ok(());
            }
        }
        let Some((state, target)) = current.control() else {
            return Ok(());
        };
        let media = candidate.session.TryGetMediaPropertiesAsync()?.join()?;
        if track.matches(
            &candidate.source,
            &media.Title()?.to_string(),
            &media.Artist().unwrap_or_default().to_string(),
        ) {
            if let Control::SpotifyPicker(uia, root, expand) = &target {
                // Never commit a user's already open playlist editor. Only
                // open it in response to this explicit widget action.
                unsafe {
                    if expand.CurrentExpandCollapseState()? != ExpandCollapseState_Collapsed {
                        return Ok(());
                    }
                    expand.Expand()?;
                    let mut row = None;
                    for _ in 0..8 {
                        thread::sleep(Duration::from_millis(90));
                        row = spotify_row(uia, root);
                        if row.is_some() {
                            break;
                        }
                    }
                    let Some((check, panel)) = row else {
                        return Ok(());
                    };
                    let Some(before) = checked(&check) else {
                        return Ok(());
                    };
                    self.state = Some(Known(before));
                    if matches!(expected.state, Known(was) if was != before) {
                        return Ok(());
                    }
                    let matches_track = || -> Result<bool> {
                        let props = candidate.session.TryGetMediaPropertiesAsync()?.join()?;
                        Ok(track.matches(
                            &candidate.source,
                            &props.Title()?.to_string(),
                            &props.Artist()?.to_string(),
                        ))
                    };
                    if !matches_track()? {
                        return Ok(());
                    }
                    check.Toggle()?;
                    let done = uia.CreatePropertyCondition(UIA_NamePropertyId, &"完成".into())?;
                    for _ in 0..6 {
                        thread::sleep(Duration::from_millis(80));
                        let Ok(button) = panel.FindFirst(TreeScope_Descendants, &done) else {
                            continue;
                        };
                        if button.CurrentControlType()? == UIA_ButtonControlTypeId
                            && button.CurrentIsEnabled()?.as_bool()
                            && checked(&check) == Some(!before)
                            && matches_track()?
                        {
                            button
                                .GetCurrentPatternAs::<IUIAutomationInvokePattern>(
                                    UIA_InvokePatternId,
                                )?
                                .Invoke()?;
                            self.generation += 1;
                            self.pending = Some((before, Instant::now() + CONFIRM_TIMEOUT));
                            break;
                        }
                    }
                }
                return Ok(());
            }
            self.activate(expected.state, state, target)?;
        }
        Ok(())
    }

    fn activate(
        &mut self,
        displayed: FavoriteState,
        observed: FavoriteState,
        target: Control,
    ) -> Result<()> {
        self.state = Some(observed);
        self.generation += 1;
        if matches!((observed, displayed), (Known(now), Known(before)) if now != before) {
            return Ok(());
        }
        target.activate()?;
        if let Known(before) = observed {
            self.pending = Some((before, Instant::now() + CONFIRM_TIMEOUT));
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) struct TestFavoriteHarness {
    service: Service,
    tx: mpsc::Sender<BarReply>,
}
#[cfg(test)]
impl TestFavoriteHarness {
    pub(crate) fn new() -> Self {
        let (requests, _jobs) = mpsc::channel();
        let (tx, results) = mpsc::channel();
        Self {
            service: Service {
                requests,
                results,
                progress: None,
                generation: 0,
                track: None,
                state: None,
                busy: false,
                next: Instant::now(),
                pending: None,
            },
            tx,
        }
    }
    pub(crate) fn generation(&self) -> u64 {
        self.service.generation
    }
    pub(crate) fn inject_reply(&self, generation: u64, state: Option<FavoriteState>) {
        let _ = self.tx.send((generation, state, None));
    }
    pub(crate) fn poll(&mut self, title: Option<&str>) -> Option<(String, FavoriteState)> {
        let track = title.and_then(|t| {
            Track::current(
                &MusicState {
                    title: t.to_owned(),
                    artist: "Artist".into(),
                    source: "AppleInc.AppleMusicWin_nzyj5cx40ttqa!App".into(),
                    nothing: false,
                    is_music: true,
                    ..Default::default()
                },
                None,
            )
        });
        self.service
            .poll(track)
            .map(|fav| (fav.track.title, fav.state))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apple() -> MusicState {
        MusicState {
            title: "Song".into(),
            artist: "Artist".into(),
            source: "AppleInc.AppleMusicWin_nzyj5cx40ttqa!App".into(),
            nothing: false,
            ..Default::default()
        }
    }

    #[test]
    fn only_current_supported_songs_get_a_target() {
        let mut state = apple();
        let track = Track::current(&state, None).unwrap();
        assert!(track.matches(&state.source, "Song", "Artist — Album"));
        assert!(!track.matches(&state.source, "Other", "Artist — Album"));
        assert!(!track.matches("QQMusic.exe", "Song", "Artist"));
        state.waiting = true;
        assert!(Track::current(&state, None).is_none());
        state.waiting = false;
        state.source = "Spotify.exe".into();
        assert!(Track::current(&state, None).is_some());
        state.source = "chrome.exe".into();
        assert!(Track::current(&state, None).is_none());
        state.source = "cloudmusic.exe".into();
        assert!(Track::current(&state, None).is_some());
    }

    #[test]
    fn netease_heart_uses_a_song_id_only_when_the_recording_is_unique() {
        let mut state = MusicState {
            source: "cloudmusic.exe".into(),
            title: "Night Springs".into(),
            artist: "Alan Wake 2".into(),
            nothing: false,
            ..Default::default()
        };
        let duet = netease::NetEaseTrack {
            id: 2094356755,
            name: state.title.clone(),
            artists: vec![state.artist.clone(), "Keira".into()],
            ..Default::default()
        };
        let mut queue = vec![duet.clone(), duet.clone()];
        let song_id = |state: &MusicState, queue: &[netease::NetEaseTrack]| {
            netease::exact_track(queue, &state.title, &state.artist).map(|t| t.id)
        };
        assert_eq!(song_id(&state, &queue), Some(duet.id));
        queue.push(netease::NetEaseTrack {
            id: 2,
            artists: vec![state.artist.clone()],
            ..duet.clone()
        });
        assert_eq!(song_id(&state, &queue), None);
        state.artist = "Alan Wake 2/Keira".into();
        assert_eq!(song_id(&state, &queue), Some(duet.id));
        state.artist = "Keira".into();
        assert_eq!(song_id(&state, &queue), Some(duet.id));
    }

    #[test]
    fn late_probe_after_switch_does_not_publish_old_heart() {
        let (requests, _jobs) = mpsc::channel();
        let (tx, results) = mpsc::channel();
        let mut service = Service {
            requests,
            results,
            progress: None,
            generation: 0,
            track: None,
            state: None,
            busy: false,
            next: Instant::now(),
            pending: None,
        };
        let a = Track::current(&apple(), None).unwrap();
        let mut b = a.clone();
        b.title = "Next".into();
        assert!(service.poll(Some(a)).is_none());
        tx.send((
            service.generation,
            Some(Known(true)),
            Some((0.5, Instant::now())),
        ))
        .unwrap();
        assert!(service.poll(Some(b.clone())).is_none());
        assert!(service.progress.is_none());
        tx.send((service.generation, Some(Known(false)), None))
            .unwrap();
        assert_eq!(
            service.poll(Some(b.clone())),
            Some(Favorite {
                track: b,
                state: Known(false)
            })
        );
        assert!(service.poll(None).is_none());
    }

    #[test]
    fn queued_click_is_visible_before_the_worker_receives_it() {
        use super::super::{
            MediaCommand, MediaService, MediaSnapshot, Shared, WidgetKind, Widgets,
        };
        use std::sync::{
            atomic::{AtomicBool, Ordering},
            Arc, Mutex,
        };
        let track = Track::current(&apple(), None).unwrap();
        for before in [false, true] {
            let expected = Favorite {
                track: track.clone(),
                state: Known(before),
            };
            let (commands, worker) = mpsc::channel();
            let media = MediaService {
                shared: Arc::new(Mutex::new(Shared {
                    snapshot: MediaSnapshot {
                        state: apple(),
                        favorite: Some(expected.clone()),
                        ..Default::default()
                    },
                    clock: Default::default(),
                })),
                commands,
                queued_favorite: Mutex::default(),
                busy: Arc::new(AtomicBool::new(false)),
                stop: Default::default(),
                unseen: Default::default(),
                started: Instant::now(),
            };
            let settings = serde_json::json!({"desktopMusicWidget":{"enabled":true,"size":320}});
            let mut widgets = Widgets::new(&std::env::temp_dir().join("heart-feedback"), &settings);
            widgets.set_hover(WidgetKind::MusicPlayer, Some((162.0, 284.0)));
            let mut painted_red = |dt| {
                let frames = widgets.tick(&media.snapshot(), &Default::default(), dt);
                let player = frames
                    .iter()
                    .find(|f| f.kind == WidgetKind::MusicPlayer)
                    .unwrap();
                let offset = (284 * player.width as usize + 162) * 4;
                player.pixels[offset..offset + 3] == [0x6d, 0x52, 0xff]
            };
            painted_red(0.2);
            assert_eq!(painted_red(0.2), before);
            media.command(MediaCommand::ToggleFavorite(expected.clone()));
            assert_eq!(painted_red(0.0), !before);
            let shown = media.snapshot().favorite.unwrap();
            assert_eq!(shown.state, Known(!before));
            assert_eq!(
                media.shared.lock().unwrap().snapshot.favorite.as_ref(),
                Some(&expected)
            );
            media.command(MediaCommand::ToggleFavorite(shown));
            assert!(
                matches!(worker.try_recv(), Ok((MediaCommand::ToggleFavorite(action), _)) if action == expected)
            );
            assert!(worker.try_recv().is_err());
            // A failed dispatch releases busy without publishing a changed favorite.
            media.busy.store(false, Ordering::Release);
            assert_eq!(media.snapshot().favorite, Some(expected));
        }
    }

    #[test]
    fn pending_heart_survives_stale_reads_until_confirmation_or_timeout() {
        let track = Track::current(&apple(), None).unwrap();
        let (requests, _jobs) = mpsc::channel();
        let (tx, results) = mpsc::channel();
        let mut service = Service {
            requests,
            results,
            progress: None,
            generation: 1,
            track: Some(track.clone()),
            state: Some(Known(false)),
            busy: false,
            next: Instant::now(),
            pending: None,
        };
        for confirmed in [false, true] {
            service.state = Some(Known(false));
            service.pending = Some((false, Instant::now() + CONFIRM_TIMEOUT));
            for stale in [Some(Known(false)), Some(Unknown), None] {
                tx.send((service.generation, stale, None)).unwrap();
                assert_eq!(
                    service.poll(Some(track.clone())).unwrap().state,
                    Known(true)
                );
                assert!(service.confirming());
            }
            if !confirmed {
                service.pending = Some((false, Instant::now()));
            }
            tx.send((service.generation, Some(Known(confirmed)), None))
                .unwrap();
            assert_eq!(
                service.poll(Some(track.clone())).unwrap().state,
                Known(confirmed)
            );
            assert!(!service.confirming());
        }
        service.pending = Some((true, Instant::now() + CONFIRM_TIMEOUT));
        let mut other = track;
        other.title = "Next song".into();
        assert!(service.poll(Some(other)).is_none());
        assert!(!service.confirming());
    }

    #[test]
    fn netease_click_sends_one_thumbnail_command_to_the_target_window() {
        unsafe {
            let hwnd = CreateWindowExW(
                Default::default(),
                windows::core::w!("STATIC"),
                PCWSTR::null(),
                Default::default(),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
            .unwrap();
            let mut service = Service::default();
            service
                .activate(Known(false), Known(true), Control::NetEase(hwnd))
                .unwrap();
            assert!(!PeekMessageW(
                &mut MSG::default(),
                Some(hwnd),
                WM_COMMAND,
                WM_COMMAND,
                PM_REMOVE
            )
            .as_bool());
            service
                .activate(Unknown, Unknown, Control::NetEase(hwnd))
                .unwrap();
            let mut msg = MSG::default();
            let received =
                PeekMessageW(&mut msg, Some(hwnd), WM_COMMAND, WM_COMMAND, PM_REMOVE).as_bool();
            let extra = PeekMessageW(
                &mut MSG::default(),
                Some(hwnd),
                WM_COMMAND,
                WM_COMMAND,
                PM_REMOVE,
            )
            .as_bool();
            DestroyWindow(hwnd).unwrap();
            assert!(received && !extra);
            assert_eq!(msg.wParam.0 & 0xffff, 303);
            assert_eq!(msg.wParam.0 >> 16, THBN_CLICKED as usize);
        }
    }

    #[test]
    #[ignore = "requires an active NetEase song and logged-in local library; read-only"]
    fn live_netease_favorite_read_only() {
        let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let session = super::super::Worker::manager()
            .unwrap()
            .GetSessions()
            .unwrap();
        let source = (0..session.Size().unwrap())
            .filter_map(|i| session.GetAt(i).ok())
            .find(|s| {
                s.SourceAppUserModelId()
                    .ok()
                    .is_some_and(|id| netease::owns(&id.to_string()))
            })
            .expect("NetEase session");
        let media = source.TryGetMediaPropertiesAsync().unwrap().join().unwrap();
        let state = MusicState {
            source: source.SourceAppUserModelId().unwrap().to_string(),
            title: media.Title().unwrap().to_string(),
            artist: media.Artist().unwrap().to_string(),
            nothing: false,
            ..Default::default()
        };
        let mut library = netease::NetEase::new(&std::env::temp_dir());
        library.refresh();
        let id = netease::exact_track(&library.queue, &state.title, &state.artist).map(|t| t.id);
        let track = Track::current(&state, id).expect("active song");
        let Some((Known(liked), Control::NetEase(target))) = track.control() else {
            panic!("missing live thumbnail toolbar");
        };
        let no_queue = Track::current(&state, None).unwrap();
        assert!(
            matches!(no_queue.control(), Some((Unknown, Control::NetEase(hwnd))) if hwnd == target)
        );
        println!(
            "NetEase favorite: title={:?} song_id={:?} liked={liked}",
            track.title, track.song_id
        );
        let mut name = [0u16; 64];
        let n = unsafe { GetClassNameW(target, &mut name) };
        assert_eq!(String::from_utf16_lossy(&name[..n as usize]), "icon");
        drop(source);
        if com.is_ok() {
            unsafe { CoUninitialize() };
        }
    }

    #[test]
    fn netease_favorite_tracks_the_selected_playlist_despite_stale_host_cache() {
        let fixture = r#"WITH persistentModel(uniKey,jsonStr) AS (VALUES
            ('host','{"data":{"isAnonymous":false}}'),
            ('async:hostResource','{"data":{"starPlaylistId":"10","likeTrackIds":["3"]}}')
        ), playlistTrackIds(id,jsonStr) AS (VALUES
            ('10','{"trackIds":[{"id":"1"},{"id":2}]}'),
            ('20','{"trackIds":[{"id":3}]}')
        ) "#;
        for (id, expected) in [(1, "1"), (2, "1"), (3, "0")] {
            let query = format!("{fixture}{}", netease_favorite_query(id));
            let rows = netease::sqlite::query(std::path::Path::new(":memory:"), &query);
            assert_eq!(rows, vec![vec![expected]]);
        }
    }

    #[test]
    fn spotify_simplified_chinese_liked_songs_is_not_a_playlist_action() {
        let accent = "icon encore-internal-color-text-bright-accent";
        assert!(spotify_playlist_button("加入歌单", accent));
        assert!(!spotify_playlist_button("加入歌单", "icon"));
        assert!(!spotify_playlist_button("新建歌单", accent));
        assert_eq!(button_state(None, "", "添加至“已点赞的歌曲”"), Known(false));
        assert_eq!(
            button_state(None, "", "从“已点赞的歌曲”中移除"),
            Known(true)
        );
        assert_eq!(action_label("添加至“歌单”"), None);
        assert_eq!(action_label("添加至播放列表"), None);
    }
    #[test]
    fn apple_labels_distinguish_both_states() {
        assert_eq!(apple_star("\u{1002c2}"), Some(false));
        assert_eq!(apple_star("\u{1002c3}"), Some(true));
        assert_eq!(apple_star("★"), None);
        assert_eq!(action_label("Save to your Liked Songs"), Some(false));
        assert_eq!(action_label("Remove from My Collection"), Some(true));
        assert_eq!(action_label("Remove from library"), None);
        for label in ["Favorite", "喜爱", "喜好項目"] {
            assert_eq!(action_label(label), Some(false));
        }
        for label in ["Undo Favorite", "已喜爱", "已加入喜好項目"] {
            assert_eq!(action_label(label), Some(true));
        }
        assert_eq!(action_label("添加到播放列表"), None);
    }

    #[test]
    fn web_favorite_buttons_need_a_known_state_and_a_favorite_action() {
        assert!(favorite_name("Thumbs up"));
        assert!(!favorite_name("Thumbs down"));
        assert_eq!(action_label("Like"), None);
        assert_eq!(aria_pressed("live=off;pressed=false"), Some(false));
        assert_eq!(aria_pressed("pressed=true;label=Like"), Some(true));
        assert_eq!(aria_pressed("pressed=mixed"), None);
        assert_eq!(aria_pressed("label=pressed=true"), None);
        assert!(transport_button("Previous track"));
        assert!(transport_button("下一首"));
        assert!(transport_button("Pause"));
        assert!(!transport_button("Next page"));
        assert_eq!(button_state(None, "Keyboard shortcut", "Favorite"), Unknown);
        assert_eq!(button_state(Some(false), "", "Favorite"), Known(false));
    }
}
