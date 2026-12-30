//! Source v7 loading/backup behavior, while retaining unknown JSON properties.
use super::{normalize, parse_legacy_json, write_synced};
use serde_json::{json, Value};
use std::{fs, io, io::Write, path::Path};

pub const MAXIMUM_UNREADABLE_BACKUPS: usize = 3;

pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    let mut last = None;
    for attempt in 0..3 {
        match fs::read(path) {
            Ok(value) => return Ok(value),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Err(error),
            Err(error) => last = Some(error),
        }
        if attempt < 2 {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
    Err(last.unwrap())
}

pub fn decode_bytes(bytes: &[u8]) -> Result<(Value, Value), String> {
    decode(std::str::from_utf8(bytes).map_err(|e| e.to_string())?)
}

pub fn decode(text: &str) -> Result<(Value, Value), String> {
    let mut document = parse_legacy_json(text)?;
    if document.is_null() {
        document = json!({});
    }
    let object = document
        .as_object()
        .ok_or("Settings document must be an object")?;
    // The source SettingsDocument initializer is version 7 when the field is absent.
    let version = if let Some(value) = object.get("version") {
        value
            .as_i64()
            .filter(|n| i32::try_from(*n).is_ok())
            .ok_or("Invalid settings version")?
    } else {
        7
    };
    let data = match object.get("portalEffect") {
        None | Some(Value::Null) => json!({}),
        Some(value) => value.clone(),
    };
    let mut data = normalize::normalize(&data)?;
    normalize::migrate(&mut data, version);
    Ok((document, normalize::normalize(&data)?))
}

fn timestamp() -> String {
    let (year, month, day, hour, minute, second, millis) = crate::platform::local_time();
    format!("{year:04}{month:02}{day:02}-{hour:02}{minute:02}{second:02}-{millis:03}")
}

fn backups(path: &Path) -> Result<Vec<fs::DirEntry>, String> {
    let directory = path.parent().ok_or("Settings file has no directory")?;
    let filename = path
        .file_name()
        .ok_or("Settings file has no name")?
        .to_string_lossy();
    let prefix = format!("{filename}.bad-");
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.to_string()),
    };
    let mut backups = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        if entry.file_name().to_string_lossy().starts_with(&prefix)
            && entry.file_type().map_err(|e| e.to_string())?.is_file()
        {
            backups.push(entry);
        }
    }
    backups.sort_by_key(|b| std::cmp::Reverse(b.file_name()));
    Ok(backups)
}

pub fn record_good(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let good = path.with_file_name("settings.json.last-good");
    if fs::read(&good).is_ok_and(|previous| previous == bytes) {
        return Ok(());
    }
    write_synced(
        &good,
        &path.with_file_name("settings.json.last-good.tmp"),
        bytes,
    )
}

fn good_bytes(path: &Path) -> Result<Option<Vec<u8>>, String> {
    let good = path.with_file_name("settings.json.last-good");
    match fs::read(&good) {
        Ok(bytes) if decode_bytes(&bytes).is_ok() => return Ok(Some(bytes)),
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            return Err(format!(
                "Cannot read recovery file {}: {error}",
                good.display()
            ));
        }
        _ => {}
    }
    // Earlier builds sometimes backed up a valid but temporarily inaccessible file.
    for backup in backups(path)? {
        let bytes = fs::read(backup.path()).map_err(|e| e.to_string())?;
        if decode_bytes(&bytes).is_ok() {
            record_good(path, &bytes)?;
            return Ok(Some(bytes));
        }
    }
    Ok(None)
}

pub fn recover(path: &Path) -> Result<Option<(Value, Value)>, String> {
    good_bytes(path)?
        .map(|bytes| decode_bytes(&bytes))
        .transpose()
}

#[cfg(all(test, feature = "full"))]
pub fn back_up(path: &Path) -> Result<(), String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    back_up_bytes(path, &bytes)
}

pub fn back_up_bytes(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let directory = path.parent().ok_or("Settings file has no directory")?;
    let filename = path
        .file_name()
        .ok_or("Settings file has no name")?
        .to_string_lossy();
    let prefix = format!("{filename}.bad-");
    // Extract any previously recoverable settings before rotating invalid originals.
    let _ = good_bytes(path)?;
    for backup in backups(path)? {
        if fs::read(backup.path()).map_err(|e| e.to_string())? == bytes {
            return Ok(());
        }
    }
    let stamp = timestamp();
    let mut copied = false;
    for collision in 0..1000 {
        let suffix = if collision == 0 {
            String::new()
        } else {
            format!("-{collision:03}")
        };
        let target = directory.join(format!("{prefix}{stamp}{suffix}"));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
        {
            Ok(mut backup) => {
                if let Err(error) = backup.write_all(bytes).and_then(|_| backup.sync_all()) {
                    drop(backup);
                    let _ = fs::remove_file(&target);
                    return Err(format!("Cannot preserve {}: {error}", path.display()));
                }
                copied = true;
                break;
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("Cannot preserve {}: {e}", path.display())),
        }
    }
    if !copied {
        return Err("Unable to allocate unreadable-settings backup name".into());
    }
    for backup in backups(path)?.into_iter().skip(MAXIMUM_UNREADABLE_BACKUPS) {
        let _ = fs::remove_file(backup.path());
    }
    Ok(())
}
