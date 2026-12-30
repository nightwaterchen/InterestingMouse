//! Geometry and values from CursorMusicLookMenu / MusicSwatchRowControl.
use super::palette;
use super::{ink, Action, PaperKit};
use crate::{
    frontend::Canvas,
    pointer::trail::TrailLineColor,
    settings::{burst_color_mask, Settings},
};
use serde_json::{json, Value};
use std::sync::OnceLock;

pub const SIDES: [i64; 13] = [2, 3, 4, 5, 6, 7, 8, 9, 10, 12, 16, 24, 0];
pub(super) fn catalog(id: u8) -> &'static [Value] {
    static COLORS: OnceLock<Value> = OnceLock::new();
    let colors = COLORS.get_or_init(crate::bundled_assets::music_colors);
    colors[match id {
        1 => "disc",
        2 => "burst",
        _ => "rings",
    }]
    .as_array()
    .unwrap()
}
fn key(id: u8) -> &'static str {
    match id {
        0 => "contourBackground",
        1 => "discColor",
        2 => "burstColors",
        3 => "ringAccent",
        _ => "chladniSides",
    }
}
pub(super) fn selected(id: u8, swatch: &Value, s: &Settings) -> bool {
    let value = &s.data["musicLooks"][key(id)];
    if id == 2 {
        u64::from(burst_color_mask(value)) & swatch["flag"].as_u64().unwrap() != 0
    } else {
        value == &swatch["value"] || value.as_u64() == swatch["flag"].as_u64()
    }
}
fn color_name(id: u8, swatch: &Value, english: bool) -> &str {
    if english {
        match swatch["value"].as_str().unwrap() {
            "Default" => {
                if id == 1 {
                    "Cyan"
                } else {
                    "Red"
                }
            }
            value => value,
        }
    } else {
        swatch["name"].as_str().unwrap()
    }
}
pub fn height(id: u8) -> f32 {
    28.0 + 38.0
        + if id == 0 {
            32.0 + 3.0 * 38.0
        } else if id == 4 {
            76.0
        } else if id == 2 {
            32.0 + 74.0
        } else {
            32.0 + 58.0
        }
}
pub(super) fn default_selected(id: u8, s: &Settings) -> bool {
    let v = &s.data["musicLooks"][key(id)];
    if id == 4 {
        v.as_i64() == Some(24)
    } else if id == 2 {
        burst_color_mask(v) == 127
    } else {
        v.as_str() == Some("Default") || v.as_u64() == Some(0)
    }
}
pub(super) fn circle_x(index: usize, count: usize) -> f32 {
    12.0 + (272.0 - (count as f32 * 24.0 + (count - 1) as f32 * 7.0)) / 2.0 + index as f32 * 31.0
}
pub fn hit(id: u8, x: f32, y: f32) -> Option<usize> {
    if (14.0..52.0).contains(&y) {
        return Some(0);
    }
    if id == 0 {
        return (84.0..198.0)
            .contains(&y)
            .then(|| 1 + ((y - 84.0) / 38.0) as usize);
    }
    if id == 4 {
        return (88.0..126.0).contains(&y).then_some(1);
    }
    catalog(id)
        .iter()
        .enumerate()
        .find(|(i, _)| {
            (x - circle_x(*i, catalog(id).len()) - 12.0).powi(2) + (y - 102.0).powi(2)
                <= 144.0 * 1.3
        })
        .map(|(i, _)| i + 1)
}
pub fn action(id: u8, index: usize, x: f32) -> Action {
    let value = if index == 0 {
        if id == 4 {
            json!(24)
        } else {
            json!("Default")
        }
    } else if id == 0 {
        json!(["Black", "White", "Transparent"][index - 1])
    } else if id == 4 {
        json!(SIDES[((x - 24.0) / 246.0 * 12.0).round().clamp(0.0, 12.0) as usize])
    } else if id == 2 {
        return Action::ToggleBurstColor(catalog(2)[index - 1]["flag"].as_u64().unwrap() as u8);
    } else {
        catalog(id)[index - 1]["value"].clone()
    };
    Action::Set(format!("/musicLooks/{}", key(id)), value)
}
pub fn draw(
    c: &mut Canvas,
    kit: &PaperKit,
    id: u8,
    s: &Settings,
    scale: f32,
    hover: Option<usize>,
) {
    let z = scale;
    if default_selected(id, s) {
        kit.shape(c, "hl.272x38", 12.0 * z, 14.0 * z, z);
    }
    if hover == Some(0) {
        kit.shape(c, "shade.272x38", 12.0 * z, 14.0 * z, z);
    }
    c.text(
        48.0 * z,
        14.0 * z,
        180.0 * z,
        38.0 * z,
        s.label("默认", "Default"),
        14.0 * z,
        ink(),
        false,
    );
    kit.shape(
        c,
        if default_selected(id, s) {
            "radio.on.1"
        } else {
            "radio.off.1"
        },
        22.0 * z,
        24.0 * z,
        z,
    );
    if id == 4 {
        let sides = s.number("/musicLooks/chladniSides", 24.0) as i64;
        let label = if sides == 0 {
            s.label("圆形", "Circle").to_owned()
        } else if sides == 2 {
            s.label("细条", "Line").to_owned()
        } else {
            sides.to_string()
        };
        c.text(
            24.0 * z,
            57.0 * z,
            120.0 * z,
            26.0 * z,
            s.label("板形", "Plate shape"),
            14.0 * z,
            ink(),
            false,
        );
        c.text_aligned(
            145.0 * z,
            57.0 * z,
            125.0 * z,
            26.0 * z,
            &label,
            14.0 * z,
            ink(),
            false,
            2,
        );
        c.line(
            24.0 * z,
            104.0 * z,
            270.0 * z,
            104.0 * z,
            palette::muted(),
            1.0 * z,
        );
        let t = SIDES.iter().position(|&v| v == sides).unwrap_or(11) as f32 / 12.0;
        for i in 0..13 {
            let x = (24.0 + i as f32 / 12.0 * 246.0) * z;
            c.line(x, 101.0 * z, x, 107.0 * z, palette::muted(), z);
        }
        c.ellipse(
            (19.0 + t * 246.0) * z,
            99.0 * z,
            10.0 * z,
            10.0 * z,
            ink(),
            None,
        );
        return;
    }
    c.text(
        24.0 * z,
        52.0 * z,
        248.0 * z,
        32.0 * z,
        s.label(
            if id == 0 {
                "背景"
            } else if id == 2 {
                "混色（可多选）"
            } else if id == 3 {
                "强调色"
            } else {
                "颜色"
            },
            if id == 0 {
                "Background"
            } else if id == 2 {
                "Mix (pick several)"
            } else if id == 3 {
                "Accent"
            } else {
                "Colour"
            },
        ),
        12.0 * z,
        palette::muted(),
        false,
    );
    if id == 0 {
        for (i, (zh, en, value)) in [
            ("黑色", "Black", "Black"),
            ("白色", "White", "White"),
            ("透明", "Transparent", "Transparent"),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 84.0 + i as f32 * 38.0;
            if s.data["musicLooks"][key(id)] == value
                || s.data["musicLooks"][key(id)].as_u64() == Some(i as u64 + 1)
            {
                kit.shape(c, "hl.272x38", 12.0 * z, y * z, z);
            }
            if hover == Some(i + 1) {
                kit.shape(c, "shade.272x38", 12.0 * z, y * z, z);
            }
            c.text(
                48.0 * z,
                y * z,
                180.0 * z,
                38.0 * z,
                s.label(zh, en),
                14.0 * z,
                ink(),
                false,
            );
            let on = s.data["musicLooks"][key(id)] == value
                || s.data["musicLooks"][key(id)].as_u64() == Some(i as u64 + 1);
            kit.shape(
                c,
                if on { "radio.on.1" } else { "radio.off.1" },
                22.0 * z,
                (y + 10.0) * z,
                z,
            );
        }
        return;
    }
    let mut names = vec![];
    for (i, swatch) in catalog(id).iter().enumerate() {
        let x = circle_x(i, catalog(id).len());
        let on = selected(id, swatch, s);
        if on {
            c.ellipse(
                (x - 4.0) * z,
                86.0 * z,
                32.0 * z,
                32.0 * z,
                palette::highlight(),
                None,
            );
            names.push(color_name(id, swatch, s.english));
        }
        c.ellipse(
            (x + 1.0) * z,
            91.0 * z,
            22.0 * z,
            22.0 * z,
            swatch["argb"].as_u64().unwrap() as u32,
            None,
        );
        kit.shape(c, "ringOption", x * z, 90.0 * z, 24.0 / 42.0 * z);
        if hover == Some(i + 1) {
            c.ellipse(
                (x - 1.0) * z,
                89.0 * z,
                26.0 * z,
                26.0 * z,
                0xffe3262e,
                Some(z),
            );
        }
    }
    let text = hover
        .filter(|&i| id != 2 && i > 0)
        .and_then(|i| catalog(id).get(i - 1))
        .map(|v| color_name(id, v, s.english))
        .map(str::to_owned)
        .unwrap_or_else(|| names.join(s.label("、", ", ")));
    let wrap_names = id == 2 && c.measure_text(&text, 12.0 * z, false) > 252.0 * z;
    c.text_layout(
        22.0 * z,
        120.0 * z,
        252.0 * z,
        if wrap_names { 32.0 } else { 16.0 } * z,
        &text,
        12.0 * z,
        palette::muted(),
        false,
        "Microsoft YaHei UI",
        if wrap_names { 0 } else { 4096 },
        0,
        if wrap_names { 0 } else { 1 },
        3,
    );
}

pub fn trail_height() -> f32 {
    28.0 + 38.0 + 32.0 + 58.0
}

pub fn trail_hit(x: f32, y: f32) -> Option<usize> {
    if (14.0..52.0).contains(&y) {
        return Some(0);
    }
    let count = TrailLineColor::ALL.len();
    TrailLineColor::ALL
        .iter()
        .enumerate()
        .find(|(i, _)| (x - circle_x(*i, count) - 12.0).powi(2) + (y - 102.0).powi(2) <= 144.0 * 1.3)
        .map(|(i, _)| i + 1)
}

pub fn trail_action(index: usize) -> Action {
    let color = if index == 0 {
        TrailLineColor::Default
    } else {
        TrailLineColor::ALL
            .get(index - 1)
            .copied()
            .unwrap_or(TrailLineColor::Default)
    };
    Action::SetTrailColor(color.name().into())
}

pub fn draw_trail_color(
    c: &mut Canvas,
    kit: &PaperKit,
    s: &Settings,
    scale: f32,
    hover: Option<usize>,
) {
    let z = scale;
    let current = TrailLineColor::read(&s.data);
    let is_default = current == TrailLineColor::Default;
    if is_default {
        kit.shape(c, "hl.272x38", 12.0 * z, 14.0 * z, z);
    }
    if hover == Some(0) {
        kit.shape(c, "shade.272x38", 12.0 * z, 14.0 * z, z);
    }
    c.text(
        48.0 * z,
        14.0 * z,
        180.0 * z,
        38.0 * z,
        s.label("默认", "Default"),
        14.0 * z,
        ink(),
        false,
    );
    kit.shape(
        c,
        if is_default {
            "radio.on.1"
        } else {
            "radio.off.1"
        },
        22.0 * z,
        24.0 * z,
        z,
    );
    c.text(
        24.0 * z,
        52.0 * z,
        248.0 * z,
        32.0 * z,
        s.label("颜色", "Colour"),
        12.0 * z,
        palette::muted(),
        false,
    );
    let count = TrailLineColor::ALL.len();
    for (i, &swatch) in TrailLineColor::ALL.iter().enumerate() {
        let x = circle_x(i, count);
        let on = current == swatch;
        if on {
            c.ellipse(
                (x - 4.0) * z,
                86.0 * z,
                32.0 * z,
                32.0 * z,
                palette::highlight(),
                None,
            );
        }
        c.ellipse(
            (x + 1.0) * z,
            91.0 * z,
            22.0 * z,
            22.0 * z,
            swatch.argb(),
            None,
        );
        kit.shape(c, "ringOption", x * z, 90.0 * z, 24.0 / 42.0 * z);
        if hover == Some(i + 1) {
            c.ellipse(
                (x - 1.0) * z,
                89.0 * z,
                26.0 * z,
                26.0 * z,
                0xffe3262e,
                Some(z),
            );
        }
    }
    let text = hover
        .filter(|&i| i > 0)
        .and_then(|i| TrailLineColor::ALL.get(i - 1))
        .copied()
        .unwrap_or(current)
        .label(s.english);
    c.text_layout(
        22.0 * z,
        120.0 * z,
        252.0 * z,
        16.0 * z,
        text,
        12.0 * z,
        palette::muted(),
        false,
        "Microsoft YaHei UI",
        4096,
        0,
        1,
        3,
    );
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_burst_flags_do_not_allow_empty() {
        let mut s =
            Settings::load(std::env::temp_dir().join("interesting-rust-palette-test")).unwrap();
        s.data["musicLooks"]["burstColors"] = json!(1);
        assert!(!crate::settings::toggle_burst_color(&mut s.data, 1));
        assert_eq!(s.data["musicLooks"]["burstColors"], 1);
        assert_eq!(burst_color_mask(&json!("Cyan, Gold")), 65);
        assert_eq!(burst_color_mask(&json!("Default")), 127);
        s.data["musicLooks"]["burstColors"] = json!("All");
        assert!(catalog(2).iter().all(|swatch| selected(2, swatch, &s)));
        assert!(crate::settings::toggle_burst_color(&mut s.data, 128));
        assert!(default_selected(2, &s));
    }
    #[test]
    fn burst_picks_accumulate_from_a_saved_single_color() {
        let dir = std::env::temp_dir().join(format!("interesting-burst-{}", std::process::id()));
        let mut s = Settings::load(dir.clone()).unwrap();
        s.data["musicLooks"]["burstColors"] = json!(32);
        s.save().unwrap();
        let mut s = Settings::load(dir.clone()).unwrap();
        assert_eq!(s.data["musicLooks"]["burstColors"], "Orange");

        // Multiple activations can be delivered before the menu is redrawn.
        for pick in [action(2, 1, 0.0), action(2, 2, 0.0)] {
            let Action::ToggleBurstColor(flag) = pick else {
                panic!("missing color action")
            };
            assert!(crate::settings::toggle_burst_color(&mut s.data, flag));
        }
        assert_eq!(s.data["musicLooks"]["burstColors"], 35);
        s.save().unwrap();
        let s = Settings::load(dir.clone()).unwrap();
        for (index, swatch) in catalog(2).iter().enumerate() {
            assert_eq!(selected(2, swatch, &s), matches!(index, 0 | 1 | 5));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn source_plate_stops_and_circle_hit() {
        assert_eq!(SIDES[11], 24);
        assert_eq!(SIDES[12], 0);
        assert_eq!(hit(1, circle_x(0, 8) + 12.0, 102.0), Some(1));
        assert_eq!(hit(1, 0.0, 102.0), None);
    }

    #[test]
    fn disc_swatches_match_other_audio_menus_in_brightness() {
        for swatch in catalog(1) {
            let argb = swatch["argb"].as_u64().unwrap() as u32;
            let (r, g, b) = ((argb >> 16) & 0xff, (argb >> 8) & 0xff, argb & 0xff);
            let value = r.max(g).max(b);
            if swatch["value"].as_str() == Some("Graphite") {
                assert!(value >= 165, "graphite swatch too dark: {argb:#010x}");
            } else {
                assert!(
                    value >= 205,
                    "disc swatch {:?} too dark compared to other audio menus: {argb:#010x}",
                    swatch["value"]
                );
            }
        }
        if let Some(dir) = std::env::var_os("INTERESTING_MOUSE_RUST_MUSIC_SWATCH_PREVIEW_DIR") {
            let out = std::path::PathBuf::from(dir);
            std::fs::create_dir_all(&out).unwrap();
            let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
            let kit = PaperKit::load(&assets).unwrap();
            let settings = Settings::load(
                std::env::temp_dir().join(format!("im-music-swatch-{}", std::process::id())),
            )
            .unwrap();
            for (id, name) in [(1u8, "disc"), (2, "burst"), (3, "rings")] {
                let h = height(id);
                let bg = kit.sheet("audio", 296.0, h, 1.0).unwrap();
                let mut canvas = Canvas::new(bg.width, bg.height).unwrap();
                canvas.begin(&bg);
                draw(&mut canvas, &kit, id, &settings, 1.0, None);
                canvas.finish().unwrap();
                canvas
                    .into_native()
                    .save_png(&out.join(format!("audio-{name}.png")))
                    .unwrap();
            }
        }
    }
}
