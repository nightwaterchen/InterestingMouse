//! Shared native SMTC service. Windows calls and artwork decoding stay off the UI thread.
mod album_history;
mod artwork;
mod cover_cache;
mod events;
pub(crate) mod favorite;
pub use favorite::{Favorite, FavoriteState};
mod http;
mod kugou;
mod kuwo;
mod local_lrc;
mod lyric_raster;
pub mod lyrics;
mod native_position;
pub mod netease;
mod player_library;
mod qqmusic;
mod resume;
mod trail;
pub mod widgets;
pub use lyrics::{LyricsState, TimedLyric};
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
pub use widgets::{NoteActivatableZones, WidgetAction, WidgetFrame, WidgetKind, Widgets};
use windows::{core::Result, Media::Control::*, Storage::Streams::DataReader};

#[derive(Clone, Debug, PartialEq)]
pub struct MusicState {
    pub title: String,
    pub artist: String,
    pub source: String,
    pub playing: bool,
    pub can_toggle: bool,
    pub can_previous: bool,
    pub can_next: bool,
    pub is_music: bool,
    pub untitled: bool,
    pub nothing: bool,
    pub waiting: bool,
    pub opening: bool,
    pub error: Option<String>,
}
impl Default for MusicState {
    fn default() -> Self {
        Self {
            title: "暂无播放内容".into(),
            artist: String::new(),
            source: String::new(),
            playing: false,
            can_toggle: false,
            can_previous: false,
            can_next: false,
            is_music: false,
            untitled: false,
            nothing: true,
            waiting: false,
            opening: false,
            error: None,
        }
    }
}
#[derive(Clone, Debug)]
pub struct Artwork {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}
impl Artwork {
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > 20 * 1024 * 1024 {
            return None;
        }
        let picture = match image::load_from_memory(bytes) {
            Ok(image) => image,
            Err(_) => {
                let c = crate::platform::Canvas::decode_image(bytes, 1600).ok()?;
                c.flush();
                let mut rgba = c.pixels.clone();
                for p in rgba.chunks_exact_mut(4) {
                    let a = p[3] as u32;
                    let (r, b) = (p[2], p[0]);
                    p[0] = if a == 0 {
                        0
                    } else {
                        (r as u32 * 255 / a).min(255) as u8
                    };
                    p[1] = if a == 0 {
                        0
                    } else {
                        (p[1] as u32 * 255 / a).min(255) as u8
                    };
                    p[2] = if a == 0 {
                        0
                    } else {
                        (b as u32 * 255 / a).min(255) as u8
                    };
                }
                return Some(Self {
                    width: c.width,
                    height: c.height,
                    rgba,
                });
            }
        };
        let picture = if picture.width().max(picture.height()) > 1600 {
            picture.thumbnail(1600, 1600)
        } else {
            picture
        };
        let image = picture.to_rgba8();
        Some(Self {
            width: image.width(),
            height: image.height(),
            rgba: image.into_raw(),
        })
    }
    pub fn signature(&self) -> Vec<f32> {
        let Some(image) = image::RgbaImage::from_raw(self.width, self.height, self.rgba.clone())
        else {
            return vec![];
        };
        let Ok(source) = crate::platform::Canvas::from_rgba(&image) else {
            return vec![];
        };
        let Ok(mut small) = crate::platform::Canvas::new(32, 32) else {
            return vec![];
        };
        small.draw_image(&source, (0.0, 0.0, 32.0, 32.0), None, 1.0, 7, true);
        small.flush();
        small
            .pixels
            .chunks_exact(4)
            .flat_map(|p| {
                let a = p[3] as f32;
                [
                    if a > 0.0 {
                        p[2] as f32 * 255.0 / a
                    } else {
                        0.0
                    },
                    if a > 0.0 {
                        p[1] as f32 * 255.0 / a
                    } else {
                        0.0
                    },
                    if a > 0.0 {
                        p[0] as f32 * 255.0 / a
                    } else {
                        0.0
                    },
                ]
            })
            .collect()
    }
}
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverTrack {
    pub title: String,
    pub artist: String,
    pub source: String,
    pub cover_file: Option<String>,
    pub cover_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub netease_id: Option<i64>,
}
impl CoverTrack {
    pub fn same_song(&self, title: &str, artist: &str) -> bool {
        if self.title.trim().to_lowercase() != title.trim().to_lowercase() {
            return false;
        }
        let normalized = |artist: &str| {
            netease::split_artists(artist)
                .into_iter()
                .map(|a| a.to_lowercase())
                .collect::<std::collections::BTreeSet<_>>()
        };
        normalized(&self.artist) == normalized(artist)
    }
    pub fn same_track(&self, other: &Self) -> bool {
        self.source.eq_ignore_ascii_case(&other.source)
            && match (self.netease_id, other.netease_id) {
                (Some(a), Some(b)) => a == b,
                _ => self.same_song(&other.title, &other.artist),
            }
    }
}
#[derive(Clone, Debug, Default)]
pub struct MediaSnapshot {
    pub command_busy: bool,
    pub favorite: Option<Favorite>,
    pub favorite_confirming: bool,
    pub state: MusicState,
    pub artwork: Option<Arc<Artwork>>,
    pub artwork_revision: u64,
    pub artwork_trusted: bool,
    pub lyrics: LyricsState,
    pub history: Vec<CoverTrack>,
    pub revision: u64,
    pub timing_source: String,
    pub remembered: Option<CoverTrack>,
    pub remembered_artwork: Option<Arc<Artwork>>,
    pub clickable_history: Vec<bool>,
    pub known_artwork: Option<Arc<Artwork>>,
    pub artwork_age: f64,
}
#[derive(Clone, Debug)]
pub enum MediaCommand {
    ToggleFavorite(Favorite),
    Toggle,
    Previous,
    Next,
    PlayTrack {
        title: String,
        artist: String,
        netease_id: Option<i64>,
    },
}
#[derive(Clone)]
struct Shared {
    snapshot: MediaSnapshot,
    clock: lyrics::PlaybackClock,
}
// The UI owns the only interactive service. Separate diagnostic processes can
// explicitly request a media probe without enabling either desktop widget.
static MUSIC_WIDGETS_OFF: AtomicBool = AtomicBool::new(false);

#[cfg(test)]
#[test]
#[ignore = "checks the process-wide music gate in isolation"]
fn disabled_music_widgets_skip_service_and_http() {
    let dir = std::env::temp_dir().join(format!("im-no-music-{}", std::process::id()));
    let widgets = Widgets::new(
        &dir,
        &serde_json::json!({
            "desktopMusicWidget": {"enabled": false},
            "desktopCoverCluster": {"enabled": false}
        }),
    );
    let mut service = None;
    MediaService::sync_widgets(&mut service, &widgets, &dir);
    assert!(service.is_none());
    assert!(MUSIC_WIDGETS_OFF.load(Ordering::Acquire));
    assert!(http::get("localhost", "/unused", 1).is_none());
    MUSIC_WIDGETS_OFF.store(false, Ordering::Release);
}

pub struct MediaService {
    shared: Arc<Mutex<Shared>>,
    commands: mpsc::Sender<(MediaCommand, Instant)>,
    queued_favorite: Mutex<Option<(Favorite, Instant)>>,
    stop: Arc<AtomicBool>,
    busy: Arc<AtomicBool>,
    unseen: Arc<AtomicBool>,
    started: Instant,
}
impl MediaService {
    pub(crate) fn sync_widgets(service: &mut Option<Self>, widgets: &Widgets, data: &Path) {
        let wanted = widgets.placement(WidgetKind::MusicPlayer).enabled
            || widgets.placement(WidgetKind::CoverCluster).enabled;
        MUSIC_WIDGETS_OFF.store(!wanted, Ordering::Release);
        if wanted {
            service.get_or_insert_with(|| Self::start(data));
        } else {
            *service = None;
        }
    }

    pub fn start(data_dir: &Path) -> Self {
        let shared = Arc::new(Mutex::new(Shared {
            snapshot: MediaSnapshot::default(),
            clock: Default::default(),
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let unseen = Arc::new(AtomicBool::new(false));
        let busy = Arc::new(AtomicBool::new(false));
        let started = Instant::now();
        let (commands, rx) = mpsc::channel();
        let home = data_dir.to_owned();
        let target = shared.clone();
        let quit = stop.clone();
        let busy_worker = busy.clone();
        let unseen_worker = unseen.clone();
        thread::Builder::new()
            .name("InterestingMouse SMTC".into())
            .spawn(move || {
                unsafe {
                    let _ = windows::Win32::System::Com::CoInitializeEx(
                        None,
                        windows::Win32::System::Com::COINIT_MULTITHREADED,
                    );
                }
                if !quit.load(Ordering::Acquire) {
                    let mut worker = Worker::new(&home, target, started);
                    worker.run(rx, &quit, &busy_worker, &unseen_worker);
                }
                unsafe {
                    windows::Win32::System::Com::CoUninitialize();
                }
            })
            .expect("media worker");
        Self {
            shared,
            commands,
            queued_favorite: Mutex::default(),
            stop,
            busy,
            unseen,
            started,
        }
    }
    pub fn set_unseen(&self, unseen: bool) {
        self.unseen.store(unseen, Ordering::Release);
    }
    pub fn snapshot(&self) -> MediaSnapshot {
        let shared = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        let mut copy = shared.snapshot.clone();
        copy.command_busy = self.busy.load(Ordering::Acquire);
        if copy.command_busy {
            // Only the view is optimistic. The worker still validates the original state.
            if let (Some(shown), Some((expected, queued))) = (
                &mut copy.favorite,
                self.queued_favorite.lock().unwrap().as_ref(),
            ) {
                if shown == expected && queued.elapsed() < favorite::CONFIRM_TIMEOUT {
                    shown.state = expected.state.toggled();
                }
            }
        }
        if shared.clock.valid {
            copy.lyrics.position_seconds =
                shared.clock.position(self.started.elapsed().as_secs_f64());
            copy.lyrics.playing = shared.clock.playing;
        } else {
            copy.lyrics.lines = Arc::new(vec![]);
        }
        copy
    }
    pub fn command(&self, command: MediaCommand) {
        let shared = self.shared.lock().unwrap();
        let now = Instant::now();
        let preview = if let MediaCommand::ToggleFavorite(expected) = &command {
            if shared.snapshot.favorite_confirming
                || shared
                    .snapshot
                    .favorite
                    .as_ref()
                    .is_none_or(|shown| !shown.track.same_song(&expected.track))
            {
                return;
            }
            Some((expected.clone(), now))
        } else {
            None
        };
        if self.busy.swap(true, Ordering::AcqRel) {
            return;
        }
        *self.queued_favorite.lock().unwrap() = preview;
        if self.commands.send((command, now)).is_err() {
            self.busy.store(false, Ordering::Release);
        }
    }
}
impl Drop for MediaService {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

#[derive(Clone)]
struct Candidate {
    session: GlobalSystemMediaTransportControlsSession,
    media: GlobalSystemMediaTransportControlsSessionMediaProperties,
    source: String,
    playing: bool,
    priority: i32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MusicPlayer {
    NetEase,
    Kugou,
    QqMusic,
    Kuwo,
    Spotify,
    AppleMusic,
    AmazonMusic,
    Tidal,
}
fn music_player(source: &str) -> Option<MusicPlayer> {
    let path = Path::new(source);
    let id = if path.is_absolute() {
        if !path.extension()?.eq_ignore_ascii_case("exe") {
            return None;
        }
        path.file_name()?.to_str()?
    } else {
        source
    };
    match id.to_ascii_lowercase().as_str() {
        "cloudmusic.exe" => Some(MusicPlayer::NetEase),
        "kugou" | "kugou.exe" => Some(MusicPlayer::Kugou),
        "qqmusic.exe" => Some(MusicPlayer::QqMusic),
        "kwmusic.exe" => Some(MusicPlayer::Kuwo),
        "spotify.exe" | "spotifyab.spotifymusic_zpdnekdrzrea0!spotify" => {
            Some(MusicPlayer::Spotify)
        }
        "applemusic.exe" | "appleinc.applemusicwin_nzyj5cx40ttqa!app" => {
            Some(MusicPlayer::AppleMusic)
        }
        "amazon music.exe" | "amazon.music" => Some(MusicPlayer::AmazonMusic),
        "tidal.exe" | "com.squirrel.tidal.tidal" => Some(MusicPlayer::Tidal),
        _ => None,
    }
}
fn display_artist<'a>(source: &str, artist: &'a str) -> &'a str {
    if music_player(source) == Some(MusicPlayer::AppleMusic) {
        if let Some((name, _)) = artist.split_once(" — ") {
            return name;
        }
    }
    artist
}

pub fn recognized_player(source: &str) -> bool {
    music_player(source).is_some()
}
fn idle_screen(player: MusicPlayer, playing: bool, title: &str, artist: &str, album: &str) -> bool {
    !playing
        && artist.trim().is_empty()
        && album.trim().is_empty()
        && matches!(
            (player, title.trim()),
            (MusicPlayer::AppleMusic, "未在播放" | "Not Playing") | (MusicPlayer::Tidal, "TIDAL")
        )
}
fn timeline_now(source: &str, published: i64, utc: i64) -> i64 {
    // QQ announces Playing before replacing the paused position. Its ordinary
    // playing samples arrive several times a second. A stale sample must not
    // advance by the entire pause when a widget starts during that interval.
    if music_player(source) == Some(MusicPlayer::QqMusic)
        && utc.saturating_sub(published) > 20_000_000
    {
        published
    } else {
        utc
    }
}
pub fn session_priority(source: &str, _is_music: bool) -> i32 {
    if recognized_player(source) {
        2
    } else {
        0
    }
}
/// Stable previous source outranks the Windows current source, including while paused.
pub fn select_source(
    candidates: &[(String, bool, i32)],
    current: Option<&str>,
    previous: Option<&str>,
) -> Option<usize> {
    let highest = candidates.iter().map(|c| c.2).max().unwrap_or(0);
    if highest <= 0 {
        return None;
    }
    let valid = |i: usize| candidates[i].2 == highest;
    previous
        .and_then(|s| candidates.iter().position(|c| c.0 == s))
        .filter(|i| valid(*i))
        .or_else(|| {
            current
                .and_then(|s| candidates.iter().position(|c| c.0 == s && c.1))
                .filter(|i| valid(*i))
        })
        .or_else(|| candidates.iter().position(|c| c.2 == highest && c.1))
        .or_else(|| {
            current
                .and_then(|s| candidates.iter().position(|c| c.0 == s))
                .filter(|i| valid(*i))
        })
        .or_else(|| candidates.iter().position(|c| c.2 == highest))
}
struct Worker {
    event_signal: Arc<std::sync::atomic::AtomicU32>,
    manager_events: Option<events::ManagerEvents>,
    session_events: Option<events::SessionEvents>,
    shared: Arc<Mutex<Shared>>,
    started: Instant,
    resume: resume::PlayerResume,
    track: String,
    track_started: Instant,
    art_signature: Option<Vec<f32>>,
    rejected_signatures: Vec<Vec<f32>>,
    stepped_at: Option<Instant>,
    art_sample: usize,
    netease: netease::NetEase,
    local_library: player_library::Service,
    favorites: favorite::Service,
    data: std::path::PathBuf,
    history: Vec<CoverTrack>,
    current: Option<CoverTrack>,
    current_cover: Option<Arc<Artwork>>,
    history_dirty: bool,
    current_dirty: bool,
    lyrics_rx: mpsc::Receiver<(String, Vec<TimedLyric>)>,
    lyrics_tx: mpsc::Sender<(String, Vec<TimedLyric>)>,
    native_position: native_position::NativePosition,
    quality_generation: Arc<std::sync::atomic::AtomicU64>,
    quality_token: u64,
    quality_priority: u8,
    quality_tx: mpsc::Sender<(u64, u8, Artwork)>,
    quality_rx: mpsc::Receiver<(u64, u8, Artwork)>,
    resume_failed: bool,
    trail: trail::Trail,
    wanders: std::collections::HashMap<String, u32>,
    albums: album_history::Albums,
}
impl Worker {
    fn new(data: &Path, shared: Arc<Mutex<Shared>>, started: Instant) -> Self {
        let folder = data.join("cover-cluster");
        let mut history = std::fs::read(folder.join("history.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<Vec<CoverTrack>>(strip_bom(&b)).ok())
            .unwrap_or_default();
        let loaded = history.len();
        history.retain(|track| recognized_player(&track.source));
        limit_track_history(&mut history);
        let history_dirty = history.len() != loaded;
        let current = std::fs::read(folder.join("now.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<CoverTrack>(strip_bom(&b)).ok())
            .filter(|track| recognized_player(&track.source));
        let current_cover = current.as_ref().and_then(|track| {
            let file = track
                .cover_file
                .as_deref()
                .filter(|file| album_history::safe_file(file))?;
            std::fs::read(folder.join(file))
                .ok()
                .and_then(|b| Artwork::decode(&b))
                .map(Arc::new)
        });
        let mut albums = album_history::Albums::default();
        {
            let mut s = shared.lock().unwrap();
            let own = history
                .iter()
                .filter(|t| {
                    current
                        .as_ref()
                        .map(|c| c.source.as_str())
                        .or_else(|| history.first().map(|t| t.source.as_str()))
                        .is_some_and(|source| source.eq_ignore_ascii_case(&t.source))
                })
                .cloned()
                .collect();
            s.snapshot.history = albums.select(&folder, own);
            s.snapshot.remembered = current.clone();
            s.snapshot.remembered_artwork = current_cover.clone();
        }
        let (lyrics_tx, lyrics_rx) = mpsc::channel();
        let (quality_tx, quality_rx) = mpsc::channel();
        Self {
            event_signal: Arc::new(std::sync::atomic::AtomicU32::new(0)),
            manager_events: None,
            session_events: None,
            shared,
            started,
            resume: resume::PlayerResume::new(data),
            track: String::new(),
            track_started: Instant::now(),
            art_signature: None,
            rejected_signatures: Vec::new(),
            stepped_at: None,
            art_sample: 0,
            netease: netease::NetEase::new(data),
            local_library: Default::default(),
            favorites: Default::default(),
            data: data.to_owned(),
            history,
            current,
            current_cover,
            history_dirty,
            current_dirty: false,
            lyrics_rx,
            lyrics_tx,
            native_position: Default::default(),
            quality_generation: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            quality_token: 0,
            quality_priority: 0,
            quality_tx,
            quality_rx,
            resume_failed: false,
            trail: trail::Trail::new(data),
            wanders: Default::default(),
            albums,
        }
    }
    fn run(
        &mut self,
        rx: mpsc::Receiver<(MediaCommand, Instant)>,
        stop: &AtomicBool,
        busy: &AtomicBool,
        unseen: &AtomicBool,
    ) {
        let mut next = Instant::now();
        let mut was_unseen = false;
        while !stop.load(Ordering::Acquire) {
            while let Ok((key, lines)) = self.lyrics_rx.try_recv() {
                if key == self.track {
                    let mut shared = self.shared.lock().unwrap();
                    shared.snapshot.lyrics.lines = Arc::new(lines);
                    shared.snapshot.revision += 1;
                }
            }
            while let Ok((token, priority, art)) = self.quality_rx.try_recv() {
                if token == self.quality_token {
                    let mut shared = self.shared.lock().unwrap();
                    if priority > self.quality_priority
                        || priority == self.quality_priority
                            && shared.snapshot.artwork.as_ref().is_none_or(|previous| {
                                art.width.max(art.height) > previous.width.max(previous.height)
                            })
                    {
                        self.quality_priority = priority;
                        shared.snapshot.artwork = Some(Arc::new(art));
                        shared.snapshot.artwork_revision += 1;
                        shared.snapshot.revision += 1;
                    }
                }
            }
            let mut command_pending = false;
            let mut click_pending = false;
            if let Ok((command, queued)) = rx.recv_timeout(Duration::from_millis(50)) {
                command_pending = true;
                click_pending = matches!(command, MediaCommand::PlayTrack { .. });
                if matches!(command, MediaCommand::PlayTrack { .. }) {
                    crate::diagnostics::line(&format!(
                        "MEDIA_CLICK queueMs={:.2}",
                        queued.elapsed().as_secs_f64() * 1000.0
                    ));
                }
                if let Err(e) = self.command(command, stop) {
                    self.shared.lock().unwrap().snapshot.state.error = Some(e.to_string());
                }
                next = Instant::now();
            }
            if stop.load(Ordering::Acquire) {
                break;
            }
            let now_unseen = unseen.load(Ordering::Acquire);
            if was_unseen && !now_unseen {
                next = Instant::now();
            }
            was_unseen = now_unseen;
            let events = self.event_signal.swap(0, Ordering::AcqRel);
            if events & 1 != 0 {
                self.art_sample = 0;
            }
            if events != 0 {
                next = Instant::now();
            }
            if Instant::now() >= next {
                let publishing = Instant::now();
                if let Err(e) = self.poll() {
                    self.favorites.clear();
                    let mut shared = self.shared.lock().unwrap();
                    shared.snapshot.favorite = None;
                    shared.snapshot.favorite_confirming = false;
                    shared.snapshot.state.error = Some(e.to_string());
                }
                if click_pending {
                    crate::diagnostics::line(&format!(
                        "MEDIA_CLICK publishMs={:.2}",
                        publishing.elapsed().as_secs_f64() * 1000.0
                    ));
                }
                next = Instant::now() + Duration::from_millis(if now_unseen { 2000 } else { 500 });
            }
            if command_pending {
                busy.store(false, Ordering::Release);
            }
        }
        self.quality_generation.store(u64::MAX, Ordering::Release);
    }
    fn manager() -> Result<GlobalSystemMediaTransportControlsSessionManager> {
        GlobalSystemMediaTransportControlsSessionManager::RequestAsync()?.join()
    }
    fn select(
        &self,
        manager: &GlobalSystemMediaTransportControlsSessionManager,
    ) -> Result<(Option<Candidate>, bool)> {
        let current = manager
            .GetCurrentSession()
            .ok()
            .and_then(|s| s.SourceAppUserModelId().ok())
            .map(|s| s.to_string());
        let mut candidates = vec![];
        let sessions = manager.GetSessions()?;
        for i in 0..sessions.Size()? {
            let Ok(session) = sessions.GetAt(i) else {
                continue;
            };
            let Ok(source) = session.SourceAppUserModelId() else {
                continue;
            };
            let source = source.to_string();
            // Identify the source before reading any media, playback state or artwork.
            let Some(player) = music_player(&source) else {
                continue;
            };
            let Ok(media) = session.TryGetMediaPropertiesAsync().and_then(|a| a.join()) else {
                continue;
            };
            let Ok(status) = session.GetPlaybackInfo().and_then(|p| p.PlaybackStatus()) else {
                continue;
            };
            let playing =
                status == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
            // Apple and TIDAL publish idle screens as paused songs.
            let idle = matches!(player, MusicPlayer::AppleMusic | MusicPlayer::Tidal)
                && idle_screen(
                    player,
                    playing,
                    &media.Title().unwrap_or_default().to_string(),
                    &media.Artist().unwrap_or_default().to_string(),
                    &media.AlbumTitle().unwrap_or_default().to_string(),
                );
            let priority = if idle {
                0
            } else {
                session_priority(&source, false)
            };
            candidates.push(Candidate {
                session,
                media,
                source,
                playing,
                priority,
            });
        }
        let previous = self.shared.lock().unwrap().snapshot.state.source.clone();
        let previous = if previous.is_empty() {
            self.resume.last.as_ref().map(|r| r.source.as_str())
        } else {
            Some(previous.as_str())
        };
        if let Some(previous) = previous.filter(|s| recognized_player(s)) {
            if !candidates.iter().any(|c| c.source == previous)
                && self
                    .resume
                    .last
                    .as_ref()
                    .is_some_and(|r| r.source == previous && r.is_running())
            {
                return Ok((None, true));
            }
        }
        let slim: Vec<_> = candidates
            .iter()
            .map(|c| (c.source.clone(), c.playing, c.priority))
            .collect();
        let selected = select_source(&slim, current.as_deref(), previous)
            .map(|i| candidates[i].clone())
            // Only Apple has a usable Play action in this state. TIDAL's
            // unsigned-in screen publishes an unrelated five-second clip.
            .or_else(|| {
                candidates.into_iter().find(|c| {
                    c.priority == 0 && music_player(&c.source) == Some(MusicPlayer::AppleMusic)
                })
            });
        Ok((selected, false))
    }
    fn poll(&mut self) -> Result<()> {
        if self.manager_events.is_none() {
            self.manager_events = Some(events::ManagerEvents::new(&self.event_signal)?);
        }
        let manager = self.manager_events.as_ref().unwrap().manager.clone();
        let (selected, waiting) = self.select(&manager)?;
        // A real SMTC session always takes precedence for the same player.
        // Preserve the paused-source lock when another player owns the widget.
        let last = self.resume.last.as_ref().map(|r| r.source.as_str());
        let kw_locked = last.and_then(music_player) == Some(MusicPlayer::Kuwo);
        let no_track = selected.as_ref().is_none_or(|c| c.priority == 0);
        if (no_track && (!waiting || kw_locked))
            || (last.is_none()
                && selected.as_ref().is_some_and(|c| {
                    !c.playing && music_player(&c.source) != Some(MusicPlayer::Kuwo)
                }))
        {
            if let Some(frame) = kuwo::read().filter(|f| no_track || f.state.playing) {
                self.publish_kuwo(frame);
                return Ok(());
            }
        }
        let idle_toggle = selected.as_ref().filter(|c| c.priority == 0).map(|c| {
            c.session
                .GetPlaybackInfo()
                .and_then(|p| p.Controls())
                .is_ok_and(|ctl| {
                    ctl.IsPlayEnabled().unwrap_or(false)
                        || ctl.IsPlayPauseToggleEnabled().unwrap_or(false)
                })
        });
        let Some(candidate) = selected.filter(|c| c.priority > 0) else {
            if !waiting {
                self.session_events = None;
            }
            let mut shared = self.shared.lock().unwrap();
            self.favorites.clear();
            shared.snapshot.favorite = None;
            shared.snapshot.favorite_confirming = false;
            if waiting {
                shared.clock.reset();
                shared.snapshot.timing_source = "none".into();
                shared.snapshot.clickable_history.fill(false);
                shared.snapshot.state.waiting = true;
                shared.snapshot.state.playing = false;
                shared.snapshot.state.can_toggle = false;
                shared.snapshot.state.can_next = false;
                shared.snapshot.state.can_previous = false;
            } else {
                shared.snapshot.state = MusicState {
                    title: "暂无播放内容".into(),
                    nothing: true,
                    can_toggle: idle_toggle.unwrap_or_else(|| self.resume.available()),
                    artist: if self.resume_failed {
                        "播放器暂未响应，请重试".into()
                    } else {
                        String::new()
                    },
                    ..Default::default()
                };
                shared.snapshot.artwork = None;
                shared.snapshot.lyrics = LyricsState::default();
                shared.snapshot.timing_source = "none".into();
                self.track.clear();
                shared.clock.reset();
            }
            shared.snapshot.revision += 1;
            return Ok(());
        };
        if self
            .session_events
            .as_ref()
            .is_none_or(|e| !e.same(&candidate.session))
        {
            self.session_events = Some(events::SessionEvents::observe(
                &candidate.session,
                &self.event_signal,
            ));
        }
        self.resume_failed = false;
        self.resume.remember(&candidate.source);
        let raw_title = candidate.media.Title()?.to_string();
        let untitled = raw_title.trim().is_empty();
        let title = if untitled {
            "未命名媒体".into()
        } else {
            raw_title
        };
        let artist = display_artist(
            &candidate.source,
            &candidate.media.Artist().unwrap_or_default().to_string(),
        )
        .to_owned();
        let controls = candidate
            .session
            .GetPlaybackInfo()
            .and_then(|i| i.Controls())
            .ok();
        let state = MusicState {
            title,
            artist,
            source: candidate.source.clone(),
            playing: candidate.playing,
            can_toggle: controls.as_ref().is_some_and(|c| {
                c.IsPlayPauseToggleEnabled().unwrap_or(false)
                    || if candidate.playing {
                        c.IsPauseEnabled()
                    } else {
                        c.IsPlayEnabled()
                    }
                    .unwrap_or(false)
            }),
            can_previous: controls
                .as_ref()
                .is_some_and(|c| c.IsPreviousEnabled().unwrap_or(false)),
            can_next: controls
                .as_ref()
                .is_some_and(|c| c.IsNextEnabled().unwrap_or(false)),
            is_music: true,
            untitled,
            nothing: false,
            ..Default::default()
        };
        // Only this worker writes Shared. Stage the complete poll off-lock so
        // the UI cannot see a new playing track with its old history/artwork.
        let mut shared = self.shared.lock().unwrap().clone();
        let netease = netease::owns(&state.source);
        if netease && self.netease.refresh() {
            let history = self.netease.read_history(80);
            self.netease.guess_order(&history);
        }
        let published_shuffle = netease
            .then(|| {
                candidate
                    .session
                    .GetPlaybackInfo()
                    .ok()
                    .and_then(|info| info.IsShuffleActive().ok())
                    .and_then(|value| value.Value().ok())
            })
            .flatten();
        let previous = &shared.snapshot.state;
        if let Some(shuffle) = published_shuffle {
            self.netease.shuffle = Some(shuffle);
        } else if netease
            && netease::owns(&previous.source)
            && (previous.title != state.title || previous.artist != state.artist)
        {
            self.netease.observe_change(
                &previous.title,
                &previous.artist,
                &state.title,
                &state.artist,
            );
        }
        let (song_id, netease_url, native_duration) = if netease {
            netease::exact_track(&self.netease.queue, &state.title, &state.artist).map_or(
                (None, None, 0.0),
                |t| {
                    (
                        Some(t.id),
                        netease::cover_at(&t.cover_url, 800),
                        t.duration_seconds,
                    )
                },
            )
        } else {
            (None, None, 0.0)
        };
        let mut key = format!("{}\n{}\n{}", state.source, state.title, state.artist);
        if let Some(id) = song_id {
            key.push_str(&format!("\n{id}"));
        }
        let changed = key != self.track;
        let expected = self.known_cover(&state);
        if changed {
            if let Some(prev_sig) = self.art_signature.take() {
                self.push_rejected_signature(prev_sig);
            }
            self.track = key.clone();
            self.track_started = Instant::now();
            self.art_sample = 0;
            self.quality_priority = 0;
            self.quality_token += 1;
            self.quality_generation
                .store(self.quality_token, Ordering::Release);
            shared.clock.start_track();
            shared.snapshot.lyrics = LyricsState {
                track_key: key.clone(),
                ..Default::default()
            };
            shared.snapshot.artwork = None;
            shared.snapshot.artwork_trusted = false;
            shared.snapshot.known_artwork = expected.clone();
            if let Some(id) = song_id.filter(|_| !state.untitled) {
                let tx = self.lyrics_tx.clone();
                let data = self.data.clone();
                let key = key.clone();
                thread::spawn(move || {
                    let source = netease::NetEase::new(&data);
                    let _ = tx.send((key, source.lyrics(id)));
                });
            }
        }
        let age = self.track_started.elapsed().as_secs_f64();
        let resamples = [0.0, 0.6, 1.6, 4.0, 9.0];
        if self.art_sample < resamples.len() && age >= resamples[self.art_sample] {
            self.art_sample += 1;
            if let Ok(art) = read_thumbnail(&candidate.media) {
                if let Some((art, sig)) =
                    self.accept_sampled_thumbnail(art, age, expected.as_ref(), &mut shared.snapshot)
                {
                    let url = netease_url.clone();
                    let (token, tx) = (self.quality_token, self.quality_tx.clone());
                    let generation = self.quality_generation.clone();
                    let source = state.source.clone();
                    let folder = self.data.clone();
                    thread::spawn(move || {
                        let _background = cover_cache::Background::enter();
                        let wanted = || generation.load(Ordering::Acquire) == token;
                        let published = (art.width, art.height);
                        let due = cover_cache::due(&source);
                        if due {
                            if let Some(path) =
                                cover_cache::nearby(&folder, &source, &sig, published, &wanted)
                            {
                                if let Some(found) = cover_cache::load(&path) {
                                    if wanted() {
                                        let _ = tx.send((token, 1, found));
                                        cover_cache::note(&source, true);
                                        return;
                                    }
                                }
                            }
                        }
                        if !wanted() {
                            return;
                        }
                        if let Some(enlarged) = artwork::enhance(&art) {
                            let _ = tx.send((token, 0, enlarged));
                        }
                        if let Some(url) = url {
                            if let Some(bytes) = http::get_url(&url, 20 * 1024 * 1024) {
                                if let Some(cover) = Artwork::decode(&bytes) {
                                    if wanted()
                                        && cover_difference(&sig, &cover.signature()) <= 12.0
                                    {
                                        let _ = tx.send((token, 2, cover));
                                    }
                                }
                            }
                        }
                        if !wanted() {
                            return;
                        }
                        if let Some(path) = cover_cache::find_own(&source, &sig, &wanted) {
                            if let Some(url) = cover_cache::larger_cover(&path, 800) {
                                if let Some(bytes) = http::get_url(&url, 20 * 1024 * 1024) {
                                    if let Some(found) = Artwork::decode(&bytes) {
                                        if wanted() {
                                            let _ = tx.send((token, 2, found));
                                            cover_cache::note(&source, true);
                                            return;
                                        }
                                    }
                                }
                            }
                        }
                        if due && wanted() {
                            let found =
                                cover_cache::sharper(&folder, &source, &sig, published, &wanted);
                            let adopted = found.as_ref().and_then(|p| cover_cache::load(p));
                            let success = adopted.is_some();
                            if wanted() {
                                if let Some(found) = adopted {
                                    let _ = tx.send((token, 1, found));
                                }
                                cover_cache::note(&source, success);
                            }
                        }
                    });
                }
            }
        }
        let (duration, position, published) = candidate
            .session
            .GetTimelineProperties()
            .ok()
            .and_then(|t| {
                Some((
                    (t.EndTime().ok()?.Duration - t.StartTime().ok()?.Duration) as f64 / 1e7,
                    (t.Position().ok()?.Duration - t.StartTime().ok()?.Duration) as f64 / 1e7,
                    t.LastUpdatedTime().ok()?.UniversalTime,
                ))
            })
            .unwrap_or((0.0, 0.0, 0));
        let utc = windows_ticks();
        let now = self.started.elapsed().as_secs_f64();
        let rate = candidate
            .session
            .GetPlaybackInfo()
            .ok()
            .and_then(|i| i.PlaybackRate().ok())
            .and_then(|r| r.Value().ok())
            .unwrap_or(1.0);
        shared.clock.update(
            position,
            duration,
            published,
            state.playing,
            rate,
            timeline_now(&state.source, published, utc),
            now,
        );
        shared.snapshot.timing_source = if shared.clock.valid { "SMTC" } else { "none" }.into();
        if let Some(lines) = self.local_library.poll(&state, &key, duration, &self.data) {
            shared.snapshot.lyrics.lines = Arc::new(lines);
        }
        self.local_library.sequential = candidate
            .session
            .GetPlaybackInfo()
            .ok()
            .and_then(|i| i.IsShuffleActive().ok())
            .and_then(|v| v.Value().ok())
            == Some(false);
        if !shared.clock.valid && netease {
            let native_position = self.native_position.read(native_duration);
            if let Some(position) = native_position {
                shared
                    .clock
                    .update(position, native_duration, utc, state.playing, 1.0, utc, now);
                shared.snapshot.timing_source = "netease-native-readonly".into();
            }
        }
        let kugou = music_player(&state.source) == Some(MusicPlayer::Kugou);
        if kugou && state.playing != shared.snapshot.state.playing {
            self.favorites.refresh_progress();
        }
        shared.snapshot.favorite = self
            .favorites
            .poll(favorite::Track::current(&state, song_id));
        if !shared.clock.valid && kugou {
            // The standard KuGou skin exposes a progress bar even when SMTC
            // has no timeline. Only use it with the matched recording's duration.
            if let (Some((fraction, sampled)), Some(seconds)) = (
                self.favorites.progress,
                self.local_library.published_duration.filter(|&d| d > 0.0),
            ) {
                let age = sampled.elapsed().as_secs_f64();
                if age <= 3.0 {
                    let stamp = utc - (age * 1e7) as i64;
                    shared.clock.update(
                        fraction * seconds,
                        seconds,
                        stamp,
                        state.playing,
                        rate,
                        utc,
                        now,
                    );
                    shared.snapshot.timing_source = "kugou-playback-bar".into();
                }
            }
        }
        shared.snapshot.favorite_confirming = self.favorites.confirming();
        shared.snapshot.state = state.clone();
        shared.snapshot.artwork_age = age;
        shared.snapshot.revision += 1;
        let artwork = shared.snapshot.artwork.clone();
        let trusted = shared.snapshot.artwork_trusted;
        self.observe_history(
            &state,
            artwork.filter(|_| trusted),
            changed,
            &mut shared.snapshot,
        );
        *self.shared.lock().unwrap() = shared;
        Ok(())
    }
    fn publish_kuwo(&mut self, frame: kuwo::Frame) {
        self.session_events = None;
        self.resume_failed = false;
        self.resume.remember(kuwo::SOURCE);
        let favorite = frame.favorite();
        let state = frame.state;
        let mut shared = self.shared.lock().unwrap().clone();
        let key = format!("{}\n{}\n{}", state.source, state.title, state.artist);
        let changed = self.track != key;
        if changed {
            self.track = key.clone();
            self.track_started = Instant::now();
            self.art_signature = None;
            self.favorites.clear();
            shared.snapshot.lyrics = LyricsState {
                track_key: key.clone(),
                ..Default::default()
            };
            shared.clock.reset();
        }
        shared.snapshot.favorite = favorite;
        shared.snapshot.favorite_confirming = false;
        let signature = frame.artwork.signature();
        if self
            .art_signature
            .as_ref()
            .is_none_or(|s| cover_difference(s, &signature) > 12.0)
        {
            self.art_signature = Some(signature.clone());
            shared.snapshot.artwork = Some(Arc::new(frame.artwork));
            shared.snapshot.artwork_revision += 1;
            self.quality_priority = 0;
            self.quality_token += 1;
            let token = self.quality_token;
            let generation = self.quality_generation.clone();
            generation.store(token, Ordering::Release);
            let tx = self.quality_tx.clone();
            thread::spawn(move || {
                let _background = cover_cache::Background::enter();
                let wanted = || generation.load(Ordering::Acquire) == token;
                if let Some(art) = kuwo::large_cover(&signature, &wanted) {
                    if wanted() {
                        let _ = tx.send((token, 2, art));
                    }
                }
            });
        }
        shared.snapshot.artwork_trusted = true;
        shared.snapshot.artwork_age = self.track_started.elapsed().as_secs_f64();
        if let Some((position, duration)) = frame.time {
            let utc = windows_ticks();
            let now = self.started.elapsed().as_secs_f64();
            // The bar reports whole seconds. Keep the fractional progress within
            // the displayed second instead of rewinding on each 500 ms poll.
            let position = position as f64;
            let position = if state.playing && shared.clock.playing {
                shared.clock.position(now).clamp(position, position + 1.0)
            } else {
                position
            };
            shared
                .clock
                .update(position, duration as f64, utc, state.playing, 1.0, utc, now);
            shared.snapshot.timing_source = "kuwo-playback-bar".into();
        } else {
            shared.clock.reset();
            shared.snapshot.timing_source = "none".into();
        }
        let duration = frame.time.map_or(0., |(_, end)| end as f64);
        if let Some(lines) = self.local_library.poll(&state, &key, duration, &self.data) {
            shared.snapshot.lyrics.lines = Arc::new(lines);
        }
        shared.snapshot.state = state.clone();
        shared.snapshot.revision += 1;
        let artwork = shared.snapshot.artwork.clone();
        self.observe_history(&state, artwork, changed, &mut shared.snapshot);
        *self.shared.lock().unwrap() = shared;
    }
    pub(crate) fn push_rejected_signature(&mut self, sig: Vec<f32>) {
        if self
            .rejected_signatures
            .iter()
            .any(|existing| cover_difference(existing, &sig) <= 4.0)
        {
            return;
        }
        if self.rejected_signatures.len() >= 16 {
            self.rejected_signatures.remove(0);
        }
        self.rejected_signatures.push(sig);
    }
    pub(crate) fn known_cover(&mut self, state: &MusicState) -> Option<Arc<Artwork>> {
        if state.untitled || state.source.is_empty() {
            return None;
        }
        let folder = self.data.join("cover-cluster");
        let _ = std::fs::create_dir_all(&folder);
        let current = self.cover_track(state);
        if netease::owns(&current.source) && current.netease_id.is_none() {
            return None;
        }
        self.history
            .iter()
            .find(|track| {
                if netease::owns(&current.source) && current.netease_id.is_some() {
                    track.source == current.source
                        && self.netease.target_id(track) == current.netease_id
                } else {
                    track.same_track(&current)
                }
            })
            .cloned()
            .or_else(|| {
                self.netease
                    .queue
                    .iter()
                    .find(|track| Some(track.id) == current.netease_id)
                    .map(|track| CoverTrack {
                        cover_url: Some(track.cover_url.clone()),
                        ..current
                    })
            })
            .and_then(|t| self.albums.known(&folder, &t, 512))
    }
    fn cover_track(&self, state: &MusicState) -> CoverTrack {
        CoverTrack {
            title: state.title.clone(),
            artist: state.artist.clone(),
            source: state.source.clone(),
            netease_id: if netease::owns(&state.source) {
                netease::exact_track(&self.netease.queue, &state.title, &state.artist)
                    .map(|track| track.id)
            } else {
                None
            },
            ..Default::default()
        }
    }
    pub(crate) fn accept_sampled_thumbnail(
        &mut self,
        art: Artwork,
        age: f64,
        expected: Option<&Arc<Artwork>>,
        snapshot: &mut MediaSnapshot,
    ) -> Option<(Arc<Artwork>, Vec<f32>)> {
        let sig = art.signature();
        let is_rejected = self
            .rejected_signatures
            .iter()
            .any(|r| cover_difference(&sig, r) <= 12.0);
        let multi_step = self
            .stepped_at
            .is_some_and(|at| at.elapsed() < Duration::from_secs(3));
        let trusted = if let Some(exp) = expected {
            cover_difference(&sig, &exp.signature()) <= 16.0 || (age >= 4.0 && !is_rejected)
        } else {
            (!is_rejected && !(multi_step && age < 0.6))
                || (!multi_step && age >= 1.5)
                || age >= 4.0
        };
        if !trusted {
            snapshot.artwork_trusted = false;
            return None;
        }
        self.rejected_signatures.clear();
        self.stepped_at = None;
        snapshot.artwork_trusted = true;
        if self
            .art_signature
            .as_ref()
            .is_none_or(|previous| cover_difference(&sig, previous) > 12.0)
        {
            let art = Arc::new(art);
            snapshot.artwork = Some(art.clone());
            snapshot.artwork_revision += 1;
            self.art_signature = Some(sig.clone());
            self.quality_priority = 0;
            self.quality_token += 1;
            self.quality_generation
                .store(self.quality_token, Ordering::Release);
            Some((art, sig))
        } else {
            None
        }
    }
    fn observe_history(
        &mut self,
        state: &MusicState,
        art: Option<Arc<Artwork>>,
        changed: bool,
        snapshot: &mut MediaSnapshot,
    ) {
        if state.untitled || state.source.is_empty() {
            return;
        }
        let folder = self.data.join("cover-cluster");
        let _ = std::fs::create_dir_all(&folder);
        let known = self.known_cover(state);
        let observed = self.cover_track(state);
        if let Some(id) = observed.netease_id {
            let order =
                netease::ordered(&self.netease.queue, self.netease.shuffle.unwrap_or(false));
            if let Some(at) = order.iter().position(|t| t.id == id) {
                let next = order[(at + 1) % order.len()];
                let _ = self.albums.known(
                    &folder,
                    &CoverTrack {
                        cover_url: Some(next.cover_url.clone()),
                        ..Default::default()
                    },
                    512,
                );
            }
        }
        let changed = changed
            && self
                .current
                .as_ref()
                .is_none_or(|track| !track.same_track(&observed));
        if changed {
            if let Some(mut previous) = self.current.take() {
                self.history.retain(|t| !t.same_track(&previous));
                // Older versions used a fixed now.png. Copy that artwork to a
                // recording-specific file before putting it in the history.
                if previous.cover_file.as_deref() == Some("now.png") {
                    previous.cover_file = self
                        .current_cover
                        .as_ref()
                        .and_then(|art| persist_track_cover(&folder, &previous, art));
                }
                self.history.insert(0, previous);
            }
            self.history.retain(|t| !t.same_track(&observed));
            self.current = Some(observed.clone());
            self.current_cover = None;
            self.current_dirty = true;
            self.history_dirty = true;
            if netease::owns(&state.source)
                && self
                    .history
                    .iter()
                    .filter(|t| t.source == state.source)
                    .count()
                    < crate::settings::MAX_CLUSTER_COVERS
            {
                let old_history = self.netease.read_history(80);
                self.netease.guess_order(&old_history);
                for (older, _) in old_history {
                    if self
                        .history
                        .iter()
                        .filter(|t| t.source == state.source)
                        .count()
                        >= 24
                    {
                        break;
                    }
                    let track = CoverTrack {
                        title: older.name,
                        artist: older.artists.join("/"),
                        source: state.source.clone(),
                        cover_url: Some(older.cover_url),
                        cover_file: None,
                        netease_id: Some(older.id),
                    };
                    if self.current.as_ref().is_some_and(|t| t.same_track(&track))
                        || self.history.iter().any(|t| t.same_track(&track))
                    {
                        continue;
                    }
                    self.history.push(track);
                }
            }
            // Include backfilled tracks in the same budget as live observations.
            limit_track_history(&mut self.history);
        } else if let Some(current) = self.current.as_mut() {
            if observed.netease_id.is_some() && current.netease_id != observed.netease_id {
                current.netease_id = observed.netease_id;
                self.current_dirty = true;
            }
        }
        if let (Some(art), Some(current)) = (art, self.current.as_mut()) {
            if self
                .current_cover
                .as_ref()
                .is_none_or(|last| !Arc::ptr_eq(last, &art))
                || current.cover_file.is_none()
                || current.cover_file.as_deref() == Some("now.png")
            {
                // The artwork becomes a persisted reference only after the image is complete.
                if let Some(file) = persist_track_cover(&folder, current, &art) {
                    current.cover_file = Some(file);
                    self.current_cover = Some(art);
                    self.current_dirty = true;
                }
            }
        }
        let pending = self.history_dirty || self.current_dirty;
        if self.history_dirty && save_track_records(&folder.join("history.json"), &self.history) {
            self.history_dirty = false;
        }
        if self.current_dirty
            && self
                .current
                .as_ref()
                .is_some_and(|current| save_track_records(&folder.join("now.json"), current))
        {
            self.current_dirty = false;
        }
        // The previous on-disk records still own their images when either write fails.
        if pending && !self.history_dirty && !self.current_dirty {
            trim_track_covers(&folder);
        }
        self.trail
            .observe(&state.source, &state.title, &state.artist, &self.history);
        let mut candidates = album_history::candidates(&self.history, state, &self.netease);
        for track in &self.local_library.history {
            if track.source == state.source
                && !candidates
                    .iter()
                    .any(|t| t.same_song(&track.title, &track.artist))
            {
                candidates.push(track.clone());
            }
        }
        for track in &self.local_library.queue {
            if self
                .local_library
                .route(&state.title, &state.artist, &track.title, &track.artist)
                .is_some()
                && !candidates
                    .iter()
                    .any(|t| t.same_song(&track.title, &track.artist))
            {
                candidates.push(CoverTrack {
                    title: track.title.clone(),
                    artist: track.artist.clone(),
                    source: state.source.clone(),
                    cover_url: track.cover_url.clone(),
                    cover_file: None,
                    netease_id: None,
                });
            }
        }
        let history = self.albums.select(&folder, candidates);
        let clickable = history
            .iter()
            .map(|t| {
                if netease::owns(&state.source) {
                    observed
                        .netease_id
                        .and_then(|from| {
                            self.netease
                                .target_id(t)
                                .and_then(|to| self.netease.route_to(from, to))
                        })
                        .is_some_and(|(forward, steps)| {
                            steps > 0
                                && steps <= crate::settings::MAX_CLUSTER_COVERS
                                && if forward {
                                    state.can_next
                                } else {
                                    state.can_previous
                                }
                        })
                } else {
                    self.local_library
                        .route(&state.title, &state.artist, &t.title, &t.artist)
                        .is_some_and(|(forward, _)| {
                            if forward {
                                state.can_next
                            } else {
                                state.can_previous
                            }
                        })
                        || state.can_previous
                            && self.wanders.get(&state.source).copied().unwrap_or(0) < 2
                            && self.trail.behind_to(&t.title, &t.artist).is_some()
                }
            })
            .collect();
        snapshot.history = history;
        snapshot.clickable_history = clickable;
        snapshot.remembered = self.current.clone();
        snapshot.remembered_artwork = self.current_cover.clone();
        if known.is_some() {
            snapshot.known_artwork = known
        } else if changed {
            snapshot.known_artwork = None;
        }
    }
    fn command(&mut self, command: MediaCommand, stop: &AtomicBool) -> Result<()> {
        let started = Instant::now();
        if self.session_events.is_none() {
            let shown = self.shared.lock().unwrap().snapshot.state.clone();
            if shown.source == kuwo::SOURCE && !shown.waiting {
                if let MediaCommand::PlayTrack {
                    title,
                    artist,
                    netease_id: None,
                } = &command
                {
                    if let Some(path) = self.trail.behind_to(title, artist) {
                        if matches!(
                            kuwo::backtrack(shown, &path, stop),
                            kuwo::Backtrack::WrongPath
                        ) {
                            self.trail.forget();
                        }
                    }
                } else {
                    kuwo::command(&shown, &command);
                }
                return Ok(());
            }
        }
        let clicked = matches!(command, MediaCommand::PlayTrack { .. });
        let manager = Self::manager()?;
        let (selected, waiting) = self.select(&manager)?;
        let selected_ms = started.elapsed().as_secs_f64() * 1000.0;
        if waiting {
            return Ok(());
        }
        let Some(candidate) = selected else {
            if matches!(command, MediaCommand::Toggle) {
                if let Some(launch) = self.resume.last.clone().filter(|l| l.available()) {
                    self.resume_failed = false;
                    {
                        let mut shared = self.shared.lock().unwrap();
                        shared.snapshot.state.opening = true;
                        shared.snapshot.state.title = "正在打开播放器…".into();
                        shared.snapshot.state.artist.clear();
                    }
                    let mut success = false;
                    if launch.start() {
                        let deadline = Instant::now() + Duration::from_secs(20);
                        while Instant::now() < deadline && !stop.load(Ordering::Acquire) {
                            if music_player(&launch.source) == Some(MusicPlayer::Kuwo) {
                                if let Some(frame) = kuwo::read() {
                                    success = frame.state.playing
                                        || kuwo::command(&frame.state, &MediaCommand::Toggle);
                                    if success {
                                        break;
                                    }
                                }
                            }
                            if let Ok(Some(session)) = find_session(&launch.source) {
                                if let Ok(info) = session.GetPlaybackInfo() {
                                    if info.PlaybackStatus().ok()==Some(GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing){success=true;break}
                                    if info
                                        .Controls()
                                        .and_then(|c| c.IsPlayEnabled())
                                        .unwrap_or(false)
                                    {
                                        success = session
                                            .TryPlayAsync()
                                            .and_then(|a| a.join())
                                            .unwrap_or(false);
                                        if success {
                                            break;
                                        }
                                    }
                                }
                            }
                            thread::sleep(Duration::from_millis(250));
                        }
                    }
                    self.resume_failed = !success;
                    {
                        let mut shared = self.shared.lock().unwrap();
                        shared.snapshot.state.opening = false;
                        shared.snapshot.state.title = "暂无播放内容".into();
                        shared.snapshot.state.artist = if success {
                            String::new()
                        } else {
                            "播放器暂未响应，请重试".into()
                        };
                    }
                }
            }
            return Ok(());
        };
        let displayed = self.shared.lock().unwrap().snapshot.state.source.clone();
        if candidate.priority == 0 && !matches!(command, MediaCommand::Toggle) {
            return Ok(());
        }
        if !displayed.is_empty() && candidate.source != displayed {
            return self.poll();
        }
        match command {
            MediaCommand::ToggleFavorite(expected) => {
                if netease::owns(&candidate.source) {
                    self.netease.refresh();
                }
                self.favorites
                    .toggle(&expected, &candidate, &self.netease.queue)?;
            }
            MediaCommand::Previous => {
                let _ = candidate.session.TrySkipPreviousAsync()?.join();
            }
            MediaCommand::Next => {
                let _ = candidate.session.TrySkipNextAsync()?.join();
            }
            MediaCommand::Toggle => {
                let controls = candidate.session.GetPlaybackInfo()?.Controls()?;
                if candidate.playing && controls.IsPauseEnabled().unwrap_or(false) {
                    let _ = candidate.session.TryPauseAsync()?.join();
                } else if !candidate.playing && controls.IsPlayEnabled().unwrap_or(false) {
                    let _ = candidate.session.TryPlayAsync()?.join();
                } else if controls.IsPlayPauseToggleEnabled().unwrap_or(false) {
                    let _ = candidate.session.TryTogglePlayPauseAsync()?.join();
                }
            }
            MediaCommand::PlayTrack {
                title,
                artist,
                netease_id,
            } => self.step_to(
                &candidate.session,
                &candidate.source,
                &title,
                &artist,
                netease_id,
                stop,
            )?,
        }
        if clicked {
            crate::diagnostics::line(&format!(
                "MEDIA_CLICK selectedMs={selected_ms:.2} playbackMs={:.2}",
                started.elapsed().as_secs_f64() * 1000.0 - selected_ms
            ));
        }
        // The worker publishes once immediately after handling the command.
        Ok(())
    }
    fn step_to(
        &mut self,
        session: &GlobalSystemMediaTransportControlsSession,
        source: &str,
        title: &str,
        artist: &str,
        netease_id: Option<i64>,
        stop: &AtomicBool,
    ) -> Result<()> {
        if !netease::owns(source) {
            if netease_id.is_some() {
                return Ok(());
            }
            let props = session.TryGetMediaPropertiesAsync()?.join()?;
            let (from_title, from_artist) =
                (props.Title()?.to_string(), props.Artist()?.to_string());
            if let Some((forward, path)) =
                self.local_library
                    .route(&from_title, &from_artist, title, artist)
            {
                return self.step_sequence(
                    session,
                    (from_title, from_artist),
                    forward,
                    &path,
                    stop,
                );
            }
            return self.step_other(session, source, title, artist, stop);
        }
        let Some(target_id) = netease_id else {
            return Ok(());
        };
        self.netease.refresh();
        let clicked = CoverTrack {
            title: title.into(),
            artist: artist.into(),
            source: source.into(),
            netease_id: Some(target_id),
            ..Default::default()
        };
        if self.netease.target_id(&clicked) != Some(target_id) {
            return Ok(());
        }
        for pressed in 0..crate::settings::MAX_CLUSTER_COVERS {
            if stop.load(Ordering::Acquire)
                || self.netease.refresh()
                || self.netease.queue.is_empty()
            {
                break;
            }
            let props = session.TryGetMediaPropertiesAsync()?.join()?;
            let Some(current) = netease::exact_track(
                &self.netease.queue,
                &props.Title()?.to_string(),
                &props.Artist()?.to_string(),
            )
            .cloned() else {
                break;
            };
            if current.id == target_id {
                break;
            }
            if pressed == 0 {
                let shown = self.shared.lock().unwrap().snapshot.state.clone();
                if netease::exact_track(&self.netease.queue, &shown.title, &shown.artist)
                    .map(|track| track.id)
                    != Some(current.id)
                {
                    break;
                }
            }
            if let Some(shuffle) = session
                .GetPlaybackInfo()
                .ok()
                .and_then(|info| info.IsShuffleActive().ok())
                .and_then(|value| value.Value().ok())
            {
                self.netease.shuffle = Some(shuffle);
            }
            let Some((forward, _)) =
                self.netease
                    .route_to(current.id, target_id)
                    .filter(|(_, steps)| {
                        *steps > 0 && *steps <= crate::settings::MAX_CLUSTER_COVERS - pressed
                    })
            else {
                break;
            };
            let Some(expected) = self.netease.next_id(current.id, forward) else {
                break;
            };
            let controls = session.GetPlaybackInfo()?.Controls()?;
            if !(if forward {
                controls.IsNextEnabled()?
            } else {
                controls.IsPreviousEnabled()?
            }) {
                break;
            }
            if let Ok(art) = read_thumbnail(&props) {
                self.push_rejected_signature(art.signature());
            }
            if self.netease.refresh() || self.netease.queue.is_empty() {
                break;
            }
            let pressed_at = Instant::now();
            let accepted = if forward {
                session.TrySkipNextAsync()?.join()?
            } else {
                session.TrySkipPreviousAsync()?.join()?
            };
            let accepted_ms = pressed_at.elapsed().as_secs_f64() * 1000.0;
            if !accepted {
                break;
            }
            let deadline = Instant::now() + Duration::from_millis(2500);
            let mut moved = false;
            while Instant::now() < deadline && !stop.load(Ordering::Acquire) {
                thread::sleep(Duration::from_millis(40));
                if self.netease.refresh() || self.netease.queue.is_empty() {
                    return Ok(());
                }
                let props = session.TryGetMediaPropertiesAsync()?.join()?;
                if let Some(seen) = netease::exact_track(
                    &self.netease.queue,
                    &props.Title()?.to_string(),
                    &props.Artist()?.to_string(),
                )
                .cloned()
                {
                    if seen.id != current.id {
                        if seen.id != expected {
                            return Ok(());
                        }
                        if seen.id != target_id {
                            if let Ok(art) = read_thumbnail(&props) {
                                self.push_rejected_signature(art.signature());
                            }
                        }
                        moved = true;
                        break;
                    }
                }
            }
            if pressed >= 1 {
                self.stepped_at = Some(Instant::now());
            }
            crate::diagnostics::line(&format!(
                "MEDIA_STEP number={} acceptedMs={accepted_ms:.2} observedMs={:.2} moved={moved}",
                pressed + 1,
                pressed_at.elapsed().as_secs_f64() * 1000.0
            ));
            if !moved {
                break;
            }
        }
        Ok(())
    }
    fn step_sequence(
        &mut self,
        session: &GlobalSystemMediaTransportControlsSession,
        mut from: (String, String),
        forward: bool,
        path: &[player_library::Track],
        stop: &AtomicBool,
    ) -> Result<()> {
        let same = |track: &player_library::Track, title: &str, artist: &str| {
            let library = player_library::Library {
                queue: vec![track.clone()],
                ..Default::default()
            };
            library.exact(title, artist, 0.0).is_some()
        };
        let mut may_restart = !forward;
        let multi = path.len() > 1;
        for (step_idx, expected) in path.iter().enumerate() {
            loop {
                if stop.load(Ordering::Acquire) {
                    return Ok(());
                }
                let info = session.GetPlaybackInfo()?;
                if info.IsShuffleActive().ok().and_then(|v| v.Value().ok()) != Some(false) {
                    return Ok(());
                }
                let controls = info.Controls()?;
                if !(if forward {
                    controls.IsNextEnabled()?
                } else {
                    controls.IsPreviousEnabled()?
                }) {
                    return Ok(());
                }
                let before = session.TryGetMediaPropertiesAsync()?.join()?;
                let (title, artist) = (before.Title()?.to_string(), before.Artist()?.to_string());
                if (title.as_str(), artist.as_str()) != (from.0.as_str(), from.1.as_str()) {
                    return Ok(());
                }
                if let Ok(art) = read_thumbnail(&before) {
                    self.push_rejected_signature(art.signature());
                }
                let accepted = if forward {
                    session.TrySkipNextAsync()?.join()?
                } else {
                    session.TrySkipPreviousAsync()?.join()?
                };
                if !accepted {
                    return Ok(());
                }
                let deadline = Instant::now() + Duration::from_millis(2500);
                let mut landed = None;
                while Instant::now() < deadline && !stop.load(Ordering::Acquire) {
                    thread::sleep(Duration::from_millis(40));
                    let props = session.TryGetMediaPropertiesAsync()?.join()?;
                    let next = (props.Title()?.to_string(), props.Artist()?.to_string());
                    if next.0 != title || next.1 != artist {
                        if step_idx + 1 < path.len() {
                            if let Ok(art) = read_thumbnail(&props) {
                                self.push_rejected_signature(art.signature());
                            }
                        }
                        landed = Some(next);
                        break;
                    }
                }
                let Some((title, artist)) = landed else {
                    if may_restart {
                        may_restart = false;
                        continue;
                    }
                    return Ok(());
                };
                may_restart = false;
                if multi {
                    self.stepped_at = Some(Instant::now());
                }
                if !same(expected, &title, &artist) {
                    self.local_library.reject_order();
                    return Ok(());
                }
                from = (title, artist);
                break;
            }
        }
        Ok(())
    }
    fn step_other(
        &mut self,
        session: &GlobalSystemMediaTransportControlsSession,
        source: &str,
        title: &str,
        artist: &str,
        stop: &AtomicBool,
    ) -> Result<()> {
        if self.wanders.get(source).copied().unwrap_or(0) >= 2 {
            return Ok(());
        }
        let Some(behind) = self.trail.behind_to(title, artist) else {
            return Ok(());
        };
        let mut may_restart = true;
        let mut reached = 0;
        while reached < behind.len() && !stop.load(Ordering::Acquire) {
            let before = session.TryGetMediaPropertiesAsync()?.join()?;
            let (title, artist) = (before.Title()?.to_string(), before.Artist()?.to_string());
            if let Ok(art) = read_thumbnail(&before) {
                self.push_rejected_signature(art.signature());
            }
            if !session.TrySkipPreviousAsync()?.join()? {
                break;
            }
            let wait = if may_restart { 1200 } else { 2500 };
            let deadline = Instant::now() + Duration::from_millis(wait);
            let mut landed = None;
            while Instant::now() < deadline && !stop.load(Ordering::Acquire) {
                thread::sleep(Duration::from_millis(40));
                let props = session.TryGetMediaPropertiesAsync()?.join()?;
                let (next_title, next_artist) =
                    (props.Title()?.to_string(), props.Artist()?.to_string());
                if next_title != title || next_artist != artist {
                    if reached + 1 < behind.len() {
                        if let Ok(art) = read_thumbnail(&props) {
                            self.push_rejected_signature(art.signature());
                        }
                    }
                    landed = Some((next_title, next_artist));
                    break;
                }
            }
            let Some((next_title, next_artist)) = landed else {
                if may_restart {
                    may_restart = false;
                    continue;
                } else {
                    // KuGou acknowledges Previous even at the beginning of a
                    // refreshed radio queue. The old path cannot be replayed.
                    if music_player(source) == Some(MusicPlayer::Kugou)
                        && !stop.load(Ordering::Acquire)
                    {
                        self.trail.forget();
                    }
                    break;
                }
            };
            may_restart = false;
            let expected = &behind[reached];
            let same = CoverTrack {
                title: expected.title.clone(),
                artist: expected.artist.clone(),
                ..Default::default()
            }
            .same_song(&next_title, display_artist(source, &next_artist));
            if !same {
                if expected.seen {
                    *self.wanders.entry(source.into()).or_default() += 1;
                }
                self.trail.forget();
                break;
            }
            reached += 1;
            if behind.len() > 1 {
                self.stepped_at = Some(Instant::now());
            }
        }
        if reached == behind.len() {
            self.wanders.remove(source);
        }
        Ok(())
    }
}
fn find_session(source: &str) -> Result<Option<GlobalSystemMediaTransportControlsSession>> {
    if !recognized_player(source) {
        return Ok(None);
    }
    let manager = Worker::manager()?;
    let sessions = manager.GetSessions()?;
    for i in 0..sessions.Size()? {
        let session = sessions.GetAt(i)?;
        if session.SourceAppUserModelId()?.to_string() == source {
            return Ok(Some(session));
        }
    }
    Ok(None)
}
fn read_thumbnail(
    media: &GlobalSystemMediaTransportControlsSessionMediaProperties,
) -> Result<Artwork> {
    let stream = media.Thumbnail()?.OpenReadAsync()?.join()?;
    let size = stream.Size()?.min(20 * 1024 * 1024) as u32;
    let reader = DataReader::CreateDataReader(&stream)?;
    reader.LoadAsync(size)?.join()?;
    let mut bytes = vec![0u8; size as usize];
    reader.ReadBytes(&mut bytes)?;
    Artwork::decode(&bytes).ok_or_else(|| {
        windows::core::Error::from_hresult(windows::core::HRESULT(0x80004005u32 as i32))
    })
}
fn cover_difference(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 1.0;
    }
    a.iter().zip(b).map(|(a, b)| (a - b).abs()).sum::<f32>() / a.len() as f32
}
fn windows_ticks() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
        .saturating_div(100) as i64
        + 116_444_736_000_000_000
}
fn track_hash(track: &CoverTrack) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for b in format!(
        "{}\n{}\n{}\n{:?}",
        track.source, track.title, track.artist, track.netease_id
    )
    .bytes()
    {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    h
}
fn persist_track_cover(folder: &Path, track: &CoverTrack, art: &Artwork) -> Option<String> {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    art.width.hash(&mut hasher);
    art.height.hash(&mut hasher);
    art.rgba.hash(&mut hasher);
    let file = format!(
        "rust-{:016x}-{:016x}.png",
        track_hash(track),
        hasher.finish()
    );
    let path = folder.join(&file);
    if path.is_file() {
        return Some(file);
    }
    let temp = path.with_extension("tmp.png");
    if save_cover(&temp, art) && crate::platform::replace_file(&temp, &path).is_ok() {
        return Some(file);
    }
    let _ = std::fs::remove_file(&temp);
    None
}
fn save_track_records(path: &Path, records: &impl serde::Serialize) -> bool {
    let Ok(bytes) = serde_json::to_vec_pretty(records) else {
        return false;
    };
    let temp = path.with_extension("json.tmp");
    let saved =
        std::fs::write(&temp, bytes).is_ok() && crate::platform::replace_file(&temp, path).is_ok();
    if !saved {
        let _ = std::fs::remove_file(&temp);
    }
    saved
}
fn limit_track_history(history: &mut Vec<CoverTrack>) {
    // Records are newest first. Keep the same priority after upgrades and backfill.
    let mut counts = std::collections::HashMap::new();
    history.retain(|track| {
        let count = counts.entry(track.source.to_ascii_lowercase()).or_insert(0);
        *count += 1;
        *count <= 24
    });
    history.truncate(120);
}

fn trim_track_covers(folder: &Path) {
    let (Ok(history), Ok(current)) = (
        std::fs::read(folder.join("history.json")),
        std::fs::read(folder.join("now.json")),
    ) else {
        return;
    };
    let (Ok(history), Ok(current)) = (
        serde_json::from_slice::<Vec<CoverTrack>>(strip_bom(&history)),
        serde_json::from_slice::<CoverTrack>(strip_bom(&current)),
    ) else {
        return;
    };
    let referenced: std::collections::HashSet<_> = history
        .into_iter()
        .chain(std::iter::once(current))
        .filter_map(|track| track.cover_file)
        .map(|name| name.to_ascii_lowercase())
        .collect();
    let Ok(files) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in files.flatten() {
        if !entry.file_type().is_ok_and(|kind| kind.is_file()) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        let Some(body) = name
            .strip_prefix("rust-")
            .and_then(|name| name.strip_suffix(".png"))
        else {
            continue;
        };
        // The original one-hash filenames and the recording + image hash names
        // are reserved for this cache. Leave every other file in the folder alone.
        let hash = |s: &str| s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit());
        let generated = hash(body)
            || body
                .split_once('-')
                .is_some_and(|(a, b)| hash(a) && hash(b));
        if generated && !referenced.contains(&name) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}
fn save_cover(path: &Path, art: &Artwork) -> bool {
    image::save_buffer(
        path,
        &art.rgba,
        art.width,
        art.height,
        image::ColorType::Rgba8,
    )
    .is_ok()
}
fn strip_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn qq_resume_does_not_count_a_pause_as_playback() {
        let mut clock = lyrics::PlaybackClock::default();
        let stamp = 134_000_000_000_000_000;
        let utc = stamp + 300 * 10_000_000;
        let now = timeline_now("QQMusic.exe", stamp, utc);
        clock.update(9.0, 246.28, stamp, true, 1.0, now, 0.0);
        assert_eq!(clock.position(0.5), 9.5);
        let fresh = utc + 10_000_000;
        let now = timeline_now("QQMusic.exe", fresh, fresh + 1_500_000);
        clock.update(10.0, 246.28, fresh, true, 1.0, now, 1.15);
        assert!((clock.position(1.15) - 10.15).abs() < 0.001);
        assert_eq!(timeline_now("Spotify.exe", stamp, utc), utc);
    }
    #[test]
    fn idle_apple_does_not_outrank_real_songs_or_hide_a_song_with_the_same_title() {
        use MusicPlayer::{AppleMusic, QqMusic, Tidal};
        assert!(idle_screen(AppleMusic, false, "未在播放", "", ""));
        assert!(idle_screen(AppleMusic, false, "Not Playing", "", ""));
        assert!(!idle_screen(AppleMusic, true, "未在播放", "", ""));
        assert!(!idle_screen(AppleMusic, false, "未在播放", "artist", ""));
        assert!(!idle_screen(AppleMusic, false, "Not Playing", "", "album"));
        assert!(!idle_screen(AppleMusic, false, "real song", "", ""));
        assert!(idle_screen(Tidal, false, "TIDAL", "", ""));
        assert!(!idle_screen(Tidal, false, "TIDAL", "artist", ""));
        assert!(!idle_screen(QqMusic, false, "TIDAL", "", ""));
        let apple = "AppleMusic.exe";
        let candidates = [(apple.into(), false, 0), ("QQMusic.exe".into(), false, 2)];
        assert_eq!(
            select_source(&candidates, Some(apple), Some(apple)),
            Some(1)
        );
        assert_eq!(select_source(&candidates[..1], Some(apple), None), None);
    }
    #[test]
    fn paused_previous_music_is_not_replaced_by_other_playing() {
        let c: Vec<_> = [
            ("cloudmusic.exe", false),
            ("qqmusic.exe", true),
            ("chrome.exe", true),
        ]
        .into_iter()
        .map(|(source, playing)| (source.into(), playing, session_priority(source, true)))
        .collect();
        assert_eq!(
            select_source(&c, Some("qqmusic.exe"), Some("cloudmusic.exe")),
            Some(0)
        );
    }
    #[test]
    fn video_alone_is_not_music() {
        assert_eq!(
            select_source(&[("video".into(), true, 0)], Some("video"), None),
            None
        );
    }
    #[test]
    fn verified_player_ids_and_absolute_executable_paths_are_allowed() {
        for source in [
            "cloudmusic.exe",
            r"D:\CloudMusic\cloudmusic.exe",
            "kugou",
            "KuGou.exe",
            r"D:\KGMusic\KuGou.exe",
            "QQMusic.exe",
            r"D:\QQMusic\QQMusic2261.16.53.00\QQMusic.exe",
            "KwMusic.exe",
            "Spotify.exe",
            "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify",
            "AppleMusic.exe",
            "AppleInc.AppleMusicWin_nzyj5cx40ttqa!App",
            "Amazon Music.exe",
            "Amazon.Music",
            "TIDAL.exe",
            "com.squirrel.TIDAL.TIDAL",
        ] {
            assert!(recognized_player(source), "{source}");
            assert!(recognized_player(&source.to_ascii_uppercase()), "{source}");
            assert_eq!(session_priority(source, false), 2);
        }
    }
    #[test]
    fn unknown_and_similar_sources_cannot_claim_music_priority() {
        for source in [
            "",
            "chrome.exe",
            "msedge.exe",
            "firefox.exe",
            "QQ.exe",
            "vlc.exe",
            "video",
            "fake-qqmusic.exe",
            "qqmusic.exe.helper",
            "not-kugou",
            "my.applemusic",
            "kwmusic",
            "kuwo",
            "kuwomusic",
            "SpotifyAB.SpotifyMusic_other!Spotify",
            "AppleInc.AppleMusicWin_nzyj5cx40ttqa!Helper",
            "AppleMusicHelper.exe",
            "AppleInc.AppleMusicWin_nzyj5cx40ttqa",
            "relative\\cloudmusic.exe",
            r"C:\Other\kugou",
            r"C:\Other\Amazon.Music",
        ] {
            assert!(!recognized_player(source), "{source}");
            assert_eq!(session_priority(source, true), 0, "{source}");
            assert_eq!(session_priority(source, false), 0, "{source}");
        }
        let candidates = vec![(
            "chrome.exe".into(),
            true,
            session_priority("chrome.exe", true),
        )];
        assert_eq!(select_source(&candidates, Some("chrome.exe"), None), None);
    }
    #[test]
    fn legacy_cache_rejects_other_sources_before_publishing_or_loading_artwork() {
        let folder = std::env::temp_dir().join(format!(
            "interestingmouse-media-filter-{}",
            std::process::id()
        ));
        let covers = folder.join("cover-cluster");
        std::fs::create_dir_all(&covers).unwrap();
        let allowed = CoverTrack {
            source: "QQMusic.exe".into(),
            cover_file: Some("now.png".into()),
            ..Default::default()
        };
        let rejected = CoverTrack {
            source: "chrome.exe".into(),
            ..Default::default()
        };
        std::fs::write(
            covers.join("history.json"),
            serde_json::to_vec(&[rejected.clone(), allowed.clone()]).unwrap(),
        )
        .unwrap();
        std::fs::write(
            covers.join("now.json"),
            serde_json::to_vec(&rejected).unwrap(),
        )
        .unwrap();
        let art = Artwork {
            width: 1,
            height: 1,
            rgba: vec![255; 4],
        };
        assert!(save_cover(&covers.join("now.png"), &art));
        let shared = Arc::new(Mutex::new(Shared {
            snapshot: Default::default(),
            clock: Default::default(),
        }));
        let worker = Worker::new(&folder, shared.clone(), Instant::now());
        assert_eq!(worker.history.len(), 1);
        assert_eq!(worker.history[0].source, allowed.source);
        assert!(worker.current.is_none());
        assert!(worker.current_cover.is_none());
        let shared = shared.lock().unwrap();
        assert!(shared.snapshot.remembered.is_none());
        assert!(shared.snapshot.remembered_artwork.is_none());
        assert!(shared
            .snapshot
            .history
            .iter()
            .all(|t| t.source == allowed.source));
        drop(shared);
        std::fs::write(
            covers.join("now.json"),
            serde_json::to_vec(&allowed).unwrap(),
        )
        .unwrap();
        let worker = Worker::new(
            &folder,
            Arc::new(Mutex::new(Shared {
                snapshot: Default::default(),
                clock: Default::default(),
            })),
            Instant::now(),
        );
        assert_eq!(worker.current.unwrap().source, allowed.source);
        assert!(worker.current_cover.is_some());
        std::fs::remove_dir_all(folder).unwrap();
    }
    #[test]
    fn upgraded_and_backfilled_histories_share_the_same_total_budget() {
        let mut records = Vec::new();
        for source in [
            "Spotify.exe",
            "QQMusic.exe",
            "Kugou.exe",
            "Tidal.exe",
            "kwmusic.exe",
        ] {
            for i in 0..25 {
                records.push(CoverTrack {
                    source: if i == 24 {
                        source.to_ascii_uppercase()
                    } else {
                        source.into()
                    },
                    title: i.to_string(),
                    ..Default::default()
                });
            }
        }
        records.push(CoverTrack {
            source: "cloudmusic.exe".into(),
            ..Default::default()
        });
        limit_track_history(&mut records);
        assert_eq!(records.len(), 120);
        assert!(records
            .iter()
            .all(|r| r.title != "24" && !r.title.is_empty()));
        assert_eq!(records.last().unwrap().title, "23");
    }

    #[test]
    fn current_cover_restarts_with_its_recording_and_history_files_are_bounded() {
        let folder = std::env::temp_dir().join(format!("im-history-{}", windows_ticks()));
        let create = || {
            Worker::new(
                &folder,
                Arc::new(Mutex::new(Shared {
                    snapshot: MediaSnapshot::default(),
                    clock: Default::default(),
                })),
                Instant::now(),
            )
        };
        let mut worker = create();
        let mut snapshot = MediaSnapshot::default();
        let state = |n| MusicState {
            source: "spotify.exe".into(),
            title: format!("Song {n}"),
            artist: "Example".into(),
            untitled: false,
            ..Default::default()
        };
        let art = |n: u8| {
            Arc::new(Artwork {
                width: 2,
                height: 2,
                rgba: [n, 2, 1, 255].repeat(4),
            })
        };
        worker.observe_history(&state(1), Some(art(177)), true, &mut snapshot);
        let covers = folder.join("cover-cluster");
        // Legacy now.png from the audited failure must not be loaded for a song with no reference.
        assert!(save_cover(&covers.join("now.png"), &art(177)));
        std::fs::write(covers.join("user.png"), b"unmanaged").unwrap();
        std::fs::write(covers.join("rust-my-photo.png"), b"unmanaged").unwrap();
        worker.observe_history(&state(2), None, true, &mut snapshot);
        drop(worker);
        let mut worker = create();
        assert_eq!(worker.current.as_ref().unwrap().title, "Song 2");
        assert!(worker.current_cover.is_none());
        assert!(worker.current.as_ref().unwrap().cover_file.is_none());
        assert_eq!(worker.history[0].title, "Song 1");
        assert_eq!(
            worker
                .albums
                .known(&covers, &worker.history[0], 256)
                .unwrap()
                .rgba[0],
            177
        );
        for i in 3..=39 {
            worker.observe_history(&state(i), Some(art(i)), true, &mut snapshot);
        }
        let files = std::fs::read_dir(&covers)
            .unwrap()
            .flatten()
            .filter(|entry| {
                entry.file_name().to_string_lossy().starts_with("rust-")
                    && entry.file_name() != "rust-my-photo.png"
            })
            .count();
        assert_eq!(worker.history.len(), 24);
        assert_eq!(files, 25);
        assert!(covers.join("user.png").is_file());
        assert!(covers.join("rust-my-photo.png").is_file());
        drop(worker);
        let worker = create();
        assert_eq!(worker.current.as_ref().unwrap().title, "Song 39");
        assert_eq!(worker.current_cover.as_ref().unwrap().rgba[0], 39);
        std::fs::remove_dir_all(folder).unwrap();
    }
}

#[cfg(test)]
mod live_probe {
    use super::*;
    #[test]
    #[ignore = "set INTERESTINGMOUSE_TEST_PLAYER to a live SMTC source; normal widget data requests, no playback commands"]
    fn live_matching_widget_source() {
        let source = std::env::var("INTERESTINGMOUSE_TEST_PLAYER").expect("set a player source");
        assert!(recognized_player(&source));
        let _ = unsafe {
            windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            )
        };
        let session = find_session(&source).unwrap().expect("missing session");
        let dir = std::env::temp_dir().join(format!("widget-probe-{}", windows_ticks()));
        let mut resume = resume::PlayerResume::new(&dir);
        resume.remember(&source);
        let restored = resume::PlayerResume::new(&dir);
        assert!(restored.available() && restored.last.is_some_and(|r| r.source == source));
        let media = MediaService::start(&dir);
        let mut samples = 0;
        let mut max_delta = 0.0_f64;
        let mut positions = vec![];
        let mut active_rows = std::collections::BTreeSet::new();
        for _ in 0..24 {
            thread::sleep(Duration::from_millis(250));
            let snapshot = media.snapshot();
            if snapshot.state.source != source || snapshot.timing_source == "none" {
                continue;
            }
            positions.push(snapshot.lyrics.position_seconds);
            if snapshot.timing_source == "SMTC" {
                let t = session.GetTimelineProperties().unwrap();
                let seconds =
                    (t.Position().unwrap().Duration - t.StartTime().unwrap().Duration) as f64 / 1e7;
                max_delta = max_delta.max((seconds - snapshot.lyrics.position_seconds).abs());
            }
            samples += 1;
            let index =
                lyrics::current_line(&snapshot.lyrics.lines, snapshot.lyrics.position_seconds);
            if index >= 0 {
                active_rows.insert(index);
            }
        }
        let result = media.snapshot();
        let properties = session
            .TryGetMediaPropertiesAsync()
            .unwrap()
            .join()
            .unwrap();
        let player = music_player(&source).unwrap();
        if let (Some(start), Some(end)) = (positions.first(), positions.last()) {
            println!("position={start:.2}..{end:.2}");
        }
        println!(
            "{player:?} match={} playing={} cover={:?} controls={}/{}/{} favorite={} timing={} samples={samples} max_raw_gap={max_delta:.3} lyrics={} active_rows={} history={} reachable={}",
            result.state.source == source,
            result.state.playing,
            result.artwork.as_ref().map(|a| (a.width, a.height)),
            result.state.can_previous, result.state.can_toggle, result.state.can_next,
            result.favorite.is_some(), result.timing_source, result.lyrics.lines.len(), active_rows.len(),
            result.history.len(), result.clickable_history.iter().filter(|&&v| v).count()
        );
        assert!(
            result.state.source == source
                && result.state.title == properties.Title().unwrap().to_string()
        );
        assert!(!result.state.nothing && result.state.can_toggle);
        if matches!(player, MusicPlayer::QqMusic | MusicPlayer::Kugou) {
            assert!(samples > 0 && !result.lyrics.lines.is_empty());
        }
        if player == MusicPlayer::QqMusic {
            assert!(
                max_delta < 3.0,
                "QQ position drifted from the published clock"
            );
        }
    }

    #[test]
    #[ignore = "read-only timing of live SMTC requests; no playback commands"]
    fn live_session_latency_timing() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            );
        }
        let mut samples = vec![];
        for _ in 0..4 {
            let start = Instant::now();
            let manager = Worker::manager().unwrap();
            let manager_ms = start.elapsed().as_secs_f64() * 1000.0;
            let sessions = manager.GetSessions().unwrap();
            let mut reads = vec![];
            for index in 0..sessions.Size().unwrap() {
                let session = sessions.GetAt(index).unwrap();
                let source = session.SourceAppUserModelId().unwrap().to_string();
                if !recognized_player(&source) {
                    continue;
                }
                let start = Instant::now();
                let props = session
                    .TryGetMediaPropertiesAsync()
                    .unwrap()
                    .join()
                    .unwrap();
                let properties_ms = start.elapsed().as_secs_f64() * 1000.0;
                let start = Instant::now();
                let artwork = read_thumbnail(&props).ok();
                reads.push(serde_json::json!({"source":source,"propertiesMs":properties_ms,"thumbnailMs":start.elapsed().as_secs_f64()*1000.0,"artwork":artwork.map(|a|(a.width,a.height))}));
            }
            samples.push(serde_json::json!({"managerMs":manager_ms,"sessions":reads}));
        }
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/probes/media-latency");
        std::fs::create_dir_all(&folder).unwrap();
        let report = serde_json::to_string_pretty(&samples).unwrap();
        std::fs::write(folder.join("read-only.json"), &report).unwrap();
        println!("{report}");
        unsafe {
            windows::Win32::System::Com::CoUninitialize();
        }
    }
    /// Read-only integration probe. It never sends playback, window or cursor commands.
    #[test]
    #[ignore]
    fn read_only_media_audio_and_widget_probe() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/probes/media-readonly");
        let _ = std::fs::create_dir_all(&folder);
        let live = std::env::var_os("LOCALAPPDATA")
            .map(std::path::PathBuf::from)
            .unwrap()
            .join("InterestingMouse");
        if live.join("last-music-player.json").is_file() {
            let _ = std::fs::copy(
                live.join("last-music-player.json"),
                folder.join("last-music-player.json"),
            );
        }
        let media = MediaService::start(&folder);
        let audio = crate::audio::AudioService::start();
        audio.listen(true);
        thread::sleep(Duration::from_secs(3));
        let snapshot = media.snapshot();
        let sound = audio.snapshot();
        let report = serde_json::json!({"title":snapshot.state.title,"artist":snapshot.state.artist,"source":snapshot.state.source,"playing":snapshot.state.playing,"waiting":snapshot.state.waiting,"error":snapshot.state.error,"artwork":snapshot.artwork.as_ref().map(|a|(a.width,a.height)),"lyricsLines":snapshot.lyrics.lines.len(),"lyricsPosition":snapshot.lyrics.position_seconds,"timingSource":snapshot.timing_source,"history":snapshot.history.len(),"audioState":format!("{:?}",sound.state),"audioDevice":sound.device.as_ref(),"audioFrames":sound.frames,"audioAudible":sound.audible,"audioRms":sound.rms});
        let text = serde_json::to_string_pretty(&report).unwrap();
        println!("{text}");
        std::fs::write(folder.join("report.json"), text).unwrap();
        let settings = serde_json::json!({"desktopMusicWidget":{"enabled":true,"size":320},"desktopCoverCluster":{"enabled":true,"bigSize":320}});
        let mut widgets = Widgets::new(&folder, &settings);
        widgets.set_hover(WidgetKind::MusicPlayer, Some((80.0, 200.0)));
        let mut frames = widgets.tick(&snapshot, &sound, 0.05);
        let cluster = frames
            .iter()
            .find(|f| f.kind == WidgetKind::CoverCluster)
            .unwrap();
        let origin = (widgets.cluster.x - cluster.x, widgets.cluster.y - cluster.y);
        widgets.set_hover(
            WidgetKind::CoverCluster,
            Some(((origin.0 + 160) as f32, (origin.1 + 120) as f32)),
        );
        for _ in 0..4 {
            frames = widgets.tick(&snapshot, &sound, 0.05);
        }
        if let Some(favorite) = &snapshot.favorite {
            assert_eq!(
                widgets.hit_test(
                    WidgetKind::CoverCluster,
                    (origin.0 + 250) as f32,
                    (origin.1 + 284) as f32
                ),
                WidgetAction::ToggleFavorite(favorite.clone())
            );
            println!("Cover cluster heart available: {:?}", favorite.state);
        }
        for frame in frames {
            let mut c = crate::platform::Canvas::new(frame.width, frame.height).unwrap();
            c.pixels.copy_from_slice(&frame.pixels);
            c.save_png(&folder.join(format!("{:?}.png", frame.kind)))
                .unwrap();
        }
        assert!(
            snapshot.state.error.is_none(),
            "SMTC: {:?}",
            snapshot.state.error
        );
        assert_eq!(sound.state, crate::audio::LoopbackState::Live);
    }
}
