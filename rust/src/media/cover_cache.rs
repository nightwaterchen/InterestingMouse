//! Source image-verified player-owned cache discovery and QQ/KuGou original CDN routes.
use super::Artwork;
use std::{
    collections::{HashMap, HashSet},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant, SystemTime},
};
#[derive(Default)]
struct SearchState {
    deep: bool,
    players: HashMap<String, (u32, u32)>,
}
static STATE: OnceLock<Mutex<SearchState>> = OnceLock::new();
fn state() -> &'static Mutex<SearchState> {
    STATE.get_or_init(Default::default)
}
pub fn due(source: &str) -> bool {
    let mut s = state().lock().unwrap_or_else(|e| e.into_inner());
    let Some((misses, skipped)) = s.players.get_mut(&source.to_ascii_lowercase()) else {
        return true;
    };
    if *misses < 3 {
        return true;
    }
    let every = (1u32 << (*misses - 2).min(4)).min(8);
    let due = *skipped + 1 >= every;
    *skipped = if due { 0 } else { *skipped + 1 };
    due
}
pub fn note(source: &str, found: bool) {
    let mut s = state().lock().unwrap_or_else(|e| e.into_inner());
    let key = source.to_ascii_lowercase();
    if found {
        s.players.remove(&key);
        return;
    }
    if s.players.len() >= 32 && !s.players.contains_key(&key) {
        s.players.clear()
    }
    let p = s.players.entry(key).or_default();
    p.0 = p.0.saturating_add(1);
    p.1 = 0;
}
#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentThread() -> isize;
    fn SetThreadPriority(thread: isize, priority: i32) -> i32;
}
pub struct Background(bool);
impl Background {
    pub fn enter() -> Self {
        Self(unsafe { SetThreadPriority(GetCurrentThread(), 0x10000) != 0 })
    }
}
impl Drop for Background {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                SetThreadPriority(GetCurrentThread(), 0x20000);
            }
        }
    }
}
fn qq_folder() -> Option<PathBuf> {
    let path = super::qqmusic::cache_root()?.join("QQMusicPicture");
    path.is_dir().then_some(path)
}
fn apple_artwork_folders() -> Vec<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::{
        System::Com::CoTaskMemFree,
        UI::Shell::{FOLDERID_Music, SHGetKnownFolderPath, KF_FLAG_DEFAULT},
    };
    let music = unsafe {
        let Ok(path) = SHGetKnownFolderPath(&FOLDERID_Music, KF_FLAG_DEFAULT, None) else {
            return vec![];
        };
        let folder = PathBuf::from(std::ffi::OsString::from_wide(path.as_wide()));
        CoTaskMemFree(Some(path.0.cast()));
        folder
    };
    let library = music.join("Apple Music/Apple Music Library.musiclibrary");
    ["artwork", "artwork_originals"]
        .map(|name| library.join(name))
        .into_iter()
        .filter(|p| p.is_dir())
        .collect()
}
fn own_folders(source: &str) -> Vec<PathBuf> {
    if super::music_player(source) == Some(super::MusicPlayer::Kugou) {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .map(|p| p.join("KuGou8/ImagesCache/AlbumImg"))
            .filter(|p| p.is_dir())
            .into_iter()
            .collect()
    } else if super::music_player(source) == Some(super::MusicPlayer::QqMusic) {
        qq_folder().into_iter().collect()
    } else if super::music_player(source) == Some(super::MusicPlayer::AppleMusic) {
        apple_artwork_folders()
    } else {
        vec![]
    }
}
pub fn larger_cover(path: &Path, side: u32) -> Option<String> {
    let stem = path.file_stem()?.to_string_lossy();
    if path
        .to_string_lossy()
        .to_ascii_lowercase()
        .contains("\\imagescache\\albumimg\\")
        && stem.len() >= 14
        && stem.bytes().all(|b| b.is_ascii_digit())
    {
        return Some(format!(
            "https://imge.kugou.com/stdmusic/{side}/{}/{}.jpg",
            &stem[..8],
            stem
        ));
    }
    let rest = stem.strip_prefix("T002R")?;
    let (w, rest) = rest.split_once('x')?;
    if w.is_empty() || !w.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (h, rest) = rest.split_once("M000")?;
    if h.is_empty() || !h.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let id = if let Some((id, version)) = rest.split_once('_') {
        if version.is_empty() || !version.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        id
    } else {
        rest
    };
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    Some(format!(
        "https://y.gtimg.cn/music/photo_new/T002R{side}x{side}M000{id}.jpg"
    ))
}
fn within(folder: &Path, outer: &Path) -> bool {
    let a = folder
        .to_string_lossy()
        .trim_end_matches(['\\', '/'])
        .to_ascii_lowercase();
    let b = outer
        .to_string_lossy()
        .trim_end_matches(['\\', '/'])
        .to_ascii_lowercase();
    a == b
        || a.strip_prefix(&b)
            .is_some_and(|s| s.starts_with(['\\', '/']))
}
fn extension(path: &Path) -> bool {
    path.extension().is_some_and(|e| {
        ["jpg", "jpeg", "png", "bmp"]
            .iter()
            .any(|v| e.to_string_lossy().eq_ignore_ascii_case(v))
    })
}
fn owned(path: &Path, own: &Path) -> bool {
    within(path, own)
        || std::env::var_os("LOCALAPPDATA")
            .is_some_and(|p| within(path, &PathBuf::from(p).join("InterestingMouse")))
}
#[derive(Clone)]
struct File {
    path: PathBuf,
    written: SystemTime,
    bytes: u64,
}
fn collect(
    path: &Path,
    cutoff: SystemTime,
    files: &mut HashMap<PathBuf, File>,
    examined: &mut usize,
    watch: Instant,
    budget: Duration,
    depth: u32,
    own: &Path,
    wanted: &impl Fn() -> bool,
) {
    if depth > 7 || *examined > 400000 || watch.elapsed() > budget || owned(path, own) || !wanted()
    {
        return;
    }
    let Ok(entries) = std::fs::read_dir(path) else {
        return;
    };
    for entry in entries.flatten() {
        if *examined > 400000 || watch.elapsed() > budget || !wanted() {
            return;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if meta.file_attributes() & 0x400 != 0 {
            continue;
        }
        let written = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        let path = entry.path();
        if meta.is_dir() {
            if written >= cutoff {
                collect(
                    &path,
                    cutoff,
                    files,
                    examined,
                    watch,
                    budget,
                    depth + 1,
                    own,
                    wanted,
                );
            }
        } else if meta.is_file() {
            *examined += 1;
            if meta.len() >= 8192 && written >= cutoff && extension(&path) {
                files.insert(
                    path.clone(),
                    File {
                        path,
                        written,
                        bytes: meta.len(),
                    },
                );
            }
        }
    }
}
fn hints(path: &Path) -> i32 {
    let p = path
        .parent()
        .unwrap_or(path)
        .to_string_lossy()
        .to_ascii_lowercase();
    [
        ("cover", 3),
        ("album", 3),
        ("artwork", 3),
        ("thumb", 3),
        ("photo", 3),
        ("picture", 3),
        ("image", 1),
        ("img", 1),
        ("cache", 1),
        ("pic", 1),
        ("art", 1),
    ]
    .iter()
    .filter(|(s, _)| p.contains(s))
    .map(|(_, n)| n)
    .sum()
}
fn read(path: &Path) -> Option<Artwork> {
    if std::fs::metadata(path).ok()?.len() > 20 * 1024 * 1024 {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    Artwork::decode(&bytes)
}
fn match_signature(path: &Path, reference: &[f32]) -> bool {
    read(path).is_some_and(|a| super::cover_difference(&a.signature(), reference) <= 12.0)
}
pub fn find_own(source: &str, reference: &[f32], wanted: &impl Fn() -> bool) -> Option<PathBuf> {
    // Only these players have an original image URL derived from the cache filename.
    if !matches!(
        super::music_player(source),
        Some(super::MusicPlayer::QqMusic | super::MusicPlayer::Kugou)
    ) {
        return None;
    }
    let folders = own_folders(source);
    if folders.is_empty() {
        return None;
    }
    let mut compared = HashSet::new();
    for attempt in 0..=6 {
        if !wanted() {
            return None;
        }
        let now = SystemTime::now();
        let cutoff = if attempt < 6 {
            now - Duration::from_secs(120)
        } else {
            SystemTime::UNIX_EPOCH
        };
        let mut files = HashMap::new();
        let watch = Instant::now();
        for f in &folders {
            collect(
                f,
                cutoff,
                &mut files,
                &mut 0,
                watch,
                Duration::from_secs(3),
                0,
                Path::new("?not-own"),
                wanted,
            )
        }
        let mut files: Vec<_> = files.into_values().collect();
        files.sort_by(|a, b| b.written.cmp(&a.written));
        for file in files.into_iter().take(if attempt < 6 { 40 } else { 800 }) {
            if !wanted() {
                return None;
            }
            if !compared.insert((file.path.clone(), file.written))
                || larger_cover(&file.path, 800).is_none()
            {
                continue;
            }
            if match_signature(&file.path, reference) {
                return Some(file.path);
            }
        }
        if attempt < 6 {
            for _ in 0..10 {
                if !wanted() {
                    return None;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
    None
}
fn search(
    own: &Path,
    reference: &[f32],
    published: (u32, u32),
    scope: u32,
    roots: Option<&[PathBuf]>,
    wanted: &impl Fn() -> bool,
) -> Option<PathBuf> {
    // Only explicit player-owned roots are searchable. Old learned directories
    // and whole AppData trees are never fallback roots.
    let roots = roots?;
    let watch = Instant::now();
    let budget = Duration::from_secs(match scope {
        0 => 2,
        1 => 3,
        _ => 90,
    });
    let mut files = HashMap::new();
    let mut examined = 0;
    {
        let cutoff = if scope == 1 {
            SystemTime::now() - Duration::from_secs(12 * 3600)
        } else {
            SystemTime::UNIX_EPOCH
        };
        for root in roots {
            collect(
                &root,
                cutoff,
                &mut files,
                &mut examined,
                watch,
                budget,
                0,
                own,
                wanted,
            )
        }
    }
    let mut files: Vec<_> = files.into_values().collect();
    files.sort_by(|a, b| {
        hints(&b.path)
            .cmp(&hints(&a.path))
            .then_with(|| b.written.cmp(&a.written))
    });
    let (mut opened, mut measured, mut best, mut best_side) =
        (0, 0, None, published.0.min(published.1));
    let shape = published.0 as f64 / published.1.max(1) as f64;
    for file in files {
        if watch.elapsed() > budget || !wanted() {
            break;
        }
        let (mo, mm) = match scope {
            0 => (4000, 4000),
            1 => (400, 64),
            _ => (60000, 30000),
        };
        if opened >= mo || measured >= mm {
            break;
        }
        let _ = file.bytes;
        let dimensions = image::ImageReader::open(&file.path)
            .ok()
            .and_then(|r| r.with_guessed_format().ok())
            .and_then(|r| r.into_dimensions().ok())
            .or_else(|| bmp_dimensions(&file.path));
        let Some((w, h)) = dimensions else { continue };
        opened += 1;
        if h == 0 || w.min(h) <= best_side || (w as f64 / h as f64 - shape).abs() > 0.02 {
            continue;
        }
        measured += 1;
        if match_signature(&file.path, reference) {
            best_side = w.min(h);
            best = Some(file.path)
        }
    }
    best
}
fn bmp_dimensions(path: &Path) -> Option<(u32, u32)> {
    use std::io::Read;
    let mut header = [0u8; 26];
    std::fs::File::open(path)
        .ok()?
        .read_exact(&mut header)
        .ok()?;
    if &header[..2] != b"BM" {
        return None;
    }
    let dib = u32::from_le_bytes(header[14..18].try_into().ok()?);
    if dib == 12 {
        Some((
            u16::from_le_bytes(header[18..20].try_into().ok()?) as u32,
            u16::from_le_bytes(header[20..22].try_into().ok()?) as u32,
        ))
    } else if dib >= 40 {
        Some((
            i32::from_le_bytes(header[18..22].try_into().ok()?).unsigned_abs(),
            i32::from_le_bytes(header[22..26].try_into().ok()?).unsigned_abs(),
        ))
    } else {
        None
    }
}
pub fn nearby(
    own: &Path,
    source: &str,
    reference: &[f32],
    published: (u32, u32),
    wanted: &impl Fn() -> bool,
) -> Option<PathBuf> {
    search(
        own,
        reference,
        published,
        0,
        Some(&own_folders(source)),
        wanted,
    )
}
pub fn sharper(
    own: &Path,
    source: &str,
    reference: &[f32],
    published: (u32, u32),
    wanted: &impl Fn() -> bool,
) -> Option<PathBuf> {
    let roots = own_folders(source);
    if let Some(path) = search(own, reference, published, 1, Some(&roots), wanted) {
        return Some(path);
    }
    if !wanted() {
        return None;
    }
    {
        let mut s = state().lock().unwrap_or_else(|e| e.into_inner());
        if s.deep {
            return None;
        }
        s.deep = true;
    }
    search(own, reference, published, 2, Some(&roots), wanted)
}
pub fn load(path: &Path) -> Option<Artwork> {
    read(path)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn player_urls_use_only_verified_cache_id_formats() {
        assert_eq!(
            larger_cover(
                Path::new(r"C:\KuGou8\ImagesCache\AlbumImg\album\120\20241018123456789.jpg"),
                800
            )
            .unwrap(),
            "https://imge.kugou.com/stdmusic/800/20241018/20241018123456789.jpg"
        );
        assert_eq!(
            larger_cover(
                Path::new(r"C:\QQMusicPicture\T002R500x500M000003xABC_2.jpg"),
                800
            )
            .unwrap(),
            "https://y.gtimg.cn/music/photo_new/T002R800x800M000003xABC.jpg"
        );
        assert!(larger_cover(Path::new("unrelated.jpg"), 800).is_none());
    }
    #[test]
    fn no_unowned_search_roots_are_available() {
        for source in [
            "Spotify.exe",
            "fake-AppleMusic.exe",
            "Amazon.Music",
            "TIDAL.exe",
            "KwMusic.exe",
            "chrome.exe",
            "fake-qqmusic.exe",
        ] {
            assert!(own_folders(source).is_empty(), "{source}");
        }
        assert!(
            search(Path::new("unused"), &[], (64, 64), 2, None, &|| panic!(
                "must not search without owned roots"
            ))
            .is_none()
        );
    }
    #[test]
    fn apple_cache_is_local_and_limited_to_library_artwork() {
        let source = "AppleInc.AppleMusicWin_nzyj5cx40ttqa!App";
        for root in own_folders(source) {
            assert!(
                root.ends_with("Apple Music/Apple Music Library.musiclibrary/artwork")
                    || root.ends_with(
                        "Apple Music/Apple Music Library.musiclibrary/artwork_originals"
                    )
            );
        }
        assert!(find_own(source, &[], &|| panic!("no CDN search")).is_none());
    }
    #[test]
    #[ignore = "requires installed Apple Music with cached images; no playback or network"]
    fn installed_apple_cover_probe() {
        let source = "AppleInc.AppleMusicWin_nzyj5cx40ttqa!App";
        let mut tested = 0;
        for file in own_folders(source)
            .iter()
            .filter_map(|root| std::fs::read_dir(root).ok())
            .flatten()
            .flatten()
            .filter(|f| extension(&f.path()))
            .take(8)
        {
            let Some(art) = read(&file.path()) else {
                continue;
            };
            if art.width <= 96 || art.width != art.height {
                continue;
            }
            let pixels = image::RgbaImage::from_raw(art.width, art.height, art.rgba).unwrap();
            let small =
                image::imageops::resize(&pixels, 96, 96, image::imageops::FilterType::Triangle);
            let sample = Artwork {
                width: 96,
                height: 96,
                rgba: small.into_raw(),
            };
            let found = nearby(
                &std::env::temp_dir(),
                source,
                &sample.signature(),
                (96, 96),
                &|| true,
            )
            .and_then(|p| read(&p))
            .expect("verified Apple cover");
            assert!(found.width >= art.width);
            tested += 1;
        }
        println!("Apple sampled artwork matches={tested}");
        assert!(tested > 0);
    }
}

#[cfg(test)]
mod image_cache_fixture {
    use super::*;
    #[test]
    fn header_filtered_local_search_matches_pixels_and_keeps_largest() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/probes/cover-cache-fixture");
        let _ = std::fs::create_dir_all(&root);
        let side = 128u32;
        let mut bmp = vec![0u8; 54 + (side * side * 3) as usize];
        bmp[..2].copy_from_slice(b"BM");
        let length = bmp.len() as u32;
        bmp[2..6].copy_from_slice(&length.to_le_bytes());
        bmp[10..14].copy_from_slice(&54u32.to_le_bytes());
        bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
        bmp[18..22].copy_from_slice(&(side as i32).to_le_bytes());
        bmp[22..26].copy_from_slice(&(side as i32).to_le_bytes());
        bmp[26..28].copy_from_slice(&1u16.to_le_bytes());
        bmp[28..30].copy_from_slice(&24u16.to_le_bytes());
        for y in 0..side {
            for x in 0..side {
                let at = 54 + ((y * side + x) * 3) as usize;
                bmp[at] = (x * 2) as u8;
                bmp[at + 1] = (y * 2) as u8;
                bmp[at + 2] = ((x + y) % 128 * 2) as u8;
            }
        }
        let path = root.join("verified.bmp");
        std::fs::write(&path, &bmp).unwrap();
        assert_eq!(bmp_dimensions(&path), Some((128, 128)));
        let a = Artwork::decode(&bmp).unwrap();
        let signature = a.signature();
        let own = root.join("our-data");
        let found = search(&own, &signature, (64, 64), 1, Some(&[root]), &|| true).unwrap();
        assert_eq!(found, path);
    }
}
