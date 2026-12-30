//! QQ Music's metadata-only qmlist64.db codec: MD5-derived fixed key, XXTEA per page.
//! Verified against DatabaseMgr 2261.16.53.00 and the installed database. No player DLL is loaded.
use super::super::{
    netease::sqlite,
    player_library::{Library, Track},
};
use std::{collections::HashMap, fs, path::PathBuf};

const LIMIT: usize = 32 * 1024 * 1024;
// MD5("@!)QQMusic(") as little-endian words; this is the shipped metadata codec, not an account key.
const KEY: [u32; 4] = [3620257826, 1348724636, 4052101906, 2077322043];

fn decrypt_page(bytes: &mut [u8]) {
    let mut words: Vec<u32> = bytes
        .chunks_exact(4)
        .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
        .collect();
    let n = words.len();
    if n < 2 {
        return;
    }
    let mut sum = (6 + 52 / n as u32).wrapping_mul(0x9e3779b9);
    let mut y = words[0];
    while sum != 0 {
        let e = (sum >> 2) & 3;
        for p in (0..n).rev() {
            let z = words[if p == 0 { n - 1 } else { p - 1 }];
            let mx = ((z >> 5) ^ (y << 2)).wrapping_add((y >> 3) ^ (z << 4))
                ^ (sum ^ y).wrapping_add(KEY[((p as u32 & 3) ^ e) as usize] ^ z);
            words[p] = words[p].wrapping_sub(mx);
            y = words[p];
        }
        sum = sum.wrapping_sub(0x9e3779b9);
    }
    for (b, w) in bytes.chunks_exact_mut(4).zip(words) {
        b.copy_from_slice(&w.to_le_bytes());
    }
}

fn decode(mut bytes: Vec<u8>) -> Option<Vec<u8>> {
    if bytes.len() < 512 || bytes.len() > LIMIT {
        return None;
    }
    // The observed version uses 1024-byte pages. Identify other valid page sizes by the
    // decrypted SQLite header, then require its own page size and page count to agree.
    let mut selected = None;
    for size in [1024usize, 512, 2048, 4096, 8192, 16384, 32768, 65536] {
        if bytes.len() < size || bytes.len() % size != 0 {
            continue;
        }
        let mut page = bytes[..size].to_vec();
        decrypt_page(&mut page);
        let header_size = u16::from_be_bytes([page[16], page[17]]) as usize;
        let header_size = if header_size == 1 { 65536 } else { header_size };
        if page.starts_with(b"SQLite format 3\0")
            && header_size == size
            && page[18] == 1
            && page[19] == 1
            && page[21..24] == [64, 32, 32]
            && u32::from_be_bytes(page[28..32].try_into().unwrap()) as usize == bytes.len() / size
        {
            selected = Some(size);
            break;
        }
    }
    let size = selected?;
    for page in bytes.chunks_exact_mut(size) {
        decrypt_page(page);
    }
    Some(bytes)
}

fn ids(text: &str) -> Option<Vec<u32>> {
    if text.len() > 16384 {
        return None;
    }
    if text.trim().is_empty() {
        return Some(vec![]);
    }
    text.split(',')
        .take(301)
        .map(|s| s.trim().parse::<u32>().ok().filter(|v| *v > 0))
        .collect()
}

fn cover(info: &str) -> Option<String> {
    let id = info.split('&').find_map(|s| s.strip_prefix("D="))?;
    if id.len() != 14 || !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    Some(format!(
        "https://y.gtimg.cn/music/photo_new/T002R800x800M000{id}.jpg"
    ))
}

// PublicInfo 0 is the song MID. The album and media identifiers are not song MIDs.
fn song_mid(info: &str) -> Option<String> {
    let mut mids = info.split('&').filter_map(|v| v.strip_prefix("0="));
    let mid = mids.next()?;
    (mids.next().is_none() && mid.len() == 14 && mid.bytes().all(|b| b.is_ascii_alphanumeric()))
        .then(|| mid.to_owned())
}

fn library(bytes: &mut [u8]) -> Library {
    let mut library = Library::default();
    let cats = sqlite::query_memory(
        bytes,
        "SELECT Cat_nCatID,Cat_textSongs FROM Cat WHERE Cat_nCatID IN (973,985)",
    );
    let list = |id: &str| -> Vec<u32> {
        let rows: Vec<_> = cats.iter().filter(|r| r.len() == 2 && r[0] == id).collect();
        if rows.len() != 1 {
            return vec![];
        }
        ids(&rows[0][1])
            .filter(|v| v.len() <= 300)
            .unwrap_or_default()
    };
    let queue = list("985");
    let history = list("973");
    let mut wanted = Vec::new();
    for id in queue.iter().chain(&history) {
        if !wanted.contains(id) && wanted.len() < 300 {
            wanted.push(*id);
        }
    }
    if wanted.is_empty() {
        return library;
    }
    let sql=format!("SELECT dwSigID,wcsTitle,wcsAuthor,nDuration,wcsPublicInfo FROM SongInfo WHERE dwSigID IN ({})",wanted.iter().map(u32::to_string).collect::<Vec<_>>().join(","));
    let mut tracks = HashMap::new();
    for row in sqlite::query_memory(bytes, &sql) {
        if row.len() != 5 || row[1].trim().is_empty() || row[2].trim().is_empty() {
            continue;
        }
        let Ok(id) = row[0].parse::<u32>() else {
            continue;
        };
        let Ok(duration) = row[3].parse::<u32>() else {
            continue;
        };
        if duration > 86400 {
            continue;
        }
        tracks.insert(
            id,
            Track {
                id: format!("song:{id}"),
                qq_mid: song_mid(&row[4]),
                title: row[1].clone(),
                artist: row[2].clone(),
                duration_seconds: duration as f64,
                cover_url: cover(&row[4]),
            },
        );
    }
    // Never shorten a queue with missing rows; doing so changes next/previous semantics.
    if queue.iter().all(|id| tracks.contains_key(id)) {
        library.queue = queue
            .iter()
            .filter_map(|id| tracks.get(id).cloned())
            .collect();
    }
    library.history = history
        .iter()
        .filter_map(|id| tracks.get(id).cloned())
        .collect();
    library
}

pub(super) fn read() -> Library {
    let Some(appdata) = std::env::var_os("APPDATA") else {
        return Library::default();
    };
    let path = PathBuf::from(appdata).join("Tencent/QQMusic/qmlist64.db");
    let Ok(before) = fs::metadata(&path) else {
        return Library::default();
    };
    if before.len() > LIMIT as u64 {
        return Library::default();
    }
    // A live rollback journal means the file may describe an unfinished transaction.
    if fs::metadata(path.with_file_name("qmlist64.db-journal")).is_ok_and(|m| m.len() > 0) {
        return Library::default();
    }
    let Ok(raw) = fs::read(&path) else {
        return Library::default();
    };
    let Ok(after) = fs::metadata(&path) else {
        return Library::default();
    };
    if before.len() != after.len() || before.modified().ok() != after.modified().ok() {
        return Library::default();
    }
    if fs::metadata(path.with_file_name("qmlist64.db-journal")).is_ok_and(|m| m.len() > 0) {
        return Library::default();
    }
    let Some(mut bytes) = decode(raw) else {
        return Library::default();
    };
    library(&mut bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_invalid_database_and_playlist_ids() {
        assert!(decode(vec![0; 1024]).is_none());
        assert!(decode(vec![0; LIMIT + 1]).is_none());
        assert_eq!(ids("2,7,1"), Some(vec![2, 7, 1]));
        assert!(ids("1,x,2").is_none());
        assert!(ids("1,0,2").is_none());
        assert_eq!(
            cover("D=001D7fUF1KOwQx&E=extra"),
            Some("https://y.gtimg.cn/music/photo_new/T002R800x800M000001D7fUF1KOwQx.jpg".into())
        );
        assert!(cover("D=../elsewhere").is_none());
        assert_eq!(
            song_mid("3=003Qui1q2u1Zho&0=0039MnYb0qxYhV&D=000MkMni19ClKG").as_deref(),
            Some("0039MnYb0qxYhV")
        );
        assert!(song_mid("0=../elsewhere").is_none());
        assert!(song_mid("0=0039MnYb0qxYhV&0=003Qui1q2u1Zho").is_none());
    }
    #[test]
    fn metadata_xxtea_known_vector() {
        let mut bytes = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
        decrypt_page(&mut bytes);
        assert_eq!(
            bytes,
            [
                0x06, 0xd6, 0xd1, 0xfa, 0xb4, 0x67, 0x3a, 0x43, 0x12, 0x7c, 0x3b, 0x3d, 0x27, 0x35,
                0x30, 0x41
            ]
        );
    }
    #[test]
    fn synthetic_encrypted_database_preserves_explicit_queue_order() {
        let mut bytes = decode(include_bytes!("metadata-test.bin").to_vec()).unwrap();
        let library = library(&mut bytes);
        assert_eq!(
            library
                .queue
                .iter()
                .map(|t| t.id.as_str())
                .collect::<Vec<_>>(),
            ["song:3", "song:1", "song:2"]
        );
        assert_eq!(
            library
                .history
                .iter()
                .map(|t| t.id.as_str())
                .collect::<Vec<_>>(),
            ["song:2", "song:3"]
        );
        assert_eq!(library.queue[0].title, "Third");
        assert_eq!(library.queue[0].duration_seconds, 203.0);
    }
}
