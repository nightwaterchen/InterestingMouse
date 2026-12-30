//! The cluster shows reachable songs, sharing album art up to the adjustable 24-cover limit.
use super::{netease, Artwork, CoverTrack, MusicState};
use crate::settings::MAX_CLUSTER_COVERS;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};
#[derive(Default)]
pub struct Albums {
    requested: Arc<Mutex<HashMap<String, (bool, u32, Instant)>>>,
    touched: HashSet<PathBuf>,
    pictures: HashMap<PathBuf, (Option<SystemTime>, Arc<Artwork>)>,
}
pub fn candidates(
    history: &[CoverTrack],
    state: &MusicState,
    queue: &netease::NetEase,
) -> Vec<CoverTrack> {
    let mut own: Vec<_> = history
        .iter()
        .filter(|t| t.source == state.source)
        .cloned()
        .collect();
    if !netease::owns(&state.source) || queue.queue.len() < 2 {
        return own;
    }
    let Some(current) = netease::exact_track(&queue.queue, &state.title, &state.artist) else {
        return own;
    };
    own.retain_mut(|track| {
        if let Some(id) = queue.target_id(track) {
            track.netease_id = Some(id);
            id != current.id
                && queue
                    .route_to(current.id, id)
                    .is_some_and(|(_, steps)| steps > 0 && steps <= MAX_CLUSTER_COVERS)
        } else {
            // Historical information can be incomplete. A conflicting ID and
            // metadata must not suppress the live queue's own cover/card.
            !track.netease_id.is_some_and(|id| {
                queue.queue.iter().any(|candidate| candidate.id == id)
                    && !queue
                        .queue
                        .iter()
                        .filter(|candidate| candidate.id == id)
                        .any(|candidate| {
                            netease::exact_track(
                                std::slice::from_ref(candidate),
                                &track.title,
                                &track.artist,
                            )
                            .is_some()
                        })
            })
        }
    });
    let ordered = netease::ordered(&queue.queue, queue.shuffle.unwrap_or(false));
    let Some(at) = ordered.iter().position(|t| t.id == current.id) else {
        return own;
    };
    for step in 1..=MAX_CLUSTER_COVERS.min(ordered.len() - 1) {
        for near in [
            ordered[(at + ordered.len() - step) % ordered.len()],
            ordered[(at + step) % ordered.len()],
        ] {
            if near.id == current.id || own.iter().any(|t| t.netease_id == Some(near.id)) {
                continue;
            }
            own.push(CoverTrack {
                title: near.name.clone(),
                artist: near.artists.join("/"),
                source: state.source.clone(),
                cover_url: Some(near.cover_url.clone()),
                cover_file: None,
                netease_id: Some(near.id),
            });
        }
    }
    own
}
impl Albums {
    fn web_file(&mut self, folder: &Path, url: &str, side: u32) -> Option<String> {
        self.web_file_impl(folder, url, side, true).0
    }
    fn web_cache_file(url: &str) -> Option<String> {
        #[link(name = "bcrypt")]
        unsafe extern "system" {
            fn BCryptHash(
                algorithm: isize,
                secret: *const u8,
                secret_len: u32,
                input: *const u8,
                input_len: u32,
                output: *mut u8,
                output_len: u32,
            ) -> i32;
        }
        let mut digest = [0u8; 20];
        unsafe {
            if BCryptHash(
                49,
                std::ptr::null(),
                0,
                url.as_ptr(),
                url.len() as u32,
                digest.as_mut_ptr(),
                20,
            ) < 0
            {
                return None;
            }
        }
        Some(format!(
            "web/{}.jpg",
            digest[..12]
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        ))
    }
    fn web_file_impl(
        &mut self,
        folder: &Path,
        url: &str,
        side: u32,
        download: bool,
    ) -> (Option<String>, bool) {
        let Some(url) = super::player_library::cover_at(url, side) else {
            return (None, false);
        };
        let Some(file) = Self::web_cache_file(&url) else {
            return (None, false);
        };
        let path = folder.join(&file);
        if path.is_file() {
            if self.touched.len() > 600 {
                self.touched.clear()
            }
            if self.touched.insert(path.clone()) {
                if let Ok(f) = std::fs::File::open(&path) {
                    let _ = f.set_times(std::fs::FileTimes::new().set_accessed(SystemTime::now()));
                }
            }
            return (Some(file), false);
        }
        if !download {
            return (None, false);
        }
        let mut requested = self.requested.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if let Some((pending, _, at)) = requested.get(&url) {
            if *pending {
                return (None, true);
            }
            if now < *at {
                return (None, false);
            }
        }
        let failures = requested.get(&url).map(|(_, n, _)| *n).unwrap_or(0);
        requested.insert(url.clone(), (true, failures, now));
        let done = self.requested.clone();
        std::thread::spawn(move || {
            let _background = super::cover_cache::Background::enter();
            let success = super::http::get_url(&url, 20 * 1024 * 1024)
                .filter(|bytes| Artwork::decode(bytes).is_some())
                .is_some_and(|bytes| {
                    let _ = std::fs::create_dir_all(path.parent().unwrap());
                    let temp = path.with_extension("jpg.tmp");
                    std::fs::write(&temp, bytes).is_ok()
                        && crate::platform::replace_file(&temp, &path).is_ok()
                });
            let mut requested = done.lock().unwrap_or_else(|e| e.into_inner());
            if success {
                requested.remove(&url);
                drop(requested);
                trim_web(path.parent().unwrap());
            } else {
                let n = failures + 1;
                requested.insert(
                    url,
                    (
                        false,
                        n,
                        Instant::now()
                            + Duration::from_secs(
                                (15u64.saturating_mul(1u64 << n.saturating_sub(1).min(16)))
                                    .min(600),
                            ),
                    ),
                );
                if requested.len() > 256 {
                    if let Some(key) = requested
                        .iter()
                        .filter(|(_, v)| !v.0)
                        .min_by_key(|(_, v)| v.2)
                        .map(|(k, _)| k.clone())
                    {
                        requested.remove(&key);
                    }
                }
            }
        });
        (None, true)
    }
    pub fn select(&mut self, folder: &Path, tracks: Vec<CoverTrack>) -> Vec<CoverTrack> {
        let mut chosen = vec![];
        let mut pending = 0usize;
        for mut track in tracks {
            if chosen.len() == MAX_CLUSTER_COVERS {
                break;
            }
            if track.cover_file.is_some() {
                if self.known(folder, &track, 256).is_some() {
                    chosen.push(track);
                    continue;
                }
                track.cover_file = None;
            }
            let Some(url) = track.cover_url.as_ref().filter(|s| !s.is_empty()) else {
                continue;
            };
            let download = chosen.len() + pending < MAX_CLUSTER_COVERS;
            let (file, in_flight) = self.web_file_impl(folder, url, 256, download);
            let Some(file) = file else {
                if in_flight {
                    pending += 1;
                }
                continue;
            };
            track.cover_file = Some(file);
            if self.known(folder, &track, 256).is_some() {
                chosen.push(track);
            }
        }
        chosen
    }
    pub fn known(&mut self, folder: &Path, track: &CoverTrack, side: u32) -> Option<Arc<Artwork>> {
        let file = track
            .cover_file
            .clone()
            .or_else(|| self.web_file(folder, track.cover_url.as_deref()?, side))?;
        if !safe_file(&file) {
            return None;
        }
        let path = folder.join(file);
        let at = std::fs::metadata(&path).ok()?.modified().ok();
        if let Some((written, art)) = self.pictures.get(&path) {
            if *written == at {
                return Some(art.clone());
            }
        }
        let art = Arc::new(Artwork::decode(&std::fs::read(&path).ok()?)?);
        if self.pictures.len() > 200 {
            self.pictures.clear()
        }
        self.pictures.insert(path, (at, art.clone()));
        Some(art)
    }
}
pub(super) fn safe_file(file: &str) -> bool {
    let p: Vec<_> = Path::new(file).components().collect();
    p.iter()
        .all(|c| matches!(c, std::path::Component::Normal(_)))
        && (p.len() == 1 || p.len() == 2 && p[0].as_os_str() == "web")
}
fn trim_web(folder: &Path) {
    let mut files: Vec<_> = std::fs::read_dir(folder)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            if !m.is_file() {
                return None;
            }
            if e.path().extension().is_some_and(|x| x == "tmp") {
                if m.modified()
                    .ok()
                    .and_then(|at| at.elapsed().ok())
                    .is_some_and(|d| d > Duration::from_secs(120))
                {
                    let _ = std::fs::remove_file(e.path());
                }
                return None;
            }
            Some((e.path(), m.accessed().or_else(|_| m.modified()).ok()))
        })
        .collect();
    files.sort_by_key(|(_, at)| *at);
    let count = files.len().saturating_sub(300);
    for (path, _) in files.into_iter().take(count) {
        let _ = std::fs::remove_file(path);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nearest_queue_tracks_follow_current_order() {
        let mut q = netease::NetEase::new(Path::new("."));
        q.queue = (0..20)
            .map(|i| netease::NetEaseTrack {
                id: i + 1,
                name: format!("Song{i}"),
                artists: vec!["A".into()],
                display_order: i as f64,
                random_order: ((i * 7) % 20) as f64,
                ..Default::default()
            })
            .collect();
        let s = MusicState {
            title: "Song10".into(),
            artist: "A".into(),
            source: "cloudmusic.exe".into(),
            ..Default::default()
        };
        let r = candidates(&[], &s, &q);
        assert_eq!(r[0].title, "Song9");
        assert_eq!(r[1].title, "Song11");
        assert_eq!(r.len(), 19);
        q.shuffle = Some(true);
        let r = candidates(&[], &s, &q);
        assert_ne!(r[0].title, "Song9");
    }
    #[test]
    fn identically_named_duets_keep_separate_recording_ids_and_routes() {
        let mut netease = netease::NetEase::new(Path::new("."));
        let song = |id, name: &str, artists: &str| netease::NetEaseTrack {
            id,
            name: name.into(),
            artists: netease::split_artists(artists),
            display_order: id as f64,
            ..Default::default()
        };
        netease.queue = vec![
            song(1, "Current", "A"),
            song(2, "Duet", "A/B"),
            song(3, "Other", "X"),
            song(4, "Duet", "A/C"),
        ];
        netease.shuffle = Some(false);
        let state = MusicState {
            source: "cloudmusic.exe".into(),
            title: "Current".into(),
            artist: "A".into(),
            ..Default::default()
        };
        let history = vec![
            CoverTrack {
                source: state.source.clone(),
                title: "Duet".into(),
                artist: "A/B".into(),
                netease_id: Some(4),
                ..Default::default()
            },
            CoverTrack {
                source: state.source.clone(),
                title: "Duet".into(),
                artist: "A".into(),
                ..Default::default()
            },
        ];
        let tracks = candidates(&history, &state, &netease);
        let first = tracks
            .iter()
            .find(|track| track.netease_id == Some(2))
            .unwrap();
        let second = tracks
            .iter()
            .find(|track| track.netease_id == Some(4))
            .unwrap();
        assert_eq!(first.artist, "A/B");
        assert_eq!(second.artist, "A/C");
        assert_eq!(
            netease
                .target_id(first)
                .and_then(|id| netease.route_to(1, id)),
            Some((true, 1))
        );
        assert_eq!(
            netease
                .target_id(second)
                .and_then(|id| netease.route_to(1, id)),
            Some((false, 1))
        );
        assert!(netease.target_id(&history[0]).is_none());
        assert!(netease.target_id(&history[1]).is_none());
        let conflict = CoverTrack {
            artist: "different".into(),
            ..second.clone()
        };
        assert!(netease.target_id(&conflict).is_none());
    }
    #[test]
    fn songs_can_share_local_album_art_and_unreadable_files_are_omitted() {
        let folder = std::env::temp_dir().join(format!("im-albums-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let a = Artwork {
            width: 32,
            height: 32,
            rgba: [255, 0, 0, 255].repeat(1024),
        };
        let b = Artwork {
            width: 32,
            height: 32,
            rgba: [0, 0, 255, 255].repeat(1024),
        };
        super::super::save_cover(&folder.join("a.png"), &a);
        super::super::save_cover(&folder.join("b.png"), &b);
        let tracks = [
            ("First", "a.png"),
            ("Second", "a.png"),
            ("Missing", "missing.png"),
            ("Third", "b.png"),
        ]
        .into_iter()
        .map(|(title, f)| CoverTrack {
            title: title.into(),
            cover_file: Some(f.into()),
            ..Default::default()
        })
        .collect();
        let selected = Albums::default().select(&folder, tracks);
        assert_eq!(
            selected
                .iter()
                .map(|t| t.title.as_str())
                .collect::<Vec<_>>(),
            ["First", "Second", "Third"]
        );
        assert_eq!(selected[0].cover_file.as_deref(), Some("a.png"));
        assert_eq!(selected[1].cover_file, selected[0].cover_file);
        assert_eq!(selected[2].cover_file.as_deref(), Some("b.png"));
        let _ = std::fs::remove_file(folder.join("a.png"));
        let _ = std::fs::remove_file(folder.join("b.png"));
        let _ = std::fs::remove_dir(folder);
    }
    #[test]
    fn songs_can_share_cover_urls_up_to_the_limit() {
        let folder = std::env::temp_dir().join(format!("im-album-urls-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("web")).unwrap();
        let url = "https://p3.music.126.net/shared-album.jpg";
        let resolved = netease::cover_at(url, 256).unwrap();
        let mut albums = Albums::default();
        // Model an in-flight download without making a network request.
        albums
            .requested
            .lock()
            .unwrap()
            .insert(resolved.clone(), (true, 0, Instant::now()));
        let tracks: Vec<_> = (0..MAX_CLUSTER_COVERS + 1)
            .map(|i| CoverTrack {
                title: format!("Song{i}"),
                cover_url: Some(url.into()),
                ..Default::default()
            })
            .collect();
        // While the cover is still downloading, no blank placeholder entries are selected.
        assert!(albums.select(&folder, tracks.clone()).is_empty());
        assert_eq!(albums.requested.lock().unwrap().len(), 1);

        // Once the cached image lands on disk, every song sharing the URL is selected up to the cap.
        let rgb = [40u8, 120, 200].repeat(32 * 32);
        let cache_file = Albums::web_cache_file(&resolved).unwrap();
        image::save_buffer(
            folder.join(&cache_file),
            &rgb,
            32,
            32,
            image::ColorType::Rgb8,
        )
        .unwrap();
        let selected = albums.select(&folder, tracks);
        assert_eq!(selected.len(), MAX_CLUSTER_COVERS);
        assert_eq!(selected[0].cover_file.as_deref(), Some(cache_file.as_str()));
        for (i, track) in selected.iter().enumerate() {
            assert_eq!(track.title, format!("Song{i}"));
            assert_eq!(track.cover_file, selected[0].cover_file);
        }
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn pending_or_failed_web_covers_are_skipped_so_ready_covers_fill_the_cluster() {
        let folder = std::env::temp_dir().join(format!("im-album-mixed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("web")).unwrap();
        let pending_url = "https://p3.music.126.net/pending-cover.jpg";
        let failed_url = "https://p3.music.126.net/failed-cover.jpg";
        let ready_url = "https://p3.music.126.net/ready-cover.jpg";
        let mut albums = Albums::default();
        {
            let mut requested = albums.requested.lock().unwrap();
            requested.insert(
                netease::cover_at(pending_url, 256).unwrap(),
                (true, 0, Instant::now()),
            );
            requested.insert(
                netease::cover_at(failed_url, 256).unwrap(),
                (false, 2, Instant::now() + Duration::from_secs(60)),
            );
        }
        let art = Artwork {
            width: 16,
            height: 16,
            rgba: [90, 180, 60, 255].repeat(256),
        };
        super::super::save_cover(&folder.join("local.png"), &art);
        let ready_resolved = netease::cover_at(ready_url, 256).unwrap();
        let ready_file = Albums::web_cache_file(&ready_resolved).unwrap();
        let ready_rgb = [90u8, 180, 60].repeat(16 * 16);
        image::save_buffer(
            folder.join(&ready_file),
            &ready_rgb,
            16,
            16,
            image::ColorType::Rgb8,
        )
        .unwrap();

        let tracks = vec![
            CoverTrack {
                title: "Downloading".into(),
                cover_url: Some(pending_url.into()),
                ..Default::default()
            },
            CoverTrack {
                title: "Failed".into(),
                cover_url: Some(failed_url.into()),
                ..Default::default()
            },
            CoverTrack {
                title: "NoArt".into(),
                ..Default::default()
            },
            CoverTrack {
                title: "MissingLocalFallbackReady".into(),
                cover_file: Some("missing.png".into()),
                cover_url: Some(ready_url.into()),
                ..Default::default()
            },
            CoverTrack {
                title: "LocalReady".into(),
                cover_file: Some("local.png".into()),
                ..Default::default()
            },
        ];
        let selected = albums.select(&folder, tracks);
        assert_eq!(
            selected
                .iter()
                .map(|t| t.title.as_str())
                .collect::<Vec<_>>(),
            ["MissingLocalFallbackReady", "LocalReady"]
        );
        assert_eq!(selected[0].cover_file.as_deref(), Some(ready_file.as_str()));
        assert_eq!(selected[1].cover_file.as_deref(), Some("local.png"));
        let _ = std::fs::remove_dir_all(&folder);
    }
}
