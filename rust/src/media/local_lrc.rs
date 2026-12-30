//! Timed LRCs only. Resolve one player-specific path, without a shared title search.
use super::{
    lyrics::{self, TimedLyric},
    player_library::artists,
    MusicPlayer,
};
use std::path::{Path, PathBuf};

// Kuwo writes the lyric path and LRC in the Chinese Windows code page.
#[link(name = "kernel32")]
extern "system" {
    fn MultiByteToWideChar(
        cp: u32,
        flags: u32,
        src: *const u8,
        len: i32,
        dst: *mut u16,
        size: i32,
    ) -> i32;
}

fn text(path: &Path) -> Option<String> {
    use std::io::Read;
    const LIMIT: u64 = 512 * 1024;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.is_empty() || bytes.len() > LIMIT as usize {
        return None;
    }
    if let Ok(s) = std::str::from_utf8(super::strip_bom(&bytes)) {
        return Some(s.to_owned());
    }
    let mut wide = vec![0u16; bytes.len()];
    let n = unsafe {
        MultiByteToWideChar(
            936,
            8,
            bytes.as_ptr(),
            bytes.len() as i32,
            wide.as_mut_ptr(),
            wide.len() as i32,
        )
    };
    (n > 0).then(|| String::from_utf16(&wide[..n as usize]).ok())?
}

// Kuwo sometimes exports an LRC with *both* tags empty. Its own lyric
// cache is written alongside that exact artist-title file (1–41 ms here).
fn paired_kuwo_cache(path: &Path, cache: &Path) -> bool {
    let Ok(time) = path.metadata().and_then(|m| m.modified()) else {
        return false;
    };
    let Ok(files) = std::fs::read_dir(cache) else {
        return false;
    };
    let mut paired = false;
    for (i, entry) in files.enumerate() {
        if i >= 8192 {
            return false;
        }
        let Ok(entry) = entry else { return false };
        if entry.path().extension().is_none_or(|ext| ext != "dat") {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            return false;
        };
        if meta.is_file()
            && meta.len() != 0
            && meta
                .modified()
                .ok()
                .and_then(|t| time.duration_since(t).ok())
                .is_some_and(|d| d <= std::time::Duration::from_millis(100))
        {
            if paired {
                return false;
            }
            paired = true;
        }
    }
    paired
}

fn verified_lyrics(
    raw: &str,
    title: &str,
    artist: &str,
    duration: f64,
    paired: impl FnOnce() -> bool,
) -> Option<Vec<TimedLyric>> {
    let tag = |field: &str| {
        let mut values = raw
            .lines()
            .filter_map(|line| line.strip_prefix(field)?.strip_suffix(']'));
        let v = values.next()?.trim();
        values.next().is_none().then_some(v)
    };
    let expected = artists(artist);
    let (ti, ar) = (tag("[ti:")?, tag("[ar:")?);
    let blank = ti.is_empty() && ar.is_empty();
    if expected.is_empty() || title.trim().is_empty() {
        return None;
    }
    if blank {
        if title.contains('-') || artist.contains('-') || !paired() {
            return None;
        }
    } else if !ti.eq_ignore_ascii_case(title) || artists(ar) != expected {
        return None;
    }
    if raw.lines().any(|line| line.starts_with("[length:")) {
        let (minutes, seconds) = tag("[length:")?.split_once(':')?;
        let seconds = seconds.parse::<f64>().ok()?;
        let declared = minutes.parse::<u32>().ok()? as f64 * 60.0 + seconds;
        if !(0.0..60.0).contains(&seconds) || (declared - duration).abs() > 2.0 {
            return None;
        }
    }
    let lines = lyrics::parse_lrc(raw);
    let last = lines.last()?.seconds;
    if blank && (lines.len() < 5 || last < duration * 0.75) {
        return None;
    }
    (duration > 0.0 && last <= duration + 3.0).then_some(lines)
}

fn kuwo_file(title: &str, artist: &str) -> Option<PathBuf> {
    if [title, artist]
        .iter()
        .any(|s| s.is_empty() || s.contains(['/', '\\', ':', '\0']))
    {
        return None;
    }
    let config = PathBuf::from(std::env::var_os("PROGRAMDATA")?)
        .join("kuwodata/kwmusic2013/Conf/user/config.ini");
    let ini = text(&config)?;
    let mut paths = ini.lines().filter_map(|s| s.strip_prefix("LrcSavePath="));
    let folder = PathBuf::from(paths.next()?.trim());
    if !matches!(folder.components().next()?, std::path::Component::Prefix(p) if matches!(p.kind(), std::path::Prefix::Disk(_)))
        || !folder.is_absolute()
        || paths.next().is_some()
    {
        return None;
    }
    Some(folder.join(format!("{artist}-{title}.lrc")))
}

fn file(
    player: MusicPlayer,
    data: &Path,
    title: &str,
    artist: &str,
    duration: f64,
) -> Option<PathBuf> {
    if title.trim().is_empty()
        || artist.trim().is_empty()
        || !duration.is_finite()
        || duration <= 0.0
    {
        return None;
    }
    let folder = match player {
        MusicPlayer::Kuwo => return kuwo_file(title, artist),
        MusicPlayer::AppleMusic => "applemusic",
        MusicPlayer::Spotify => "spotify",
        // The preview clock is relative to a clip, not the full recording.
        MusicPlayer::Tidal if duration > 31.0 => "tidal",
        _ => return None,
    };
    let name = format!("{artist} - {title}.lrc").replace(
        |ch: char| ch.is_control() || r#"<>:"/\|?*"#.contains(ch),
        "_",
    );
    Some(data.join("lyrics").join(folder).join(name))
}

pub(super) fn read(
    player: MusicPlayer,
    data: &Path,
    title: &str,
    artist: &str,
    duration: f64,
) -> Option<Vec<TimedLyric>> {
    let path = file(player, data, title, artist, duration)?;
    verified_lyrics(&text(&path)?, title, artist, duration, || {
        player == MusicPlayer::Kuwo
            && std::env::var_os("PROGRAMDATA").is_some_and(|base| {
                paired_kuwo_cache(
                    &path,
                    &PathBuf::from(base).join("kuwodata/kwmusic2013/Res/cache/KW_SEARCH_LYRIC"),
                )
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lyrics_require_complete_identity_and_consistent_duration() {
        let verified_lyrics = |raw: &str, title: &str, artist: &str, duration| {
            super::verified_lyrics(raw, title, artist, duration, || false)
        };
        let lrc = "[ti:Song]\n[ar:B/A]\n[00:12.30]first\n[00:23.45]second";
        assert_eq!(verified_lyrics(lrc, "Song", "A&B", 30.0).unwrap().len(), 2);
        assert!(verified_lyrics(lrc, "Song", "A", 30.0).is_none());
        assert!(verified_lyrics(lrc, "Song (Live)", "A&B", 30.0).is_none());
        assert!(verified_lyrics(lrc, "Song", "A&B", 15.0).is_none());
        assert!(verified_lyrics(&format!("{lrc}\n[ti:Song]"), "Song", "A&B", 30.0).is_none());
        assert!(verified_lyrics(&format!("[length:00:30]\n{lrc}"), "Song", "A&B", 31.0).is_some());
        for bad in ["00:53", "01:61", "00:NaN", ""] {
            assert!(
                verified_lyrics(&format!("[length:{bad}]\n{lrc}"), "Song", "A&B", 30.0).is_none()
            );
        }
    }

    #[test]
    fn kuwo_pair_requires_one_cache_record_written_just_before_export() {
        use std::{
            fs,
            time::{Duration, SystemTime},
        };
        let dir = std::env::temp_dir().join(format!("kw-pair-{}", super::super::windows_ticks()));
        fs::create_dir_all(&dir).unwrap();
        let stamp = SystemTime::now();
        let write = |name: &str, age| {
            let path = dir.join(name);
            fs::write(&path, b"fixture").unwrap();
            fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(stamp - Duration::from_millis(age))
                .unwrap();
            path
        };
        let lrc = write("A-Song.lrc", 0);
        write("old.dat", 200);
        assert!(!paired_kuwo_cache(&lrc, &dir));
        write("current.dat", 41);
        assert!(paired_kuwo_cache(&lrc, &dir));
        write("ambiguous.dat", 1);
        assert!(!paired_kuwo_cache(&lrc, &dir));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn blank_kuwo_tags_need_a_paired_cache_and_a_full_timeline() {
        let raw = "[ti:]\n[ar:]\n[00:00]a\n[00:05]b\n[00:12]c\n[00:20]d\n[00:27]e";
        let check = |s: &str, d, pair| verified_lyrics(s, "Song", "A", d, || pair);
        assert!(check(raw, 32., true).is_some());
        assert!(check(raw, 32., false).is_none());
        assert!(check(raw, 45., true).is_none());
        assert!(check(raw, 15., true).is_none());
        for changed in [
            raw.replace("[ar:]", "[ar:B]"),
            raw.replace("[ti:]", "[ti:Live]"),
            raw.replace("[ti:]", ""),
            format!("{raw}\n[ar:]"),
        ] {
            assert!(check(&changed, 32., true).is_none());
        }
        assert!(verified_lyrics(raw, "A-Song", "B", 32., || true).is_none());
    }

    #[test]
    fn local_lyrics_never_cross_player_folders_or_use_preview_time() {
        let dir = std::env::temp_dir().join(format!("local-lrc-{}", super::super::windows_ticks()));
        let path = |player, seconds| file(player, &dir, "Song: X?", "A/B", seconds);
        assert_eq!(path(MusicPlayer::Tidal, 29.95), None);
        assert_eq!(path(MusicPlayer::Spotify, 0.0), None);
        for (player, folder) in [
            (MusicPlayer::Spotify, "spotify"),
            (MusicPlayer::AppleMusic, "applemusic"),
            (MusicPlayer::Tidal, "tidal"),
        ] {
            let dest = path(player, 210.0).unwrap();
            assert_eq!(
                dest,
                dir.join("lyrics").join(folder).join("A_B - Song_ X_.lrc")
            );
            std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
            std::fs::write(
                &dest,
                "[ti:Song: X?]\n[ar:A/B]\n[length:03:30]\n[00:03.10]Test",
            )
            .unwrap();
            for check in [
                MusicPlayer::Spotify,
                MusicPlayer::AppleMusic,
                MusicPlayer::Tidal,
            ] {
                assert_eq!(
                    read(check, &dir, "Song: X?", "A/B", 210.0).is_some(),
                    player == check
                );
            }
            assert!(read(player, &dir, "Song_ X_", "A/B", 210.0).is_none());
            std::fs::remove_file(dest).unwrap();
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
