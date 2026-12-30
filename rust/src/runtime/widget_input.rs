//! Consume mouse, focus, keyboard and IME in the order delivered to the window.
use super::*;

#[derive(Default)]
pub(super) struct Interaction {
    pub(super) drag: Option<WidgetDrag>,
    pub(super) pending_track: Option<(WidgetDrag, String, String, Option<i64>)>,
    last_note_click: Option<(Instant, (i32, i32), u8)>,
}

impl Interaction {
    pub(super) fn dispatch(
        &mut self,
        widgets: &mut Widgets,
        settings: &RuntimeSettings,
        windows: &HashMap<WidgetKind, LayeredWindow>,
        raw_frames: &[crate::media::WidgetFrame],
        media: Option<&MediaService>,
        menu_open: bool,
        running: bool,
        now: Instant,
    ) -> bool {
        let mut settings_changed = false;
        // Dispatch against the last presented geometry, before menu actions or exit.
        let send_media = |cmd| {
            if let Some(service) = &media {
                service.command(cmd);
            }
        };
        for input in native::take_widget_events() {
            let event = match input {
                native::WidgetInput::Pointer(e)
                    if !menu_open
                        && (running
                            || windows
                                .get(&WidgetKind::Note)
                                .is_some_and(|w| w.hwnd == e.window)) =>
                {
                    e
                }
                native::WidgetInput::Pointer(_) => continue,
                native::WidgetInput::KeyDown { vk, shift, ctrl } => {
                    if vk == 0x1B {
                        if widgets.end_note_edit() {
                            if let Some(w) = windows.get(&WidgetKind::Note) {
                                w.blur();
                            }
                        }
                    } else if let Some((key, value)) = widgets.note_key_down(vk, shift, ctrl) {
                        settings_changed |= settings.set(key, value);
                    }
                    continue;
                }
                native::WidgetInput::Char(text) => {
                    if let Some((key, value)) = widgets.note_insert_text(&text) {
                        settings_changed |= settings.set(key, value);
                    }
                    continue;
                }
                native::WidgetInput::ImePreedit { text, cursor } => {
                    widgets.note_ime_preedit(text, cursor);
                    continue;
                }
                native::WidgetInput::ImeCommit(text) => {
                    if let Some((key, value)) = widgets.note_ime_commit(&text) {
                        settings_changed |= settings.set(key, value);
                    }
                    continue;
                }
                native::WidgetInput::ImeClear => {
                    widgets.note_ime_clear();
                    continue;
                }
                native::WidgetInput::Blur => {
                    widgets.end_note_edit();
                    continue;
                }
            };
            let kind = windows
                .iter()
                .find_map(|(kind, window)| (window.hwnd == event.window).then_some(*kind));
            if let Some(kind) = kind {
                if kind == WidgetKind::Note
                    && matches!(event.message, 0x200 | 0x202)
                    && self.drag.as_ref().is_some_and(|d| {
                        d.mode == DragMode::SelectText
                            && (d.moved
                                || (event.screen.0 - d.start.0).abs()
                                    + (event.screen.1 - d.start.1).abs()
                                    >= 3)
                    })
                {
                    widgets.drag_note_select_to(event.x as f32, event.y as f32);
                }
                if matches!(event.message, 0x202 | 0x1f | 0x215) {
                    widgets.set_pressed(kind, None);
                    if let Some((press, title, artist, netease_id)) = self.pending_track.take() {
                        if event.message == 0x202
                            && kind == press.kind
                            && widgets.hit_test(kind, event.x as f32, event.y as f32)
                                == (WidgetAction::PlayTrack {
                                    title: title.clone(),
                                    artist: artist.clone(),
                                    netease_id,
                                })
                        {
                            send_media(MediaCommand::PlayTrack {
                                title,
                                artist,
                                netease_id,
                            });
                        }
                    }
                    if let Some(d) = self.drag.take() {
                        if matches!(
                            d.mode,
                            DragMode::Resize | DragMode::ResizeHeight | DragMode::ResizeWidth
                        ) {
                            widgets.set_resizing(d.kind, false);
                        }
                        if d.mode != DragMode::SelectText {
                            settings_changed |= settings.edit(|data| {
                                keep_widget_on_screen(widgets, d.kind, raw_frames, data)
                            });
                        }
                    }
                    continue;
                }
                if event.message == 0x200 {
                    if let Some((press, _, _, _)) = &self.pending_track {
                        if (event.screen.0 - press.start.0).abs()
                            + (event.screen.1 - press.start.1).abs()
                            >= 4
                        {
                            let press = *press;
                            self.pending_track = None;
                            widgets.set_pressed(kind, None);
                            self.drag = Some(press);
                        }
                    }
                    continue;
                }
                if event.message == 0x20a {
                    if kind == WidgetKind::Note {
                        if event.ctrl {
                            let step = if event.delta > 0 { 2.0 } else { -2.0 };
                            if let Some((key, value)) = widgets.adjust_note_font_size(step) {
                                settings_changed |= settings.set(key, value);
                            }
                        } else {
                            widgets.scroll_note(event.delta);
                        }
                    }
                    continue;
                }
                if event.message != 0x201 {
                    continue;
                }
                widgets.set_pressed(kind, Some((event.x as f32, event.y as f32)));
                match widgets.hit_test(kind, event.x as f32, event.y as f32) {
                    WidgetAction::EditNote => {
                        let shift = event.shift;
                        let clicks = if shift {
                            self.last_note_click = None;
                            1
                        } else {
                            let next = match self.last_note_click {
                                Some((at, prev_pt, prev_count))
                                    if now.duration_since(at) <= Duration::from_millis(450)
                                        && (event.screen.0 - prev_pt.0).abs()
                                            + (event.screen.1 - prev_pt.1).abs()
                                            <= 16 =>
                                {
                                    (prev_count % 3) + 1
                                }
                                _ => 1,
                            };
                            self.last_note_click = Some((now, event.screen, next));
                            next
                        };
                        match clicks {
                            2 => widgets.select_note_word_at(event.x as f32, event.y as f32),
                            3 => widgets.select_note_line_at(event.x as f32, event.y as f32),
                            _ => {
                                widgets.begin_note_edit_at(event.x as f32, event.y as f32, shift);
                                let p = widgets.placement(kind);
                                self.drag = Some(WidgetDrag {
                                    kind,
                                    start: event.screen,
                                    position: (p.x, p.y),
                                    size: p.size,
                                    height: p.height,
                                    mode: DragMode::SelectText,
                                    moved: false,
                                });
                            }
                        }
                        if let Some(w) = windows.get(&WidgetKind::Note) {
                            if !w.is_focused() {
                                w.focus();
                            }
                        }
                    }
                    WidgetAction::AddNoteTodo => {
                        self.last_note_click = None;
                        let (key, value) = widgets.add_note_todo_inline();
                        settings_changed |= settings.set(key, value);
                        if let Some(w) = windows.get(&WidgetKind::Note) {
                            if !w.is_focused() {
                                w.focus();
                            }
                        }
                    }
                    WidgetAction::NoteFontDelta(delta) => {
                        self.last_note_click = None;
                        if let Some((key, value)) = widgets.adjust_note_font_size(delta as f32) {
                            settings_changed |= settings.set(key, value);
                        }
                    }
                    WidgetAction::ToggleNoteItem(line) => {
                        self.last_note_click = None;
                        if let Some((key, value)) = widgets.toggle_note_todo(line) {
                            settings_changed |= settings.set(key, value);
                        }
                    }
                    WidgetAction::Toggle => send_media(MediaCommand::Toggle),
                    WidgetAction::ToggleFavorite(expected) => {
                        send_media(MediaCommand::ToggleFavorite(expected));
                        Target::Ui.notify();
                    }
                    WidgetAction::Previous => send_media(MediaCommand::Previous),
                    WidgetAction::Next => send_media(MediaCommand::Next),
                    action @ (WidgetAction::ToggleLyrics | WidgetAction::ToggleSpectrum) => {
                        let key = if action == WidgetAction::ToggleLyrics {
                            "lyricsEnabled"
                        } else {
                            "spectrumEnabled"
                        };
                        settings_changed |= settings.edit(|data| {
                            let value = &mut data["desktopCoverCluster"][key];
                            *value = json!(!value.as_bool().unwrap_or(true));
                            true
                        });
                        widgets.update_settings(&settings.read().data);
                    }
                    WidgetAction::PlayTrack {
                        title,
                        artist,
                        netease_id,
                    } => {
                        let p = widgets.placement(kind);
                        self.pending_track = Some((
                            WidgetDrag {
                                kind,
                                start: event.screen,
                                position: (p.x, p.y),
                                size: p.size,
                                height: p.height,
                                mode: DragMode::Move,
                                moved: false,
                            },
                            title,
                            artist,
                            netease_id,
                        ));
                    }
                    WidgetAction::Pin => {
                        let (key, value) = widgets.cycle_display_mode(kind);
                        settings_changed |= settings.set(key, value);
                    }
                    WidgetAction::DesktopPin => {
                        let (key, value) = widgets.toggle_pin(kind, false);
                        settings_changed |= settings.set(key, value);
                    }
                    action @ WidgetAction::Drag
                    | action @ WidgetAction::Resize
                    | action @ WidgetAction::ResizeHeight
                    | action @ WidgetAction::ResizeWidth => {
                        if kind == WidgetKind::Note {
                            self.last_note_click = None;
                            if widgets.end_note_edit() {
                                if let Some(w) = windows.get(&WidgetKind::Note) {
                                    w.blur();
                                }
                            }
                        }
                        if matches!(
                            action,
                            WidgetAction::Resize
                                | WidgetAction::ResizeHeight
                                | WidgetAction::ResizeWidth
                        ) {
                            widgets.set_resizing(kind, true);
                        }
                        let p = widgets.placement(kind);
                        let current_h = raw_frames
                            .iter()
                            .find(|f| f.kind == kind)
                            .map(|f| f.height)
                            .unwrap_or_else(|| {
                                if p.height > 0 {
                                    p.height
                                } else {
                                    p.size * 3 / 4
                                }
                            });
                        self.drag = Some(WidgetDrag {
                            kind,
                            start: event.screen,
                            position: (p.x, p.y),
                            size: p.size,
                            height: current_h,
                            mode: match action {
                                WidgetAction::Resize => DragMode::Resize,
                                WidgetAction::ResizeHeight => DragMode::ResizeHeight,
                                WidgetAction::ResizeWidth => DragMode::ResizeWidth,
                                _ => DragMode::Move,
                            },
                            moved: false,
                        });
                    }
                    WidgetAction::None => {}
                }
            }
        }

        settings_changed
    }
}

#[cfg(test)]
#[test]
#[ignore = "test-owned windows on a private Windows desktop"]
fn click_typing_and_close_commit_in_message_order() {
    let _desktop = crate::reveal::private_test_desktop();
    let dir = std::env::temp_dir().join(format!("im-note-dispatch-{}", std::process::id()));
    let mut initial = Settings::load(dir.clone()).unwrap();
    initial.data["desktopNote"]["enabled"] = json!(true);
    let mut widgets = Widgets::new(&dir, &initial.data);
    widgets.set_note_dpi_override(Some(96));
    widgets.set_assets_directory(&Path::new(env!("CARGO_MANIFEST_DIR")).join("assets"));
    widgets.set_note_placement(200, 100, 600, 540);
    let frames = widgets.tick(&Default::default(), &Default::default(), 0.1);
    let settings = RuntimeSettings::new(initial, Instant::now());
    let note = LayeredWindow::with_proc("IM.Test.OrderedNote", false, native::widget_proc).unwrap();
    let ctl = LayeredWindow::with_proc("IM.Test.OrderedController", true, native::controller_proc)
        .unwrap();
    let handle = note.hwnd;
    let windows = HashMap::from([(WidgetKind::Note, note)]);
    native::set_note_window(handle);
    native::set_note_activatable_zones(widgets.note_activatable_zones());
    let point = (140 << 16) | 140;
    assert_eq!(
        widgets.hit_test(WidgetKind::Note, 140., 140.),
        WidgetAction::EditNote
    );
    let post = |h, msg, wp, lp| assert_ne!(unsafe { platform::PostMessageW(h, msg, wp, lp) }, 0);
    let mut events = Interaction::default();
    post(handle, 0x201, 1, point);
    post(handle, 0x202, 0, point);
    post(handle, 0x102, '甲' as usize, 1);
    assert!(platform::pump_messages());
    assert!(events.dispatch(
        &mut widgets,
        &settings,
        &windows,
        &frames,
        None,
        false,
        true,
        Instant::now()
    ));
    assert_eq!(settings.read().data["desktopNote"]["text"], "甲");
    post(handle, 0x102, '乙' as usize, 1);
    post(ctl.hwnd, 0x10, 0, 0);
    let running = platform::pump_messages();
    assert!(!running);
    assert!(events.dispatch(
        &mut widgets,
        &settings,
        &windows,
        &frames,
        None,
        false,
        running,
        Instant::now()
    ));
    settings.flush_on_exit(false).unwrap();
    assert_eq!(
        Settings::load(dir.clone()).unwrap().data["desktopNote"]["text"],
        "甲乙"
    );
    native::set_note_window(0);
    native::set_note_activatable_zones(Default::default());
    std::fs::remove_dir_all(dir).unwrap();
}
