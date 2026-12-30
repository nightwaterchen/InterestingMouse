//! Import only data owned by InterestingMouse. The settings file is published last.
use super::store;
use std::{
    fs, io,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
};
use windows::{
    core::PCWSTR,
    Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_WRITE_THROUGH},
};

fn metadata(path: &Path) -> Result<Option<fs::Metadata>, String> {
    match fs::symlink_metadata(path) {
        Ok(info) if info.file_attributes() & 0x400 != 0 => Err(format!(
            "Import cannot traverse a reparse point: {}",
            path.display()
        )),
        Ok(info) => Ok(Some(info)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

fn resolve_directory(path: &Path) -> Result<PathBuf, String> {
    let absolute = std::path::absolute(path).map_err(|e| e.to_string())?;
    let mut existing = None;
    for ancestor in absolute.ancestors() {
        if let Some(info) = metadata(ancestor)? {
            if !info.is_dir() {
                return Err(format!(
                    "Import directory is a file: {}",
                    ancestor.display()
                ));
            }
            if existing.is_none() {
                existing = Some(ancestor);
            }
        }
    }
    let existing = existing.ok_or("Import directory has no existing ancestor")?;
    Ok(fs::canonicalize(existing)
        .map_err(|e| e.to_string())?
        .join(absolute.strip_prefix(existing).map_err(|e| e.to_string())?))
}

fn already_present(path: &Path) -> Result<(), String> {
    if metadata(path)?.is_some() {
        return Err(format!(
            "Destination already has data; import will not overwrite {}",
            path.display()
        ));
    }
    Ok(())
}

fn add_file(source: &Path, relative: PathBuf, files: &mut Vec<PathBuf>) -> Result<(), String> {
    let path = source.join(&relative);
    match metadata(&path)? {
        Some(info) if info.is_file() => files.push(relative),
        Some(_) => return Err(format!("Expected an import file: {}", path.display())),
        None => {}
    }
    Ok(())
}

fn add_folder_files(
    source: &Path,
    relative: &str,
    matches: impl Fn(&str) -> bool,
    files: &mut Vec<PathBuf>,
) -> Result<(), String> {
    let folder = source.join(relative);
    let Some(info) = metadata(&folder)? else {
        return Ok(());
    };
    if !info.is_dir() {
        return Err(format!(
            "Expected an import directory: {}",
            folder.display()
        ));
    }
    for entry in fs::read_dir(&folder).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        if entry.file_name().to_str().is_some_and(&matches) {
            add_file(source, Path::new(relative).join(entry.file_name()), files)?;
        }
    }
    Ok(())
}

fn hex_filename(name: &str, prefix: &str, suffix: &str, length: usize) -> bool {
    name.strip_prefix(prefix)
        .and_then(|s| s.strip_suffix(suffix))
        .is_some_and(|s| s.len() == length && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn publish(from: &Path, to: &Path) -> Result<(), String> {
    let from = crate::platform::wide(&from.to_string_lossy());
    let to = crate::platform::wide(&to.to_string_lossy());
    unsafe {
        MoveFileExW(
            PCWSTR(from.as_ptr()),
            PCWSTR(to.as_ptr()),
            MOVEFILE_WRITE_THROUGH,
        )
    }
    .map_err(|e| e.to_string())
}

pub fn import_from(source: &Path, destination: &Path) -> Result<usize, String> {
    let source = resolve_directory(source)?;
    let destination = resolve_directory(destination)?;
    let source_key = PathBuf::from(source.to_string_lossy().to_lowercase());
    let destination_key = PathBuf::from(destination.to_string_lossy().to_lowercase());
    if source_key.starts_with(&destination_key) || destination_key.starts_with(&source_key) {
        return Err("Import source and destination must be separate directories".into());
    }
    let settings_path = source.join("settings.json");
    if !metadata(&settings_path)?.is_some_and(|info| info.is_file()) {
        return Err("Import source must contain settings.json".into());
    }
    let roots = [
        "language.txt",
        "last-music-player.json",
        "cover-cluster",
        "lyrics",
        "astra-photos",
        "astra-backgrounds",
        "settings.json",
    ];
    // A previous recovery copy also represents existing destination settings.
    for name in roots.into_iter().chain(["settings.json.last-good"]) {
        already_present(&destination.join(name))?;
    }
    if destination.is_dir() {
        for entry in fs::read_dir(&destination).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            if entry
                .file_name()
                .to_string_lossy()
                .to_lowercase()
                .starts_with("settings.json.bad-")
            {
                return Err("Destination has previous settings recovery files".into());
            }
        }
    }
    let mut files = Vec::new();
    for name in ["settings.json", "language.txt", "last-music-player.json"] {
        add_file(&source, name.into(), &mut files)?;
    }
    add_folder_files(
        &source,
        "cover-cluster",
        |name| {
            matches!(name, "history.json" | "now.json" | "now.png" | "trail.json")
                || hex_filename(name, "", ".png", 20)
                || hex_filename(name, "rust-", ".png", 16)
                || name
                    .strip_prefix("rust-")
                    .and_then(|name| name.strip_suffix(".png"))
                    .and_then(|name| name.split_once('-'))
                    .is_some_and(|(a, b)| {
                        hex_filename(a, "", "", 16) && hex_filename(b, "", "", 16)
                    })
        },
        &mut files,
    )?;
    add_folder_files(
        &source,
        "cover-cluster/web",
        |name| hex_filename(name, "", ".jpg", 24),
        &mut files,
    )?;
    if metadata(&source.join("lyrics"))?.is_some_and(|info| info.is_dir()) {
        add_folder_files(
            &source,
            "lyrics/netease",
            |name| {
                name.strip_suffix(".lrc")
                    .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
            },
            &mut files,
        )?;
    }
    for name in ["astra-photos", "astra-backgrounds"] {
        add_folder_files(
            &source,
            name,
            |name| hex_filename(name, "photo-", ".png", 32),
            &mut files,
        )?;
    }

    fs::create_dir_all(&destination).map_err(|e| e.to_string())?;
    let unique =
        unsafe { windows::Win32::System::Com::CoCreateGuid() }.map_err(|e| e.to_string())?;
    let staging = destination.join(format!(".import-{unique:?}"));
    fs::create_dir(&staging).map_err(|e| e.to_string())?;
    let mut installed = Vec::new();
    let result = (|| {
        for relative in &files {
            let target = staging.join(relative);
            fs::create_dir_all(target.parent().unwrap()).map_err(|e| e.to_string())?;
            let mut input = fs::File::open(source.join(relative)).map_err(|e| e.to_string())?;
            let mut output = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&target)
                .map_err(|e| e.to_string())?;
            io::copy(&mut input, &mut output)
                .and_then(|_| output.sync_all())
                .map_err(|e| e.to_string())?;
        }
        let bytes = fs::read(staging.join("settings.json")).map_err(|e| e.to_string())?;
        store::decode_bytes(&bytes).map_err(|error| format!("Invalid source settings: {error}"))?;
        for name in roots {
            let staged = staging.join(name);
            if staged.exists() {
                publish(&staged, &destination.join(name))?;
                installed.push(name);
            }
        }
        Ok(files.len())
    })();
    if let Err(error) = result {
        for name in installed.into_iter().rev() {
            if let Err(rollback) = publish(&destination.join(name), &staging.join(name)) {
                return Err(format!(
                    "Import failed: {error}; could not undo {name}: {rollback}; staging: {}",
                    staging.display()
                ));
            }
        }
        let _ = fs::remove_dir_all(&staging);
        return Err(error);
    }
    let _ = fs::remove_dir_all(staging);
    result
}
