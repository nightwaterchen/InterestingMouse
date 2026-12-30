//! The per-player previous-button trail, compatible with cover-cluster/trail.json.
use super::CoverTrack;
use std::path::{Path, PathBuf};
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Footprint {
    pub title: String,
    pub artist: String,
    #[serde(skip)]
    pub seen: bool,
}
impl Footprint {
    fn same(&self, source: &str, title: &str, artist: &str) -> bool {
        if source == super::kuwo::SOURCE {
            // A cached entry can be the *next* song in today's queue.
            // It is not evidence that we walked back to an earlier song.
            return self.seen && self.title == title && self.artist == artist;
        }
        CoverTrack {
            title: self.title.clone(),
            artist: self.artist.clone(),
            ..Default::default()
        }
        .same_song(title, artist)
    }
}
#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Saved {
    source: String,
    at: usize,
    tracks: Vec<Footprint>,
}
pub struct Trail {
    saved: Saved,
    path: PathBuf,
}
impl Trail {
    pub fn new(data: &Path) -> Self {
        let path = data.join("cover-cluster/trail.json");
        let saved = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice::<Saved>(super::strip_bom(&b)).ok())
            .filter(|saved| super::recognized_player(&saved.source))
            .unwrap_or_default();
        Self { saved, path }
    }
    fn save(&self) {
        if let Some(parent) = self.path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let tmp = self.path.with_extension("json.tmp");
        if std::fs::write(
            &tmp,
            serde_json::to_vec_pretty(&self.saved).unwrap_or_default(),
        )
        .is_ok()
        {
            let _ = crate::platform::replace_file(&tmp, &self.path);
        }
    }
    pub fn observe(&mut self, source: &str, title: &str, artist: &str, earlier: &[CoverTrack]) {
        if source.is_empty() {
            return;
        }
        if source != self.saved.source {
            self.saved.source = source.into();
            self.saved.tracks = earlier
                .iter()
                .filter(|t| t.source == source && !t.same_song(title, artist))
                .take(63)
                .map(|t| Footprint {
                    title: t.title.clone(),
                    artist: t.artist.clone(),
                    seen: false,
                })
                .collect();
            self.saved.tracks.reverse();
            self.saved.tracks.push(Footprint {
                title: title.into(),
                artist: artist.into(),
                seen: true,
            });
            self.saved.at = self.saved.tracks.len() - 1;
            self.save();
            return;
        }
        if self
            .saved
            .tracks
            .get(self.saved.at)
            .is_some_and(|t| t.same(source, title, artist))
        {
            self.saved.tracks[self.saved.at].seen = true;
            return;
        }
        let back = (1..=crate::settings::MAX_CLUSTER_COVERS.min(self.saved.at))
            .find(|back| self.saved.tracks[self.saved.at - back].same(source, title, artist))
            .map(|back| self.saved.at - back);
        let forward = self
            .saved
            .tracks
            .get(self.saved.at + 1)
            .filter(|t| t.same(source, title, artist))
            .map(|_| self.saved.at + 1);
        if let Some(at) = back.or(forward) {
            self.saved.at = at;
        } else {
            self.saved
                .tracks
                .truncate((self.saved.at + 1).min(self.saved.tracks.len()));
            self.saved.tracks.push(Footprint {
                title: title.into(),
                artist: artist.into(),
                seen: true,
            });
            if self.saved.tracks.len() > 64 {
                self.saved.tracks.remove(0);
            }
            self.saved.at = self.saved.tracks.len() - 1;
        }
        self.saved.tracks[self.saved.at].seen = true;
        self.save();
    }
    pub fn behind_to(&self, title: &str, artist: &str) -> Option<Vec<Footprint>> {
        for back in 1..=crate::settings::MAX_CLUSTER_COVERS.min(self.saved.at) {
            let step = &self.saved.tracks[self.saved.at - back];
            // Kuwo has no session ID or guaranteed queue order. Never walk
            // into inferred history from an earlier run or a partial duet.
            if self.saved.source == super::kuwo::SOURCE && !step.seen {
                return None;
            }
            if step.same(&self.saved.source, title, artist) {
                return Some(
                    (1..=back)
                        .map(|n| self.saved.tracks[self.saved.at - n].clone())
                        .collect(),
                );
            }
        }
        None
    }
    pub fn forget(&mut self) {
        self.saved.tracks.clear();
        self.saved.at = 0;
        self.save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn kuwo_history_needs_a_continuous_observed_path_and_full_artist() {
        let dir = std::env::temp_dir().join(format!("kw-trail-{}", super::super::windows_ticks()));
        let source = super::super::kuwo::SOURCE;
        let old = CoverTrack {
            source: source.into(),
            title: "old".into(),
            artist: "A".into(),
            ..Default::default()
        };
        let mut trail = Trail::new(&dir);
        trail.observe(source, "duet", "A&B", &[old]);
        trail.observe(source, "two", "B", &[]);
        trail.observe(source, "three", "C", &[]);
        assert_eq!(trail.behind_to("duet", "A&B").unwrap().len(), 2);
        assert!(trail.behind_to("duet", "A").is_none());
        assert!(trail.behind_to("old", "A").is_none());
        let mut restarted = Trail::new(&dir);
        assert!(restarted.behind_to("two", "B").is_none());
        restarted.observe(source, "three", "C", &[]);
        restarted.observe(source, "two", "B", &[]);
        assert_eq!(restarted.behind_to("three", "C").unwrap().len(), 1);
        trail.observe(source, "duet", "A", &[]);
        assert_eq!(trail.behind_to("three", "C").unwrap().len(), 1);
        trail.forget();
        assert!(trail.behind_to("two", "B").is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
