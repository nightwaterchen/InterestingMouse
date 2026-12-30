//! Player-owned metadata and lyrics. Cached songs never imply a playback order.
use super::{lyrics::TimedLyric, netease::split_artists, CoverTrack, MusicPlayer, MusicState};
use std::{
    collections::BTreeSet,
    path::Path,
    sync::mpsc,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub id: String,
    pub qq_mid: Option<String>,
    pub title: String,
    pub artist: String,
    pub cover_url: Option<String>,
    pub duration_seconds: f64,
}

#[derive(Default)]
pub struct Library {
    pub queue: Vec<Track>,
    pub history: Vec<Track>,
    pub catalog: Vec<Track>,
}

pub(super) fn artists(value: &str) -> BTreeSet<String> {
    split_artists(value)
        .into_iter()
        .map(|a| a.to_lowercase())
        .collect()
}

/// Only the three known album CDN routes may populate downloaded history artwork.
pub fn cover_at(url: &str, side: u32) -> Option<String> {
    if let Some(url) = super::netease::cover_at(url, side) {
        return Some(url);
    }
    let uri = url.strip_prefix("https://")?;
    let (host, path) = uri.split_once('/')?;
    let side = side.clamp(64, 1600);
    if host.eq_ignore_ascii_case("y.gtimg.cn") {
        let name = path.strip_prefix("music/photo_new/")?;
        let (size, rest) = name.strip_prefix("T002R")?.split_once("M000")?;
        let (width, height) = size.split_once('x')?;
        if width.is_empty()
            || height.is_empty()
            || !width
                .bytes()
                .chain(height.bytes())
                .all(|b| b.is_ascii_digit())
        {
            return None;
        }
        let id = rest.strip_suffix(".jpg")?;
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return None;
        }
        // QQ serves discrete sizes. The cluster's 256 and 512 requests return 404.
        let side = match side {
            ..=150 => 150,
            ..=300 => 300,
            ..=512 => 500,
            _ => 800,
        };
        return Some(format!(
            "https://y.gtimg.cn/music/photo_new/T002R{side}x{side}M000{id}.jpg"
        ));
    }
    if host.eq_ignore_ascii_case("imge.kugou.com") {
        let parts: Vec<_> = path.split('/').collect();
        if parts.len() != 4
            || parts[0] != "stdmusic"
            || parts[1].is_empty()
            || !parts[1].bytes().all(|b| b.is_ascii_digit())
            || parts[2].len() != 8
            || !parts[2].bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        let id = parts[3].strip_suffix(".jpg")?;
        if id.len() < 14 || !id.bytes().all(|b| b.is_ascii_digit()) || !id.starts_with(parts[2]) {
            return None;
        }
        return Some(format!(
            "https://imge.kugou.com/stdmusic/{side}/{}/{}.jpg",
            parts[2], id
        ));
    }
    None
}

impl Library {
    /// Reject different performers/versions and ambiguous identities instead of guessing a lyric.
    pub fn exact(&self, title: &str, artist: &str, duration: f64) -> Option<&Track> {
        if title.trim().is_empty() || artist.trim().is_empty() {
            return None;
        }
        let wanted = artists(artist);
        let mut found: Option<&Track> = None;
        for track in self.queue.iter().chain(&self.catalog).chain(&self.history) {
            if track.id.is_empty()
                || !track.title.trim().eq_ignore_ascii_case(title.trim())
                || artists(&track.artist) != wanted
                || (duration.is_finite()
                    && duration > 0.0
                    && track.duration_seconds > 0.0
                    && (duration - track.duration_seconds).abs() > 3.0)
            {
                continue;
            }
            // A cache filename without a duration must not bypass a duration known from history.
            if duration.is_finite()
                && duration > 0.0
                && self.history.iter().chain(&self.queue).any(|known| {
                    known.id == track.id
                        && known.duration_seconds > 0.0
                        && (duration - known.duration_seconds).abs() > 3.0
                })
            {
                continue;
            }
            if found.is_some_and(|previous| previous.id != track.id) {
                return None;
            }
            found = Some(track);
        }
        found
    }
}

struct Loaded {
    key: String,
    queue: Vec<Track>,
    history: Vec<CoverTrack>,
    lines: Vec<TimedLyric>,
    matched_duration: Option<f64>,
    missing_qq: Option<Track>,
}

pub struct Service {
    tx: mpsc::Sender<Loaded>,
    rx: mpsc::Receiver<Loaded>,
    pending: bool,
    key: String,
    next: Instant,
    pub history: Vec<CoverTrack>,
    pub queue: Vec<Track>,
    pub sequential: bool,
    rejected_queue: Vec<Track>,
    pub(super) published_duration: Option<f64>,
    qq_fallback: Option<mpsc::Receiver<(f64, Vec<TimedLyric>)>>,
}

impl Default for Service {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            tx,
            rx,
            pending: false,
            key: String::new(),
            next: Instant::now(),
            history: vec![],
            queue: vec![],
            sequential: false,
            rejected_queue: vec![],
            published_duration: None,
            qq_fallback: None,
        }
    }
}

impl Service {
    pub fn poll(
        &mut self,
        state: &MusicState,
        key: &str,
        duration: f64,
        data: &Path,
    ) -> Option<Vec<TimedLyric>> {
        if self.key != key {
            self.key = key.into();
            self.history.clear();
            self.queue.clear();
            self.published_duration = None;
            self.qq_fallback = None;
            self.next = Instant::now();
        }
        let mut result = None;
        let conflicts = |known: Option<f64>| {
            duration.is_finite()
                && duration > 0.0
                && known.is_some_and(|known| known > 0.0 && (known - duration).abs() > 3.0)
        };
        if conflicts(self.published_duration) {
            self.published_duration = None;
            result = Some(vec![]);
            self.next = Instant::now();
        }
        if let Some(Ok((seconds, lines))) = self.qq_fallback.as_ref().map(|rx| rx.try_recv()) {
            if !conflicts(Some(seconds)) && self.published_duration.is_none() && !lines.is_empty() {
                self.published_duration = Some(seconds);
                result = Some(lines);
            }
        }
        while let Ok(loaded) = self.rx.try_recv() {
            self.pending = false;
            if loaded.key == key {
                self.history = loaded.history;
                self.queue = loaded.queue;
                // A temporarily missing/locked cache must not erase lyrics already loaded for this song.
                if conflicts(loaded.matched_duration) {
                    self.published_duration = None;
                    result = Some(vec![]);
                    self.next = Instant::now();
                } else if !loaded.lines.is_empty() {
                    self.published_duration = loaded.matched_duration;
                    result = Some(loaded.lines);
                } else if let Some(track) = loaded.missing_qq {
                    // Once per song. A change of source/song drops this receiver, never the
                    // local library worker. The queue and playback buttons stay available.
                    if self.qq_fallback.is_none() {
                        let (tx, rx) = mpsc::channel();
                        self.qq_fallback = Some(rx);
                        let data = data.to_owned();
                        std::thread::spawn(move || {
                            let lines = super::qqmusic::web_lyrics(&track, &data);
                            let _ = tx.send((track.duration_seconds, lines));
                        });
                    }
                }
            }
        }
        if state.untitled || self.pending || Instant::now() < self.next {
            return result;
        }
        let player = super::music_player(&state.source);
        let lrc = match player {
            Some(MusicPlayer::QqMusic | MusicPlayer::Kugou) => None,
            Some(
                p @ (MusicPlayer::Kuwo
                | MusicPlayer::Spotify
                | MusicPlayer::AppleMusic
                | MusicPlayer::Tidal),
            ) if duration > 0.0 => Some((p, data.to_owned())),
            _ => return result,
        };
        self.pending = true;
        self.next = Instant::now() + Duration::from_secs(15);
        let (tx, key, state) = (self.tx.clone(), key.to_owned(), state.clone());
        std::thread::spawn(move || {
            let _background = super::cover_cache::Background::enter();
            if let Some((player, dir)) = lrc {
                let lines =
                    super::local_lrc::read(player, &dir, &state.title, &state.artist, duration)
                        .unwrap_or_default();
                let _ = tx.send(Loaded {
                    key,
                    queue: vec![],
                    history: vec![],
                    lines,
                    matched_duration: Some(duration),
                    missing_qq: None,
                });
                return;
            }
            let library = match player {
                Some(MusicPlayer::QqMusic) => super::qqmusic::read_library(),
                Some(MusicPlayer::Kugou) => super::kugou::read_library(),
                _ => Library::default(),
            };
            let matched = library.exact(&state.title, &state.artist, duration);
            let matched_duration = matched.map(|t| {
                if t.duration_seconds > 0.0 {
                    t.duration_seconds
                } else {
                    duration
                }
            });
            let lines = matched
                .map(|track| match player {
                    Some(MusicPlayer::QqMusic) => super::qqmusic::local_lyrics(track),
                    Some(MusicPlayer::Kugou) => super::kugou::lyrics(track, duration),
                    _ => vec![],
                })
                .unwrap_or_default();
            let missing_qq = matched
                .filter(|t| lines.is_empty() && t.qq_mid.is_some() && t.duration_seconds > 0.0)
                .cloned();
            let history = library
                .history
                .into_iter()
                .filter(|t| {
                    !t.title.trim().is_empty()
                        && !(t.title.eq_ignore_ascii_case(&state.title)
                            && artists(&t.artist) == artists(&state.artist))
                })
                .take(80)
                .map(|t| CoverTrack {
                    title: t.title,
                    artist: t.artist,
                    source: state.source.clone(),
                    cover_url: t.cover_url,
                    cover_file: None,
                    netease_id: None,
                })
                .collect();
            let _ = tx.send(Loaded {
                key,
                queue: library.queue,
                history,
                lines,
                matched_duration,
                missing_qq,
            });
        });
        result
    }

    pub fn route(
        &self,
        from_title: &str,
        from_artist: &str,
        title: &str,
        artist: &str,
    ) -> Option<(bool, Vec<Track>)> {
        if !self.sequential || self.queue == self.rejected_queue {
            return None;
        }
        sequence_route(&self.queue, from_title, from_artist, title, artist)
    }

    pub fn reject_order(&mut self) {
        self.rejected_queue = self.queue.clone();
    }
}

/// Walk only within the verified linear list; repeat/wrap and random order are not inferred.
fn sequence_route(
    queue: &[Track],
    from_title: &str,
    from_artist: &str,
    title: &str,
    artist: &str,
) -> Option<(bool, Vec<Track>)> {
    let locate = |title: &str, artist: &str| {
        if title.trim().is_empty() || artist.trim().is_empty() {
            return None;
        }
        let mut matches = queue.iter().enumerate().filter(|(_, t)| {
            t.title.trim().eq_ignore_ascii_case(title.trim())
                && artists(&t.artist) == artists(artist)
        });
        let (at, _) = matches.next()?;
        matches.next().is_none().then_some(at)
    };
    let from = locate(from_title, from_artist)?;
    let to = locate(title, artist)?;
    if from == to || from.abs_diff(to) > crate::settings::MAX_CLUSTER_COVERS {
        return None;
    }
    Some(if to > from {
        (true, queue[from + 1..=to].to_vec())
    } else {
        (false, queue[to..from].iter().rev().cloned().collect())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sequence_routes_require_unique_tracks_and_never_wrap() {
        let queue: Vec<_> = (0..30)
            .map(|n| Track {
                id: n.to_string(),
                title: format!("Song {n}"),
                artist: "A".into(),
                ..Default::default()
            })
            .collect();
        let (forward, path) = sequence_route(&queue, "Song 3", "A", "Song 5", "A").unwrap();
        assert!(forward);
        assert_eq!(
            path.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            ["4", "5"]
        );
        let (forward, path) = sequence_route(&queue, "Song 3", "A", "Song 1", "A").unwrap();
        assert!(!forward);
        assert_eq!(
            path.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            ["2", "1"]
        );
        assert!(sequence_route(&queue, "Song 0", "A", "Song 29", "A").is_none());
        assert!(sequence_route(&queue, "Song 3", "B", "Song 5", "A").is_none());
        let mut service = Service::default();
        service.queue = queue;
        assert!(service.route("Song 3", "A", "Song 5", "A").is_none());
        service.sequential = true;
        assert!(service.route("Song 3", "A", "Song 5", "A").is_some());
        service.reject_order();
        assert!(service.route("Song 3", "A", "Song 5", "A").is_none());
        service.queue.push(service.queue[3].clone());
        assert!(service.route("Song 3", "A", "Song 5", "A").is_none());
    }
    #[test]
    fn known_duration_overrides_an_undated_cache_entry() {
        let track = Track {
            id: "one".into(),
            title: "Song".into(),
            artist: "A".into(),
            ..Default::default()
        };
        let library = Library {
            catalog: vec![track.clone()],
            history: vec![Track {
                duration_seconds: 100.0,
                ..track
            }],
            ..Default::default()
        };
        assert!(library.exact("Song", "A", 200.0).is_none());
        assert!(library.exact("Song", "A", 100.0).is_some());
    }
    #[test]
    fn cover_routes_are_player_owned_and_bounded() {
        let qq = "https://y.gtimg.cn/music/photo_new/T002R800x800M000abc123.jpg";
        for (side, supplied) in [(256, 300), (512, 500), (800, 800)] {
            assert_eq!(
                cover_at(qq, side).unwrap(),
                format!(
                    "https://y.gtimg.cn/music/photo_new/T002R{supplied}x{supplied}M000abc123.jpg"
                )
            );
        }
        assert_eq!(
            cover_at(
                "https://y.gtimg.cn/music/photo_new/T002R300x300M000abc123.jpg",
                800
            )
            .unwrap(),
            "https://y.gtimg.cn/music/photo_new/T002R800x800M000abc123.jpg"
        );
        assert!(cover_at(
            "https://imge.kugou.com/stdmusic/120/20241018/20241018123456789.jpg",
            800
        )
        .unwrap()
        .contains("/800/"));
        for url in [
            "https://y.gtimg.cn.evil/music/photo_new/T002R300x300M000abc.jpg",
            "https://y.gtimg.cn/music/photo_new/T002R300x300M000../bad.jpg",
            "https://imge.kugou.com/stdmusic/120/../20241018123456789.jpg",
        ] {
            assert!(cover_at(url, 800).is_none());
        }
    }
    #[test]
    fn exact_identity_rejects_artist_versions_and_ambiguity() {
        let track = Track {
            id: "one".into(),
            title: "Song".into(),
            artist: "A/B".into(),
            duration_seconds: 200.0,
            ..Default::default()
        };
        let mut library = Library {
            catalog: vec![track.clone()],
            ..Default::default()
        };
        assert!(library.exact("song", "b & a", 201.0).is_some());
        assert!(library.exact("Song", "A", 200.0).is_none());
        assert!(library.exact("Song", "A/B", 210.0).is_none());
        assert!(library.exact("Song (Live)", "A/B", 200.0).is_none());
        assert!(library.exact("Song", "", 200.0).is_none());
        library.history.push(track.clone());
        assert!(library.exact("Song", "A/B", 200.0).is_some());
        library.catalog.push(Track {
            id: "other".into(),
            ..track
        });
        assert!(library.exact("Song", "A/B", 200.0).is_none());
    }
    #[test]
    fn old_song_results_cannot_publish_after_source_change() {
        let mut service = Service::default();
        service.pending = true;
        service
            .tx
            .send(Loaded {
                key: "old".into(),
                missing_qq: None,
                queue: vec![],
                matched_duration: None,
                history: vec![CoverTrack::default()],
                lines: vec![TimedLyric {
                    seconds: 0.0,
                    text: "stale".into(),
                }],
            })
            .unwrap();
        assert!(service
            .poll(&MusicState::default(), "new", 0.0, Path::new("."))
            .is_none());
        assert!(service.history.is_empty());
        assert!(!service.pending);
    }
    #[test]
    fn qq_reply_must_still_belong_to_the_same_song_and_duration() {
        for (key, duration, expected) in [
            ("new", 180.0, false),
            ("old", 200.0, false),
            ("old", 180.0, true),
        ] {
            let mut service = Service::default();
            service.key = "old".into();
            let (tx, rx) = mpsc::channel();
            service.qq_fallback = Some(rx);
            tx.send((
                180.0,
                vec![TimedLyric {
                    seconds: 1.0,
                    text: "one".into(),
                }],
            ))
            .unwrap();
            let result = service.poll(&MusicState::default(), key, duration, Path::new("."));
            assert_eq!(result.is_some(), expected);
            assert_eq!(service.qq_fallback.is_some(), key == "old");
        }
    }
    #[test]
    fn delayed_timeline_rejects_a_different_version_and_clears_published_lyrics() {
        let mut service = Service::default();
        service.key = "song".into();
        service.pending = true;
        service
            .tx
            .send(Loaded {
                key: "song".into(),
                queue: vec![],
                history: vec![],
                lines: vec![TimedLyric {
                    seconds: 0.0,
                    text: "wrong version".into(),
                }],
                matched_duration: Some(100.0),
                missing_qq: None,
            })
            .unwrap();
        let state = MusicState::default();
        assert_eq!(
            service.poll(&state, "song", 200.0, Path::new(".")),
            Some(vec![])
        );
        assert_eq!(service.published_duration, None);
        service.published_duration = Some(100.0);
        assert_eq!(
            service.poll(&state, "song", 200.0, Path::new(".")),
            Some(vec![])
        );
        service.published_duration = Some(200.0);
        service
            .tx
            .send(Loaded {
                key: "song".into(),
                queue: vec![],
                history: vec![],
                lines: vec![],
                matched_duration: None,
                missing_qq: None,
            })
            .unwrap();
        assert!(service
            .poll(&state, "song", 200.0, Path::new("."))
            .is_none());
        assert_eq!(service.published_duration, Some(200.0));
    }
}
