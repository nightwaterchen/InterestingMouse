use super::*;

// These are the actual rounded tiles before flattening, in paint order.
// Keep their origins relative to the unmodified widget frame, including during a song change.
pub(crate) struct CoverTile {
    pub key: String,
    pub x: i32,
    pub y: i32,
    pub side: u32,
    pub opacity: f32,
    pub pixels: Arc<Vec<u8>>,
}

impl CoverTile {
    pub(crate) fn paint_layer(&self, dst: &mut [u8], margin: u32, scale: f32) {
        let width = self.side + 2 * margin;
        let side = self.side as f32;
        let m = margin as f32;
        clear_shadow_pixels(
            dst,
            width,
            width,
            &[(m, m, side, 4.0 * scale + side * 0.055, 1.0)],
            scale,
            false,
        );
        cover_raster::composite_raw_pixels(
            dst,
            width,
            width,
            &self.pixels,
            self.side,
            self.side,
            (m, m, side, side),
            1.0,
        );
    }
}

fn song_key(title: &str, artist: &str, netease_id: Option<i64>) -> String {
    if let Some(id) = netease_id {
        return format!("netease:{id}");
    }
    let mut artists: Vec<_> = super::super::netease::split_artists(artist)
        .iter()
        .map(|a| a.to_lowercase())
        .collect();
    artists.sort();
    format!("{}|{}", title.trim().to_lowercase(), artists.join("/"))
}
impl Widgets {
    pub(super) fn draw_cluster(
        &mut self,
        media: &MediaSnapshot,
        dt: f64,
    ) -> Result<WidgetFrame, String> {
        #[cfg(test)]
        super::transition_probe::mark("before_cluster");
        let mut used = std::collections::HashSet::new();
        let next_key = |used: &std::collections::HashSet<String>, base: String| {
            let mut k = base.clone();
            let mut n = 2;
            while used.contains(&k) {
                k = format!("{base}#{n}");
                n += 1;
            }
            k
        };
        let big_key = next_key(
            &used,
            if !media.state.nothing {
                song_key(
                    &media.state.title,
                    &media.state.artist,
                    media
                        .remembered
                        .as_ref()
                        .filter(|track| {
                            track.source == media.state.source
                                && track.same_song(&media.state.title, &media.state.artist)
                        })
                        .and_then(|track| track.netease_id),
                )
            } else if let Some(t) = &media.remembered {
                song_key(&t.title, &t.artist, t.netease_id)
            } else {
                "#idle".into()
            },
        );
        if self.big_key != big_key {
            self.cluster_preview = None;
            self.cluster_hover_until = f64::NEG_INFINITY;
        }
        used.insert(big_key.clone());
        let max_covers = crate::settings::cluster_cover_count(&self.settings);
        let mut keys = Vec::with_capacity(max_covers.min(media.history.len()));
        let mut history_indices = Vec::with_capacity(max_covers.min(media.history.len()));
        let mut history_files: Vec<Option<String>> =
            Vec::with_capacity(max_covers.min(media.history.len()));
        for (index, t) in media.history.iter().enumerate() {
            if keys.len() >= max_covers {
                break;
            }
            let k = next_key(&used, song_key(&t.title, &t.artist, t.netease_id));
            let valid_file = t
                .cover_file
                .as_deref()
                .filter(|f| super::super::album_history::safe_file(f));
            let retained = self.scene.covers.get(&k).is_some_and(|cv| {
                cv.picture.is_some()
                    && (valid_file.is_some_and(|f| self.retained_history.contains(f))
                        || cv.big.at(self.now) > 0.0)
            });
            if retained {
                // The departing current cover already owns these pixels.
                // Re-decoding its newly saved history PNG on this frame
                // stalls the transition and needlessly starts a crossfade.
                if let Some(file) = valid_file {
                    self.retained_history.insert(file.to_owned());
                }
                used.insert(k.clone());
                keys.push(k);
                history_indices.push(index);
                history_files.push(None);
                continue;
            }
            let mut file_to_show = None;
            if let Some(file) = valid_file {
                if !self.history_art.contains_key(file) {
                    let path = self.data.join("cover-cluster").join(file);
                    if let Ok(art) = Canvas::load(&path) {
                        self.history_art.insert(file.to_owned(), art);
                    }
                }
                if self.history_art.contains_key(file) {
                    file_to_show = Some(file.to_owned());
                }
            }
            let has_art = file_to_show.is_some()
                || self
                    .scene
                    .covers
                    .get(&k)
                    .is_some_and(|cv| cv.picture.is_some() || cv.fading.is_some());
            if !has_art {
                continue;
            }
            used.insert(k.clone());
            keys.push(k);
            history_indices.push(index);
            history_files.push(file_to_show);
        }
        self.layout_history = history_indices;
        let mut squeeze = None;
        if keys != self.layout_keys {
            let where_: HashMap<_, _> = self
                .slots
                .iter()
                .skip(1)
                .filter_map(|s| {
                    self.layout_keys
                        .get(s.index as usize)
                        .map(|k| (k.clone(), *s))
                })
                .collect();
            let olds: Vec<_> = keys.iter().map(|k| where_.get(k).copied()).collect();
            let mut freed: Vec<_> = where_
                .iter()
                .filter(|(k, _)| !keys.contains(k))
                .map(|(_, s)| *s)
                .collect();
            freed.sort_by_key(|s| s.index);
            if olds.iter().all(Option::is_none) {
                self.slots = self.opening.iter().take(1 + keys.len()).copied().collect();
            } else {
                self.reflows = self.reflows.wrapping_add(1);
                let cell = 22.0 * self.cluster.size as f32 / 192.0;
                let room = crate::platform::display_rectangles()
                    .into_iter()
                    .find(|r| {
                        self.cluster.x >= r.left
                            && self.cluster.y >= r.top
                            && self.cluster.x < r.right
                            && self.cluster.y < r.bottom
                    })
                    .map(|r| {
                        (
                            -((self.cluster.x - r.left) as f32 / cell).floor() as i32,
                            -((self.cluster.y - r.top) as f32 / cell).floor() as i32,
                            ((r.right - self.cluster.x) as f32 / cell + 6.0 / 22.0).floor() as i32,
                            ((r.bottom - self.cluster.y) as f32 / cell + 6.0 / 22.0).floor() as i32,
                        )
                    });
                self.slots =
                    layout::replace(&olds, &self.opening, self.seed, self.reflows, room, &freed);
                if olds.first().is_some_and(Option::is_none) {
                    if let Some(s) = self.slots.get(1) {
                        squeeze = Some((
                            s.x as f32 + s.side as f32 / 2.0,
                            s.y as f32 + s.side as f32 / 2.0,
                            22.0,
                        ));
                    }
                }
            }
            self.layout_keys = keys;
        }
        let mut places = vec![scene::Place {
            key: big_key.clone(),
            x: 0.0,
            y: 0.0,
            side: 192.0,
            age: 0.0,
            big: true,
            order: 0,
        }];
        for s in self.slots.iter().skip(1) {
            if let Some(k) = self.layout_keys.get(s.index as usize) {
                places.push(scene::Place {
                    key: k.clone(),
                    x: s.x as f32,
                    y: s.y as f32,
                    side: s.side as f32,
                    age: s.index.min(7) as f32,
                    big: false,
                    order: 2 + s.index as usize,
                });
            }
        }
        self.scene
            .arrange(&places, self.now, self.arranged, squeeze);
        self.arranged = true;
        self.big_key = big_key.clone();
        if !media.state.nothing {
            let has_fallback = media.known_artwork.is_some()
                || self
                    .scene
                    .covers
                    .get(&big_key)
                    .is_some_and(|cv| cv.picture.is_some());
            if let Some(art) = self
                .artwork
                .as_ref()
                .filter(|_| media.artwork_trusted || (!has_fallback && media.artwork_age >= 0.6))
            {
                self.scene.show(&big_key, Some(art), art.id(), self.now);
            } else if let Some(a) = &media.known_artwork {
                if !self
                    .known_artwork_cache
                    .as_ref()
                    .is_some_and(|(src, _)| Arc::ptr_eq(src, a))
                {
                    self.known_artwork_cache = art_canvas(a).map(|canvas| (a.clone(), canvas));
                }
                if let Some((_, art)) = &self.known_artwork_cache {
                    self.scene.show(&big_key, Some(art), art.id(), self.now);
                }
            }
        } else if let Some(a) = &media.remembered_artwork {
            if !self
                .remembered_artwork_cache
                .as_ref()
                .is_some_and(|(src, _)| Arc::ptr_eq(src, a))
            {
                self.remembered_artwork_cache = art_canvas(a).map(|canvas| (a.clone(), canvas));
            }
            if let Some((_, art)) = &self.remembered_artwork_cache {
                self.scene.show(&big_key, Some(art), art.id(), self.now);
            }
        }
        for (k, file) in self.layout_keys.iter().zip(history_files) {
            if let Some(file) = file {
                if let Some(art) = self.history_art.get(&file) {
                    self.scene.show(k, Some(art), art.id(), self.now);
                }
            }
        }
        let moving = self.scene.settle(self.now);
        // A small card's hover/press animation must not switch the stationary
        // player's scaling between the moving tile path and the settled player path.
        let player_settled = self
            .scene
            .covers
            .get(&big_key)
            .is_some_and(|cover| !cover.moving(self.now));
        #[cfg(test)]
        super::transition_probe::mark("scene_and_artwork");
        let never = media.state.nothing && media.remembered.is_none() && media.history.is_empty();
        let mut extent = layout::extent(&self.slots);
        if never {
            let e = layout::extent(&self.opening[..self.opening.len().min(5)]);
            extent = (
                extent.0.min(e.0),
                extent.1.min(e.1),
                extent.2.max(e.2),
                extent.3.max(e.3),
            );
        }
        if moving {
            for cv in self.scene.covers.values() {
                let (x, y, side) = cv.bounds(self.now);
                extent.0 = extent.0.min(x.floor() as i32);
                extent.1 = extent.1.min(y.floor() as i32);
                extent.2 = extent.2.max((x + side).ceil() as i32);
                extent.3 = extent.3.max((y + side).ceil() as i32);
            }
        }
        self.cluster_extent = extent;
        let scale = self.cluster.size as f32 / 192.0;
        let margin = (28.0 * scale).ceil() as i32;
        self.cluster_shadow = margin;
        let width = ((extent.2 - extent.0) as f32 * scale).round() as u32 + 2 * margin as u32;
        let height = ((extent.3 - extent.1) as f32 * scale).round() as u32 + 2 * margin as u32;
        let big_x = margin + (-extent.0 as f32 * scale).round() as i32;
        let big_y = margin + (-extent.1 as f32 * scale).round() as i32;
        let pointer = self.cluster_hover.map(|(x, y)| {
            (
                (x - big_x as f32) * 320.0 / self.cluster.size as f32,
                (y - big_y as f32) * 320.0 / self.cluster.size as f32,
            )
        });
        let over_small = self.cluster_hover.is_some_and(|(x, y)| {
            !contains(
                x,
                y,
                big_x as f32,
                big_y as f32,
                self.cluster.size as f32,
                self.cluster.size as f32,
            )
        });
        let mut shown = media.clone();
        if never {
            shown.state.title.clear();
            shown.state.artist.clear();
            shown.state.nothing = false;
        } else if media.state.nothing {
            if let Some(t) = &media.remembered {
                shown.state.title = t.title.clone();
                shown.state.artist = format!("上次播放 · {}", t.artist);
                shown.state.nothing = false;
            }
        }
        let mut hover_key = None;
        let mut hover_track = None;
        if over_small {
            if let Some((px, py)) = self.cluster_hover {
                let (lx, ly) = (
                    (px - margin as f32) / scale + extent.0 as f32,
                    (py - margin as f32) / scale + extent.1 as f32,
                );
                for s in self.slots.iter().skip(1) {
                    if contains(lx, ly, s.x as f32, s.y as f32, s.side as f32, s.side as f32) {
                        if let Some(&history_index) = self.layout_history.get(s.index as usize) {
                            if let Some(t) = media.history.get(history_index) {
                                hover_key = self.layout_keys.get(s.index as usize).cloned();
                                hover_track = Some((t.title.clone(), t.artist.clone()));
                            }
                        }
                    }
                }
            }
        }
        let over_main = self.cluster_hover.is_some() && !over_small;
        if let Some((title, artist)) = &hover_track {
            shown.state.title.clone_from(title);
            shown.state.artist.clone_from(artist);
            shown.state.nothing = false;
        }
        if over_main || hover_key.is_some() {
            self.cluster_hover_until = self.now + COVER_HOVER_HOLD;
            self.cluster_preview = hover_track;
        }
        let step = dt.clamp(0.0, 0.1) as f32 / 0.2;
        // Keep one song-info presentation across the desktop gaps between real cards.
        // Only hovering the main cover itself reveals playback and display controls.
        self.cluster_opacity = approach(
            self.cluster_opacity,
            if over_main || hover_key.is_some() || self.now <= self.cluster_hover_until {
                1.0
            } else {
                0.0
            },
            step,
        );
        self.cluster_controls_opacity = approach(
            self.cluster_controls_opacity,
            if over_main { 1.0 } else { 0.0 },
            step,
        );
        let previewing = hover_key.is_some() || (!over_main && self.cluster_preview.is_some());
        if self.cluster_opacity == 0.0 {
            self.cluster_preview = None;
        } else if !over_main && hover_key.is_none() {
            if let Some((title, artist)) = &self.cluster_preview {
                shown.state.title.clone_from(title);
                shown.state.artist.clone_from(artist);
                shown.state.nothing = false;
            }
        }
        let pressed = if let Some((px, py)) = self.cluster_pressed {
            let (lx, ly) = (
                (px - margin as f32) / scale + extent.0 as f32,
                (py - margin as f32) / scale + extent.1 as f32,
            );
            self.slots
                .iter()
                .skip(1)
                .find(|s| {
                    contains(lx, ly, s.x as f32, s.y as f32, s.side as f32, s.side as f32)
                        && self
                            .layout_history
                            .get(s.index as usize)
                            .and_then(|&index| media.clickable_history.get(index))
                            .copied()
                            .unwrap_or(false)
                })
                .and_then(|s| self.layout_keys.get(s.index as usize))
                .cloned()
        } else {
            None
        };
        if pressed.is_some() || !media.command_busy {
            self.pressed_key = pressed;
        }
        for (k, cv) in &mut self.scene.covers {
            cv.hover.to(
                (hover_key.as_ref() == Some(k)) as i32 as f32,
                self.now,
                0.14,
                0.0,
                true,
            );
            cv.press.to(
                (self.pressed_key.as_ref() == Some(k)) as i32 as f32,
                self.now,
                0.12,
                0.0,
                true,
            );
        }
        let paint_background = |canvas: &mut Canvas| blank(canvas, [36, 66, 85], [7, 18, 29]);
        let composite_image = if let Some(cv) = self.scene.covers.get_mut(&big_key) {
            let interpolation = if cv.moving(self.now) { 6 } else { 7 };
            if cv.fading.is_none() {
                if let Some(picture) = &cv.picture {
                    let fade = cv.fade(self.now);
                    if fade >= 1.0 && cv.picture_opaque {
                        let key = (picture.id(), self.cluster.size, interpolation);
                        if let Some((cached_key, img)) = &self.composite_background_cache {
                            if *cached_key == key {
                                Some(img.clone())
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                        .or_else(|| {
                            let len = self.cluster.size as usize * self.cluster.size as usize * 4;
                            let mut bgra = vec![0u8; len];
                            cv.raster
                                .paint_pixels(
                                    &mut bgra,
                                    self.cluster.size,
                                    self.cluster.size,
                                    picture,
                                    0.0,
                                    1.0,
                                    interpolation,
                                )
                                .ok()?;
                            let img = crate::frontend::Image::from_bgra_premultiplied(
                                self.cluster.size,
                                self.cluster.size,
                                bgra,
                            )
                            .ok()?;
                            self.composite_background_cache = Some((key, img.clone()));
                            Some(img)
                        })
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };
        let composite_image = match composite_image {
            Some(img) => img,
            None => {
                let mut composite = Canvas::new(self.cluster.size, self.cluster.size)?;
                if let Some(cv) = self.scene.covers.get_mut(&big_key) {
                    let interpolation = if cv.moving(self.now) { 6 } else { 7 };
                    if let Some(old) = &cv.fading {
                        cv.fading_raster.paint_over(
                            &mut composite,
                            old,
                            0.0,
                            1.0,
                            interpolation,
                            paint_background,
                        )?;
                        if let Some(picture) = &cv.picture {
                            let fade = cv.fade(self.now);
                            cv.raster
                                .paint(&mut composite, picture, 0.0, fade, interpolation)?;
                        }
                    } else if let Some(picture) = &cv.picture {
                        let fade = cv.fade(self.now);
                        cv.raster.paint_over(
                            &mut composite,
                            picture,
                            0.0,
                            fade,
                            interpolation,
                            paint_background,
                        )?;
                    } else {
                        paint_background(&mut composite);
                    }
                } else {
                    paint_background(&mut composite);
                }
                crate::frontend::image(&composite)
            }
        };
        #[cfg(test)]
        super::transition_probe::mark("composite_base");
        let show_record = self
            .scene
            .covers
            .get(&big_key)
            .is_none_or(|cover| cover.picture.is_none() && cover.fading.is_none());
        let mut current = self.draw_player(
            &shown,
            self.cluster.size,
            true,
            self.cluster_opacity,
            self.cluster_controls_opacity,
            previewing,
            pointer,
            Some(composite_image),
            show_record,
        )?;
        #[cfg(test)]
        super::transition_probe::mark("current_cover");
        let draw_keys: Vec<_> = self
            .scene
            .keys(self.now)
            .into_iter()
            .filter(|k| {
                *k == big_key
                    || self
                        .scene
                        .covers
                        .get(k)
                        .is_some_and(|cv| cv.picture.is_some() || cv.fading.is_some())
            })
            .collect();
        let picture_keys: Vec<_> = draw_keys
            .iter()
            .map(|k| {
                let cv = &self.scene.covers[k];
                (
                    k,
                    cv.picture.as_ref().map(Canvas::id),
                    cv.age.at(self.now),
                    cv.hover.at(self.now),
                )
            })
            .collect();
        let keep_tiles =
            self.cluster.display_mode == 2 && self.settings["desktopWidgetMouseDodge"] == true;
        let cache_key = format!(
            "{keep_tiles}|{}|{}|{:?}|{}|{}|{:?}",
            big_key, self.cluster.size, extent, width, height, picture_keys
        );
        let reused = !moving
            && self.static_cluster_key == cache_key
            && self
                .static_cluster
                .as_ref()
                .is_some_and(|c| c.width == width && c.height == height);
        let main_tile = |current: Canvas| CoverTile {
            key: big_key.clone(),
            x: big_x,
            y: big_y,
            side: current.width,
            opacity: 1.0,
            pixels: Arc::new(current.into_pixels()),
        };
        if reused && player_settled {
            let base = self.static_cluster.as_ref().unwrap();
            base.flush();
            let side = self.cluster.size;
            round_corners(&mut current, (4.0 + 192.0 * 0.055) * scale);
            let len = base.pixels.len();
            if self.retained_cluster_key != cache_key || self.retained_cluster.len() != len {
                self.retained_cluster.resize(len, 0);
                self.retained_cluster.copy_from_slice(&base.pixels);
                self.retained_cluster_key.clone_from(&cache_key);
            } else {
                let left = big_x.clamp(0, width as i32) as usize;
                let top = big_y.clamp(0, height as i32) as usize;
                let right = (big_x + side as i32).clamp(0, width as i32) as usize;
                let bottom = (big_y + side as i32).clamp(0, height as i32) as usize;
                let stride = width as usize * 4;
                if left < right && top < bottom {
                    for row in top..bottom {
                        let span = row * stride + left * 4..row * stride + right * 4;
                        self.retained_cluster[span.clone()].copy_from_slice(&base.pixels[span]);
                    }
                }
            }
            #[cfg(test)]
            super::transition_probe::mark("shadow");
            super::cover_raster::composite_pixels(
                &mut self.retained_cluster,
                width,
                height,
                &current,
                (big_x as f32, big_y as f32, side as f32, side as f32),
                1.0,
            );
            if keep_tiles {
                // Small covers still use the same cached surfaces. Only the player changed.
                self.cluster_tiles.pop();
                self.cluster_tiles.push(main_tile(current));
            }
            #[cfg(test)]
            super::transition_probe::mark("tiles");
            let result = WidgetFrame {
                width,
                height,
                pixels: Arc::new(self.retained_cluster.clone()),
                x: self.cluster.x - big_x,
                y: self.cluster.y - big_y,
                topmost: self.cluster.display_mode == 2,
                reveal_only: self.cluster.display_mode == 3,
                kind: WidgetKind::CoverCluster,
            };
            #[cfg(test)]
            super::transition_probe::mark("frame_copy");
            return Ok(result);
        }

        let mut tiles = Vec::new();
        let frame_len = width as usize * height as usize * 4;
        self.cluster_buffer.resize(frame_len, 0);
        if reused {
            let base = self.static_cluster.as_ref().unwrap();
            base.flush();
            self.cluster_buffer.copy_from_slice(&base.pixels);
        } else {
            let casts: Vec<_> = draw_keys
                .iter()
                .map(|k| {
                    let cv = &self.scene.covers[k];
                    let (x, y, side) = cv.bounds(self.now);
                    (
                        margin as f32 + (x - extent.0 as f32) * scale,
                        margin as f32 + (y - extent.1 as f32) * scale,
                        side * scale,
                        (4.0 + side * 0.055) * scale,
                        cv.opacity.at(self.now),
                    )
                })
                .collect();
            // Keep the stationary main card's shadow unchanged while only a
            // neighbouring small card animates its hover or press.
            let transitioning = self.cluster_transitioning();
            clear_shadow_pixels(
                &mut self.cluster_buffer,
                width,
                height,
                &casts,
                scale,
                transitioning,
            );
        }
        #[cfg(test)]
        super::transition_probe::mark("shadow");
        if moving {
            self.static_cluster_key.clear();
            self.retained_cluster_key.clear();
        }

        if never && !reused {
            let mut slot_canvas = Canvas::new(width, height)?;
            slot_canvas.pixels.copy_from_slice(&self.cluster_buffer);
            for s in self.opening.iter().skip(1).take(4) {
                let side = (s.side as f32 * scale).round() as u32;
                let x = margin + ((s.x - extent.0) as f32 * scale).round() as i32;
                let y = margin + ((s.y - extent.1) as f32 * scale).round() as i32;
                let icon = if s.side < 78 {
                    "slot.small"
                } else if s.side < 134 {
                    "slot.mid"
                } else {
                    "slot.big"
                };
                draw_icon(&mut slot_canvas, icon, x as f32, y as f32, side as f32, 0.7);
                if keep_tiles {
                    let mut slot = Canvas::new(side, side)?;
                    draw_icon(&mut slot, icon, 0.0, 0.0, side as f32, 0.7);
                    tiles.push(CoverTile {
                        key: format!("#slot:{}", s.index),
                        x,
                        y,
                        side,
                        opacity: 1.0,
                        pixels: Arc::new(slot.into_pixels()),
                    });
                }
            }
            slot_canvas.flush();
            self.cluster_buffer.copy_from_slice(&slot_canvas.pixels);
        }
        for k in draw_keys
            .iter()
            .filter(|k| !reused && !(player_settled && **k == big_key))
        {
            let k = k.clone();
            let cv = self.scene.covers.get_mut(&k).unwrap();
            let (x, y, side) = cv.bounds(self.now);
            let opacity = cv.opacity.at(self.now);
            if side * scale < 2.0 || opacity < 0.004 {
                continue;
            }
            let pixels = (side * scale).round().max(2.0) as u32;
            let radius = (4.0 + side * 0.055) * scale;
            let age = cv.age.at(self.now);
            let place = (
                margin as f32 + (x - extent.0 as f32) * scale,
                margin as f32 + (y - extent.1 as f32) * scale,
                pixels as f32,
                pixels as f32,
            );
            let interpolation = if cv.moving(self.now) { 6 } else { 7 };
            let tile_layer = |data| CoverTile {
                key: k.clone(),
                x: place.0.round() as i32,
                y: place.1.round() as i32,
                side: pixels,
                opacity,
                pixels: data,
            };
            let cacheable = k != big_key
                && cv.fading.is_none()
                && cv.big.at(self.now) == 0.0
                && cv.hover.at(self.now) == 0.0
                && cv.press.at(self.now) == 0.0;
            #[cfg(test)]
            let cacheable = cacheable && !self.reference_cluster_compositing;
            if cacheable {
                if let Some(cached) = cv.settled_tile.as_ref().filter(|cached| {
                    cached.pixels == pixels
                        && cached.radius == radius
                        && cached.age == age
                        && cached.interpolation == interpolation
                }) {
                    if keep_tiles {
                        tiles.push(tile_layer(cached.data.clone()));
                    }
                    super::cover_raster::composite_raw_pixels(
                        &mut self.cluster_buffer,
                        width,
                        height,
                        &cached.data,
                        pixels,
                        pixels,
                        place,
                        opacity,
                    );
                    #[cfg(test)]
                    super::transition_probe::mark("tile_cache_hit");
                    continue;
                }
            } else {
                cv.settled_tile = None;
            }
            let current_opacity = cv.big.at(self.now).clamp(0.0, 1.0);
            // The player surface is opaque and already contains this cover.
            // Once it fills the card, another artwork resize is overwritten.
            let covered = k == big_key && current_opacity == 1.0;
            let can_fast_tile = !covered
                && cv.fading.is_none()
                && cv.picture.is_some()
                && cv.picture_opaque
                && (k != big_key || moving)
                && (k == big_key || cv.big.at(self.now) <= 0.0);
            if can_fast_tile {
                let tile_len = pixels as usize * pixels as usize * 4;
                self.tile_buffer.resize(tile_len, 0);
                #[cfg(test)]
                super::transition_probe::mark("tile_blank");
                let picture = cv.picture.as_ref().unwrap();
                cv.raster.paint_pixels(
                    &mut self.tile_buffer,
                    pixels,
                    pixels,
                    picture,
                    age,
                    1.0,
                    interpolation,
                )?;
                #[cfg(test)]
                super::transition_probe::mark("tile_raster");
                if k == big_key {
                    super::cover_raster::composite_pixels(
                        &mut self.tile_buffer,
                        pixels,
                        pixels,
                        &current,
                        (0.0, 0.0, pixels as f32, pixels as f32),
                        current_opacity,
                    );
                }
                let hover = cv.hover.at(self.now);
                #[cfg(test)]
                super::transition_probe::mark("tile_current");
                if hover > 0.0 {
                    fill_solid_pixels(
                        &mut self.tile_buffer[..tile_len],
                        alpha(0xffffff, 26.0 / 255.0 * hover),
                    );
                }
                let press = cv.press.at(self.now);
                if press > 0.0 {
                    fill_solid_pixels(
                        &mut self.tile_buffer[..tile_len],
                        alpha(0x04080e, 80.0 / 255.0 * press),
                    );
                }
                #[cfg(test)]
                super::transition_probe::mark("tile_finish");
                round_corners_pixels(&mut self.tile_buffer[..tile_len], pixels, pixels, radius);
                if cacheable || keep_tiles {
                    let data = Arc::new(self.tile_buffer[..tile_len].to_vec());
                    if keep_tiles {
                        tiles.push(tile_layer(data.clone()));
                    }
                    if cacheable {
                        cv.settled_tile = Some(scene::SettledTile {
                            pixels,
                            radius,
                            age,
                            interpolation,
                            data,
                        });
                    }
                }
                super::cover_raster::composite_raw_pixels(
                    &mut self.cluster_buffer,
                    width,
                    height,
                    &self.tile_buffer[..tile_len],
                    pixels,
                    pixels,
                    place,
                    opacity,
                );
                #[cfg(test)]
                super::transition_probe::mark("tile_composite");
                continue;
            }

            let mut tile = Canvas::new(pixels, pixels)?;
            #[cfg(test)]
            super::transition_probe::mark("tile_blank");
            if covered {
                paint_background(&mut tile);
            } else if let Some(old) = &cv.fading {
                cv.fading_raster.paint_over(
                    &mut tile,
                    old,
                    age,
                    1.0,
                    interpolation,
                    paint_background,
                )?;
                if let Some(picture) = &cv.picture {
                    let fade = cv.fade(self.now);
                    cv.raster
                        .paint(&mut tile, picture, age, fade, interpolation)?;
                }
            } else if let Some(picture) = &cv.picture {
                cv.raster.paint_over(
                    &mut tile,
                    picture,
                    age,
                    1.0,
                    interpolation,
                    paint_background,
                )?;
            } else {
                paint_background(&mut tile);
            }
            #[cfg(test)]
            super::transition_probe::mark("tile_raster");
            if k == big_key {
                if moving {
                    super::cover_raster::composite(
                        &mut tile,
                        &current,
                        (0.0, 0.0, pixels as f32, pixels as f32),
                        current_opacity,
                    );
                } else {
                    tile.draw_image(
                        &current,
                        (0.0, 0.0, pixels as f32, pixels as f32),
                        None,
                        current_opacity,
                        if moving { 6 } else { 7 },
                        true,
                    );
                }
            } else if cv.big.at(self.now) > 0.0 {
                let shade = 64.0 + 171.0 * self.cluster_opacity;
                tile.linear_gradient_rect(
                    0.0,
                    0.0,
                    pixels as f32,
                    pixels as f32,
                    90.0,
                    &[0, 0, alpha(0x00050d, shade / 255.0 * cv.big.at(self.now))],
                    &[0.0, 0.375, 1.0],
                );
            }
            let hover = cv.hover.at(self.now);
            #[cfg(test)]
            super::transition_probe::mark("tile_current");
            if hover > 0.0 {
                tile.fill_rect(
                    0.0,
                    0.0,
                    pixels as f32,
                    pixels as f32,
                    alpha(0xffffff, 26.0 / 255.0 * hover),
                );
            }
            let press = cv.press.at(self.now);
            if press > 0.0 {
                tile.fill_rect(
                    0.0,
                    0.0,
                    pixels as f32,
                    pixels as f32,
                    alpha(0x04080e, 80.0 / 255.0 * press),
                );
            }
            #[cfg(test)]
            super::transition_probe::mark("tile_finish");
            round_corners(&mut tile, radius);
            let tile_pixels = Arc::new(tile.into_pixels());
            if keep_tiles {
                tiles.push(tile_layer(tile_pixels.clone()));
            }
            if cacheable {
                cv.settled_tile = Some(scene::SettledTile {
                    pixels,
                    radius,
                    age,
                    interpolation,
                    data: tile_pixels.clone(),
                });
            }
            super::cover_raster::composite_raw_pixels(
                &mut self.cluster_buffer,
                width,
                height,
                &tile_pixels,
                pixels,
                pixels,
                place,
                opacity,
            );
            #[cfg(test)]
            super::transition_probe::mark("tile_composite");
        }
        if !moving && !reused {
            let mut base = Canvas::new(width, height)?;
            base.pixels.copy_from_slice(&self.cluster_buffer);
            self.retained_cluster.resize(base.pixels.len(), 0);
            self.retained_cluster.copy_from_slice(&base.pixels);
            self.retained_cluster_key.clone_from(&cache_key);
            self.static_cluster = Some(base);
            self.static_cluster_key = cache_key;
        }
        if player_settled {
            let side = self.cluster.size;
            round_corners(&mut current, (4.0 + 192.0 * 0.055) * scale);
            super::cover_raster::composite_pixels(
                &mut self.cluster_buffer,
                width,
                height,
                &current,
                (big_x as f32, big_y as f32, side as f32, side as f32),
                1.0,
            );
            if keep_tiles {
                tiles.push(main_tile(current));
            }
        }
        self.cluster_tiles = tiles;
        #[cfg(test)]
        super::transition_probe::mark("tiles");
        if self.history_art.len() > 120 {
            self.history_art.clear();
        }
        if self.retained_history.len() > 120 {
            self.retained_history.clear();
        }
        let result = WidgetFrame {
            width,
            height,
            pixels: Arc::new(self.cluster_buffer.clone()),
            x: self.cluster.x - big_x,
            y: self.cluster.y - big_y,
            topmost: self.cluster.display_mode == 2,
            reveal_only: self.cluster.display_mode == 3,
            kind: WidgetKind::CoverCluster,
        };
        #[cfg(test)]
        super::transition_probe::mark("frame_copy");
        Ok(result)
    }
    pub fn menu_previews(
        &mut self,
        media: &MediaSnapshot,
    ) -> Result<(Canvas, Canvas, Canvas), String> {
        let mut state = media.clone();
        if !self.player.enabled && !self.cluster.enabled {
            state.state = super::super::MusicState {
                title: "单独封面".into(),
                source: "#preview".into(),
                can_toggle: true,
                can_previous: true,
                can_next: true,
                nothing: false,
                ..Default::default()
            };
        }
        let player = self.draw_player(
            &state,
            168,
            false,
            1.0,
            1.0,
            false,
            None,
            None,
            self.artwork.is_none(),
        )?;
        let mut cluster = Canvas::new(168, 168)?;
        let slots = if self.cluster.enabled {
            self.slots.clone()
        } else {
            self.opening.clone()
        };
        let e = layout::extent(&slots);
        let scale = 168.0 / ((e.2 - e.0).max(e.3 - e.1)) as f32;
        let ox = (168.0 - (e.2 - e.0) as f32 * scale) / 2.0 - e.0 as f32 * scale;
        let oy = (168.0 - (e.3 - e.1) as f32 * scale) / 2.0 - e.1 as f32 * scale;
        // Exact source ControlPaint.Light(.25)/Dark(.35), exported once during development.
        let tints = [
            ([71, 114, 148], [26, 40, 53]),
            ([143, 88, 111], [51, 32, 39]),
            ([86, 129, 114], [31, 46, 40]),
            ([120, 105, 152], [45, 39, 56]),
            ([157, 124, 83], [57, 45, 30]),
            ([79, 96, 136], [29, 34, 48]),
            ([113, 132, 140], [43, 50, 53]),
            ([145, 103, 79], [52, 37, 29]),
            ([98, 120, 90], [34, 41, 31]),
            ([111, 86, 133], [39, 31, 48]),
        ];
        for (i, s) in slots.iter().enumerate() {
            let size = (s.side as f32 * scale).round().max(1.0) as u32;
            let mut tile = Canvas::new(size, size)?;
            if self.cluster.enabled {
                let k = if s.index < 0 {
                    Some(&self.big_key)
                } else {
                    self.layout_keys.get(s.index as usize)
                };
                let picture = k
                    .and_then(|k| self.scene.covers.get(k))
                    .and_then(|cv| cv.picture.as_ref().or(cv.fading.as_ref()));
                if picture.is_none() && s.index >= 0 {
                    continue;
                }
                blank(&mut tile, [36, 66, 85], [7, 18, 29]);
                if let Some(picture) = picture {
                    crop_cover(&mut tile, picture, s.index.clamp(0, 7) as f32, 1.0, 7);
                } else if s.index < 0 {
                    let scale = size as f32 / 320.0;
                    draw_icon(
                        &mut tile,
                        "disc",
                        96.0 * scale,
                        96.0 * scale,
                        128.0 * scale,
                        1.0,
                    );
                }
            } else {
                let (light, dark) = tints[i % 10];
                blank(&mut tile, light, dark);
            }
            round_corners(&mut tile, (4.0 + s.side as f32 * 0.055) * scale);
            cluster.draw_image(
                &tile,
                (
                    ox + s.x as f32 * scale,
                    oy + s.y as f32 * scale,
                    size as f32,
                    size as f32,
                ),
                None,
                1.0,
                7,
                true,
            );
        }
        Ok((player, cluster, self.note_preview()?))
    }
}
