//! NetEase's own queue, read-only history and original lyric endpoint.
use super::lyrics::{parse_lrc, TimedLyric};
use serde_json::Value;
use std::{
    collections::{BTreeSet, HashMap},
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Default)]
pub struct NetEaseTrack {
    pub id: i64,
    pub name: String,
    pub artists: Vec<String>,
    pub cover_url: String,
    pub display_order: f64,
    pub random_order: f64,
    pub duration_seconds: f64,
}
pub fn owns(source: &str) -> bool {
    let source = source.to_ascii_lowercase();
    source == "cloudmusic.exe" || source.ends_with("\\cloudmusic.exe")
}
pub fn split_artists(artist: &str) -> Vec<String> {
    artist
        .split(['/', ',', '，', '、', '&', ';', '；'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}
fn text(v: &Value, key: &str) -> String {
    v.get(key)
        .map(|v| {
            v.as_str().map(str::to_owned).unwrap_or_else(|| {
                if v.is_number() {
                    v.to_string()
                } else {
                    String::new()
                }
            })
        })
        .unwrap_or_default()
}
fn number(v: &Value, key: &str) -> f64 {
    v.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}
fn parse_queue(v: &Value) -> Vec<NetEaseTrack> {
    v.get("list")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let track = entry.get("track")?;
            let id = text(track, "id").parse().ok()?;
            Some(NetEaseTrack {
                id,
                name: text(track, "name"),
                artists: track
                    .get("artists")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(|a| text(a, "name"))
                    .filter(|a| !a.is_empty())
                    .collect(),
                cover_url: track
                    .get("album")
                    .map(|a| text(a, "picUrl"))
                    .unwrap_or_default(),
                display_order: number(entry, "displayOrder"),
                random_order: number(entry, "randomOrder"),
                duration_seconds: number(track, "duration") / 1000.0,
            })
        })
        .collect()
}
/// SMTC can omit artists or publish only part of the credits. A song ID
/// is usable when all matching queue entries refer to the same recording.
pub fn exact_track<'a>(
    queue: &'a [NetEaseTrack],
    title: &str,
    artist: &str,
) -> Option<&'a NetEaseTrack> {
    if title.trim().is_empty() {
        return None;
    }
    let wanted: BTreeSet<_> = split_artists(artist)
        .into_iter()
        .map(|s| s.to_lowercase())
        .collect();
    let mut found = None;
    for track in queue {
        if track.id <= 0 || !track.name.trim().eq_ignore_ascii_case(title.trim()) {
            continue;
        }
        let artists: BTreeSet<_> = track
            .artists
            .iter()
            .map(|s| s.trim().to_lowercase())
            .collect();
        if !artists.contains(&artist.trim().to_lowercase()) && !wanted.is_subset(&artists) {
            continue;
        }
        if found.is_some_and(|last: &NetEaseTrack| last.id != track.id) {
            return None;
        }
        found = Some(track);
    }
    found
}
pub fn ordered(queue: &[NetEaseTrack], shuffle: bool) -> Vec<&NetEaseTrack> {
    let mut order: Vec<_> = queue.iter().collect();
    order.sort_by(|a, b| {
        (if shuffle {
            a.random_order
        } else {
            a.display_order
        })
        .total_cmp(&if shuffle {
            b.random_order
        } else {
            b.display_order
        })
    });
    order
}
fn explains(queue: &[NetEaseTrack], from: i64, to: i64) -> Option<bool> {
    let after = |shuffle| {
        let order = ordered(queue, shuffle);
        let mut matches = order
            .iter()
            .enumerate()
            .filter(|(_, track)| track.id == from);
        let (at, _) = matches.next()?;
        if matches.next().is_some() || order.iter().filter(|track| track.id == to).count() != 1 {
            return None;
        }
        if order.len() < 2 {
            return None;
        }
        Some(order[(at + 1) % order.len()].id)
    };
    let a = after(false) == Some(to);
    let b = after(true) == Some(to);
    if a == b {
        None
    } else {
        Some(b)
    }
}
pub fn route(queue: &[NetEaseTrack], from: i64, to: i64, shuffle: bool) -> Option<(bool, usize)> {
    let order = ordered(queue, shuffle);
    // A recording can occur more than once. Relative navigation needs one queue slot.
    let position = |id| {
        let mut matches = order.iter().enumerate().filter(|(_, track)| track.id == id);
        let (index, _) = matches.next()?;
        matches.next().is_none().then_some(index)
    };
    let i = position(from)?;
    let j = position(to)?;
    let n = order.len();
    let forward = (j + n - i) % n;
    let back = (i + n - j) % n;
    Some(if back <= forward {
        (false, back)
    } else {
        (true, forward)
    })
}
pub struct NetEase {
    pub queue: Vec<NetEaseTrack>,
    path: PathBuf,
    written: Option<std::time::SystemTime>,
    cache: PathBuf,
    pub shuffle: Option<bool>,
}
// Convert NetEase's millisecond line headers and inline word timings to our cached LRC.
fn yrc_as_lrc(source: &str) -> Option<String> {
    use std::fmt::Write;
    let mut out = String::new();
    let mut has_words = false;
    for line in source
        .lines()
        .map(|line| line.trim_start_matches('\u{feff}').trim())
    {
        let (ms, text) = if line.starts_with('{') {
            let Ok(meta) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            let (Some(time), Some(parts)) = (meta["t"].as_i64(), meta["c"].as_array()) else {
                continue;
            };
            (
                time.max(0) as u64,
                parts
                    .iter()
                    .filter_map(|part| part["tx"].as_str())
                    .collect::<String>(),
            )
        } else if let Some(row) = line.strip_prefix('[') {
            let (header, mut rest) = row.split_once(']')?;
            let (start, duration) = header.split_once(',')?;
            let ms = start.parse::<u32>().ok()?;
            duration.parse::<u32>().ok()?;
            let mut text = String::new();
            let mut timed = false;
            while let Some((preceding, after)) = rest.split_once('(') {
                text.push_str(preceding);
                if let Some((tag, tail)) = after.split_once(')') {
                    let mut values = tag.split(',');
                    if (0..3).all(|_| values.next().is_some_and(|v| v.parse::<u32>().is_ok()))
                        && values.next().is_none()
                    {
                        timed = true;
                        rest = tail;
                        continue;
                    }
                }
                text.push('(');
                rest = after;
            }
            text.push_str(rest);
            if !text.trim().is_empty() {
                if !timed {
                    return None;
                }
                has_words = true;
            }
            (u64::from(ms), text)
        } else {
            continue;
        };
        writeln!(
            out,
            "[{:02}:{:02}.{:03}]{}",
            ms / 60000,
            ms / 1000 % 60,
            ms % 1000,
            text
        )
        .ok()?;
    }
    has_words.then_some(out)
}

pub(super) fn translation_at(lines: &[TimedLyric], seconds: f64) -> Option<&str> {
    // LRC offsets can produce tiny floating-point differences for the same millisecond.
    let ms = (seconds * 1000.0).round() as i64;
    let i = lines
        .binary_search_by_key(&ms, |line| (line.seconds * 1000.0).round() as i64)
        .ok()?;
    let text = lines[i].text.trim();
    text.chars()
        .any(|c| matches!(c, '㐀'..='鿿' | '豈'..='﫿' | '\u{20000}'..='\u{2FA1F}'))
        .then_some(text)
}

fn lyric_words(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn synced_lyrics(response: &[u8]) -> Option<Vec<TimedLyric>> {
    let json: Value = serde_json::from_slice(response).ok()?;
    if json["code"] != 200 || json["nolyric"] == true || json["uncollected"] == true {
        return None;
    }
    let lrc = |key: &str| {
        json[key]["lyric"]
            .as_str()
            .map(parse_lrc)
            .unwrap_or_default()
    };
    let regular = lrc("lrc");
    let regular_translation = lrc("tlyric");
    let words = json["yrc"]["lyric"]
        .as_str()
        .and_then(yrc_as_lrc)
        .map(|lrc| parse_lrc(&lrc))
        .filter(|lines| !lines.is_empty());
    let mut by_words = HashMap::new();
    let (mut lines, translation) = if let Some(words) = words {
        // Ordinary translations may follow a different recording timeline. Use a
        // matching original sentence only when it has an unambiguous translation.
        for line in &regular {
            if let Some(translated) = translation_at(&regular_translation, line.seconds) {
                let key = lyric_words(&line.text);
                if !key.is_empty() {
                    by_words
                        .entry(key)
                        .and_modify(|old| {
                            if *old != Some(translated) {
                                *old = None;
                            }
                        })
                        .or_insert(Some(translated));
                }
            }
        }
        (words, lrc("ytlrc"))
    } else {
        (regular, regular_translation.clone())
    };
    for line in &mut lines {
        if line.text.is_empty() {
            continue;
        }
        let translated = translation_at(&translation, line.seconds).or_else(|| {
            if by_words.is_empty() {
                return None;
            }
            by_words.get(&lyric_words(&line.text)).copied().flatten()
        });
        if let Some(text) = translated.filter(|text| *text != line.text) {
            line.text.push('\n');
            line.text.push_str(text);
        }
    }
    (!lines.is_empty()).then_some(lines)
}

impl NetEase {
    pub fn new(data: &Path) -> Self {
        let local = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_default();
        Self {
            queue: vec![],
            path: local.join("NetEase/CloudMusic/webdata/file/playingList"),
            written: None,
            cache: data.join("lyrics/netease"),
            shuffle: None,
        }
    }
    pub fn refresh(&mut self) -> bool {
        let loaded = (|| {
            // Open even when the timestamp is unchanged. The player can hold
            // the file exclusively while rebuilding its queue.
            let file = fs::File::open(&self.path).ok()?;
            let metadata = file.metadata().ok()?;
            let at = metadata.modified().ok()?;
            if Some(at) == self.written {
                return Some(None);
            }
            if metadata.len() > 32 * 1024 * 1024 {
                return None;
            }
            let json = std::io::read_to_string(file).ok()?;
            let value: Value = serde_json::from_str(json.trim_start_matches('\u{feff}')).ok()?;
            value.get("list")?.as_array()?;
            Some(Some((at, parse_queue(&value))))
        })();
        match loaded {
            Some(None) => false,
            Some(Some((at, queue))) => {
                // The player also rewrites this file to advance its cursor. Only
                // changes affecting identity or order invalidate a route in flight.
                let changed = self.written.is_none()
                    || self.queue.len() != queue.len()
                    || self.queue.iter().zip(&queue).any(|(a, b)| {
                        a.id != b.id
                            || a.name != b.name
                            || a.artists != b.artists
                            || a.display_order != b.display_order
                            || a.random_order != b.random_order
                    });
                if changed {
                    self.shuffle = None;
                }
                self.queue = queue;
                self.written = Some(at);
                changed
            }
            None => {
                // Do not route using a stale queue. The next regular poll
                // retries even when the player has not changed the timestamp.
                self.queue.clear();
                self.shuffle = None;
                self.written = None;
                false
            }
        }
    }
    pub fn observe_change(
        &mut self,
        from_title: &str,
        from_artist: &str,
        to_title: &str,
        to_artist: &str,
    ) {
        if let (Some(a), Some(b)) = (
            exact_track(&self.queue, from_title, from_artist),
            exact_track(&self.queue, to_title, to_artist),
        ) {
            if let Some(s) = explains(&self.queue, a.id, b.id) {
                self.shuffle = Some(s)
            }
        }
    }
    pub fn target_id(&self, track: &super::CoverTrack) -> Option<i64> {
        let matched = exact_track(&self.queue, &track.title, &track.artist)?.id;
        track
            .netease_id
            .is_none_or(|id| id == matched)
            .then_some(matched)
    }
    pub fn next_id(&self, from: i64, forward: bool) -> Option<i64> {
        let next = |shuffle| {
            let order = ordered(&self.queue, shuffle);
            let at = order.iter().position(|track| track.id == from)?;
            let to = if forward {
                (at + 1) % order.len()
            } else {
                (at + order.len() - 1) % order.len()
            };
            Some(order[to].id)
        };
        if let Some(shuffle) = self.shuffle {
            return next(shuffle);
        }
        let sequential = next(false)?;
        (next(true) == Some(sequential)).then_some(sequential)
    }
    pub fn route_to(&self, from: i64, to: i64) -> Option<(bool, usize)> {
        if let Some(shuffle) = self.shuffle {
            return route(&self.queue, from, to, shuffle);
        }
        let sequence = route(&self.queue, from, to, false)?;
        let random = route(&self.queue, from, to, true)?;
        (sequence == random && (sequence.1 == 0 || self.next_id(from, sequence.0).is_some()))
            .then_some(sequence)
    }
    pub fn guess_order(&mut self, history: &[(NetEaseTrack, i64)]) {
        if self.shuffle.is_some() {
            return;
        }
        let since = self
            .written
            .and_then(|v| v.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let (mut sequence, mut shuffle) = (0, 0);
        for i in (1..history.len()).rev() {
            if history[i].1 <= since {
                continue;
            }
            match explains(&self.queue, history[i].0.id, history[i - 1].0.id) {
                Some(true) => shuffle += 1,
                Some(false) => sequence += 1,
                None => {}
            }
        }
        if sequence != shuffle {
            self.shuffle = Some(shuffle > sequence)
        }
    }
    pub fn lyrics(&self, id: i64) -> Vec<TimedLyric> {
        let bilingual = self.cache.join(format!("{id}.bilingual.json"));
        if let Some(lines) = fs::read(&bilingual)
            .ok()
            .and_then(|data| synced_lyrics(&data))
        {
            return lines;
        }
        let fetch = |path: &str, cache: &Path| {
            let bytes = super::http::get("music.163.com", path, 512 * 1024)?;
            let lines = synced_lyrics(&bytes)?;
            let _ = fs::create_dir_all(&self.cache);
            let temp = cache.with_extension(format!(
                "{}.{:?}.tmp",
                std::process::id(),
                std::thread::current().id()
            ));
            if fs::write(&temp, bytes).is_ok()
                && crate::platform::replace_file(&temp, cache).is_err()
            {
                let _ = fs::remove_file(temp);
            }
            Some(lines)
        };
        let fallback = self.cache.join(format!("{id}.bilingual-legacy.json"));
        fetch(
            &format!("/api/song/lyric/v1?id={id}&lv=-1&yv=-1&tv=-1&ytv=-1"),
            &bilingual,
        )
        .or_else(|| {
            fs::read(&fallback)
                .ok()
                .and_then(|data| synced_lyrics(&data))
        })
        .or_else(|| fetch(&format!("/api/song/lyric?id={id}&lv=-1&tv=-1"), &fallback))
        .or_else(|| {
            ["sync.lrc", "lrc"].iter().find_map(|ext| {
                fs::read_to_string(self.cache.join(format!("{id}.{ext}")))
                    .ok()
                    .map(|s| parse_lrc(&s))
                    .filter(|v| !v.is_empty())
            })
        })
        .unwrap_or_default()
    }
    pub fn read_history(&self, limit: usize) -> Vec<(NetEaseTrack, i64)> {
        let Some(local) = std::env::var_os("LOCALAPPDATA") else {
            return vec![];
        };
        let path = PathBuf::from(local).join("NetEase/CloudMusic/Library/webdb.dat");
        sqlite::query(
            &path,
            &format!(
                "select playtime, id, jsonStr from historyTracks order by playtime desc limit {}",
                limit.clamp(1, 300)
            ),
        )
        .into_iter()
        .filter_map(|row| {
            if row.len() < 3 {
                return None;
            }
            let id = row[1].parse::<i64>().ok()?;
            let track = serde_json::from_str::<Value>(&row[2]).ok()?;
            Some((
                NetEaseTrack {
                    id,
                    name: text(&track, "name"),
                    artists: track
                        .get("artists")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .map(|a| text(a, "name"))
                        .filter(|a| !a.is_empty())
                        .collect(),
                    cover_url: track
                        .get("album")
                        .map(|a| text(a, "picUrl"))
                        .unwrap_or_default(),
                    duration_seconds: number(&track, "duration") / 1000.0,
                    ..Default::default()
                },
                row[0].parse().unwrap_or(0),
            ))
        })
        .collect()
    }
}

pub fn cover_at(url: &str, side: u32) -> Option<String> {
    let uri = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let (host, path) = uri.split_once('/')?;
    let host = host.to_ascii_lowercase();
    if host != "126.net" && !host.ends_with(".126.net") {
        return None;
    }
    let path = path.split('?').next()?;
    Some(format!("https://{host}/{path}?param={side}y{side}"))
}

pub(super) mod sqlite {
    use std::{
        ffi::{c_void, CStr, CString},
        path::Path,
        sync::OnceLock,
    };
    type Db = *mut c_void;
    struct Api {
        open: unsafe extern "C" fn(*const i8, *mut Db, i32, *const i8) -> i32,
        timeout: unsafe extern "C" fn(Db, i32) -> i32,
        prepare: unsafe extern "C" fn(Db, *const i8, i32, *mut Db, *mut *const i8) -> i32,
        columns: unsafe extern "C" fn(Db) -> i32,
        step: unsafe extern "C" fn(Db) -> i32,
        text: unsafe extern "C" fn(Db, i32) -> *const i8,
        finalize: unsafe extern "C" fn(Db) -> i32,
        close: unsafe extern "C" fn(Db) -> i32,
        deserialize: Option<unsafe extern "C" fn(Db, *const i8, *mut u8, i64, i64, u32) -> i32>,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryW(name: *const u16) -> isize;
        fn GetProcAddress(module: isize, name: *const u8) -> *mut c_void;
    }
    static API: OnceLock<Option<Api>> = OnceLock::new();
    fn api() -> Option<&'static Api> {
        API.get_or_init(|| unsafe {
            let module = LoadLibraryW(
                "winsqlite3.dll\0"
                    .encode_utf16()
                    .collect::<Vec<_>>()
                    .as_ptr(),
            );
            if module == 0 {
                return None;
            }
            macro_rules! load {
                ($name:literal,$ty:ty) => {{
                    let p = GetProcAddress(module, concat!($name, "\0").as_ptr());
                    if p.is_null() {
                        return None;
                    }
                    std::mem::transmute::<*mut c_void, $ty>(p)
                }};
            }
            Some(Api {
                open: load!(
                    "sqlite3_open_v2",
                    unsafe extern "C" fn(*const i8, *mut Db, i32, *const i8) -> i32
                ),
                timeout: load!("sqlite3_busy_timeout", unsafe extern "C" fn(Db, i32) -> i32),
                prepare: load!(
                    "sqlite3_prepare_v2",
                    unsafe extern "C" fn(Db, *const i8, i32, *mut Db, *mut *const i8) -> i32
                ),
                columns: load!("sqlite3_column_count", unsafe extern "C" fn(Db) -> i32),
                step: load!("sqlite3_step", unsafe extern "C" fn(Db) -> i32),
                text: load!(
                    "sqlite3_column_text",
                    unsafe extern "C" fn(Db, i32) -> *const i8
                ),
                finalize: load!("sqlite3_finalize", unsafe extern "C" fn(Db) -> i32),
                close: load!("sqlite3_close_v2", unsafe extern "C" fn(Db) -> i32),
                deserialize: {
                    let p = GetProcAddress(module, c"sqlite3_deserialize".as_ptr().cast());
                    if p.is_null() {
                        None
                    } else {
                        Some(std::mem::transmute::<
                            *mut c_void,
                            unsafe extern "C" fn(Db, *const i8, *mut u8, i64, i64, u32) -> i32,
                        >(p))
                    }
                },
            })
        })
        .as_ref()
    }
    pub fn query(path: &Path, sql: &str) -> Vec<Vec<String>> {
        let Some(api) = api() else { return vec![] };
        let Ok(path) = CString::new(path.to_string_lossy().as_bytes()) else {
            return vec![];
        };
        let Ok(sql) = CString::new(sql) else {
            return vec![];
        };
        let mut rows = vec![];
        unsafe {
            let (mut db, mut statement) = (std::ptr::null_mut(), std::ptr::null_mut());
            if (api.open)(path.as_ptr(), &mut db, 1, std::ptr::null()) == 0 {
                (api.timeout)(db, 500);
                if (api.prepare)(db, sql.as_ptr(), -1, &mut statement, std::ptr::null_mut()) == 0 {
                    let columns = (api.columns)(statement);
                    while (api.step)(statement) == 100 {
                        let mut row = vec![];
                        for i in 0..columns {
                            let text = (api.text)(statement, i);
                            row.push(if text.is_null() {
                                String::new()
                            } else {
                                CStr::from_ptr(text).to_string_lossy().into_owned()
                            });
                        }
                        rows.push(row);
                        if rows.len() >= 300 {
                            break;
                        }
                    }
                }
            }
            if !statement.is_null() {
                (api.finalize)(statement);
            }
            if !db.is_null() {
                (api.close)(db);
            }
        }
        rows
    }

    /// Borrow a decoded database for a read-only in-memory query. SQLite never owns the buffer.
    pub fn query_memory(bytes: &mut [u8], sql: &str) -> Vec<Vec<String>> {
        if !bytes.starts_with(b"SQLite format 3\0") || bytes.len() > 32 * 1024 * 1024 {
            return vec![];
        }
        let Some(api) = api() else { return vec![] };
        let Some(deserialize) = api.deserialize else {
            return vec![];
        };
        let Ok(sql) = CString::new(sql) else {
            return vec![];
        };
        let mut rows = vec![];
        unsafe {
            let (mut db, mut statement) = (std::ptr::null_mut(), std::ptr::null_mut());
            if (api.open)(c":memory:".as_ptr(), &mut db, 6, std::ptr::null()) == 0
                && deserialize(
                    db,
                    c"main".as_ptr(),
                    bytes.as_mut_ptr(),
                    bytes.len() as i64,
                    bytes.len() as i64,
                    4,
                ) == 0
                && (api.prepare)(db, sql.as_ptr(), -1, &mut statement, std::ptr::null_mut()) == 0
            {
                let columns = (api.columns)(statement);
                while rows.len() < 300 && (api.step)(statement) == 100 {
                    rows.push(
                        (0..columns)
                            .map(|i| {
                                let text = (api.text)(statement, i);
                                if text.is_null() {
                                    String::new()
                                } else {
                                    CStr::from_ptr(text).to_string_lossy().into_owned()
                                }
                            })
                            .collect(),
                    );
                }
            }
            if !statement.is_null() {
                (api.finalize)(statement);
            }
            if !db.is_null() {
                (api.close)(db);
            }
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn word_timing_takes_priority_and_keeps_sung_parentheses() {
        let data = serde_json::json!({"code":200,
            "lrc":{"lyric":"[00:25.98]First line"},
            "yrc":{"lyric":"{\"t\":0,\"c\":[{\"tx\":\"Credits\"}]}\n[10860,1620](10860,700,0)First (11560,920,0)line (echo)\n[12790,1550](12790,1550,0)Next"}});
        let lines = synced_lyrics(&serde_json::to_vec(&data).unwrap()).unwrap();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].text, "Credits");
        assert_eq!(
            (lines[1].seconds, lines[1].text.as_str()),
            (10.86, "First line (echo)")
        );
        assert_eq!(super::super::lyrics::current_line(&lines, 12.789), 1);
        assert_eq!(super::super::lyrics::current_line(&lines, 12.790), 2);
    }

    #[test]
    fn missing_or_broken_word_timing_uses_the_regular_lyrics() {
        for word in [
            "",
            "{}",
            "[900,200]missing word timing",
            "[100,200](100,200,0)ok\n[broken]",
        ] {
            let data = serde_json::json!({"code":200,"lrc":{"lyric":"[00:01.25]Line"},"yrc":{"lyric":word}});
            let lines = synced_lyrics(&serde_json::to_vec(&data).unwrap()).unwrap();
            assert_eq!(lines[0].seconds, 1.25);
        }
    }

    #[test]
    fn bilingual_rows_keep_the_original_timeline() {
        let mut data = serde_json::json!({"code":200,
            "lrc":{"lyric":"[00:01]First line\n[00:02]Second line\n[00:03]Third line"},
            "tlyric":{"lyric":"[00:01]第一句\n[00:01.8]多余的译文\n[00:02]第二句"},
        });
        let decode = |j: &Value| synced_lyrics(&serde_json::to_vec(j).unwrap()).unwrap();
        let normal = decode(&data);
        assert_eq!(normal.len(), 3);
        assert_eq!(normal[0].text, "First line\n第一句");
        assert_eq!(normal[2].text, "Third line");
        data["yrc"] = serde_json::json!({"lyric":"[10000,500](10000,500,0)First line!\n[11000,500](11000,500,0)Second line\n[12000,500](12000,500,0)Third line"});
        data["ytlrc"] = serde_json::json!({"lyric":"[00:10]逐字版第一句"});
        let words = decode(&data);
        assert_eq!(words.len(), 3);
        assert_eq!(words[0].text, "First line!\n逐字版第一句");
        assert_eq!(
            (words[1].seconds, words[1].text.as_str()),
            (11.0, "Second line\n第二句")
        );
        assert_eq!(words[2].text, "Third line");

        data["lrc"] = serde_json::json!({"lyric":"[00:01]Second line\n[00:02]Second line"});
        assert_eq!(decode(&data)[1].text, "Second line");
    }

    #[test]
    fn partial_or_missing_credits_still_identify_one_recording() {
        let a = NetEaseTrack {
            id: 1,
            name: "Song".into(),
            artists: vec!["A".into(), "B".into()],
            ..Default::default()
        };
        assert_eq!(
            exact_track(std::slice::from_ref(&a), "Song", "A")
                .unwrap()
                .id,
            1
        );
        assert_eq!(
            exact_track(std::slice::from_ref(&a), "Song", "")
                .unwrap()
                .id,
            1
        );
        assert!(exact_track(std::slice::from_ref(&a), "Song", "Other").is_none());
        assert!(exact_track(&[a.clone()], "Song", "B/A").is_some());
        let mut b = a.clone();
        b.id = 2;
        let ambiguous = [a, b];
        for artist in ["A/B", "A", ""] {
            assert!(exact_track(&ambiguous, "Song", artist).is_none());
        }
    }
    #[test]
    fn shortest_route_wraps() {
        let q: Vec<_> = (0..8)
            .map(|i| NetEaseTrack {
                id: i,
                display_order: i as f64,
                ..Default::default()
            })
            .collect();
        assert_eq!(route(&q, 0, 7, false), Some((false, 1)));
    }
    #[test]
    fn learned_shuffle_uses_the_same_unique_recording_as_navigation() {
        let mut source = NetEase::new(Path::new("."));
        source.queue = (0..10)
            .map(|i| NetEaseTrack {
                id: i + 1,
                name: format!("Song{i}"),
                artists: vec!["A".into(), "B".into()],
                display_order: i as f64,
                random_order: ((i * 3) % 10) as f64,
                ..Default::default()
            })
            .collect();
        assert!(source.route_to(1, 8).is_none());
        source.observe_change("Song0", "A", "Song7", "Unreported");
        assert_eq!(source.shuffle, None);
        source.observe_change("Song0", "A", "Song7", "A");
        assert_eq!(source.shuffle, Some(true));
        assert_eq!(source.route_to(1, 8), Some((true, 1)));
        source.observe_change("Song0", "A", "Song1", "A");
        assert_eq!(source.shuffle, Some(false));
        assert_eq!(source.route_to(1, 8), Some((false, 3)));
    }

    #[test]
    fn a_locked_queue_is_unavailable_and_reloaded_without_a_new_timestamp() {
        use std::os::windows::fs::OpenOptionsExt;
        let folder = std::env::temp_dir().join(format!("im-queue-lock-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let mut source = NetEase::new(&folder);
        source.path = folder.join("playingList");
        fs::write(
            &source.path,
            r#"{"list":[{"track":{"id":1,"name":"old"}}]}"#,
        )
        .unwrap();
        assert!(source.refresh());
        fs::write(
            &source.path,
            r#"{"list":[{"track":{"id":2,"name":"new"}}]}"#,
        )
        .unwrap();
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&source.path)
            .unwrap();
        assert!(!source.refresh());
        assert!(source.queue.is_empty());
        drop(lock);
        assert!(source.refresh());
        assert_eq!(source.queue[0].id, 2);
        assert!(!source.refresh());
        source.shuffle = Some(true);
        fs::write(
            &source.path,
            r#"{"index":0,"list":[{"track":{"id":2,"name":"new","duration":3000}}]}"#,
        )
        .unwrap();
        source.written = Some(std::time::UNIX_EPOCH);
        assert!(!source.refresh());
        assert_eq!(source.shuffle, Some(true));
        assert_eq!(source.queue[0].duration_seconds, 3.0);
        fs::write(
            &source.path,
            r#"{"list":[{"randomOrder":2,"track":{"id":2,"name":"new"}}]}"#,
        )
        .unwrap();
        source.written = Some(std::time::UNIX_EPOCH);
        assert!(source.refresh());
        assert_eq!(source.shuffle, None);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn duplicate_recording_slots_are_ambiguous_even_with_a_known_id() {
        let track = |id, display_order| NetEaseTrack {
            id,
            display_order,
            ..Default::default()
        };
        let queue = vec![track(1, 0.0), track(2, 1.0), track(1, 2.0)];
        assert!(route(&queue, 1, 2, false).is_none());
        assert!(route(&queue, 2, 1, false).is_none());
    }
}
