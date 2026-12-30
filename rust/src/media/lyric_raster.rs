//! Source cached regular/bold glyph rasters and two-pass white blur, kept only around visible rows.
use super::{
    lyrics::{scrolling_row, LyricsScroll, LyricsState, TimedLyric},
    widgets::{font_family, split_in_two},
};
use crate::platform::Canvas;
use std::{collections::HashMap, sync::Arc};
struct TextImage {
    picture: Canvas,
    blurred: [Option<Canvas>; 2],
    blur_unit: f32,
    font_size: f32,
    ink_width: f32,
    ink_height: f32,
}
impl TextImage {
    fn new(text: &str, current: bool, side: f32) -> Result<Self, String> {
        let mut size = side * if current { 0.119 } else { 0.078 };
        let max_width = side * 0.94;
        let family = font_family(text, current);
        let mut measure = Canvas::new(1, 1)?;
        measure.set_text_hint(3);
        let mut content = text.replace('\r', "");
        let initial = size;
        let measure_width = |text: &str| {
            text.lines()
                .map(|row| {
                    measure
                        .measure_text_typographic(row, initial, current, family, 6144)
                        .0
                })
                .fold(1.0, f32::max)
        };
        let mut measured = measure_width(&content);
        if current && !content.contains('\n') && max_width / measured < 0.49 {
            content = split_in_two(&content);
            measured = measure_width(&content);
        }
        if current && content.contains('\n') {
            size = size.min(side * 0.067);
        }
        size = size.min(initial * max_width / measured.max(1.0)).max(1.0);
        let rows: Vec<_> = content.lines().collect();
        let ink_width = rows
            .iter()
            .map(|row| {
                measure
                    .measure_text_typographic(row, size, current, family, 6144)
                    .0
            })
            .fold(1.0, f32::max);
        let row_height = measure
            .measure_text_typographic("Mg", size, current, family, 6144)
            .2;
        let ink_height = row_height * rows.len() as f32;
        let pad = 4.0;
        // Rasterize each cached row at 2x, then filter it once at its display density.
        let mut raster = Canvas::new(ink_width.ceil() as u32 + 8, ink_height.ceil() as u32 + 8)?;
        let mut picture = Canvas::new(raster.width * 2, raster.height * 2)?;
        for (i, row) in rows.iter().enumerate() {
            picture.text_typographic(
                pad * 2.0,
                (pad + i as f32 * row_height) * 2.0,
                ink_width * 2.0,
                row_height * 2.0,
                row,
                size * 2.0,
                0xffffffff,
                current,
                family,
                6144,
                1,
                1,
                0,
            );
        }
        raster.draw_image(
            &picture,
            (0.0, 0.0, raster.width as f32, raster.height as f32),
            None,
            1.0,
            7,
            false,
        );
        Ok(Self {
            picture: raster,
            blur_unit: side / 330.0,
            blurred: [None, None],
            font_size: size,
            ink_width,
            ink_height,
        })
    }
    fn variant(&mut self, level: usize) -> Result<&Canvas, String> {
        if level == 0 {
            return Ok(&self.picture);
        }
        let at = level.min(2) - 1;
        if self.blurred[at].is_none() {
            self.picture.flush();
            let mut picture = Canvas::new(self.picture.width, self.picture.height)?;
            picture.pixels.copy_from_slice(&self.picture.pixels);
            let radius = (self.blur_unit * level as f32).round_ties_even().max(1.0) as usize;
            blur(&mut picture, radius);
            blur(&mut picture, radius);
            self.blurred[at] = Some(picture);
        }
        Ok(self.blurred[at].as_ref().unwrap())
    }
}
fn blur(c: &mut Canvas, radius: usize) {
    c.flush();
    let (w, h) = (c.width as usize, c.height as usize);
    let mut plane: Vec<i32> = c.pixels.chunks_exact(4).map(|p| p[3] as i32).collect();
    let mut line = vec![0; w.max(h)];
    crate::platform::box_blur_plane(&mut plane, &mut line, w, h, radius);
    for (dst, &alpha) in c.pixels.chunks_exact_mut(4).zip(&plane) {
        dst.fill(alpha as u8);
    }
}
#[derive(Default)]
pub struct LyricRaster {
    track: String,
    lines: Arc<Vec<TimedLyric>>,
    side: u32,
    images: HashMap<(usize, bool), TextImage>,
}
impl LyricRaster {
    pub fn paint(
        &mut self,
        c: &mut Canvas,
        state: &LyricsState,
        scroll: &LyricsScroll,
        opacity: f32,
    ) {
        let opacity = opacity.clamp(0.0, 1.0);
        if opacity == 0.0 {
            return;
        }
        if self.track != state.track_key
            || !Arc::ptr_eq(&self.lines, &state.lines)
            || self.side != c.width
        {
            self.side = c.width;
            self.track = state.track_key.clone();
            self.lines = state.lines.clone();
            self.images.clear();
        }
        let side = c.width as f32;
        c.fill_rect(
            0.0,
            0.0,
            side,
            side,
            ((112.0 * opacity).round() as u32) << 24,
        );
        let first = (scroll.scroll_position.floor() as isize - 5).max(0) as usize;
        let last = (scroll.scroll_position.ceil() as usize + 6).min(state.lines.len());
        for index in first..last {
            let text = &state.lines[index].text;
            if text.trim().is_empty() {
                continue;
            }
            let row = scrolling_row(
                side,
                index as f32 - scroll.scroll_position as f32,
                scroll.current_index >= 0,
            );
            for (current, weight) in [(false, 1.0 - row.emphasis), (true, row.emphasis)] {
                if row.opacity * weight <= 0.005 {
                    continue;
                }
                if !self.images.contains_key(&(index, current)) {
                    if let Ok(image) = TextImage::new(text, current, side) {
                        self.images.insert((index, current), image);
                    }
                }
                let Some(image) = self.images.get_mut(&(index, current)) else {
                    continue;
                };
                let scale = (row.width / image.ink_width)
                    .min(row.font_size / image.font_size)
                    .min(row.height / image.ink_height);
                let width = image.picture.width as f32 * scale;
                let height = image.picture.height as f32 * scale;
                let x = row.x + (row.width - width) / 2.0;
                let y = row.y + (row.height - height) / 2.0;
                let blur = row.blur.clamp(0.0, 2.0);
                let lower = blur as usize;
                let blend = blur - lower as f32;
                for (level, amount) in [(lower, 1.0 - blend), (lower + 1, blend)] {
                    if amount <= 0.005 {
                        continue;
                    }
                    if let Ok(picture) = image.variant(level) {
                        c.draw_image(
                            picture,
                            (x, y, width, height),
                            None,
                            row.opacity * weight * amount * opacity,
                            7,
                            false,
                        );
                    }
                }
            }
        }
        self.images
            .retain(|(index, _), _| *index >= first && *index < last);
    }
}
