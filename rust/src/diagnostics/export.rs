//! Export typed diagnostics without copying free-form logs or settings.
use serde_json::{json, Map, Value};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_LOG_BYTES: u64 = 1024 * 1024;
static EXPORT_SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub fn export(directory: &Path, settings: &Value) -> Result<PathBuf, String> {
    export_inner(directory, settings).map_err(|error| error.to_string())
}

fn export_inner(directory: &Path, settings: &Value) -> io::Result<PathBuf> {
    let mut events = Vec::new();
    for name in ["crash.1.log", "crash.log"] {
        let mut file = match File::open(directory.join(name)) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        let offset = file.metadata()?.len().saturating_sub(MAX_LOG_BYTES);
        file.seek(SeekFrom::Start(offset))?;
        let mut bytes = Vec::new();
        file.take(MAX_LOG_BYTES).read_to_end(&mut bytes)?;
        events.extend(
            String::from_utf8_lossy(&bytes)
                .lines()
                .filter_map(safe_event),
        );
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let output = directory.join(format!(
        "diagnostics-{}-{}-{}.json",
        stamp.as_millis(),
        std::process::id(),
        EXPORT_SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    let temporary = output.with_extension("tmp");
    fs::create_dir_all(directory)?;
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temporary)?;
    let result = (|| {
        serde_json::to_writer_pretty(
            &mut file,
            &json!({
                "schema": 1,
                "version": env!("CARGO_PKG_VERSION"),
                "settings": safe_settings(settings),
                "events": events,
            }),
        )?;
        file.flush()?;
        drop(file);
        fs::rename(&temporary, &output)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result.map(|_| output)
}

fn safe_settings(settings: &Value) -> Value {
    let mut summary = Map::new();
    for key in [
        "animatedCursorEnabled",
        "astraMusicEnabled",
        "desktopRevealHoldToFront",
    ] {
        if let Some(value) = settings[key].as_bool() {
            summary.insert(key.into(), value.into());
        }
    }
    for key in [
        "version",
        "astraMusicIdleSeconds",
        "musicEffect",
        "cursorScalePercent",
        "musicScalePercent",
        "desktopRevealRadius",
    ] {
        if let Some(value) = settings[key].as_number() {
            summary.insert(key.into(), value.clone().into());
        }
    }
    for group in [
        "desktopMusicWidget",
        "desktopCoverCluster",
        "standaloneMusic",
    ] {
        let mut fields = Map::new();
        for key in ["enabled", "lyricsEnabled", "spectrumEnabled"] {
            if let Some(value) = settings[group][key].as_bool() {
                fields.insert(key.into(), value.into());
            }
        }
        for key in ["size", "bigSize", "displayMode"] {
            if let Some(value) = settings[group][key].as_i64() {
                fields.insert(key.into(), value.into());
            }
        }
        if !fields.is_empty() {
            summary.insert(group.into(), Value::Object(fields));
        }
    }
    Value::Object(summary)
}

fn event_number(raw: &str) -> Option<Value> {
    if let Some(hex) = raw.strip_prefix("0x") {
        return u64::from_str_radix(hex, 16).ok().map(Value::from);
    }
    if let Ok(value) = raw.parse::<u64>() {
        return Some(value.into());
    }
    raw.parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
        .map(Value::from)
}

fn safe_fields<'a>(
    fields: impl Iterator<Item = &'a str>,
    separator: char,
    allowed: &[&str],
) -> Map<String, Value> {
    fields
        .filter_map(|field| {
            let (key, raw) = field.split_once(separator)?;
            if !allowed.contains(&key) {
                return None;
            }
            let value = match raw {
                "-" | ">100" => Value::from(raw),
                _ => event_number(raw)?,
            };
            Some((key.to_owned(), value))
        })
        .collect()
}

fn safe_event(line: &str) -> Option<Value> {
    let mut parts = line.split_ascii_whitespace();
    let date = parts.next()?;
    let time = parts.next()?;
    if date.len() != 10
        || time.len() != 12
        || !date.bytes().all(|c| c.is_ascii_digit() || c == b'-')
        || !time
            .bytes()
            .all(|c| c.is_ascii_digit() || matches!(c, b':' | b'.'))
    {
        return None;
    }
    let mut header = safe_fields(
        parts.by_ref().take(4),
        '=',
        &["pid", "gdi", "user", "handles"],
    );
    if header.len() != 4 || header.values().any(|value| value.as_u64().is_none()) {
        return None;
    }
    let kind = match parts.next()? {
        "PERF" => "PERF",
        "PERF_ALERT" => "PERF_ALERT",
        "HEARTBEAT" => "HEARTBEAT",
        "EXIT" => "EXIT",
        "PARENT_EXIT" => "PARENT_EXIT",
        "PREVIOUS_UNCLEAN" => "PREVIOUS_UNCLEAN",
        "CRASH" => "CRASH",
        "AUDIO_CAPTURE" => "AUDIO_CAPTURE",
        "EVENT" => match (parts.next()?, parts.next()?, parts.next()?) {
            ("watchdog", "presenter", "hung") => "PRESENTER_HUNG",
            ("watchdog", "presenter", "recovered") => "PRESENTER_RECOVERED",
            ("watchdog", "UI", "hung") => "UI_HUNG",
            ("watchdog", "UI", "recovered") => "UI_RECOVERED",
            _ => return None,
        },
        _ => return None,
    };
    header.insert("kind".into(), kind.into());
    header.insert("at".into(), format!("{date} {time}").into());
    let mut details = match kind {
        "PERF" => safe_fields(
            parts.clone(),
            '=',
            &[
                "cpu_delta_ms",
                "working_set_bytes",
                "private_bytes",
                "log_dropped",
                "log_dropped_delta",
            ],
        ),
        "PERF_ALERT" => safe_fields(
            parts.clone(),
            '=',
            &[
                "parent",
                "rising_minutes",
                "count",
                "baseline",
                "value",
                "threshold_exceeded",
            ],
        ),
        "HEARTBEAT" | "EXIT" => safe_fields(
            parts.clone(),
            '=',
            &["code", "uptime_seconds", "write_failures", "dropped"],
        ),
        "PARENT_EXIT" => safe_fields(parts.clone(), '=', &["parent", "code"]),
        "PREVIOUS_UNCLEAN" => safe_fields(parts.clone(), '=', &["pid"]),
        _ => Map::new(),
    };
    for field in parts {
        let Some((key, raw)) = field.split_once('=') else {
            continue;
        };
        match (kind, key, raw) {
            (
                "PERF",
                "ui" | "pointer" | "pointer_interval" | "pointer_age"
                | "audio" | "reveal" | "covers" | "layered_window"
                | "capture_latency",
                _,
            ) => {
                let Some(body) = raw.strip_prefix('{').and_then(|raw| raw.strip_suffix('}')) else {
                    continue;
                };
                let timing = safe_fields(
                    body.split(','),
                    ':',
                    &["n", "p50_ms", "p95_ms", "p99_ms", "max_us", "late"],
                );
                details.insert(key.into(), timing.into());
            }
            ("HEARTBEAT" | "PREVIOUS_UNCLEAN", "role", "watchdog" | "main_or_command")
            | (
                "EXIT",
                "reason",
                "tray_exit"
                | "window_close"
                | "session_end"
                | "smoke_complete"
                | "runtime_error"
                | "command_or_message_loop_complete",
            )
            | ("CRASH", "kind", "rust_panic")
            | ("AUDIO_CAPTURE", "mode", "event" | "poll")
            | ("AUDIO_CAPTURE", "error", "wait_failed")
            | (
                "PERF_ALERT",
                "metric",
                "gdi_handles" | "user_handles" | "working_set_bytes" | "pointer_p99_ms",
            ) => {
                details.insert(key.into(), raw.into());
            }
            _ => {}
        }
    }
    header.insert("details".into(), details.into());
    Some(Value::Object(header))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_keeps_typed_diagnostics_and_omits_paths_and_song_names() {
        let directory =
            std::env::temp_dir().join(format!("interesting-safe-export-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let prefix = "2026-11-12 10:11:12.123 pid=10 gdi=12 user=13 handles=14";
        fs::write(
            directory.join("crash.1.log"),
            format!("{prefix} CRASH kind=rust_panic D:\\secret\\foo.rs\n{prefix} MEDIA title=SecretSong\n"),
        ).unwrap();
        fs::write(
            directory.join("crash.log"),
            format!(
                "{prefix} PERF cpu_delta_ms=5.5 pointer={{n:10,p99_ms:>100,max_us:101000,late:2,title:SecretSong}} \
                 pointer_interval={{n:8,p95_ms:8,late:1,x:112}} pointer_age={{n:9,max_us:3200,y:255}}\n\
                 {prefix} EXIT code=1 reason=runtime_error error=D:\\secret\\error\n{prefix} started args=[D:\\secret\\args]"
            ),
        ).unwrap();
        let output = export(
            &directory,
            &json!({
                "astraPhotoPath": "D:\\secret\\photo",
                "animatedCursorEnabled": true,
                "musicEffect": "SecretSong",
                "desktopCoverCluster": {"enabled": true, "bigSize": 568, "title": "SecretSong"}
            }),
        )
        .unwrap();
        let raw = fs::read_to_string(&output).unwrap();
        assert!(!raw.contains("secret"));
        assert!(!raw.contains("SecretSong"));
        let bundle: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(bundle["settings"]["animatedCursorEnabled"], true);
        assert_eq!(bundle["settings"]["desktopCoverCluster"]["bigSize"], 568);
        assert_eq!(bundle["events"].as_array().unwrap().len(), 3);
        assert_eq!(bundle["events"][0]["details"]["kind"], "rust_panic");
        assert_eq!(bundle["events"][1]["details"]["pointer"]["p99_ms"], ">100");
        assert_eq!(
            bundle["events"][1]["details"]["pointer_interval"],
            json!({"n": 8, "p95_ms": 8, "late": 1})
        );
        assert_eq!(
            bundle["events"][1]["details"]["pointer_age"],
            json!({"n": 9, "max_us": 3200})
        );
        assert_eq!(bundle["events"][2]["details"]["reason"], "runtime_error");
        for path in [
            output,
            directory.join("crash.log"),
            directory.join("crash.1.log"),
        ] {
            fs::remove_file(path).unwrap();
        }
        fs::remove_dir(directory).unwrap();
    }
}
