use super::*;

pub(super) fn render_rows(
    menu: &mut Menu,
    kit: &PaperKit,
    settings: &Settings,
    icons: &process_icons::Icons,
) {
    let s = menu.scale;
    let padding = if menu.page == Page::Main || menu.page == Page::Language {
        14.0
    } else {
        16.0
    };
    let width = menu.width - 2.0 * padding;
    menu.canvas.clip_rect(
        padding * s,
        padding * s,
        width * s,
        (menu.height - padding - 12.0) * s,
    );
    let mut y = padding - menu.scroll;
    for (i, row) in menu.rows.iter().enumerate() {
        let h = row_height(&menu.page, row);
        if let Action::Shortcut(name) = &row.action {
            shortcut(
                &mut menu.canvas,
                kit,
                settings,
                name.as_deref(),
                padding,
                y,
                s,
            );
            y += h;
            continue;
        }
        if row.separator {
            kit.shape(
                &mut menu.canvas,
                &format!("rule.{}", width as u32),
                (padding + 8.0) * s,
                (y + h / 2.0) * s,
                s,
            );
            y += h;
            continue;
        }
        if let Some(page) = row_slider(&menu.page, row) {
            slider::paint(&mut menu.canvas, kit, &page, settings, padding, y, width, s);
            menu.canvas.clip_rect(
                padding * s,
                padding * s,
                width * s,
                (menu.height - padding - 12.0) * s,
            );
            y += h;
            continue;
        }
        if matches!(row.action, Action::None) {
            menu.canvas.text(
                (padding + 10.0) * s,
                (y + 8.0) * s,
                (width - 20.0) * s,
                20.0 * s,
                &row.label,
                12.0 * s,
                ink(),
                true,
            );
            y += h;
            continue;
        }
        let process = matches!(&row.action,Action::Set(key,_) if key=="toggleWhitelist");
        let switch = matches!(&row.action, Action::Startup)
            || matches!(&row.action,Action::Toggle(key) if matches!(key.as_str(),"animatedCursorEnabled"|"astraMusicEnabled"|"/standaloneMusic/enabled"));
        let check = process || matches!(&row.action, Action::Toggle(_)) && !switch;
        let radio = row.checked.is_some() && !switch && !check;
        let child = matches!(
            row.action,
            Action::Open(_) | Action::Effect(_) | Action::TrailLine
        );
        if radio && !row.disabled && row.checked == Some(true) {
            kit.shape(
                &mut menu.canvas,
                &format!("hl.{}x{}", width as u32, h as u32),
                padding * s,
                y * s,
                s,
            );
        }
        if menu.hover == Some(i) && !row.disabled {
            kit.shape(
                &mut menu.canvas,
                &format!("shade.{}x{}", width as u32, h as u32),
                padding * s,
                y * s,
                s,
            );
        }
        let mut left = 10.0;
        if process {
            icons.draw(
                &mut menu.canvas,
                &row.label,
                (padding + 47.0) * s,
                (y + h / 2.0) * s,
                s,
            );
        } else if let Action::Open(Page::ProcessKey(name)) = &row.action {
            icons.draw(
                &mut menu.canvas,
                name,
                (padding + 47.0) * s,
                (y + h / 2.0) * s,
                s,
            );
            left = 68.0;
        }
        if !row.icon.is_empty() {
            kit.shape(
                &mut menu.canvas,
                row.icon,
                (padding + 10.0) * s,
                (y + (h - 18.0) / 2.0) * s,
                s,
            );
            left = 40.0;
        }
        if radio || check {
            let name = if check {
                if row.checked == Some(true) {
                    "check.on".into()
                } else if row.disabled {
                    "check.dim".into()
                } else {
                    "check.off".into()
                }
            } else {
                format!(
                    "radio.{}.{}",
                    if row.disabled {
                        "dim"
                    } else if row.checked == Some(true) {
                        "on"
                    } else {
                        "off"
                    },
                    i % 4 + 1
                )
            };
            kit.shape(
                &mut menu.canvas,
                &name,
                (padding + 10.0) * s,
                (y + (h - 16.0) / 2.0) * s,
                s,
            );
            left = if process { 68.0 } else { 38.0 };
        }
        if switch {
            kit.shape(
                &mut menu.canvas,
                if row.checked == Some(true) {
                    "switch.on"
                } else {
                    "switch.off"
                },
                (padding + width - 46.0) * s,
                (y + (h - 20.0) / 2.0) * s,
                s,
            );
        }
        let description =
            if menu.page == Page::Main && matches!(row.action, Action::Open(Page::Whitelist)) {
                shortcut_label(settings)
            } else if matches!(&row.action,Action::Toggle(k)if k=="/standaloneMusic/enabled") {
                settings
                    .label(
                        "增加一个独立可拖动的音频响应",
                        "Adds a separate audio response you can drag around",
                    )
                    .into()
            } else if matches!(&row.action,Action::Toggle(k)if k=="desktopRevealHoldToFront") {
                settings
                    .label(
                        "透视时把白名单窗口置顶，松开消失",
                        "Brings whitelisted windows to the top while revealing",
                    )
                    .into()
            } else {
                String::new()
            };
        let right = width
            - if switch {
                58.0
            } else if child {
                30.0
            } else {
                10.0
            };
        let description_wraps = !description.is_empty()
            && menu.canvas.measure_text(&description, 12.0 * s, false) > (right - left) * s;
        let top = if description.is_empty() {
            0.0
        } else if description_wraps {
            (h - 57.0) / 2.0
        } else {
            (h - 37.0) / 2.0
        };
        let value_width = if description.is_empty() && !row.detail.is_empty() {
            (menu.canvas.measure_text(&row.detail, 12.0 * s, false) / s).min(width * 0.45)
        } else {
            0.0
        };
        menu.canvas.text_layout(
            (padding + left) * s,
            (y + top) * s,
            (right - left - value_width - if value_width > 0.0 { 12.0 } else { 0.0 }) * s,
            if description.is_empty() {
                h * s
            } else {
                19.0 * s
            },
            &row.label,
            14.0 * s,
            if row.disabled {
                palette::muted()
            } else if radio && row.checked == Some(true) {
                palette::picked()
            } else {
                ink()
            },
            !row.disabled && radio && row.checked == Some(true),
            "Microsoft YaHei UI",
            4096,
            0,
            1,
            3,
        );
        if !description.is_empty() {
            menu.canvas.text_layout(
                (padding + left) * s,
                (y + top + 21.0) * s,
                (right - left) * s,
                if description_wraps { 36.0 } else { 16.0 } * s,
                &description,
                12.0 * s,
                palette::muted(),
                false,
                "Microsoft YaHei UI",
                if description_wraps { 0 } else { 4096 },
                0,
                if description_wraps { 0 } else { 1 },
                3,
            );
        } else if value_width > 0.0 {
            menu.canvas.text_aligned(
                (padding + right - value_width) * s,
                y * s,
                value_width * s,
                h * s,
                &row.detail,
                12.0 * s,
                palette::muted(),
                false,
                2,
            );
        }
        if child {
            kit.shape(
                &mut menu.canvas,
                "chevron",
                (padding + width - 18.0) * s,
                (y + (h - 12.0) / 2.0) * s,
                s,
            );
        }
        y += h;
    }
    menu.canvas.reset_clip();
    if menu.scroll > 0.0 {
        menu.canvas.text_aligned(
            0.0,
            0.0,
            menu.width * s,
            14.0 * s,
            "▴",
            10.0 * s,
            ink(),
            false,
            1,
        );
    }
    let content: f32 = menu.rows.iter().map(|r| row_height(&menu.page, r)).sum();
    if menu.scroll + menu.height - 28.0 < content {
        menu.canvas.text_aligned(
            0.0,
            (menu.height - 12.0) * s,
            menu.width * s,
            12.0 * s,
            "▾",
            10.0 * s,
            ink(),
            false,
            1,
        );
    }
}
pub(super) fn gallery_chrome(
    canvas: &mut crate::frontend::Canvas,
    kit: &PaperKit,
    settings: &Settings,
    s: f32,
) {
    let current = theme_number(settings);
    let mut tab_x = 28.0;
    for (zh, en, id) in [
        ("标准", "Standard", 0),
        ("黑色", "Black", 1),
        ("群星", "Astra", 4),
        ("卡通手", "Cartoon hand", 2),
        ("自定义", "Custom", 3),
    ] {
        let text = settings.label(zh, en);
        let width = canvas.measure_text(text, 14.0 * s, current == id) / s;
        if current == id {
            let closest = [34, 40, 48, 54, 62, 70, 80, 96]
                .into_iter()
                .min_by_key(|v| ((*v as f32 - width).abs() * 100.0) as i32)
                .unwrap();
            kit.shape(
                canvas,
                &format!("tab.{closest}"),
                (tab_x - 3.0) * s,
                16.0 * s,
                s,
            );
        }
        canvas.text(
            tab_x * s,
            16.0 * s,
            width * s,
            19.0 * s,
            text,
            14.0 * s,
            if current == id { ink() } else { 0xff82827a },
            current == id,
        );
        tab_x += width + 20.0;
    }
    kit.shape(
        canvas,
        "grid.5",
        GalleryGrid::LEFT * s,
        GalleryGrid::TOP * s,
        s,
    );
}

pub(super) fn widgets(
    menu: &mut Menu,
    kit: &PaperKit,
    settings: &Settings,
    previews: &(crate::frontend::Image, crate::frontend::Image, crate::frontend::Image),
) {
    let s = menu.scale;
    for (column, hover, (zh, en, key, preview)) in [
        (
            0,
            0,
            (
                "单独封面",
                "Single cover",
                "/desktopMusicWidget/enabled",
                &previews.0,
            ),
        ),
        (
            1,
            1,
            (
                "封面簇",
                "Cover cluster",
                "/desktopCoverCluster/enabled",
                &previews.1,
            ),
        ),
        (
            2,
            3,
            ("便签", "Sticky note", "/desktopNote/enabled", &previews.2),
        ),
    ] {
        let x = 22.0 + column as f32 * 211.0;
        let y = 20.0;
        let showing = settings.boolean(key, false);
        if menu.hover == Some(hover) {
            kit.shape(
                &mut menu.canvas,
                "shade.193x231",
                (x + 2.0) * s,
                (y + 2.0) * s,
                s,
            );
        }
        menu.canvas.draw_cached_image(
            preview.clone(),
            (
                ((x + 14.5) * s) as i32 as f32,
                ((y + 10.0) * s) as i32 as f32,
                (168.0 * s) as u32 as f32,
                (168.0 * s) as u32 as f32,
            ),
            None,
            1.0,
        );
        let shape = if showing { "card.on" } else { "card.off" };
        let card_width = kit.data["shapes"][shape]["width"].as_f64().unwrap_or(193.0) as f32;
        let card_height = kit.data["shapes"][shape]["height"]
            .as_f64()
            .unwrap_or(231.0) as f32;
        menu.canvas.kit_transform(
            (x + 2.0) * s,
            (y + 2.0) * s,
            193.0 / card_width * s,
            231.0 / card_height * s,
            |c| kit.shape(c, shape, 0.0, 0.0, 1.0),
        );
        menu.canvas.text(
            (x + 10.0) * s,
            (y + 184.0) * s,
            177.0 * s,
            19.0 * s,
            settings.label(zh, en),
            14.0 * s,
            ink(),
            true,
        );
        kit.shape(
            &mut menu.canvas,
            if showing { "check.on" } else { "check.off" },
            (x + 10.0) * s,
            (y + 209.0) * s,
            s,
        );
        menu.canvas.text(
            (x + 32.0) * s,
            (y + 209.0) * s,
            155.0 * s,
            16.0 * s,
            if showing {
                settings.label("已显示 · 点击关闭", "Visible · Click to close")
            } else {
                settings.label("点击添加", "Click to add")
            },
            12.0 * s,
            palette::muted(),
            false,
        );
    }
    // The note's edit button sits under its card, like the cluster's slider.
    if menu.hover == Some(4) {
        kit.shape(&mut menu.canvas, "shade.193x30", 446.0 * s, 263.0 * s, s);
    }
    menu.canvas.text(
        458.0 * s,
        262.0 * s,
        172.0 * s,
        33.0 * s,
        settings.label("编辑便签…", "Edit note…"),
        13.0 * s,
        ink(),
        false,
    );
    slider::paint(
        &mut menu.canvas,
        kit,
        &Page::ClusterCount,
        settings,
        233.0,
        262.0,
        197.0,
        s,
    );
    kit.shape(&mut menu.canvas, "rule.603", 30.0 * s, 332.0 * s, s);
    if menu.hover == Some(5) {
        kit.shape(&mut menu.canvas, "shade.607x50", 28.0 * s, 339.0 * s, s);
    }
    let dodge = settings.boolean("desktopWidgetMouseDodge", false);
    kit.shape(
        &mut menu.canvas,
        if dodge { "check.on" } else { "check.off" },
        38.0 * s,
        351.0 * s,
        s,
    );
    menu.canvas.text(
        66.0 * s,
        344.0 * s,
        564.0 * s,
        19.0 * s,
        settings.label("鼠标避让", "Mouse dodge"),
        14.0 * s,
        ink(),
        false,
    );
    menu.canvas.text(
        66.0 * s,
        365.0 * s,
        564.0 * s,
        16.0 * s,
        settings.label(
            "置顶时封面散开，可点击下方窗口。按住触发键可操作封面",
            "Pinned covers spread for clicks below. Hold the trigger key to use the covers.",
        ),
        12.0 * s,
        palette::muted(),
        false,
    );
}
fn shortcut_label(s: &Settings) -> String {
    let custom = s.number("desktopRevealCustomKey", 0.0) as u32;
    let key = if crate::reveal::valid_key(custom) {
        key_label(custom, s)
    } else {
        match s.text("desktopRevealActivationKey", "LeftControl").as_str() {
            "LeftAlt" => s.label("左 Alt", "Left Alt").into(),
            "LeftShift" => s.label("左 Shift", "Left Shift").into(),
            _ => s.label("左 Ctrl", "Left Ctrl").into(),
        }
    };
    format!(
        "{key} + {}",
        if s.text("desktopRevealTriggerButton", "Middle") == "Right" {
            s.label("鼠标右键", "Right mouse")
        } else {
            s.label("鼠标中键", "Middle mouse")
        }
    )
}
pub(super) fn key_label(key: u32, s: &Settings) -> String {
    key_label_for_language(key, s.english)
}

pub(super) fn key_label_for_language(key: u32, english: bool) -> String {
    let label = |zh: &'static str, en: &'static str| if english { en } else { zh };
    match key {
        9 => "Tab".into(),
        0xa2 => label("左 Ctrl", "Left Ctrl").into(),
        0xa4 => label("左 Alt", "Left Alt").into(),
        0xa0 => label("左 Shift", "Left Shift").into(),
        0xa3 => label("右 Ctrl", "Right Ctrl").into(),
        0xa5 => label("右 Alt", "Right Alt").into(),
        0xa1 => label("右 Shift", "Right Shift").into(),
        0x20 => label("空格", "Space").into(),
        0x70..=0x87 => format!("F{}", key - 0x6f),
        0x30..=0x5a => char::from_u32(key).unwrap().to_string(),
        _ => format!("VK {key:02X}"),
    }
}
pub(super) fn effective_key(s: &Settings, name: Option<&str>) -> u32 {
    if let Some(name) = name {
        if let Some(key) = s.data["desktopRevealProcessKeys"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|v| {
                v["processName"].as_str().is_some_and(|v| {
                    crate::reveal::normalize_name(v) == crate::reveal::normalize_name(name)
                })
            })
            .and_then(|v| v["key"].as_u64())
        {
            return key as u32;
        }
    }
    let custom = s.number("desktopRevealCustomKey", 0.0) as u32;
    if crate::reveal::valid_key(custom) {
        custom
    } else {
        match s.text("desktopRevealActivationKey", "LeftControl").as_str() {
            "LeftAlt" => 0xa4,
            "LeftShift" => 0xa0,
            _ => 0xa2,
        }
    }
}
fn shortcut(
    c: &mut crate::frontend::Canvas,
    kit: &PaperKit,
    s: &Settings,
    name: Option<&str>,
    x: f32,
    y: f32,
    z: f32,
) {
    for (left, width, label, fixed) in [
        (x + 10.0, 120.0, key_label(effective_key(s, name), s), false),
        (
            x + 155.0,
            122.0,
            if s.text("desktopRevealTriggerButton", "Middle") == "Right" {
                s.label("鼠标右键", "Right click").into()
            } else {
                s.label("鼠标中键", "Middle click").into()
            },
            name.is_some(),
        ),
    ] {
        kit.shape(
            c,
            if fixed {
                "picker.fixed.122"
            } else if width == 120.0 {
                "picker.120"
            } else {
                "picker.122"
            },
            left * z,
            (y + 3.0) * z,
            z,
        );
        c.text(
            (left + 12.0) * z,
            (y + 3.0) * z,
            (width - 32.0) * z,
            34.0 * z,
            &label,
            14.0 * z,
            if fixed { palette::muted() } else { ink() },
            false,
        );
        if !fixed {
            kit.shape(c, "dropArrow", (left + width - 20.0) * z, (y + 16.0) * z, z);
        }
    }
    c.text_aligned(
        (x + 130.0) * z,
        y * z,
        25.0 * z,
        40.0 * z,
        "+",
        14.0 * z,
        palette::muted(),
        false,
        1,
    );
}
