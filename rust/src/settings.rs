use serde_json::{json, Value};
use std::{
    cell::RefCell,
    fs,
    io::Write,
    path::{Path, PathBuf},
};
mod import;
#[cfg(test)]
mod model_tests;
mod normalize;
mod store;
pub(crate) mod trail_schema;
pub(crate) use normalize::burst_color_mask;
#[cfg(all(test, feature = "full"))]
pub(crate) use normalize::normalize as normalize_settings;
#[cfg(all(test, feature = "full"))]
pub(crate) use store::back_up as back_up_settings;
#[cfg(test)]
pub(crate) use store::MAXIMUM_UNREADABLE_BACKUPS;
pub const DEFAULT_CLUSTER_COVERS: usize = 8;
pub const MAX_CLUSTER_COVERS: usize = 24;

pub(crate) fn get_ci<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    let map = value.as_object()?;
    map.get(key).or_else(|| {
        map.iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v)
    })
}

pub(crate) fn toggle_burst_color(data: &mut Value, flag: u8) -> bool {
    let value = &mut data["musicLooks"]["burstColors"];
    let next = burst_color_mask(value) ^ flag;
    if next == 0 {
        return false;
    }
    *value = json!(next);
    true
}

pub fn cluster_cover_count(data: &Value) -> usize {
    data.pointer("/desktopCoverCluster/floatingCount")
        .and_then(Value::as_i64)
        .unwrap_or(DEFAULT_CLUSTER_COVERS as i64)
        .clamp(0, MAX_CLUSTER_COVERS as i64) as usize
}

#[derive(Clone, Debug)]
pub struct Settings {
    pub data: Value,
    document: Value,
    pub directory: PathBuf,
    pub english: bool,
    pub(crate) new_profile: bool,
    original: RefCell<Option<Vec<u8>>>,
}

impl Settings {
    pub fn load(directory: PathBuf) -> Result<Self, String> {
        let path = directory.join("settings.json");
        let original = match store::read(&path) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => {
                return Err(format!(
                    "无法读取设置 / Cannot read settings {}: {error}",
                    path.display()
                ))
            }
        };
        let decoded = match original.as_deref() {
            Some(bytes) => match store::decode_bytes(bytes) {
                Ok(settings) => Some(settings),
                Err(_) => {
                    store::back_up_bytes(&path, bytes)?;
                    store::recover(&path)?
                }
            },
            None => store::recover(&path)?,
        };
        let new_profile = original.is_none() && decoded.is_none();
        let (document, data) = decoded.unwrap_or_else(|| {
            let initial = if new_profile { defaults() } else { json!({}) };
            (
                json!({}),
                normalize::normalize(&initial).expect("source defaults normalize"),
            )
        });
        let english = fs::read_to_string(directory.join("language.txt"))
            .unwrap_or_default()
            .trim()
            == "en";
        Ok(Self {
            data,
            document,
            directory,
            english,
            new_profile,
            original: RefCell::new(original),
        })
    }
    pub fn boolean(&self, key: &str, fallback: bool) -> bool {
        self.value(key).and_then(Value::as_bool).unwrap_or(fallback)
    }
    pub fn number(&self, key: &str, fallback: f64) -> f64 {
        self.value(key)
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite())
            .unwrap_or(fallback)
    }
    pub fn text(&self, key: &str, fallback: &str) -> String {
        self.value(key)
            .and_then(Value::as_str)
            .unwrap_or(fallback)
            .into()
    }
    pub fn value(&self, key: &str) -> Option<&Value> {
        if key.starts_with('/') {
            self.data.pointer(key)
        } else {
            self.data.get(key)
        }
    }
    #[cfg(test)]
    pub(crate) fn set(&mut self, key: &str, value: Value) {
        self.data[key] = value;
    }
    pub fn save(&self) -> Result<(), String> {
        let mut output = normalize::normalize(&self.data)?;
        let object = output.as_object_mut().ok_or("Settings must be an object")?;
        if let Some(cluster) = object
            .get_mut("desktopCoverCluster")
            .and_then(Value::as_object_mut)
        {
            cluster.remove("seed");
        }
        let mut document = self.document.clone();
        document["version"] = json!(7);
        document["portalEffect"] = output;
        let path = self.directory.join("settings.json");
        let temporary = self.directory.join("settings.json.tmp");
        fs::create_dir_all(&self.directory).map_err(|e| e.to_string())?;
        let mut original = self.original.borrow_mut();
        let current = match fs::read(&path) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => {
                return Err(format!(
                    "Cannot read {} before saving: {error}",
                    path.display()
                ))
            }
        };
        if current != *original {
            return Err(format!(
                "Settings changed on disk since loading: {}",
                path.display()
            ));
        }
        if let Some(previous) = current
            .as_deref()
            .filter(|bytes| store::decode_bytes(bytes).is_ok())
        {
            store::record_good(&path, previous)?;
        }
        let bytes = serde_json::to_vec_pretty(&document).map_err(|e| e.to_string())?;
        write_synced(&path, &temporary, &bytes)?;
        *original = Some(bytes.clone());
        store::record_good(&path, &bytes)
    }
    pub(crate) fn save_language(&self) -> Result<(), String> {
        fs::create_dir_all(&self.directory).map_err(|e| e.to_string())?;
        write_synced(
            &self.directory.join("language.txt"),
            &self.directory.join("language.txt.tmp"),
            if self.english { b"en" } else { b"zh-CN" },
        )
    }
    pub fn label<'a>(&self, chinese: &'a str, english: &'a str) -> &'a str {
        if self.english {
            english
        } else {
            chinese
        }
    }
    pub fn import_from(source: &Path, destination: &Path) -> Result<usize, String> {
        import::import_from(source, destination)
    }
}

fn write_synced(path: &Path, temporary: &Path, bytes: &[u8]) -> Result<(), String> {
    let result = (|| {
        {
            let mut file = fs::File::create(temporary).map_err(|e| e.to_string())?;
            file.write_all(bytes).map_err(|e| e.to_string())?;
            file.sync_all().map_err(|e| e.to_string())?;
        }
        // MoveFileEx replaces atomically on Windows, preserving the old file on failure.
        crate::platform::replace_file(temporary, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

fn merge_defaults(target: &mut Value, defaults: &Value) {
    if let (Some(target), Some(defaults)) = (target.as_object_mut(), defaults.as_object()) {
        for (key, value) in defaults {
            if let Some(current) = target.get_mut(key) {
                merge_defaults(current, value);
            } else {
                target.insert(key.clone(), value.clone());
            }
        }
    }
}

pub fn defaults() -> Value {
    let mut data = v7_defaults();
    data["cursorTheme"] = json!("Standard");
    data[trail_schema::ENABLED_KEY] = json!(false);
    data["desktopRevealTriggerButton"] = json!("Right");
    for widget in ["desktopCoverCluster", "desktopMusicWidget", "desktopNote"] {
        data[widget]["displayMode"] = json!(2);
    }
    data
}

// Missing fields in existing v7 documents retain their original meaning.
fn v7_defaults() -> Value {
    use trail_schema::{
        TrailLineColor, TrailStyle, DEFAULT_ENABLED, ENABLED_KEY, LINE_COLOR_KEY, STYLE_KEY,
    };
    let mut data = crate::bundled_assets::default_settings();
    data["desktopNote"] = json!({
        "enabled": false, "text": "", "x": i32::MIN, "y": i32::MIN,
        "size": 320, "height": 0, "fontSize": 18, "displayMode": 0
    });
    data["desktopCoverCluster"]["floatingCount"] = json!(DEFAULT_CLUSTER_COVERS);
    data["desktopWidgetMouseDodge"] = json!(false);
    data[ENABLED_KEY] = json!(DEFAULT_ENABLED);
    data[STYLE_KEY] = json!(TrailStyle::default().name());
    data[LINE_COLOR_KEY] = json!(TrailLineColor::default().name());
    data
}

/// System.Text.Json compatibility: comments and trailing commas without changing string contents.
pub fn parse_legacy_json(text: &str) -> Result<Value, String> {
    let chars: Vec<char> = text.trim_start_matches('\u{feff}').chars().collect();
    let mut filtered = String::new();
    let (mut i, mut string, mut escaped) = (0, false, false);
    while i < chars.len() {
        let ch = chars[i];
        if string {
            filtered.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                string = false;
            }
            i += 1;
            continue;
        }
        if ch == '"' {
            string = true;
            filtered.push(ch);
            i += 1;
            continue;
        }
        if ch == '/' && chars.get(i + 1) == Some(&'/') {
            i += 2;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            filtered.push('\n');
            continue;
        }
        if ch == '/' && chars.get(i + 1) == Some(&'*') {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            if i + 1 >= chars.len() {
                return Err("Unterminated JSON comment".into());
            }
            i += 2;
            filtered.push(' ');
            continue;
        }
        filtered.push(ch);
        i += 1;
    }
    let chars: Vec<char> = filtered.chars().collect();
    let (mut output, mut string, mut escaped) = (String::new(), false, false);
    for (i, &ch) in chars.iter().enumerate() {
        if !string
            && ch == ','
            && matches!(
                chars.iter().skip(i + 1).find(|ch| !ch.is_whitespace()),
                Some('}' | ']')
            )
        {
            continue;
        }
        output.push(ch);
        if string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                string = false;
            }
        } else if ch == '"' {
            string = true;
        }
    }
    serde_json::from_str(&output).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_comments_preserve_urls_and_strings() {
        let v = parse_legacy_json(
            "{ /* settings */ \"path\":\"https://a/b,}\", // next\n\"array\":[1,2,],}",
        )
        .unwrap();
        assert_eq!(v["path"], "https://a/b,}");
        assert_eq!(v["array"], json!([1, 2]));
        assert!(parse_legacy_json("{/* missing").is_err());
    }
    #[test]
    fn merges_without_discarding_existing_or_unknown_values() {
        let mut v = json!({"cursorScalePercent":130,"future":{"x":1},"desktopCoverCluster":{"enabled":true}});
        merge_defaults(&mut v, &defaults());
        assert_eq!(v["cursorScalePercent"], 130);
        assert_eq!(v["future"]["x"], 1);
        assert_eq!(v["desktopCoverCluster"]["enabled"], true);
        assert_eq!(v["desktopMusicWidget"]["size"], 320);
    }
    #[test]
    fn persisted_wrapper_and_original_values_survive_round_trip() {
        let path =
            std::env::temp_dir().join(format!("interesting-rust-settings-{}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("settings.json"),r#"{"version":7,"other":42,"portalEffect":{"cursorScalePercent":130,"cursorTheme":"CartoonHand","future":{"x":1}}}"#).unwrap();
        let settings = Settings::load(path.clone()).unwrap();
        assert_eq!(settings.number("cursorScalePercent", 0.0), 130.0);
        settings.save().unwrap();
        let saved: Value =
            serde_json::from_slice(&fs::read(path.join("settings.json")).unwrap()).unwrap();
        assert_eq!(saved["other"], 42);
        assert_eq!(saved["portalEffect"]["future"]["x"], 1);
        assert_eq!(saved["portalEffect"]["cursorTheme"], "CartoonHand");
        fs::remove_file(path.join("settings.json")).unwrap();
        fs::remove_file(path.join("settings.json.last-good")).unwrap();
        fs::remove_dir(path).unwrap();
    }
}
