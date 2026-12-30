//! Read-only KuGou recent history and the client's configured KRC lyric cache.
//! Database layout was verified against KuGou 20.1.01.27691. No audio keys are queried.
use super::{
    lyrics::TimedLyric,
    player_library::{Library, Track},
};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

const MAX_DB: u64 = 32 * 1024 * 1024;
const MAX_LYRIC: usize = 512 * 1024;
const KRC_KEY: [u8; 16] = [
    0x40, 0x47, 0x61, 0x77, 0x5e, 0x32, 0x74, 0x47, 0x51, 0x36, 0x31, 0x2d, 0xce, 0xd2, 0x6e, 0x69,
];

fn root() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("KuGou8"))
}
fn hash(value: &str) -> bool {
    value.len() == 32 && value.bytes().all(|c| c.is_ascii_hexdigit())
}
fn read_bounded(path: &Path, max: u64) -> Option<Vec<u8>> {
    let file = fs::File::open(path).ok()?;
    if file.metadata().ok()?.len() > max {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(max + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= max).then_some(bytes)
}

/// Only the client's explicitly configured lyric directory is searched, without recursion.
fn lyric_folder() -> Option<PathBuf> {
    let ini = root()?.join("KuGou.ini");
    let filename: Vec<u16> = ini
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let section: Vec<u16> = "LyricConfigSection\0".encode_utf16().collect();
    let key: Vec<u16> = "LyricPath\0".encode_utf16().collect();
    let mut output = vec![0u16; 32768];
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetPrivateProfileStringW(
            section: *const u16,
            key: *const u16,
            default: *const u16,
            output: *mut u16,
            size: u32,
            file: *const u16,
        ) -> u32;
    }
    let size = unsafe {
        GetPrivateProfileStringW(
            section.as_ptr(),
            key.as_ptr(),
            std::ptr::null(),
            output.as_mut_ptr(),
            output.len() as u32,
            filename.as_ptr(),
        )
    } as usize;
    if size == 0 || size >= output.len() - 1 {
        return None;
    }
    let path = PathBuf::from(String::from_utf16_lossy(&output[..size]));
    (path.is_absolute() && path.is_dir()).then_some(path)
}

fn cached_files() -> Vec<PathBuf> {
    lyric_folder()
        .and_then(|p| fs::read_dir(p).ok())
        .into_iter()
        .flatten()
        .take(4096)
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|s| s.eq_ignore_ascii_case("krc")))
        .collect()
}

fn cache_track(path: &Path) -> Option<Track> {
    let stem = path.file_stem()?.to_str()?;
    let (prefix, variant) = stem.rsplit_once('-')?;
    let (prefix, lyric_id) = prefix.rsplit_once('-')?;
    let (name, id) = prefix.rsplit_once('-')?;
    if !hash(id)
        || variant.is_empty()
        || !variant.bytes().all(|b| b.is_ascii_hexdigit())
        || lyric_id.is_empty()
        || !lyric_id.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let (artist, title) = name.split_once(" - ")?;
    if artist.trim().is_empty() || title.trim().is_empty() {
        return None;
    }
    Some(Track {
        id: id.to_ascii_lowercase(),
        qq_mid: None,
        title: title.trim().into(),
        artist: artist.trim().into(),
        cover_url: None,
        duration_seconds: 0.0,
    })
}

pub fn read_library() -> Library {
    let mut library = Library::default();
    // The cache is a metadata catalogue, never an inferred playback queue/history.
    library.catalog = cached_files()
        .iter()
        .filter_map(|p| cache_track(p))
        .collect();
    if let Some(mut bytes) = root()
        .and_then(|p| read_bounded(&p.join("RecentlyMusicV3.db"), MAX_DB))
        .and_then(decode_database)
    {
        library.history = super::netease::sqlite::query_memory(&mut bytes,
            "SELECT Hash, SongName, SingerName, FileDuration FROM CollectSongInfo WHERE LastPlayTime > 0 ORDER BY LastPlayTime DESC LIMIT 300")
            .into_iter().filter_map(history_track).collect();
    }
    library
}

fn history_track(row: Vec<String>) -> Option<Track> {
    if row.len() != 4 || !hash(&row[0]) || row[1].trim().is_empty() || row[2].trim().is_empty() {
        return None;
    }
    let duration = row[3].parse::<f64>().unwrap_or(0.0) / 1000.0;
    Some(Track {
        id: row[0].to_ascii_lowercase(),
        qq_mid: None,
        title: row[1].trim().into(),
        artist: row[2].trim().into(),
        cover_url: None,
        duration_seconds: if duration.is_finite() && duration >= 0.0 {
            duration
        } else {
            0.0
        },
    })
}

pub fn lyrics(track: &Track, timeline: f64) -> Vec<TimedLyric> {
    if !hash(&track.id) {
        return vec![];
    }
    let mut files: Vec<_> = cached_files()
        .into_iter()
        .filter_map(|path| {
            let cached = cache_track(&path)?;
            cached
                .id
                .eq_ignore_ascii_case(&track.id)
                .then_some((path, cached))
        })
        .collect();
    files.sort_by_key(|(p, _)| std::cmp::Reverse(fs::metadata(p).and_then(|m| m.modified()).ok()));
    let mut index = None;
    for (file, cached) in files {
        let Some(text) = read_bounded(&file, MAX_LYRIC as u64).and_then(|b| decode_krc(&b)) else {
            continue;
        };
        let matched = checked_krc(&text, track, &cached, timeline).or_else(|| {
            let rows = index.get_or_insert_with(|| lyric_index(&track.id));
            indexed_krc(&text, track, &cached, timeline, &file, rows)
        });
        if let Some(lines) = matched {
            return lines;
        }
    }
    vec![]
}

// Consult the client's own file assignment only if the ordinary KRC check failed.
// The ID has already been restricted to 32 hexadecimal digits by lyrics().
fn lyric_index(id: &str) -> Vec<Vec<String>> {
    let Some(mut bytes) = root()
        .and_then(|p| read_bounded(&p.join("KGMusicV3.db"), MAX_DB))
        .and_then(decode_database)
    else {
        return vec![];
    };
    super::netease::sqlite::query_memory(
        &mut bytes,
        &format!("SELECT LyricPath, KRCID, SongName, SingerNames, Duration FROM LyricInfo WHERE SongHash = '{id}' COLLATE NOCASE LIMIT 2"),
    )
}

fn indexed_krc(
    text: &str,
    track: &Track,
    cached: &Track,
    timeline: f64,
    file: &Path,
    rows: &[Vec<String>],
) -> Option<Vec<TimedLyric>> {
    let [row] = rows else { return None };
    let [name, lyric_id, title, artist, duration] = row.as_slice() else {
        return None;
    };
    // Never open a path from the database. Compare only the already loaded file.
    let id = file.file_stem()?.to_str()?.rsplit('-').nth(1)?;
    if name != file.file_name()?.to_str()? || id != lyric_id || id.parse::<u64>().ok()? == 0 {
        return None;
    }
    let song = label(&track.title);
    let singers = artist_set(&track.artist);
    if song.is_empty()
        || singers.is_empty()
        || label(title) != song
        || label(&cached.title) != song
        || artist_set(artist) != singers
        || artist_set(&cached.artist) != singers
    {
        return None;
    }
    let embedded = tag(text, "hash").unwrap_or("").trim();
    let ti = tag(text, "ti")?.trim();
    let ar = tag(text, "ar")?.trim();
    if !embedded.is_empty() && (!hash(embedded) || ti.is_empty() || ar.is_empty()) {
        return None;
    }
    if (!ti.is_empty() && label(ti) != song) || (!ar.is_empty() && artist_set(ar) != singers) {
        return None;
    }
    let mut shortest = f64::INFINITY;
    let mut longest = 0.0_f64;
    let krc_ms = tag(text, "total").filter(|s| !s.is_empty()).unwrap_or("0");
    for seconds in [
        timeline,
        track.duration_seconds,
        duration.parse::<u32>().ok()? as f64 / 1000.0,
        krc_ms.parse::<u32>().ok()? as f64 / 1000.0,
    ] {
        if seconds > 0.0 {
            shortest = shortest.min(seconds);
            longest = longest.max(seconds);
        }
    }
    let lines = parse_krc(text);
    if longest - shortest > 3.0 || lines.last()?.seconds > shortest + 3.0 {
        return None;
    }
    (!lines.is_empty()).then_some(lines)
}

fn label(value: &str) -> String {
    value
        .trim()
        .to_lowercase()
        .replace('（', "(")
        .replace('）', ")")
        .replace('：', ":")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace(" (", "(")
        .replace(") ", ")")
}

// The filename hash has already selected this track. Keep recording qualifiers such as Live.
fn checked_krc(
    text: &str,
    track: &Track,
    cached: &Track,
    timeline: f64,
) -> Option<Vec<TimedLyric>> {
    let embedded = tag(text, "hash").unwrap_or("").trim();
    let lines = parse_krc(text);
    let first = lines.first()?;
    if embedded.eq_ignore_ascii_case(&track.id) {
        return Some(lines);
    }
    let duration = if track.duration_seconds > 0.0 {
        track.duration_seconds
    } else {
        timeline
    };
    if duration > 0.0 && lines.last()?.seconds > duration + 3.0 {
        return None;
    }
    let title = label(&track.title);
    let artists = artist_set(&track.artist);
    if title.is_empty() || artists.is_empty() {
        return None;
    }
    let ti = tag(text, "ti")?.trim();
    let ar = tag(text, "ar")?.trim();
    let agrees = |name: &str, singer: &str| label(name) == title && artist_set(singer) == artists;
    if embedded.is_empty() && ti.is_empty() && ar.is_empty() {
        // A few KRCs put both credits in the opening timed line, leaving empty tags.
        let (a, b) = first.text.lines().next()?.split_once(" - ")?;
        return (first.seconds <= 5.0
            && agrees(&cached.title, &cached.artist)
            && (agrees(a, b) || agrees(b, a)))
        .then_some(lines);
    }
    if !agrees(ti, ar) {
        return None;
    }
    if !embedded.is_empty() {
        // A conflicting hash needs independent history or a KRC duration confirmed by SMTC.
        if !hash(embedded)
            || !duration.is_finite()
            || duration <= 0.0
            || !agrees(&cached.title, &cached.artist)
        {
            return None;
        }
        let total = tag(text, "total")
            .filter(|s| !s.is_empty())
            .unwrap_or("0")
            .parse::<u32>()
            .ok()? as f64
            / 1000.0;
        if (total == 0.0 && track.duration_seconds <= 0.0)
            || (total > 0.0 && (total - duration).abs() > 3.0)
        {
            return None;
        }
    }
    Some(lines)
}

fn tag<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let prefix = format!("[{name}:");
    text.lines().find_map(|line| {
        line.trim_start_matches('\u{feff}')
            .strip_prefix(&prefix)?
            .strip_suffix(']')
    })
}
fn artist_set(value: &str) -> std::collections::BTreeSet<String> {
    super::netease::split_artists(value)
        .into_iter()
        .map(|a| label(&a))
        .collect()
}
fn decode_krc(bytes: &[u8]) -> Option<String> {
    if bytes.len() > MAX_LYRIC || !bytes.starts_with(b"krc1") {
        return None;
    }
    let compressed: Vec<_> = bytes[4..]
        .iter()
        .enumerate()
        .map(|(i, b)| b ^ KRC_KEY[i % 16])
        .collect();
    let mut text = String::new();
    flate2::read::ZlibDecoder::new(compressed.as_slice())
        .take(MAX_LYRIC as u64 + 1)
        .read_to_string(&mut text)
        .ok()?;
    (text.len() <= MAX_LYRIC).then_some(text)
}

fn parse_krc(text: &str) -> Vec<TimedLyric> {
    let offset = tag(text, "offset")
        .and_then(|v| v.parse::<i32>().ok())
        .unwrap_or(0) as f64
        / 1000.0;
    let mut lines = Vec::new();
    let mut timed_rows = 0;
    for line in text.lines() {
        let Some((stamp, words)) = line.strip_prefix('[').and_then(|s| s.split_once(']')) else {
            continue;
        };
        let Some((start, duration)) = stamp.split_once(',') else {
            continue;
        };
        timed_rows += 1;
        let (Ok(start), Ok(_)) = (start.parse::<u32>(), duration.parse::<u32>()) else {
            continue;
        };
        let mut body = String::new();
        let mut rest = words;
        let mut valid = true;
        while !rest.is_empty() {
            let Some((timing, tail)) = rest.strip_prefix('<').and_then(|s| s.split_once('>'))
            else {
                valid = false;
                break;
            };
            let parts: Vec<_> = timing.split(',').collect();
            if parts.len() != 3 || parts.iter().any(|p| p.parse::<u32>().is_err()) {
                valid = false;
                break;
            }
            let end = tail.find('<').unwrap_or(tail.len());
            body.push_str(&tail[..end]);
            rest = &tail[end..];
        }
        if valid && !body.trim().is_empty() {
            lines.push(TimedLyric {
                seconds: (start as f64 / 1000.0 - offset).max(0.0),
                text: body.trim().into(),
            });
        }
    }
    if !lines.is_empty() && timed_rows == lines.len() {
        if let Some(encoded) = tag(text, "language").filter(|s| !s.is_empty()) {
            append_translations(encoded, &mut lines);
        }
    }
    lines.sort_by(|a, b| a.seconds.total_cmp(&b.seconds));
    lines
}

fn append_translations(encoded: &str, lines: &mut [TimedLyric]) {
    let Some(payload) = STANDARD
        .decode(encoded)
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
    else {
        return;
    };
    let Some(content) = payload["content"].as_array() else {
        return;
    };
    // KRC type 0 is phonetic transcription. Only a complete type 1 track has
    // a one-to-one mapping to the original rows, before they are time-sorted.
    let mut tracks = content.iter().filter(|c| c["type"] == 1);
    let Some(rows) = tracks.next().and_then(|t| t["lyricContent"].as_array()) else {
        return;
    };
    if tracks.next().is_some() || rows.len() != lines.len() {
        return;
    }
    for (line, row) in lines.iter_mut().zip(rows) {
        let Some([value]) = row.as_array().map(Vec::as_slice) else {
            continue;
        };
        let Some(translation) = value.as_str().map(str::trim) else {
            continue;
        };
        if translation != line.text
            && translation
                .chars()
                .any(|c| matches!(c, '㐀'..='鿿' | '豈'..='﫿'))
        {
            line.text.push('\n');
            line.text.push_str(translation);
        }
    }
}

// KuGou's 1024-byte page format uses MD5-derived AES-CBC keys and IVs.
// Format reference: unlock-music pc_kugou_db, independently checked on local metadata DBs.
fn decode_database(mut bytes: Vec<u8>) -> Option<Vec<u8>> {
    if bytes.len() < 1024 || bytes.len() as u64 > MAX_DB || bytes.len() % 1024 != 0 {
        return None;
    }
    if bytes.starts_with(b"SQLite format 3\0") {
        return Some(bytes);
    }
    if bytes[16..24] != [4, 0, 1, 1, 0, 64, 32, 32] {
        return None;
    }
    let crypto = Crypto::new()?;
    const MASTER: [u8; 16] = [
        0x1d, 0x61, 0x31, 0x45, 0xb2, 0x47, 0xbf, 0x7f, 0x3d, 0x18, 0x96, 0x72, 0x14, 0x4f, 0xe4,
        0xbf,
    ];
    for (index, page) in bytes.chunks_exact_mut(1024).enumerate() {
        let number = index as u32 + 1;
        let mut input = Vec::from(MASTER);
        input.extend_from_slice(&number.to_le_bytes());
        input.extend_from_slice(b"sAlT");
        let key = crypto.md5(&input)?;
        let mut seed = number + 1;
        let mut iv_input = Vec::with_capacity(16);
        for _ in 0..4 {
            seed = seed
                .wrapping_mul(0x9ef4)
                .wrapping_sub((seed / 0xce26).wrapping_mul(0x7fffff07));
            if seed & 0x80000000 != 0 {
                seed = seed.wrapping_add(0x7fffff07);
            }
            iv_input.extend_from_slice(&seed.to_le_bytes());
        }
        let iv = crypto.md5(&iv_input)?;
        if index == 0 {
            let expected: [u8; 8] = page[16..24].try_into().ok()?;
            page.copy_within(8..16, 16);
            crypto.decrypt(&mut page[16..], &key, &iv)?;
            if page[16..24] != expected {
                return None;
            }
            page[..16].copy_from_slice(b"SQLite format 3\0");
        } else {
            crypto.decrypt(page, &key, &iv)?;
        }
    }
    Some(bytes)
}

#[link(name = "bcrypt")]
unsafe extern "system" {
    fn BCryptOpenAlgorithmProvider(
        handle: *mut isize,
        name: *const u16,
        provider: *const u16,
        flags: u32,
    ) -> i32;
    fn BCryptCloseAlgorithmProvider(handle: isize, flags: u32) -> i32;
    fn BCryptSetProperty(
        handle: isize,
        name: *const u16,
        input: *const u8,
        len: u32,
        flags: u32,
    ) -> i32;
    fn BCryptHash(
        handle: isize,
        secret: *const u8,
        secret_len: u32,
        input: *const u8,
        len: u32,
        output: *mut u8,
        size: u32,
    ) -> i32;
    fn BCryptGenerateSymmetricKey(
        handle: isize,
        key: *mut isize,
        object: *mut u8,
        object_len: u32,
        secret: *const u8,
        size: u32,
        flags: u32,
    ) -> i32;
    fn BCryptDecrypt(
        key: isize,
        input: *const u8,
        size: u32,
        padding: *const std::ffi::c_void,
        iv: *mut u8,
        iv_size: u32,
        output: *mut u8,
        output_size: u32,
        result: *mut u32,
        flags: u32,
    ) -> i32;
    fn BCryptDestroyKey(key: isize) -> i32;
}
struct Algorithm(isize);
impl Drop for Algorithm {
    fn drop(&mut self) {
        unsafe {
            BCryptCloseAlgorithmProvider(self.0, 0);
        }
    }
}
struct Crypto {
    aes: Algorithm,
    md5: Algorithm,
}
impl Crypto {
    fn new() -> Option<Self> {
        fn open(name: &str) -> Option<Algorithm> {
            let wide: Vec<_> = name.encode_utf16().chain(Some(0)).collect();
            let mut handle = 0;
            (unsafe {
                BCryptOpenAlgorithmProvider(&mut handle, wide.as_ptr(), std::ptr::null(), 0)
            } >= 0)
                .then_some(Algorithm(handle))
        }
        let aes = open("AES")?;
        let md5 = open("MD5")?;
        let property: Vec<_> = "ChainingMode\0".encode_utf16().collect();
        let value: Vec<_> = "ChainingModeCBC\0".encode_utf16().collect();
        if unsafe {
            BCryptSetProperty(
                aes.0,
                property.as_ptr(),
                value.as_ptr().cast(),
                (value.len() * 2) as u32,
                0,
            )
        } < 0
        {
            return None;
        }
        Some(Self { aes, md5 })
    }
    fn md5(&self, input: &[u8]) -> Option<[u8; 16]> {
        let mut output = [0; 16];
        (unsafe {
            BCryptHash(
                self.md5.0,
                std::ptr::null(),
                0,
                input.as_ptr(),
                input.len() as u32,
                output.as_mut_ptr(),
                16,
            )
        } >= 0)
            .then_some(output)
    }
    fn decrypt(&self, bytes: &mut [u8], secret: &[u8; 16], iv: &[u8; 16]) -> Option<()> {
        let mut key = 0;
        if unsafe {
            BCryptGenerateSymmetricKey(
                self.aes.0,
                &mut key,
                std::ptr::null_mut(),
                0,
                secret.as_ptr(),
                16,
                0,
            )
        } < 0
        {
            return None;
        }
        let mut iv = *iv;
        let mut count = 0;
        let status = unsafe {
            BCryptDecrypt(
                key,
                bytes.as_ptr(),
                bytes.len() as u32,
                std::ptr::null(),
                iv.as_mut_ptr(),
                16,
                bytes.as_mut_ptr(),
                bytes.len() as u32,
                &mut count,
                0,
            )
        };
        unsafe {
            BCryptDestroyKey(key);
        }
        (status >= 0 && count as usize == bytes.len()).then_some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn krc_offsets_and_word_timing() {
        let lines=parse_krc("[offset:500]\n[2000,800]<0,300,0>世<300,500,0>界\n[1000,500]<0,500,0>你好\n[3000,10]broken");
        assert_eq!(
            lines,
            vec![
                TimedLyric {
                    seconds: 0.5,
                    text: "你好".into()
                },
                TimedLyric {
                    seconds: 1.5,
                    text: "世界".into()
                }
            ]
        );
    }
    #[test]
    fn cache_identity_is_not_a_title_search() {
        let t = cache_track(Path::new(
            "A-B - Song-Name-0123456789abcdef0123456789abcdef-123-00000000.krc",
        ))
        .unwrap();
        assert_eq!(t.artist, "A-B");
        assert_eq!(t.title, "Song-Name");
        assert!(cache_track(Path::new("A - Song-invalid-123-00000000.krc")).is_none());
    }
    #[test]
    fn differing_krc_hash_requires_independent_history_and_consistent_timing() {
        let cached = cache_track(Path::new(
            "A、B - 晴天 (Live)-0123456789abcdef0123456789abcdef-123-00000000.krc",
        ))
        .unwrap();
        let history = Track {
            duration_seconds: 200.0,
            ..cached.clone()
        };
        let text = "[hash:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb]\n[ti:晴天（Live）]\n[ar:B/A]\n[total:200000]\n[190000,500]<0,500,0>好";
        assert!(checked_krc(text, &history, &cached, 0.0).is_some());
        assert!(checked_krc(text, &cached, &cached, 0.0).is_none());
        assert!(checked_krc(text, &cached, &cached, 201.0).is_some());
        assert!(checked_krc(text, &cached, &cached, 210.0).is_none());
        let untimed = text.replace("200000", "0");
        assert!(checked_krc(&untimed, &cached, &cached, 200.0).is_none());
        let empty = text.replace("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "");
        assert!(checked_krc(&empty, &cached, &cached, 0.0).is_some());
        let credits = "[hash:]\n[ar:]\n[ti:]\n[0,500]<0,500,0>晴天 (Live) - B/A";
        assert!(checked_krc(credits, &cached, &cached, 0.0).is_some());
        assert!(checked_krc(&credits.replace("B/A", "B"), &cached, &cached, 0.0).is_none());
        for wrong in [
            text.replace("（Live）", ""),
            text.replace("B/A", "B"),
            text.replace("200000", "240000"),
            text.replace("190000", "210000"),
            text.replace("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "broken"),
        ] {
            assert!(checked_krc(&wrong, &history, &cached, 0.0).is_none());
        }
        let other = Track {
            title: "晴天".into(),
            ..cached
        };
        assert!(checked_krc(text, &history, &other, 0.0).is_none());
    }
    #[test]
    fn client_index_requires_a_unique_consistent_assignment() {
        let name = "A - Song-0123456789abcdef0123456789abcdef-123-0000.krc";
        let file = Path::new(name);
        let track = cache_track(file).unwrap();
        let row = [name, "123", "Song", "A", "180000"]
            .map(String::from)
            .to_vec();
        let text = "[hash:]\n[ar:]\n[ti:]\n[total:0]\n[150000,500]<0,500,0>词";
        let read = |txt: &str, rows: &[Vec<String>], timeline| {
            indexed_krc(txt, &track, &track, timeline, file, rows)
        };
        let rows = std::slice::from_ref(&row);
        assert!(checked_krc(text, &track, &track, 180.0).is_none());
        assert!(read(text, rows, 180.0).is_some());
        assert!(read(text, &[], 180.0).is_none());
        assert!(read(text, &[row.clone(), row.clone()], 180.0).is_none());
        assert!(read(text, rows, 185.0).is_none());
        assert!(read(&text.replace("total:0", "total:178000"), rows, 182.0).is_none());
        assert!(read(&text.replace("150000", "190000"), rows, 0.0).is_none());
        assert!(read(&text.replace("ti:", "ti:Song (Live)"), rows, 0.0).is_none());
        assert!(read(&text.replace("ar:", "ar:B"), rows, 0.0).is_none());
        let other = text.replace("hash:", "hash:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb");
        assert!(read(&other, rows, 0.0).is_none());
        let complete = other.replace("ti:", "ti:Song").replace("ar:", "ar:A");
        assert!(read(&complete, rows, 0.0).is_some());
        for (index, value) in ["../another.krc", "124", "Song (Live)", "B", "120000"]
            .iter()
            .enumerate()
        {
            let mut wrong = row.clone();
            wrong[index] = value.to_string();
            assert!(read(text, &[wrong], 0.0).is_none());
        }
    }
    #[test]
    fn translations_follow_original_rows_and_ignore_phonetic_tracks() {
        let input = "[2000,500]<0,500,0>second\n[1000,500]<0,500,0>first";
        let phonetic = serde_json::json!({"type":0,"lyricContent":[["音标"],["音标"]]});
        let translated = serde_json::json!({"type":1,"lyricContent":[["第二"],["第一"]]});
        let parse = |tracks: serde_json::Value, body: &str| {
            let value = serde_json::json!({"content":tracks});
            let payload = STANDARD.encode(value.to_string());
            parse_krc(&format!("[language:{payload}]\n{body}"))
        };
        let lines = parse(serde_json::json!([phonetic, translated]), input);
        assert_eq!(lines[0].text, "first\n第一");
        assert_eq!(lines[1].text, "second\n第二");
        for tracks in [
            serde_json::json!([phonetic]),
            serde_json::json!([translated, translated]),
            serde_json::json!([{"type":1,"lyricContent":[["仅一行"]]}]),
        ] {
            assert_eq!(parse(tracks, input), parse_krc(input));
        }
        let broken = format!("{input}\n[3000,500]broken");
        assert_eq!(
            parse(serde_json::json!([translated]), &broken),
            parse_krc(input)
        );
        assert_eq!(
            parse_krc(&format!("[language:???]\n{input}")),
            parse_krc(input)
        );
    }
    #[test]
    fn corrupt_and_oversized_krc_are_rejected() {
        assert!(decode_krc(b"krc1bad").is_none());
        assert!(decode_krc(b"not krc").is_none());
        assert!(decode_database(vec![0; 1024]).is_none());
    }
    #[test]
    fn compressed_krc_roundtrip_and_expansion_limit() {
        use std::io::Write;
        let pack = |text: &str| {
            let mut encoder =
                flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
            encoder.write_all(text.as_bytes()).unwrap();
            let mut bytes = b"krc1".to_vec();
            bytes.extend(
                encoder
                    .finish()
                    .unwrap()
                    .into_iter()
                    .enumerate()
                    .map(|(i, b)| b ^ KRC_KEY[i % 16]),
            );
            bytes
        };
        let text = "[hash:0123456789abcdef0123456789abcdef]\n[1000,100]<0,100,0>你好";
        assert_eq!(decode_krc(&pack(text)).as_deref(), Some(text));
        assert!(decode_krc(&pack(&"a".repeat(MAX_LYRIC + 1))).is_none());
    }
    #[test]
    fn windows_crypto_matches_md5_and_aes_cbc_vectors() {
        let crypto = Crypto::new().unwrap();
        assert_eq!(
            crypto.md5(b"abc").unwrap(),
            [
                0x90, 0x01, 0x50, 0x98, 0x3c, 0xd2, 0x4f, 0xb0, 0xd6, 0x96, 0x3f, 0x7d, 0x28, 0xe1,
                0x7f, 0x72
            ]
        );
        let key = [
            0x2b, 0x7e, 0x15, 0x16, 0x28, 0xae, 0xd2, 0xa6, 0xab, 0xf7, 0x15, 0x88, 0x09, 0xcf,
            0x4f, 0x3c,
        ];
        let iv = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
        let mut data = [
            0x76, 0x49, 0xab, 0xac, 0x81, 0x19, 0xb2, 0x46, 0xce, 0xe9, 0x8e, 0x9b, 0x12, 0xe9,
            0x19, 0x7d,
        ];
        crypto.decrypt(&mut data, &key, &iv).unwrap();
        assert_eq!(
            data,
            [
                0x6b, 0xc1, 0xbe, 0xe2, 0x2e, 0x40, 0x9f, 0x96, 0xe9, 0x3d, 0x7e, 0x11, 0x73, 0x93,
                0x17, 0x2a
            ]
        );
    }
    #[test]
    #[ignore = "reads installed KuGou metadata and lyric cache without playback commands"]
    fn installed_readonly_probe() {
        let library = read_library();
        let available = library
            .history
            .iter()
            .filter(|t| !lyrics(t, 0.0).is_empty())
            .count();
        println!(
            "KuGou history={} catalogue={} history_with_lyrics={available}",
            library.history.len(),
            library.catalog.len()
        );
        assert!(!library.history.is_empty());
        assert!(!library.catalog.is_empty());
        assert!(available > 0);
    }
}
