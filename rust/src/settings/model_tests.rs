use super::*;
#[test]
fn removed_audio_effect_falls_back_without_renumbering_existing_effects() {
    let temporary = Temporary::new();
    for id in 0..=5 {
        let mut data = defaults();
        data["musicEffect"] = json!(id);
        let data = normalize::normalize(&data).unwrap();
        assert_eq!(data["musicEffect"], if id == 5 { 0 } else { id });
        assert!(data.get("desktopAlbumOrbit").is_none());
        fs::write(
            temporary.0.join("settings.json"),
            serde_json::to_vec(&json!({"version":7,"portalEffect":{"musicEffect":id}})).unwrap(),
        )
        .unwrap();
        let settings = Settings::load(temporary.0.clone()).unwrap();
        assert_eq!(settings.data["musicEffect"], if id == 5 { 0 } else { id });
        settings.save().unwrap();
        assert_eq!(
            Settings::load(temporary.0.clone()).unwrap().data["musicEffect"],
            if id == 5 { 0 } else { id }
        );
    }
}
use std::sync::atomic::{AtomicUsize, Ordering};
struct Temporary(std::path::PathBuf);
impl Temporary {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let base = std::env::temp_dir();
        for _ in 0..1000 {
            let path = base.join(format!(
                "interesting-rust-settings-model-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("{e}"),
            }
        }
        panic!("temporary directory allocation exhausted")
    }
}
impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn new_profile_defaults_only_apply_once_and_recovery_keeps_choices() {
    let dir = Temporary::new();
    let mut settings = Settings::load(dir.0.clone()).unwrap();
    assert!(settings.new_profile);
    let data = &mut settings.data;
    assert_eq!(data["cursorTheme"], "Standard");
    assert_eq!(data["cursorBodyRgb"], 0xffffff);
    assert_eq!(data["mouseTrailEnabled"], false);
    assert_eq!(data["desktopRevealActivationKey"], "LeftControl");
    assert_eq!(data["desktopRevealTriggerButton"], "Right");
    assert_eq!(data["standaloneMusic"], v7_defaults()["standaloneMusic"]);
    for widget in ["desktopCoverCluster", "desktopMusicWidget", "desktopNote"] {
        assert_eq!(data[widget]["enabled"], false);
        assert_eq!(data[widget]["displayMode"], 2);
        data[widget]["displayMode"] = json!(0);
    }
    data["cursorTheme"] = json!("Black");
    data["mouseTrailEnabled"] = json!(true);
    data["desktopRevealActivationKey"] = json!("LeftAlt");
    data["desktopRevealTriggerButton"] = json!("Middle");
    settings.save().unwrap();
    let loaded = Settings::load(dir.0.clone()).unwrap();
    assert!(!loaded.new_profile);
    assert_eq!(loaded.data, settings.data);
    fs::remove_file(dir.0.join("settings.json")).unwrap();
    let recovered = Settings::load(dir.0.clone()).unwrap();
    assert!(!recovered.new_profile);
    assert_eq!(recovered.data, loaded.data);
}

fn compare_known(actual: &Value, expected: &Value, path: &str) {
    if let Some(object) = expected.as_object() {
        for (key, value) in object {
            compare_known(&actual[key], value, &format!("{path}/{key}"));
        }
    } else if let Some(array) = expected.as_array() {
        assert_eq!(actual.as_array().map(Vec::len), Some(array.len()), "{path}");
        for (index, value) in array.iter().enumerate() {
            compare_known(&actual[index], value, &format!("{path}/{index}"));
        }
    } else if expected.is_number() {
        assert_eq!(actual.as_f64(), expected.as_f64(), "{path}");
    } else {
        assert_eq!(actual, expected, "{path}");
    }
}
#[test]
fn source_v7_normalization_and_backup_fixtures() {
    let cases: Value =
        serde_json::from_str(include_str!("../../tests/fixtures/settings-v7-oracle.json")).unwrap();
    for case in cases.as_array().unwrap() {
        let temporary = Temporary::new();
        let name = case["name"].as_str().unwrap();
        let path = temporary.0.join("settings.json");
        let original = case["input"].as_str().unwrap();
        fs::write(&path, original).unwrap();
        let settings = Settings::load(temporary.0.clone()).unwrap();
        let mut expected = case["expected"].clone();
        for retired in [
            "desktopRevealDesktopPassthrough",
            "desktopRevealPassThroughUnclippableWindows",
        ] {
            expected.as_object_mut().unwrap().remove(retired);
            assert!(settings.data.get(retired).is_none());
        }
        compare_known(&settings.data, &expected, name);
        let backups: Vec<_> = fs::read_dir(&temporary.0)
            .unwrap()
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("settings.json.bad-")
            })
            .collect();
        assert_eq!(
            !backups.is_empty(),
            case["backedUp"].as_bool().unwrap(),
            "{name}"
        );
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            original,
            "load preserves original: {name}"
        );
        if let Some(backup) = backups.first() {
            assert_eq!(
                fs::read_to_string(backup.path()).unwrap(),
                original,
                "{name}"
            );
        }
        let normalized = normalize::normalize(&settings.data).unwrap();
        assert_eq!(
            normalized, settings.data,
            "idempotent normalization: {name}"
        );
    }
}
#[test]
fn mouse_trail_settings_extend_v7_and_round_trip() {
    use crate::settings::trail_schema::{TrailStyle, ENABLED_KEY, STYLE_KEY};

    let directory = Temporary::new();
    let path = directory.0.join("settings.json");
    let fresh = Settings::load(directory.0.clone()).unwrap();
    assert!(!fresh.boolean(ENABLED_KEY, true));
    assert_eq!(TrailStyle::read(&fresh.data), TrailStyle::Line);
    fs::write(
        &path,
        r#"{"version":7,"portalEffect":{"cursorScalePercent":125}}"#,
    )
    .unwrap();
    let mut settings = Settings::load(directory.0.clone()).unwrap();
    assert!(settings.boolean(ENABLED_KEY, false));
    assert_eq!(TrailStyle::read(&settings.data), TrailStyle::Line);
    assert_eq!(settings.number("cursorScalePercent", 0.0), 125.0);

    settings.set(ENABLED_KEY, json!(false));
    settings.set(STYLE_KEY, json!("circuit"));
    settings.save().unwrap();
    let reloaded = Settings::load(directory.0.clone()).unwrap();
    assert!(!reloaded.boolean(ENABLED_KEY, true));
    assert_eq!(reloaded.data[STYLE_KEY], "Circuit");

    settings.set(ENABLED_KEY, json!("invalid"));
    settings.set(STYLE_KEY, json!("unknown"));
    settings.save().unwrap();
    let reloaded = Settings::load(directory.0.clone()).unwrap();
    assert!(reloaded.boolean(ENABLED_KEY, false));
    assert_eq!(TrailStyle::read(&reloaded.data), TrailStyle::Line);
    assert_eq!(reloaded.number("cursorScalePercent", 0.0), 125.0);
}
#[test]
fn removed_burn_opening_falls_back_and_saves_without_renumbering_other_openings() {
    for (stored, expected) in [
        (json!("BurnPaper"), "Ring"),
        (json!(5), "Ring"),
        (json!("5"), "Ring"),
        (json!(1), "GlassShatter"),
        (json!(3), "PixelLens"),
        (json!("VoxelPortal"), "PixelLens"),
        (json!("PixelLens"), "PixelLens"),
        (json!(4), "SoftBlob"),
    ] {
        let temporary = Temporary::new();
        let path = temporary.0.join("settings.json");
        fs::write(
            &path,
            json!({"version":7,"portalEffect":{"desktopRevealOpening":stored}}).to_string(),
        )
        .unwrap();
        let settings = Settings::load(temporary.0.clone()).unwrap();
        assert_eq!(settings.data["desktopRevealOpening"], expected);
        settings.save().unwrap();
        let saved: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(saved["portalEffect"]["desktopRevealOpening"], expected);
    }
}
#[test]
fn organizer_options_retire_on_save_without_resetting_other_settings() {
    let temp = Temporary::new();
    let path = temp.0.join("settings.json");
    for mode in [false, true] {
        for fallback in [false, true] {
            let original = json!({"version":7, "portalEffect":{
                "desktopRevealDesktopPassthrough":mode,
                "DesktopRevealPassThroughUnclippableWindows":fallback,
                "desktopRevealRadius":210, "desktopRevealHoldToFront":true, "future":13
            }})
            .to_string();
            fs::write(&path, &original).unwrap();
            let settings = Settings::load(temp.0.clone()).unwrap();
            assert_eq!(fs::read_to_string(&path).unwrap(), original);
            settings.save().unwrap();
            let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            let data = &saved["portalEffect"];
            assert!(data.get("desktopRevealDesktopPassthrough").is_none());
            assert!(data
                .get("DesktopRevealPassThroughUnclippableWindows")
                .is_none());
            assert_eq!(data["desktopRevealRadius"], 210);
            assert_eq!(data["desktopRevealHoldToFront"], true);
            assert_eq!(data["future"], 13);
        }
    }
}
#[test]
fn unknown_properties_survive_normalize_and_save() {
    let temporary = Temporary::new();
    fs::write(temporary.0.join("settings.json"),r#"{"version":7,"wrapperFuture":{"x":1},"portalEffect":{"future":{"null":null},"desktopSkillWidget":{"keep":true},"customMusicStyle":12,"musicLooks":{"future":6},"desktopCoverCluster":{"seed":81,"future":"keep"},"desktopRevealProcessKeys":[{"processName":"A.exe","key":65,"future":9}]}}"#).unwrap();
    let settings = Settings::load(temporary.0.clone()).unwrap();
    settings.save().unwrap();
    let document: Value =
        serde_json::from_slice(&fs::read(temporary.0.join("settings.json")).unwrap()).unwrap();
    assert_eq!(document["wrapperFuture"]["x"], 1);
    let data = &document["portalEffect"];
    assert_eq!(data["future"], json!({"null":null}));
    assert_eq!(data["desktopSkillWidget"], json!({"keep":true}));
    assert_eq!(data["customMusicStyle"], 12);
    assert_eq!(data["musicLooks"]["future"], 6);
    assert_eq!(data["desktopCoverCluster"]["future"], "keep");
    assert!(data["desktopCoverCluster"].get("seed").is_none());
    assert_eq!(data["desktopRevealProcessKeys"][0]["future"], 9);
}
#[test]
fn bad_file_backup_rotation_preserves_latest_three_originals() {
    let temporary = Temporary::new();
    let path = temporary.0.join("settings.json");
    for index in 0..5 {
        fs::write(&path, format!("broken-{index}")).unwrap();
        Settings::load(temporary.0.clone()).unwrap();
    }
    let mut backups: Vec<_> = fs::read_dir(&temporary.0)
        .unwrap()
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("settings.json.bad-")
        })
        .collect();
    assert_eq!(backups.len(), MAXIMUM_UNREADABLE_BACKUPS);
    backups.sort_by_key(|b| b.file_name());
    let mut contents: Vec<_> = backups
        .iter()
        .map(|b| fs::read_to_string(b.path()).unwrap())
        .collect();
    contents.sort();
    assert_eq!(contents, vec!["broken-2", "broken-3", "broken-4"]);
    let settings = Settings::load(temporary.0.clone()).unwrap();
    settings.save().unwrap();
    assert!(parse_legacy_json(&fs::read_to_string(path).unwrap()).is_ok());
}
#[test]
fn invalid_in_memory_type_cannot_replace_persisted_settings() {
    let temporary = Temporary::new();
    let path = temporary.0.join("settings.json");
    fs::write(&path, "{}").unwrap();
    let mut settings = Settings::load(temporary.0.clone()).unwrap();
    settings.set("animatedCursorEnabled", json!("invalid"));
    assert!(settings.save().is_err());
    assert_eq!(fs::read_to_string(path).unwrap(), "{}");
}

#[test]
fn inaccessible_existing_settings_cannot_be_loaded_as_defaults() {
    use std::os::windows::fs::OpenOptionsExt;
    let temporary = Temporary::new();
    let path = temporary.0.join("settings.json");
    let mut settings = Settings::load(temporary.0.clone()).unwrap();
    settings.data["desktopNote"]["text"] = json!("keep note");
    settings.data["desktopRevealWhitelist"] = json!(["explorer"]);
    settings.data["futureKey"] = json!("keep future");
    settings.save().unwrap();
    let original = fs::read(&path).unwrap();
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    assert!(Settings::load(temporary.0.clone()).is_err());
    drop(lock);
    assert_eq!(fs::read(&path).unwrap(), original);
    let mut session = Settings::load(temporary.0.clone()).unwrap();
    session.set("desktopRevealRadius", json!(345));
    session.save().unwrap();
    let reopened = Settings::load(temporary.0.clone()).unwrap();
    assert_eq!(reopened.data["desktopNote"]["text"], "keep note");
    assert_eq!(reopened.data["desktopRevealWhitelist"], json!(["explorer"]));
    assert_eq!(reopened.data["futureKey"], "keep future");
    assert_eq!(reopened.data["desktopRevealRadius"], 345);
}

#[test]
fn recovery_preserves_latest_good_document_and_deduplicates_invalid_originals() {
    let temporary = Temporary::new();
    let path = temporary.0.join("settings.json");
    fs::write(&path, r#"{"version":7,"wrapperFuture":42,"portalEffect":{"desktopNote":{"text":"keep"},"futureKey":12}}"#).unwrap();
    Settings::load(temporary.0.clone()).unwrap().save().unwrap();
    let good = fs::read(&path).unwrap();
    for text in ["bad-a", "bad-b", "bad-c", "bad-d", "bad-d", "bad-d"] {
        fs::write(&path, text).unwrap();
        let settings = Settings::load(temporary.0.clone()).unwrap();
        assert_eq!(settings.data["desktopNote"]["text"], "keep");
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
    }
    let backups = fs::read_dir(&temporary.0)
        .unwrap()
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("settings.json.bad-")
        })
        .map(|entry| fs::read(entry.path()).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(backups.len(), MAXIMUM_UNREADABLE_BACKUPS);
    assert_eq!(
        backups
            .iter()
            .filter(|bytes| bytes.as_slice() == b"bad-d")
            .count(),
        1
    );
    assert_eq!(
        fs::read(temporary.0.join("settings.json.last-good")).unwrap(),
        good
    );
    let mut recovered = Settings::load(temporary.0.clone()).unwrap();
    recovered.set("desktopRevealRadius", json!(345));
    recovered.save().unwrap();
    let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved["wrapperFuture"], 42);
    assert_eq!(saved["portalEffect"]["futureKey"], 12);
    assert_eq!(saved["portalEffect"]["desktopNote"]["text"], "keep");
}

#[test]
fn settings_changed_on_disk_after_loading_are_not_overwritten() {
    let temporary = Temporary::new();
    let path = temporary.0.join("settings.json");
    let mut settings = Settings::load(temporary.0.clone()).unwrap();
    let new_baseline = br#"{"portalEffect":{"future":true}}"#;
    fs::write(&path, new_baseline).unwrap();
    settings.set("desktopRevealRadius", json!(345));
    assert!(settings.save().is_err());
    assert_eq!(fs::read(path).unwrap(), new_baseline);
}

#[test]
fn import_requires_valid_source_settings_and_leaves_unrelated_files_untouched() {
    let temporary = Temporary::new();
    let source = temporary.0.join("source");
    let destination = temporary.0.join("destination");
    fs::create_dir_all(source.join("other")).unwrap();
    fs::create_dir_all(destination.join("other")).unwrap();
    fs::write(source.join("language.txt"), "en").unwrap();
    fs::write(source.join("other/test.txt"), "old").unwrap();
    fs::write(destination.join("other/test.txt"), "new").unwrap();
    assert!(Settings::import_from(&source, &destination).is_err());
    fs::write(source.join("settings.json"), "broken").unwrap();
    assert!(Settings::import_from(&source, &destination).is_err());
    assert!(!destination.join("language.txt").exists());
    fs::write(
        source.join("settings.json"),
        r#"{"portalEffect":{"desktopRevealRadius":300}}"#,
    )
    .unwrap();
    fs::write(destination.join("language.txt"), "zh-CN").unwrap();
    assert!(Settings::import_from(&source, &destination).is_err());
    assert_eq!(
        fs::read_to_string(destination.join("language.txt")).unwrap(),
        "zh-CN"
    );
    assert!(!destination.join("settings.json").exists());
    fs::remove_file(destination.join("language.txt")).unwrap();
    assert_eq!(Settings::import_from(&source, &destination).unwrap(), 2);
    assert_eq!(
        fs::read_to_string(destination.join("other/test.txt")).unwrap(),
        "new"
    );
    let settings = Settings::load(destination.clone()).unwrap();
    assert!(settings.english);
    assert_eq!(settings.data["desktopRevealRadius"], 300);
    assert!(Settings::import_from(&source, &source.join("nested")).is_err());
    assert!(Settings::import_from(&source, &temporary.0).is_err());
    assert!(Settings::import_from(&source, &source).is_err());
    assert!(Settings::import_from(&source, &destination).is_err());
}

#[test]
fn cluster_cover_count_defaults_clamps_and_survives_reload() {
    let directory = Temporary::new();
    let mut settings = Settings::load(directory.0.clone()).unwrap();
    assert_eq!(cluster_cover_count(&settings.data), 8);
    for (input, expected) in [(-1, 0), (0, 0), (8, 8), (24, 24), (99, 24)] {
        settings.data["desktopCoverCluster"]["floatingCount"] = json!(input);
        settings.save().unwrap();
        let restored = Settings::load(directory.0.clone()).unwrap();
        assert_eq!(cluster_cover_count(&restored.data), expected);
        assert_eq!(
            restored.data["desktopCoverCluster"]["floatingCount"],
            json!(expected)
        );
    }
}
