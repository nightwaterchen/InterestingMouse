//! PortalEffectSettings.NormalizeValues and its immediate nested source models.
use super::trail_schema::{
    TrailLineColor, TrailStyle, DEFAULT_ENABLED, ENABLED_KEY, LINE_COLOR_KEY, STYLE_KEY,
};
use super::{merge_defaults, v7_defaults};
use serde_json::{json, Value};
use std::cmp::Ordering;

const FLOATS: &[&str] = &[
    "sparkStartTurns",
    "portalCompleteTurns",
    "sparkLeadSeconds",
    "portalFadeInSeconds",
    "tipSparkArcDegrees",
    "portalHoldSeconds",
    "portalFadeOutSeconds",
    "minimumFitTurns",
    "movementGapSeconds",
    "invalidTrailSeconds",
    "maximumStrokeCornerDegrees",
    "geometryResponseSeconds",
    "formedGeometryResponseSeconds",
    "opacityRiseSeconds",
    "astraMusicIdleSeconds",
];
const LENIENT: &[&str] = &[
    "desktopRevealActivationKey",
    "desktopRevealTriggerButton",
    "desktopRevealOpening",
    "cursorTheme",
    ENABLED_KEY,
    STYLE_KEY,
    LINE_COLOR_KEY,
];

fn i32_value(value: &Value) -> bool {
    value.as_i64().is_some_and(|n| i32::try_from(n).is_ok())
}
fn invalid(path: &str) -> String {
    format!("Invalid settings value at {path}")
}

/// The C# deserializer rejects wrong types for ordinary properties, but its lenient
/// enum converters deliberately consume arbitrary values and return an unknown enum.
pub fn validate(data: &Value) -> Result<(), String> {
    let object = data.as_object().ok_or_else(|| invalid("portalEffect"))?;
    let schema = v7_defaults();
    for (key, default) in schema.as_object().unwrap() {
        let Some(value) = object.get(key) else {
            continue;
        };
        if LENIENT.contains(&key.as_str()) {
            continue;
        }
        let valid = if key == "musicScalePercent" {
            value.is_null() || i32_value(value)
        } else if FLOATS.contains(&key.as_str()) {
            value.as_f64().is_some_and(f64::is_finite)
        } else if default.is_boolean() {
            value.is_boolean()
        } else if default.is_number() {
            i32_value(value)
        } else if default.is_string() {
            value.is_null() || value.is_string()
        } else if default.is_object() {
            if value.is_null() {
                true
            } else if let Some(nested) = value.as_object() {
                for (name, model) in default.as_object().unwrap() {
                    if key == "musicLooks" && name != "chladniSides" {
                        continue;
                    }
                    if let Some(v) = nested.get(name) {
                        let okay = if model.is_boolean() {
                            v.is_boolean()
                        } else if model.is_string() {
                            v.is_string()
                        } else {
                            i32_value(v)
                        };
                        if !okay {
                            return Err(invalid(&format!("{key}.{name}")));
                        }
                    }
                }
                true
            } else {
                false
            }
        } else if key == "desktopRevealWhitelist" {
            value.is_null()
                || value
                    .as_array()
                    .is_some_and(|v| v.iter().all(|x| x.is_null() || x.is_string()))
        } else if key == "desktopRevealProcessKeys" {
            if value.is_null() {
                true
            } else if let Some(rules) = value.as_array() {
                for rule in rules {
                    if rule.is_null() {
                        continue;
                    }
                    let Some(rule) = rule.as_object() else {
                        return Err(invalid(key));
                    };
                    if rule
                        .get("processName")
                        .is_some_and(|v| !v.is_null() && !v.is_string())
                        || rule.get("key").is_some_and(|v| !i32_value(v))
                    {
                        return Err(invalid(key));
                    }
                }
                true
            } else {
                false
            }
        } else {
            true
        };
        if !valid {
            return Err(invalid(key));
        }
    }
    Ok(())
}

fn integer(data: &Value, key: &str) -> i64 {
    data[key].as_i64().unwrap_or(0)
}
fn clamp_int(data: &mut Value, key: &str, min: i64, max: i64) {
    data[key] = json!(integer(data, key).clamp(min, max));
}
fn clamp_float(data: &mut Value, fallback: &Value, key: &str, min: f64, max: f64) {
    let n = data[key]
        .as_f64()
        .filter(|n| n.is_finite())
        .unwrap_or_else(|| fallback[key].as_f64().unwrap());
    data[key] = json!(n.clamp(min, max));
}

fn parse_enum(value: &Value, names: &[&str]) -> i32 {
    if let Some(number) = value.as_i64().and_then(|n| i32::try_from(n).ok()) {
        return number;
    }
    let Some(text) = value.as_str().map(str::trim) else {
        return i32::MIN;
    };
    if let Ok(number) = text.parse::<i32>() {
        return number;
    }
    let mut output = 0;
    for name in text.split(',').map(str::trim) {
        let Some(index) = names.iter().position(|n| n.eq_ignore_ascii_case(name)) else {
            return i32::MIN;
        };
        output |= index as i32;
    }
    output
}
fn enum_named(data: &mut Value, key: &str, names: &[&str], fallback: usize) -> usize {
    let n = parse_enum(&data[key], names);
    let n = if n >= 0 && (n as usize) < names.len() {
        n as usize
    } else {
        fallback
    };
    data[key] = json!(names[n]);
    n
}
fn enum_numeric(data: &mut Value, key: &str, count: i64, fallback: i64) {
    let n = integer(data, key);
    data[key] = json!(if n >= 0 && n < count { n } else { fallback });
}
fn burst(value: &Value) -> i32 {
    if let Some(n) = value.as_i64().and_then(|n| i32::try_from(n).ok()) {
        return n;
    }
    let Some(text) = value.as_str().map(str::trim) else {
        return i32::MIN;
    };
    if let Ok(n) = text.parse::<i32>() {
        return n;
    }
    let mut output = 0;
    for s in text.split(',').map(str::trim) {
        let Some(n) = [
            "None", "Cyan", "Blue", "Violet", "Magenta", "Pink", "Orange", "Gold", "Green",
            "Default", "All",
        ]
        .iter()
        .position(|n| n.eq_ignore_ascii_case(s)) else {
            return i32::MIN;
        };
        output |= [0, 1, 2, 4, 8, 16, 32, 64, 128, 127, 255][n];
    }
    output
}

pub(crate) fn burst_color_mask(value: &Value) -> u8 {
    match burst(value) as u8 {
        0 => 127,
        mask => mask,
    }
}

pub fn valid_key(key: i64) -> bool {
    matches!(key, 0xa0..=0xa5 | 0x20 | 0x09 | 0x41..=0x5a | 0x30..=0x39 | 0x70..=0x87)
}
fn process_name(name: &str) -> String {
    let name = name.trim();
    let name = if name.len() >= 4 && name.as_bytes()[name.len() - 4..].eq_ignore_ascii_case(b".exe")
    {
        &name[..name.len() - 4]
    } else {
        name
    };
    if name
        .chars()
        .any(|c| c < '\u{20}' || "<>:\"/\\|?*".contains(c))
    {
        String::new()
    } else {
        name.into()
    }
}
fn ordinal(a: &str, b: &str) -> Ordering {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CompareStringOrdinal(a: *const u16, an: i32, b: *const u16, bn: i32, ignore: i32)
            -> i32;
    }
    let a: Vec<u16> = a.encode_utf16().collect();
    let b: Vec<u16> = b.encode_utf16().collect();
    match unsafe { CompareStringOrdinal(a.as_ptr(), a.len() as i32, b.as_ptr(), b.len() as i32, 1) }
    {
        1 => Ordering::Less,
        2 => Ordering::Equal,
        3 => Ordering::Greater,
        _ => a.cmp(&b),
    }
}
fn normalize_names(data: &mut Value) {
    let mut names: Vec<String> = data["desktopRevealWhitelist"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(process_name)
        .filter(|n| !n.is_empty())
        .collect();
    names.sort_by(|a, b| ordinal(a, b));
    names.dedup_by(|a, b| ordinal(a, b) == Ordering::Equal);
    data["desktopRevealWhitelist"] = json!(names);
    let mut rules: Vec<Value> = Vec::new();
    for rule in data["desktopRevealProcessKeys"]
        .as_array()
        .into_iter()
        .flatten()
        .rev()
    {
        if !valid_key(integer(rule, "key")) {
            continue;
        }
        let name = process_name(rule["processName"].as_str().unwrap_or_default());
        if name.is_empty()
            || rules
                .iter()
                .any(|r| ordinal(r["processName"].as_str().unwrap(), &name) == Ordering::Equal)
        {
            continue;
        }
        let mut rule = rule.clone();
        rule["processName"] = json!(name);
        rules.push(rule);
    }
    rules.sort_by(|a, b| {
        ordinal(
            a["processName"].as_str().unwrap(),
            b["processName"].as_str().unwrap(),
        )
    });
    data["desktopRevealProcessKeys"] = json!(rules);
}

pub fn normalize(input: &Value) -> Result<Value, String> {
    validate(input)?;
    let defaults = v7_defaults();
    let mut data = input.clone();
    data.as_object_mut().unwrap().retain(|key, _| {
        !key.eq_ignore_ascii_case("desktopRevealDesktopPassthrough")
            && !key.eq_ignore_ascii_case("desktopRevealPassThroughUnclippableWindows")
    });
    merge_defaults(&mut data, &defaults);
    if data["desktopNote"].is_null() {
        data["desktopNote"] = defaults["desktopNote"].clone();
    }
    data[ENABLED_KEY] = json!(data[ENABLED_KEY].as_bool().unwrap_or(DEFAULT_ENABLED));
    data[STYLE_KEY] = json!(TrailStyle::read(&data).name());
    data[LINE_COLOR_KEY] = json!(TrailLineColor::read(&data).name());
    for (key, min, max) in [
        ("sparkReadyPercent", 5, 95),
        ("ringStartPercent", 5, 95),
        ("ringSparkAmountPercent", 25, 300),
        ("flyingSparkAmountPercent", 25, 300),
        ("particleMotionPercent", 25, 250),
        ("portalScalePercent", 50, 200),
        ("ringThicknessPercent", 25, 300),
        ("ringBrightnessPercent", 0, 300),
        ("interiorBrightnessPercent", 0, 300),
        ("swirlSpeedPercent", 0, 300),
        ("sparkBrightnessPercent", 0, 300),
        ("flyingSparkLifetimePercent", 50, 400),
        ("tipSparkLifetimePercent", 50, 400),
        ("sparkFadeInPercent", 0, 30),
        ("directionConsistencyPercent", 50, 100),
        ("radialTolerancePercent", 10, 80),
        ("desktopRevealRadius", 72, 640),
        ("cursorScalePercent", 50, 200),
    ] {
        clamp_int(&mut data, key, min, max);
    }
    for (key, min, max) in [
        ("sparkStartTurns", 0.4, 1.5),
        ("portalCompleteTurns", 1.2, 4.0),
        ("sparkLeadSeconds", 0.3, 5.0),
        ("portalFadeInSeconds", 0.1, 3.0),
        ("tipSparkArcDegrees", 10.0, 180.0),
        ("portalHoldSeconds", 0.1, 5.0),
        ("portalFadeOutSeconds", 0.1, 3.0),
        ("minimumFitTurns", 0.2, 1.2),
        ("movementGapSeconds", 0.1, 2.0),
        ("invalidTrailSeconds", 0.05, 1.0),
        ("maximumStrokeCornerDegrees", 30.0, 140.0),
        ("geometryResponseSeconds", 0.02, 2.0),
        ("formedGeometryResponseSeconds", 0.02, 2.0),
        ("opacityRiseSeconds", 0.03, 1.0),
        ("astraMusicIdleSeconds", 0.0, 60.0),
    ] {
        clamp_float(&mut data, &defaults, key, min, max);
    }
    data["portalCompleteTurns"] = json!(data["portalCompleteTurns"]
        .as_f64()
        .unwrap()
        .max(data["sparkStartTurns"].as_f64().unwrap() + 1.0));
    clamp_int(&mut data, "minimumRenderedRadius", 16, 312);
    let min = integer(&data, "minimumRenderedRadius");
    clamp_int(&mut data, "maximumRenderedRadius", min + 8, 320);
    clamp_int(&mut data, "minimumGestureRadius", 12, 620);
    let min = integer(&data, "minimumGestureRadius");
    clamp_int(&mut data, "maximumGestureRadius", min + 20, 640);
    let min = (integer(&data, "sparkFadeInPercent") + 5).max(10);
    clamp_int(&mut data, "sparkFadeOutStartPercent", min, 95);
    let music_scale = data["musicScalePercent"]
        .as_i64()
        .unwrap_or_else(|| integer(&data, "cursorScalePercent"));
    data["musicScalePercent"] = json!(music_scale.clamp(50, 200));
    enum_named(
        &mut data,
        "desktopRevealActivationKey",
        &["LeftControl", "LeftAlt", "LeftShift"],
        0,
    );
    enum_named(
        &mut data,
        "desktopRevealTriggerButton",
        &["Middle", "Right"],
        0,
    );
    if data["desktopRevealOpening"]
        .as_str()
        .is_some_and(|s| s.eq_ignore_ascii_case("VoxelPortal"))
    {
        data["desktopRevealOpening"] = json!("PixelLens");
    }
    let opening = enum_named(
        &mut data,
        "desktopRevealOpening",
        &[
            "Ring",
            "GlassShatter",
            "HoldToFront",
            "PixelLens",
            "SoftBlob",
        ],
        0,
    );
    if opening == 2 {
        data["desktopRevealOpening"] = json!("Ring");
        data["desktopRevealHoldToFront"] = json!(true);
    }
    enum_named(
        &mut data,
        "cursorTheme",
        &["Standard", "Black", "CartoonHand", "Custom", "Astra"],
        1,
    );
    enum_numeric(&mut data, "musicEffect", 5, 0);
    enum_numeric(&mut data, "astraBackground", 3, 0);
    if !valid_key(integer(&data, "desktopRevealCustomKey")) {
        data["desktopRevealCustomKey"] = json!(0);
    }
    for key in ["cursorBodyRgb", "cursorOutlineRgb", "cursorAccentRgb"] {
        if !(0..=0xffffff).contains(&integer(&data, key)) {
            data[key] = defaults[key].clone();
        }
    }
    data["astraPhotoPath"] = json!(data["astraPhotoPath"].as_str().unwrap_or_default().trim());
    let styles: String = data["customCursorStyles"]
        .as_str()
        .unwrap_or_default()
        .encode_utf16()
        .take(33)
        .map(|c| {
            if matches!(c, 48 | 49 | 50 | 52) {
                char::from_u32(c as u32).unwrap()
            } else {
                '-'
            }
        })
        .collect();
    data["customCursorStyles"] = json!(styles.trim_end_matches('-'));
    let shapes: String = data["customCursorShapes"]
        .as_str()
        .unwrap_or_default()
        .encode_utf16()
        .take(33)
        .enumerate()
        .map(|(i, c)| {
            if c > 65 && c <= 97 && c as usize != 65 + i {
                char::from_u32(c as u32).unwrap()
            } else {
                '-'
            }
        })
        .collect();
    data["customCursorShapes"] = json!(shapes.trim_end_matches('-'));
    if data["standaloneMusic"].is_null() {
        data["standaloneMusic"] = defaults["standaloneMusic"].clone();
    }
    if data["musicLooks"].is_null() {
        data["musicLooks"] = defaults["musicLooks"].clone();
    }
    let looks = &mut data["musicLooks"];
    enum_named(
        looks,
        "contourBackground",
        &["Default", "Black", "White", "Transparent"],
        0,
    );
    enum_named(
        looks,
        "discColor",
        &[
            "Default", "Blue", "Violet", "Magenta", "Red", "Orange", "Green", "Graphite",
        ],
        0,
    );
    enum_named(
        looks,
        "ringAccent",
        &[
            "Default", "Orange", "Gold", "Green", "Cyan", "Blue", "Violet", "Magenta",
        ],
        0,
    );
    let colors = burst_color_mask(&looks["burstColors"]);
    looks["burstColors"] = if colors == 127 {
        json!("Default")
    } else if colors == 255 {
        json!("All")
    } else if let Some(index) = [1, 2, 4, 8, 16, 32, 64, 128]
        .iter()
        .position(|n| *n == colors)
    {
        json!(["Cyan", "Blue", "Violet", "Magenta", "Pink", "Orange", "Gold", "Green"][index])
    } else {
        json!(colors)
    };
    if ![2, 3, 4, 5, 6, 7, 8, 9, 10, 12, 16, 24, 0].contains(&integer(looks, "chladniSides")) {
        looks["chladniSides"] = json!(24);
    }
    if data["desktopCoverCluster"].is_object() {
        let count = super::cluster_cover_count(&data);
        data["desktopCoverCluster"]["floatingCount"] = json!(count);
        data["desktopCoverCluster"]["seed"] = json!(42);
    }
    normalize_names(&mut data);
    Ok(data)
}

pub fn migrate(data: &mut Value, version: i64) {
    if version < 7 && integer(data, "flyingSparkAmountPercent") == 235 {
        data["flyingSparkAmountPercent"] = json!(90);
    }
    if version < 6 && integer(data, "cursorBodyRgb") == 0x111418 {
        data["cursorBodyRgb"] = json!(0xffffff);
    }
    if version < 7
        && integer(data, "cursorBodyRgb") == 0
        && integer(data, "cursorOutlineRgb") == 0xffffff
        && integer(data, "cursorAccentRgb") == 0x336ab6
    {
        data["cursorBodyRgb"] = json!(0xffffff);
        data["cursorOutlineRgb"] = json!(0);
    }
    if integer(data, "cursorBodyRgb") == 0xffffff
        && integer(data, "cursorOutlineRgb") == 0x111418
        && integer(data, "cursorAccentRgb") == 0x336ab6
    {
        data["cursorOutlineRgb"] = json!(0);
    }
}
