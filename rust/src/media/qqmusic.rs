//! Read-only QQ Music catalog and a song-MID fallback for missing local lyrics.
mod database;
mod qrc;
use super::{
    lyrics::{parse_lrc, TimedLyric},
    player_library::{Library, Track},
};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(super) fn cache_root() -> Option<PathBuf> {
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegGetValueW(
            key: isize,
            sub: *const u16,
            name: *const u16,
            flags: u32,
            kind: *mut u32,
            data: *mut std::ffi::c_void,
            size: *mut u32,
        ) -> i32;
    }
    let sub = crate::platform::wide("Software\\Tencent\\QQMusic\\LogConfig");
    let name = crate::platform::wide("CACHEPATH");
    let mut value = vec![0u16; 32768];
    let mut size = (value.len() * 2) as u32;
    let result = unsafe {
        RegGetValueW(
            -2147483647,
            sub.as_ptr(),
            name.as_ptr(),
            2,
            std::ptr::null_mut(),
            value.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if result != 0 || size < 2 || size as usize > value.len() * 2 {
        return None;
    }
    value.truncate(size as usize / 2 - 1);
    let root = PathBuf::from(String::from_utf16(&value).ok()?.trim());
    root.is_absolute().then_some(root)
}

fn lyric_folder() -> Option<PathBuf> {
    let folder = cache_root()?.join("QQMusicLyricNew");
    folder.is_dir().then_some(folder)
}

fn cached_track(name: &str) -> Option<Track> {
    // Reject ambiguous delimiters rather than assigning a lyric to the wrong song.
    if name.contains(['/', '\\', '\0']) {
        return None;
    }
    let stem = name.strip_suffix("_qm.qrc")?;
    let parts: Vec<_> = stem.split(" - ").collect();
    if parts.len() != 4 || parts.iter().any(|s| s.trim().is_empty()) {
        return None;
    }
    let duration_seconds: f64 = parts[2].parse().ok()?;
    if !duration_seconds.is_finite() || !(0.0..=86400.0).contains(&duration_seconds) {
        return None;
    }
    Some(Track {
        id: name.into(),
        qq_mid: None,
        title: parts[1].trim().into(),
        artist: parts[0].trim().into(),
        cover_url: None,
        duration_seconds,
    })
}

pub fn read_library() -> Library {
    let mut library = database::read();
    let Some(folder) = lyric_folder() else {
        return library;
    };
    let Ok(entries) = fs::read_dir(folder) else {
        return library;
    };
    for entry in entries.take(10000).flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if !kind.is_file() {
            continue;
        }
        if let Some(track) = entry.file_name().to_str().and_then(cached_track) {
            if !library
                .queue
                .iter()
                .chain(&library.history)
                .any(|known| same_metadata(known, &track))
            {
                library.catalog.push(track);
            }
        }
    }
    library
}

fn artists(text: &str) -> std::collections::BTreeSet<String> {
    super::netease::split_artists(text)
        .into_iter()
        .map(|s| s.to_lowercase())
        .collect()
}
fn same_metadata(a: &Track, b: &Track) -> bool {
    a.title.trim().eq_ignore_ascii_case(b.title.trim())
        && artists(&a.artist) == artists(&b.artist)
        && (a.duration_seconds - b.duration_seconds).abs() <= 3.0
}

fn metadata_agrees(text: &str, track: &Track) -> bool {
    let text = xml_unescape(text);
    for (tag, wanted) in [
        ("[ti:", track.title.as_str()),
        ("[ar:", track.artist.as_str()),
    ] {
        for (_, after) in text
            .match_indices(tag)
            .map(|(at, _)| (at, &text[at + tag.len()..]))
        {
            let Some((value, _)) = after.split_once(']') else {
                return false;
            };
            if (tag == "[ti:" && !value.trim().eq_ignore_ascii_case(wanted.trim()))
                || (tag == "[ar:" && artists(value) != artists(wanted))
            {
                return false;
            }
        }
    }
    true
}

fn xml_unescape(text: &str) -> String {
    text.replace("&#13;", "\r")
        .replace("&#10;", "\n")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn parse_qrc(text: &str) -> Vec<TimedLyric> {
    if text.len() > 512 * 1024 {
        return vec![];
    }
    let content = if let Some((_, after)) = text.split_once("LyricContent=\"") {
        let Some((body, _)) = after.split_once('"') else {
            return vec![];
        };
        xml_unescape(body)
    } else {
        text.to_owned()
    };
    let mut lines = Vec::new();
    for row in content.lines() {
        let Some((stamp, body)) = row.trim().strip_prefix('[').and_then(|s| s.split_once(']'))
        else {
            continue;
        };
        let Some((start, duration)) = stamp.split_once(',') else {
            continue;
        };
        let (Ok(start), Ok(duration)) = (start.parse::<u32>(), duration.parse::<u32>()) else {
            continue;
        };
        if start > 86400000 || duration > 86400000 {
            continue;
        }
        let mut clean = String::new();
        let mut rest = body;
        while let Some(at) = rest.find('(') {
            clean.push_str(&rest[..at]);
            rest = &rest[at..];
            if let Some(end) = rest.find(')') {
                let token = &rest[1..end];
                if token
                    .split_once(',')
                    .is_some_and(|(a, b)| a.parse::<u32>().is_ok() && b.parse::<u32>().is_ok())
                {
                    rest = &rest[end + 1..];
                    continue;
                }
            }
            clean.push('(');
            rest = &rest[1..];
        }
        clean.push_str(rest);
        if !clean.trim().is_empty() {
            lines.push(TimedLyric {
                seconds: start as f64 / 1000.0,
                text: clean.trim().into(),
            });
        }
    }
    lines.sort_by(|a, b| a.seconds.total_cmp(&b.seconds));
    lines
}

pub fn local_lyrics(track: &Track) -> Vec<TimedLyric> {
    let Some(folder) = lyric_folder() else {
        return vec![];
    };
    let Ok(entries) = fs::read_dir(&folder) else {
        return vec![];
    };
    let matches: Vec<_> = entries
        .take(10000)
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let expected = cached_track(name.to_str()?)?;
            same_metadata(&expected, track).then_some(entry.path())
        })
        .collect();
    if matches.len() != 1 {
        return vec![];
    }
    let path = &matches[0];
    if fs::symlink_metadata(&path).map_or(true, |m| !m.is_file() || m.len() > 512 * 1024) {
        return vec![];
    }
    let Some(text) = fs::read(path).ok().and_then(|bytes| qrc::decode(&bytes)) else {
        return vec![];
    };
    if !metadata_agrees(&text, track) {
        return vec![];
    }
    parse_qrc(&text)
}

fn verified_lines(bytes: &[u8], track: &Track) -> Option<Vec<TimedLyric>> {
    let response: Value = serde_json::from_slice(bytes).ok()?;
    let info = &response["songinfo"]["data"]["track_info"];
    let lyrics = &response["lyric"]["data"];
    let song_id = info["id"].as_u64()?;
    let artist = info["singer"]
        .as_array()?
        .iter()
        .map(|s| s["name"].as_str())
        .collect::<Option<Vec<_>>>()?
        .join("/");
    let duration = info["interval"].as_f64()?;
    if response["code"] != 0
        || response["songinfo"]["code"] != 0
        || response["lyric"]["code"] != 0
        || info["mid"].as_str()? != track.qq_mid.as_deref()?
        || song_id == 0
        || lyrics["songID"].as_u64()? != song_id
        || lyrics["crypt"] != 0
        || lyrics["qrc"] != 0
        || !info["title"]
            .as_str()?
            .trim()
            .eq_ignore_ascii_case(track.title.trim())
        || artists(&artist) != artists(&track.artist)
        || duration <= 0.0
        || (duration - track.duration_seconds).abs() > 3.0
    {
        return None;
    }
    let decode = |value: &Value| {
        let decoded = STANDARD.decode(value.as_str()?).ok()?;
        Some(parse_lrc(std::str::from_utf8(&decoded).ok()?))
    };
    let mut lines = decode(&lyrics["lyric"])?;
    if lines.is_empty() || lines.iter().any(|l| l.seconds > duration + 3.0) {
        return None;
    }
    if let Some(translated) = decode(&lyrics["trans"]) {
        for line in &mut lines {
            if let Some(text) = super::netease::translation_at(&translated, line.seconds)
                .filter(|text| !line.text.is_empty() && *text != line.text)
            {
                line.text.push('\n');
                line.text.push_str(text);
            }
        }
    }
    Some(lines)
}

pub fn web_lyrics(track: &Track, data: &Path) -> Vec<TimedLyric> {
    let Some(mid) = &track.qq_mid else {
        return vec![];
    };
    let folder = data.join("lyrics/qqmusic");
    let file = folder.join(format!("{mid}.json"));
    if let Some(lines) = fs::read(&file).ok().and_then(|b| verified_lines(&b, track)) {
        return lines;
    }
    // Only the current song MID goes to QQ Music. No account, cookies, or library upload.
    let request = json!({
        "songinfo": {
            "module": "music.pf_song_detail_svr", "method": "get_song_detail_yqq",
            "param": {"song_mid": mid}
        },
        "lyric": {
            "module": "music.musichallSong.PlayLyricInfo", "method": "GetPlayLyricInfo",
            "param": {"songMID": mid, "trans": 1}
        }
    })
    .to_string();
    let path = format!(
        "/cgi-bin/musicu.fcg?data={}",
        utf8_percent_encode(&request, NON_ALPHANUMERIC)
    );
    let Some(bytes) = super::http::get("u.y.qq.com", &path, 512 * 1024) else {
        return vec![];
    };
    let Some(lines) = verified_lines(&bytes, track) else {
        return vec![];
    };
    let temp = file.with_extension(format!("{}.tmp", std::process::id()));
    if fs::create_dir_all(&folder).is_ok()
        && fs::write(&temp, bytes).is_ok()
        && crate::platform::replace_file(&temp, &file).is_err()
    {
        let _ = fs::remove_file(temp);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_name_is_exact_and_not_a_path() {
        let t = cached_track("歌手 - 歌曲 - 123 - 专辑_qm.qrc").unwrap();
        assert_eq!(
            (t.artist.as_str(), t.title.as_str(), t.duration_seconds),
            ("歌手", "歌曲", 123.0)
        );
        for name in [
            "../歌手 - 歌曲 - 123 - 专辑_qm.qrc",
            "歌手 - 歌曲 - 特别版 - 123 - 专辑_qm.qrc",
            "歌手 - 歌曲 - NaN - 专辑_qm.qrc",
            "歌手 - 歌曲 - 123 - 专辑_qmts.qrc",
        ] {
            assert!(cached_track(name).is_none());
        }
    }
    #[test]
    fn qrc_words_xml_entities_and_literal_parentheses() {
        let lines=parse_qrc("<Lyric_1 LyricContent=\"[1234,800]你(1234,400)好(1634,400) (live) &amp; 我&#10;[2034,500]下一句(2034,500)\"/>");
        assert_eq!(lines.len(), 2);
        assert_eq!(
            lines[0],
            TimedLyric {
                seconds: 1.234,
                text: "你好 (live) & 我".into()
            }
        );
        assert_eq!(lines[1].seconds, 2.034);
        assert!(parse_qrc("[bad,1]无效").is_empty());
    }
    #[test]
    fn decoded_identity_must_agree_with_cache_name() {
        let t = cached_track("歌手 - 歌曲 - 123 - 专辑_qm.qrc").unwrap();
        assert!(metadata_agrees("[ti:歌曲]\n[ar:歌手]", &t));
        assert!(!metadata_agrees("[ti:另一首]\n[ar:歌手]", &t));
        assert!(!metadata_agrees("[ti:歌曲]\n[ar:其他人]", &t));
    }
    #[test]
    fn qq_web_lyrics_require_the_same_recording_and_keep_the_original_timeline() {
        let track = Track {
            qq_mid: Some("0039MnYb0qxYhV".into()),
            title: "Song".into(),
            artist: "A/B".into(),
            duration_seconds: 120.0,
            ..Default::default()
        };
        let response = json!({
            "code": 0,
            "songinfo":{"code":0,"data":{"track_info":{
                "mid":track.qq_mid, "id":42, "title":"Song", "interval":120,
                "singer":[{"name":"B"},{"name":"A"}]
            }}},
            "lyric":{"code":0,"data":{
                "songID":42,"crypt":0,"qrc":0,
                "lyric":STANDARD.encode("[00:01.25]Day\n[00:02.00]Night"),
                "trans":STANDARD.encode("[00:01.250]白天\n[00:02.02]夜晚")
            }}
        });
        let parse = |v: &Value| verified_lines(&serde_json::to_vec(v).unwrap(), &track);
        let lines = parse(&response).unwrap();
        assert_eq!(lines[0].text, "Day\n白天");
        assert_eq!(lines[1].text, "Night");
        for (key, value) in [
            ("/lyric/data/songID", json!(43)),
            ("/lyric/data/lyric", json!("not base64")),
            ("/lyric/data/lyric", json!(STANDARD.encode("[03:00]Late"))),
            ("/songinfo/data/track_info/mid", json!("003Qui1q2u1Zho")),
            ("/songinfo/data/track_info/title", json!("Song (Live)")),
            ("/songinfo/data/track_info/interval", json!(127)),
            ("/songinfo/data/track_info/singer/1/name", json!("C")),
        ] {
            let mut wrong = response.clone();
            *wrong.pointer_mut(key).unwrap() = value;
            assert!(parse(&wrong).is_none(), "{key}");
        }
    }
    #[test]
    #[ignore = "QQ Music public sample, online fetch and local replay"]
    fn public_sample_without_qq_cache() {
        let data = std::env::temp_dir().join(format!("im-qq-public-{}", std::process::id()));
        let track = Track {
            qq_mid: Some("0039MnYb0qxYhV".into()),
            title: "晴天".into(),
            artist: "周杰伦".into(),
            duration_seconds: 269.0,
            ..Default::default()
        };
        let lines = web_lyrics(&track, &data);
        assert!(!lines.is_empty());
        let file = data.join("lyrics/qqmusic/0039MnYb0qxYhV.json");
        let cached = verified_lines(&fs::read(&file).unwrap(), &track).unwrap();
        assert!(cached == lines);
        println!(
            "QQ public sample: {} timed rows, verified cache",
            lines.len()
        );
        let _ = fs::remove_file(file);
    }
    #[test]
    #[ignore = "read-only probe of installed QQ Music lyric cache"]
    fn installed_cache_probe() {
        let library = read_library();
        let tracks: Vec<_> = library
            .catalog
            .iter()
            .chain(&library.queue)
            .chain(&library.history)
            .collect();
        assert!(!tracks.is_empty(), "QQ metadata missing");
        let decoded = tracks
            .iter()
            .filter(|t| !local_lyrics(t).is_empty())
            .count();
        println!(
            "QQ queue={} history={} catalog={} decoded={decoded}",
            library.queue.len(),
            library.history.len(),
            library.catalog.len()
        );
        assert!(decoded > 0);
    }
}
