//! The existing authored paper artwork is exported, never procedurally redrawn.
#[cfg(feature = "full")]
mod accessibility;
#[cfg(feature = "full")]
mod aim;
pub mod lite;
#[cfg(feature = "full")]
mod music;
mod palette;
#[cfg(feature = "full")]
mod presentation;
#[cfg(feature = "full")]
mod process_icons;
#[cfg(all(test, feature = "full"))]
mod review_tests;
#[cfg(feature = "full")]
pub(crate) mod slider;
use crate::frontend::PaperSurface;
use palette::ink;
#[cfg(feature = "full")]
use std::sync::Arc;
use std::sync::Mutex;
// The menu that owns the hit areas also owns the keyboard grammar. The Lite
// executable can be built with full features, so this is a runtime choice.
struct MenuRouting {
    areas: Vec<(i32, i32, i32, i32)>,
    lite: Option<lite::LiteKeys>,
    full: MenuKeys<u32>,
}
static MENU: Mutex<MenuRouting> = Mutex::new(MenuRouting {
    areas: Vec::new(),
    lite: None,
    full: MenuKeys::new(),
});
impl MenuRouting {
    fn hit(&self, point: (i32, i32)) -> bool {
        self.areas
            .iter()
            .any(|&(x, y, w, h)| point.0 >= x && point.1 >= y && point.0 < x + w && point.1 < y + h)
    }
}
pub fn menu_hit(point: (i32, i32)) -> bool {
    MENU.lock().is_ok_and(|menu| menu.hit(point))
}
pub(crate) fn wants_mouse_move(point: (i32, i32)) -> bool {
    menu_pointer_owned() || MENU.try_lock().map_or(true, |menu| menu.hit(point))
}
static MENU_POINTER_OWNED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
pub fn menu_pointer_owned() -> bool {
    MENU_POINTER_OWNED.load(std::sync::atomic::Ordering::Acquire)
}
struct MenuKeys<T> {
    pending: Vec<T>,
    enter_down: bool,
    space_down: bool,
}
impl<T> MenuKeys<T> {
    const fn new() -> Self {
        Self {
            pending: Vec::new(),
            enter_down: false,
            space_down: false,
        }
    }

    fn enqueue(
        &mut self,
        key: u32,
        down: bool,
        blocked: impl FnOnce() -> bool,
        command: T,
    ) -> bool {
        // Only a fresh press can confirm. Navigation still auto-repeats.
        if matches!(key, 0x0d | 0x20) {
            let held = if key == 0x0d {
                &mut self.enter_down
            } else {
                &mut self.space_down
            };
            if !down {
                return std::mem::take(held);
            }
            if *held {
                return true;
            }
            if blocked() {
                return false;
            }
            *held = true;
        } else if blocked() {
            return false;
        }
        if down {
            if key == 0x1b {
                self.pending.clear();
            }
            if self.pending.len() < 64 {
                self.pending.push(command);
            }
        }
        true
    }
}
pub fn handle_key(key: u32, down: bool) -> bool {
    route_key(key, down, crate::native::reveal_input_blocked)
}
fn route_key(key: u32, down: bool, blocked: impl FnOnce() -> bool) -> bool {
    let Ok(mut menu) = MENU.lock() else {
        return false;
    };
    if menu.areas.is_empty() {
        return false;
    }
    if let Some(keys) = &mut menu.lite {
        return keys.handle(key, down, blocked);
    }
    if !matches!(key, 0x1b | 0xd | 0x20 | 0x21..=0x28 | 0x9 | 0x8 | 0x2e | 0x31..=0x34) {
        return false;
    }
    menu.full.enqueue(key, down, blocked, key)
}
static WHEELS: Mutex<Vec<((i32, i32), i32)>> = Mutex::new(Vec::new());
pub fn handle_mouse(message: u32, data: u32, point: (i32, i32)) -> bool {
    if message != 0x20a {
        return false;
    }
    let inside = menu_hit(point);
    if inside {
        if let Ok(mut events) = WHEELS.lock() {
            if events.len() < 64 {
                events.push((point, (data >> 16) as u16 as i16 as i32));
            }
        }
    }
    inside
}
use crate::platform::Canvas;
#[cfg(feature = "full")]
use crate::{
    platform::{self, LayeredWindow},
    pointer::{
        trail::{TrailLineColor, TrailStyle, DEFAULT_ENABLED, ENABLED_KEY, STYLE_KEY},
        CursorKind, PointerEngine,
    },
    settings::Settings,
};
#[cfg(feature = "full")]
use serde_json::json;
use serde_json::Value;
#[cfg(feature = "full")]
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use std::path::Path;

// Exact presentation order from CursorGalleryControl.BuildPresentationOrder.
#[cfg(feature = "full")]
const GALLERY_KINDS: [usize; 25] = [
    1, 4, 15, 2, 12, 11, 9, 10, 16, 6, 7, 3, 8, 5, 29, 30, 31, 32, 13, 14, 17, 18, 19, 20, 21,
];
#[cfg(feature = "full")]
const ACTIVATION_KEY_LABELS: [u32; 8] = [0xa2, 0xa4, 0xa0, 0xa3, 0xa5, 0xa1, 0x20, 9];
#[cfg(feature = "full")]
pub(super) const GALLERY_ASTRA_BG_HOVER: usize = usize::MAX;

#[cfg(feature = "full")]
struct GalleryGrid {
    width: f32,
}

#[cfg(feature = "full")]
#[derive(PartialEq, Eq)]
struct GalleryPaperKey {
    width: u32,
    height: u32,
    scale: u32,
    theme: i64,
    english: bool,
}

#[cfg(feature = "full")]
#[derive(PartialEq, Eq)]
struct GalleryThumbKey {
    astra_background: i64,
    astra_photo_path: String,
    body_rgb: i64,
    outline_rgb: i64,
    accent_rgb: i64,
    custom_styles: String,
    custom_shapes: String,
}

#[cfg(feature = "full")]
impl GalleryThumbKey {
    fn from_settings(settings: &Settings) -> Self {
        Self {
            astra_background: settings.data["astraBackground"].as_i64().unwrap_or(0),
            astra_photo_path: settings.text("astraPhotoPath", ""),
            body_rgb: settings.data["cursorBodyRgb"].as_i64().unwrap_or(0xffffff),
            outline_rgb: settings.data["cursorOutlineRgb"].as_i64().unwrap_or(0),
            accent_rgb: settings.data["cursorAccentRgb"].as_i64().unwrap_or(0x336ab6),
            custom_styles: settings.text("customCursorStyles", ""),
            custom_shapes: settings.text("customCursorShapes", ""),
        }
    }
}

#[cfg(feature = "full")]
impl GalleryGrid {
    const LEFT: f32 = 20.0;
    const TOP: f32 = 47.0;
    const COLUMNS: usize = 5;
    const ROW_HEIGHT: f32 = 86.0;
    const HEIGHT: f32 = GALLERY_KINDS.len().div_ceil(Self::COLUMNS) as f32 * Self::ROW_HEIGHT;

    fn new(menu_width: f32) -> Self {
        Self {
            width: menu_width - 2.0 * Self::LEFT,
        }
    }

    fn cell_width(&self) -> f32 {
        self.width / Self::COLUMNS as f32
    }

    fn cell_origin(&self, index: usize) -> (f32, f32) {
        (
            Self::LEFT + (index % Self::COLUMNS) as f32 * self.cell_width(),
            Self::TOP + (index / Self::COLUMNS) as f32 * Self::ROW_HEIGHT,
        )
    }

    fn slot_at(&self, x: f32, y: f32) -> Option<usize> {
        let x = x - Self::LEFT;
        let y = y - Self::TOP;
        if !(0.0..self.width).contains(&x) || !(0.0..Self::HEIGHT).contains(&y) {
            return None;
        }
        let column = ((x / self.cell_width()) as usize).min(Self::COLUMNS - 1);
        let row = (y / Self::ROW_HEIGHT) as usize;
        GALLERY_KINDS.get(row * Self::COLUMNS + column).copied()
    }

    fn ring_center(&self, slot: usize) -> (f32, f32) {
        let index = GALLERY_KINDS.iter().position(|&v| v == slot).unwrap_or(0);
        let (x, y) = self.cell_origin(index);
        (
            (x + self.cell_width() / 2.0).clamp(98.0, self.width - 58.0),
            (y + Self::ROW_HEIGHT / 2.0).clamp(121.0, 435.0),
        )
    }
}
type SheetCacheKey = (String, u32, u32, u32, bool, u32, u32);

pub struct PaperKit {
    data: Value,
    textures: Vec<Canvas>,
    cached_sheets: std::cell::RefCell<Vec<(SheetCacheKey, u32, u32, crate::frontend::Image)>>,
    cached_shadow: std::cell::RefCell<Option<(u32, u32, Canvas)>>,
}
impl PaperKit {
    pub fn load(assets: &Path) -> Result<Self, String> {
        let data = serde_json::from_slice(
            &std::fs::read(assets.join("paper/kit.json")).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        let mut textures = vec![];
        for i in 1..=4 {
            textures.push(Canvas::load(
                &assets.join(format!("paper/paper-menu-light-{i}.jpg")),
            )?);
        }
        Ok(Self {
            data,
            textures,
            cached_sheets: std::cell::RefCell::new(Vec::with_capacity(24)),
            cached_shadow: std::cell::RefCell::new(None),
        })
    }
    fn sheet_image(
        &self,
        key: &str,
        width: f32,
        height: f32,
        scale: f32,
    ) -> Result<(u32, u32, crate::frontend::Image), String> {
        let cache_key: SheetCacheKey = (
            key.to_owned(),
            width.to_bits(),
            height.to_bits(),
            scale.to_bits(),
            palette::high(),
            palette::background(),
            ink(),
        );
        {
            let mut cache = self.cached_sheets.borrow_mut();
            if let Some(pos) = cache.iter().position(|(k, _, _, _)| *k == cache_key) {
                let entry = cache.remove(pos);
                let out = (entry.1, entry.2, entry.3.clone());
                cache.push(entry);
                return Ok(out);
            }
        }
        let rendered = self.sheet(key, width, height, scale)?;
        let (w, h) = (rendered.width, rendered.height);
        let img = crate::frontend::image(&rendered);
        let mut cache = self.cached_sheets.borrow_mut();
        if cache.len() >= 24 {
            cache.remove(0);
        }
        cache.push((cache_key, w, h, img.clone()));
        Ok((w, h, img))
    }
    pub fn shape<C: PaperSurface>(&self, canvas: &mut C, key: &str, x: f32, y: f32, scale: f32) {
        if let Some(paths) = self.data["shapes"][key]["paths"].as_array() {
            self.paths(canvas, paths, x, y, scale);
        } else if let Some((prefix, tail)) = key.rsplit_once('.') {
            let (w, h) = tail
                .split_once('x')
                .map(|(w, h)| (w.parse::<f32>(), h.parse::<f32>()))
                .unwrap_or_else(|| (tail.parse::<f32>(), Ok(0.0)));
            if let (Ok(w), Ok(h)) = (w, h) {
                if let Some((_, shape)) = self.data["shapes"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .filter(|(name, _)| name.starts_with(&format!("{prefix}.")))
                    .filter(|(name, _)| {
                        name.rsplit('.')
                            .next()
                            .is_some_and(|tail| tail.starts_with(|c: char| c.is_ascii_digit()))
                    })
                    .min_by(|(_, a), (_, b)| {
                        let score = |v: &Value| {
                            (v["width"].as_f64().unwrap_or(0.0) - w as f64).abs()
                                + if h > 0.0 {
                                    (v["height"].as_f64().unwrap_or(0.0) - h as f64).abs() * 4.0
                                } else {
                                    0.0
                                }
                        };
                        score(a).total_cmp(&score(b))
                    })
                {
                    if let Some(paths) = shape["paths"].as_array() {
                        let sx = w / shape["width"].as_f64().unwrap_or(w as f64) as f32;
                        let sy = if h > 0.0 {
                            h / shape["height"].as_f64().unwrap_or(h as f64) as f32
                        } else {
                            1.0
                        };
                        canvas.kit_transform(x, y, sx * scale, sy * scale, |c| {
                            self.paths(c, paths, 0.0, 0.0, 1.0)
                        });
                    }
                }
            }
        }
    }
    fn paths<C: PaperSurface>(&self, canvas: &mut C, paths: &[Value], x: f32, y: f32, scale: f32) {
        canvas.kit_pen_unit(0);
        Self::each_path(paths, |data, color, stroke| {
            canvas.kit_path(data, x, y, scale, color, stroke);
        });
    }
    fn each_path(paths: &[Value], mut paint: impl FnMut(&[f32], u32, Option<f32>)) {
        let colors: [u32; 14] = [
            ink(),
            0xff56564f,
            0xff82827a,
            0xfffbf9f4,
            0xffffe15c,
            0xffe3262e,
            0xff2f62d6,
            0xff9db6ee,
            0xffb5b5ad,
            0x291e1e1e,
            0x8c1e1e1e,
            0xffffffff,
            0xbfffffff,
            0xffe6e2d8,
        ];
        for p in paths {
            let Some(values) = p["d"].as_array() else {
                continue;
            };
            let d: Vec<f32> = values
                .iter()
                .filter_map(Value::as_f64)
                .map(|v| v as f32)
                .collect();
            let mut color = colors
                .get(p["ink"].as_u64().unwrap_or(0) as usize)
                .copied()
                .unwrap_or(ink());
            if palette::high() {
                color = match p["ink"].as_u64().unwrap_or(0) {
                    1 | 2 | 8 => palette::muted(),
                    3 | 11 | 12 | 13 => palette::background(),
                    4 => palette::highlight(),
                    9 => 0x29000000 | (ink() & 0xffffff),
                    10 => 0x8c000000 | (ink() & 0xffffff),
                    _ => ink(),
                };
            }
            let alpha = ((color >> 24) as f64 * p["alpha"].as_f64().unwrap_or(1.0))
                .clamp(0.0, 255.0) as u32;
            paint(
                &d,
                (color & 0xffffff) | (alpha << 24),
                if p["fill"].as_bool().unwrap_or(false) {
                    None
                } else {
                    Some(p["width"].as_f64().unwrap_or(1.0) as f32)
                },
            );
        }
    }
    // A long dropdown only exposes a narrow strip of hatching. Keep that
    // partial bitmap local to this sheet, never in the shared shadow cache.
    fn dropdown_shadow(&self, canvas: &mut Canvas, scale: f32, visible: &[bool]) {
        let Some(paths) = self.data["shapes"]["shadow"]["paths"].as_array() else {
            return;
        };
        canvas.kit_pen_unit(0);
        let columns = canvas.width.div_ceil(SHADOW_TILE_W);
        Self::each_path(paths, |data, color, stroke| {
            // The kit uses independent move + cubic strokes. Other encodings
            // must keep their original path, including any connected joins.
            let (curves, tail) = data.as_chunks::<10>();
            if stroke.is_none()
                || !tail.is_empty()
                || curves.iter().any(|c| c[0] != 0.0 || c[3] != 2.0)
            {
                canvas.kit_path(data, 0.0, 0.0, scale, color, stroke);
                return;
            }
            // A cubic stays in its controls' convex hull. Project onto the
            // normal of the kit's diagonal strokes, padded for pen width and AA.
            let project = |x: f32, y: f32| x * 1.15 + y;
            let margin = 2.2 * (stroke.unwrap() * scale + 2.0);
            let ranges: Vec<_> = curves
                .iter()
                .map(|c| {
                    let dots = [1, 4, 6, 8].map(|i| project(c[i], c[i + 1]) * scale);
                    (
                        dots.into_iter().fold(f32::INFINITY, f32::min) - margin,
                        dots.into_iter().fold(f32::NEG_INFINITY, f32::max) + margin,
                    )
                })
                .collect();
            let mut path = Vec::new();
            for (tile, &show) in visible.iter().enumerate() {
                if !show {
                    continue;
                }
                let left = tile as u32 % columns * SHADOW_TILE_W;
                let top = tile as u32 / columns * SHADOW_TILE_H;
                let right = (left + SHADOW_TILE_W).min(canvas.width);
                let bottom = (top + SHADOW_TILE_H).min(canvas.height);
                let lo = project(left as f32, top as f32);
                let hi = project(right as f32, bottom as f32);
                path.clear();
                for (curve, &(min, max)) in curves.iter().zip(&ranges) {
                    if min <= hi && max >= lo {
                        path.extend_from_slice(curve);
                    }
                }
                if !path.is_empty() {
                    canvas.clip_rect_i(
                        left as i32,
                        top as i32,
                        (right - left) as i32,
                        (bottom - top) as i32,
                        0,
                    );
                    canvas.kit_path(&path, 0.0, 0.0, scale, color, stroke);
                }
            }
            canvas.reset_clip();
        });
    }
    pub fn sheet(&self, key: &str, width: f32, height: f32, scale: f32) -> Result<Canvas, String> {
        if palette::high() {
            let mut canvas = Canvas::new(
                ((width + 8.0) * scale).ceil() as u32,
                ((height + 8.0) * scale).ceil() as u32,
            )?;
            canvas.fill_rect(
                0.0,
                0.0,
                width * scale,
                height * scale,
                palette::background(),
            );
            canvas.polygon(
                &[
                    (0.5, 0.5),
                    (width * scale - 0.5, 0.5),
                    (width * scale - 0.5, height * scale - 0.5),
                    (0.5, height * scale - 0.5),
                ],
                ink(),
                Some(1.0),
            );
            return Ok(canvas);
        }
        let sheet = self.data["sheets"]
            .get(key)
            .unwrap_or(&self.data["sheets"]["main"]);
        let tall = sheet["tall"].as_f64().unwrap_or(1600.0) as f32;
        let sx = width / sheet["width"].as_f64().unwrap_or(width as f64) as f32;
        let dy = height - tall;
        let points_of = |value: &Value| -> Vec<(f32, f32)> {
            value
                .as_array()
                .into_iter()
                .flatten()
                .map(|p| {
                    (
                        p["x"].as_f64().unwrap_or(0.0) as f32 * sx,
                        p["y"].as_f64().unwrap_or(0.0) as f32,
                    )
                })
                .collect()
        };
        let sides: Vec<Vec<_>> = (0..4).map(|i| points_of(&sheet["sides"][i])).collect();
        let mut outline = vec![];
        for (i, side) in sides.iter().enumerate() {
            for &(x, y) in side {
                if (i == 1 || i == 3) && y >= height - 20.0 {
                    continue;
                }
                outline.push((x * scale, (if i == 2 { y + dy } else { y }) * scale));
            }
        }
        let cw_u32 = ((width + 8.0) * scale).ceil().max(1.0) as u32;
        let ch_u32 = ((height + 8.0) * scale).ceil().max(1.0) as u32;
        let mut canvas = Canvas::new(cw_u32, ch_u32)?;
        let shadow_max_w = (760.0 * scale).ceil().max(1.0) as u32;
        let shadow_max_h = (1640.0 * scale).ceil().max(1.0) as u32;
        let want_sw = cw_u32.min(shadow_max_w);
        let want_sh = ch_u32.min(shadow_max_h);
        let shadow_key = (scale.to_bits(), ink());
        let mut dropdown = None;
        {
            let mut cached = self.cached_shadow.borrow_mut();
            let reuse = cached.as_ref().is_some_and(|(sb, si, c)| {
                *sb == shadow_key.0
                    && *si == shadow_key.1
                    && c.width >= want_sw
                    && c.height >= want_sh
            });
            if !reuse && key == "drop" && height > 2.0 * width {
                let visible = shadow_tiles(&outline, cw_u32, ch_u32, want_sw, want_sh, scale);
                let mut shadow = Canvas::new(want_sw, want_sh)?;
                self.dropdown_shadow(&mut shadow, scale, &visible);
                shadow.flush();
                dropdown = Some(shadow);
            } else if !reuse {
                let (prev_w, prev_h) = cached
                    .as_ref()
                    .filter(|(sb, si, _)| *sb == shadow_key.0 && *si == shadow_key.1)
                    .map_or((0, 0), |(_, _, c)| (c.width, c.height));
                let alloc_w = want_sw.max(prev_w).min(shadow_max_w);
                let alloc_h = want_sh.max(prev_h).min(shadow_max_h);
                let mut sh = Canvas::new(alloc_w, alloc_h)?;
                self.shape(&mut sh, "shadow", 0.0, 0.0, scale);
                sh.flush();
                *cached = Some((shadow_key.0, shadow_key.1, sh));
            }
        }
        let shadow_guard = self.cached_shadow.borrow();
        let shadow = dropdown
            .as_ref()
            .unwrap_or_else(|| &shadow_guard.as_ref().unwrap().2);
        let paper = (sheet["paper"].as_u64().unwrap_or(1).clamp(1, 4) - 1) as usize;
        let texture = &self.textures[paper];
        texture.flush();
        let tx = sheet["textureX"].as_i64().unwrap_or(0);
        let ty = sheet["textureY"].as_i64().unwrap_or(0);
        let cw = canvas.width as usize;
        let ch = canvas.height as usize;
        let stride = cw * 4;
        let tex_w = texture.width as i64;
        let tex_h = texture.height as i64;
        let tex_pixels = &texture.pixels[..];
        let sh_w = shadow.width as usize;
        let sh_h = shadow.height as usize;
        let shadow_pixels = &shadow.pixels[..];
        let outline_ref = &outline[..];
        let sx_off = 7.0 * scale;
        let sy_off = 8.0 * scale;
        let fill_rows = |dst_rows: &mut [u8], y0: usize| {
            let mut paper_xs = Vec::with_capacity(16);
            let mut shadow_xs = Vec::with_capacity(16);
            for (dy_idx, row) in dst_rows.chunks_exact_mut(stride).enumerate() {
                let y_idx = y0 + dy_idx;
                let y = y_idx as f32;
                scanline_xs(y - sy_off, outline_ref, &mut shadow_xs);
                if shadow_xs.len() >= 2 {
                    let sh_row = (y_idx % sh_h) * sh_w;
                    for pair in shadow_xs.chunks_exact(2) {
                        let start = ((pair[0] + sx_off).ceil() as isize).clamp(0, cw as isize) as usize;
                        let end = ((pair[1] + sx_off).ceil() as isize).clamp(0, cw as isize) as usize;
                        if start < end {
                            if end <= sh_w {
                                let src = (sh_row + start) * 4;
                                row[start * 4..end * 4]
                                    .copy_from_slice(&shadow_pixels[src..src + (end - start) * 4]);
                            } else {
                                for x in start..end {
                                    let src = (sh_row + (x % sh_w)) * 4;
                                    let dst = x * 4;
                                    row[dst..dst + 4].copy_from_slice(&shadow_pixels[src..src + 4]);
                                }
                            }
                        }
                    }
                }
                scanline_xs(y + 0.5, outline_ref, &mut paper_xs);
                if paper_xs.len() >= 2 {
                    let sy = ((y / scale) as i64 + ty).rem_euclid(tex_h) as usize;
                    let tex_row = sy * tex_w as usize;
                    for pair in paper_xs.chunks_exact(2) {
                        let start = ((pair[0] - 0.5).ceil() as isize).clamp(0, cw as isize) as usize;
                        let end = ((pair[1] - 0.5).ceil() as isize).clamp(0, cw as isize) as usize;
                        for x in start..end {
                            let sx_tex = ((x as f32 / scale) as i64 + tx).rem_euclid(tex_w) as usize;
                            let src = (tex_row + sx_tex) * 4;
                            let dst = x * 4;
                            row[dst..dst + 4].copy_from_slice(&tex_pixels[src..src + 4]);
                        }
                    }
                }
            }
        };
        let workers = if cw * ch >= 512 * 512 {
            std::thread::available_parallelism()
                .map_or(1, usize::from)
                .min(4)
        } else {
            1
        };
        if workers <= 1 {
            fill_rows(&mut canvas.pixels, 0);
        } else {
            let rows_per = ch.div_ceil(workers);
            std::thread::scope(|scope| {
                let mut chunks = canvas.pixels.chunks_mut(stride * rows_per);
                let first = chunks.next().unwrap();
                for (idx, chunk) in chunks.enumerate() {
                    scope.spawn(move || fill_rows(chunk, (idx + 1) * rows_per));
                }
                fill_rows(first, 0);
            });
        }
        drop(shadow_guard);
        // Keep the authored borders aligned with the resized paper polygon.
        canvas.with_transform(0.0, 0.0, sx, 1.0, |canvas| {
            for side in 0..4 {
                if let Some(segments) = sheet["segments"][side].as_array() {
                    for segment in segments {
                        let ay = segment["ay"].as_f64().unwrap_or(0.0) as f32;
                        let by = segment["by"].as_f64().unwrap_or(0.0) as f32;
                        if (side == 1 && by >= height - 20.0) || (side == 3 && ay >= height - 20.0)
                        {
                            continue;
                        }
                        if let Some(paths) = segment["paths"].as_array() {
                            self.paths(
                                canvas,
                                paths,
                                0.0,
                                if side == 2 { dy * scale } else { 0.0 },
                                scale,
                            );
                        }
                    }
                }
            }
            for index in [0, 3] {
                if let Some(paths) = sheet["joins"][index]["paths"].as_array() {
                    self.paths(canvas, paths, 0.0, 0.0, scale);
                }
            }
            if let Some(flaps) = sheet["flaps"].as_array() {
                for flap in flaps {
                    if let Some(paths) = flap["paths"].as_array() {
                        self.paths(
                            canvas,
                            paths,
                            0.0,
                            if flap["corner"].as_i64().unwrap_or(0) >= 2 {
                                dy * scale
                            } else {
                                0.0
                            },
                            scale,
                        );
                    }
                }
            }
        });
        for (index, x, y, corner) in [
            (0, 11.0, 11.0, 0),
            (1, width - 11.0, 11.0, 1),
            (2, 11.0, height - 11.0, 3),
            (3, width - 11.0, height - 11.0, 2),
        ] {
            if !sheet["flaps"]
                .as_array()
                .is_some_and(|a| a.iter().any(|v| v["corner"].as_i64() == Some(corner)))
            {
                self.shape(
                    &mut canvas,
                    &format!("crop.{index}"),
                    x * scale,
                    y * scale,
                    scale,
                );
            }
        }
        if key == "main" {
            self.shape(
                &mut canvas,
                "target",
                (width - 24.0) * scale,
                (height - 24.0) * scale,
                scale,
            );
        }
        Ok(canvas)
    }
}

const SHADOW_TILE_W: u32 = 32;
const SHADOW_TILE_H: u32 = 128;

// Mark only the offset shadow spans left uncovered by the opaque paper.
// Use the same pixel centres and wrapping as fill_rows, even on tall screens.
fn shadow_tiles(
    outline: &[(f32, f32)],
    width: u32,
    height: u32,
    shadow_width: u32,
    shadow_height: u32,
    scale: f32,
) -> Vec<bool> {
    let columns = shadow_width.div_ceil(SHADOW_TILE_W);
    let mut tiles = vec![false; (columns * shadow_height.div_ceil(SHADOW_TILE_H)) as usize];
    let mut paper_xs = Vec::with_capacity(16);
    let mut shadow_xs = Vec::with_capacity(16);
    let pixel = |x: f32| (x.ceil() as i64).clamp(0, i64::from(width)) as u32;
    for y in 0..height {
        scanline_xs(y as f32 + 0.5, outline, &mut paper_xs);
        scanline_xs(y as f32 - 8.0 * scale, outline, &mut shadow_xs);
        let row = ((y % shadow_height) / SHADOW_TILE_H) * columns;
        let mut mark = |mut start: u32, end: u32| {
            while start < end {
                let x = start % shadow_width;
                let column = x / SHADOW_TILE_W;
                tiles[(row + column) as usize] = true;
                start += ((column + 1) * SHADOW_TILE_W).min(shadow_width) - x;
            }
        };
        for span in shadow_xs.chunks_exact(2) {
            let mut start = pixel(span[0] + 7.0 * scale);
            let end = pixel(span[1] + 7.0 * scale);
            for paper in paper_xs.chunks_exact(2) {
                mark(start, end.min(pixel(paper[0] - 0.5)));
                start = start.max(pixel(paper[1] - 0.5));
                if start >= end {
                    break;
                }
            }
            mark(start, end);
        }
    }
    tiles
}

fn scanline_xs(py: f32, points: &[(f32, f32)], xs: &mut Vec<f32>) {
    xs.clear();
    if points.len() < 3 {
        return;
    }
    let mut j = points.len() - 1;
    for i in 0..points.len() {
        let (a, b) = (points[i], points[j]);
        if (a.1 > py) != (b.1 > py) {
            xs.push((b.0 - a.0) * (py - a.1) / (b.1 - a.1) + a.0);
        }
        j = i;
    }
    xs.sort_unstable_by(f32::total_cmp);
}
#[cfg(all(test, feature = "full"))]
fn inside_polygon(x: f32, y: f32, points: &[(f32, f32)]) -> bool {
    if points.len() < 3 {
        return false;
    }
    let (mut inside, mut j) = (false, points.len() - 1);
    for i in 0..points.len() {
        let (a, b) = (points[i], points[j]);
        if (a.1 > y) != (b.1 > y) && x < (b.0 - a.0) * (y - a.1) / (b.1 - a.1) + a.0 {
            inside = !inside
        }
        j = i;
    }
    inside
}

#[cfg(feature = "full")]
#[derive(Clone, Debug)]
pub enum Action {
    EditNote,
    Set(String, Value),
    Toggle(String),
    ToggleBurstColor(u8),
    Language(bool),
    SwitchToLite,
    Startup,
    ExportDiagnostics,
    Exit,
    SelectPhoto,
    Shortcut(Option<String>),
    SetProcessKey(String, u32),
    SelectProgram,
    SelectProcess,
    RemoveProcessKey(String),
    Effect(u8),
    TrailLine,
    SetTrailColor(String),
    Open(Page),
    CustomStyle(usize, char),
    CustomShape(usize, usize),
    None,
}
#[cfg(feature = "full")]
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    Main,
    Gallery,
    Scale,
    Trail,
    TrailColor,
    Whitelist,
    Opening,
    Audio,
    AudioEffects,
    AudioSize,
    AudioDelay,
    ClusterCount,
    AudioLook(u8),
    Widgets,
    Background,
    Language,
    ProcessKeys,
    ActivationKey(Option<String>),
    TriggerButton,
    ProcessKey(String),
}
#[cfg(feature = "full")]
#[derive(Clone)]
struct Row {
    label: String,
    icon: &'static str,
    detail: String,
    action: Action,
    checked: Option<bool>,
    separator: bool,
    disabled: bool,
}
#[cfg(feature = "full")]
#[derive(Clone, Copy)]
struct RingState {
    slot: usize,
    value: f64,
    velocity: f64,
    closing: bool,
}
#[cfg(feature = "full")]
struct Menu {
    page: Page,
    window: LayeredWindow,
    canvas: crate::frontend::Canvas,
    background_image: crate::frontend::Image,
    rows: Vec<Row>,
    hover: Option<usize>,
    x: i32,
    y: i32,
    width: f32,
    height: f32,
    scale: f32,
    revision: u64,
    ring: Option<RingState>,
    pending_ring: Option<usize>,
    scroll: f32,
    aim: aim::Aim,
    fade: (f64, f64),
    wheel_remainders: HashMap<Page, i32>,
    accessible: Arc<std::sync::Mutex<accessibility::Tree>>,
}
#[cfg(feature = "full")]
impl Menu {
    fn open_ring(&mut self, slot: usize) {
        if let Some(ring) = &mut self.ring {
            if ring.slot == slot {
                ring.closing = !ring.closing;
                self.pending_ring = None;
            } else if ring.value > 0.0 {
                self.pending_ring = Some(slot);
                ring.closing = true;
            } else {
                ring.slot = slot;
                ring.closing = false;
            }
        } else {
            self.ring = Some(RingState {
                slot,
                value: 0.0,
                velocity: 0.0,
                closing: false,
            });
        }
        if !platform::animations_enabled() {
            if self.ring.is_some_and(|r| r.closing) {
                self.ring = self.pending_ring.take().map(|slot| RingState {
                    slot,
                    value: 1.0,
                    velocity: 0.0,
                    closing: false,
                });
            } else if let Some(r) = &mut self.ring {
                r.value = 1.0;
                r.velocity = 0.0;
            }
        }
        self.revision = u64::MAX;
    }
}
#[cfg(feature = "full")]
pub struct TrayUi {
    kit: PaperKit,
    menus: Vec<Menu>,
    left: bool,
    right: bool,
    last_position: (i32, i32),
    hover_at: Instant,
    last_tick: Instant,
    revision: u64,
    gallery_cache: HashMap<(usize, i64), crate::frontend::Image>,
    gallery_cache_key: Option<GalleryThumbKey>,
    gallery_paper: Option<(GalleryPaperKey, crate::frontend::Image)>,
    drag_start: Option<(usize, i32, i32)>,
    startup: bool,
    offscreen: bool,
    #[cfg(test)]
    test_input: Option<((i32, i32), bool, bool)>,
    #[cfg(test)]
    gallery_chrome_inline: bool,
    widget_previews: (Canvas, Canvas, Canvas),
    widget_preview_images: Option<(
        crate::frontend::Image,
        crate::frontend::Image,
        crate::frontend::Image,
    )>,
    process_icons: process_icons::Icons,
    work: Option<platform::Rect>,
    slider_drag: Option<slider::Drag>,
    slider_motion: Option<slider::Motion>,
    keyboard_owned: bool,
}
#[cfg(feature = "full")]
impl TrayUi {
    pub fn new(assets: &Path) -> Result<Self, String> {
        palette::refresh();
        Ok(Self {
            kit: PaperKit::load(assets)?,
            menus: vec![],
            left: false,
            right: false,
            last_position: (0, 0),
            hover_at: Instant::now(),
            last_tick: Instant::now(),
            revision: 0,
            gallery_cache: HashMap::new(),
            gallery_cache_key: None,
            gallery_paper: None,
            drag_start: None,
            startup: false,
            offscreen: false,
            #[cfg(test)]
            test_input: None,
            #[cfg(test)]
            gallery_chrome_inline: false,
            process_icons: process_icons::Icons::new()?,
            work: None,
            slider_drag: None,
            slider_motion: None,
            keyboard_owned: false,
            widget_previews: (
                Canvas::load(&assets.join("paper/widget-single.png"))?,
                Canvas::load(&assets.join("paper/widget-cluster.png"))?,
                // Replaced by the rendered note as soon as the widgets page opens.
                Canvas::new(168, 168)?,
            ),
            widget_preview_images: None,
        })
    }
    pub fn set_widget_previews(&mut self, previews: (Canvas, Canvas, Canvas)) {
        if self.widget_previews.0.pixels == previews.0.pixels
            && self.widget_previews.1.pixels == previews.1.pixels
            && self.widget_previews.2.pixels == previews.2.pixels
        {
            return;
        }
        self.widget_previews = previews;
        self.widget_preview_images = None;
        for menu in &mut self.menus {
            if menu.page == Page::Widgets {
                menu.revision = u64::MAX;
            }
        }
    }
    pub fn widgets_page_open(&self) -> bool {
        self.menus.iter().any(|m| m.page == Page::Widgets)
    }
    pub fn set_startup(&mut self, enabled: bool) {
        self.startup = enabled;
    }
    pub fn is_open(&self) -> bool {
        !self.menus.is_empty()
    }
    pub(crate) fn is_animating(&self) -> bool {
        self.slider_motion.is_some()
            || self.menus.iter().any(|menu| {
                menu.fade.0 < 0.999
                    || menu.fade.1.abs() > 0.01
                    || menu.ring.as_ref().is_some_and(|ring| {
                        ring.closing
                            || (ring.value - 1.0).abs() > 0.001
                            || ring.velocity.abs() > 0.01
                    })
            })
    }
    pub fn raise(&self) {
        platform::stack_topmost_windows(
            self.menus
                .iter()
                .rev()
                .filter(|menu| menu.window.visible)
                .map(|menu| &menu.window),
            None,
        );
    }
    pub(crate) fn bottom_window(&self) -> Option<isize> {
        self.menus
            .first()
            .filter(|menu| menu.window.visible)
            .map(|menu| menu.window.hwnd)
    }
    pub(crate) fn top_window(&self) -> Option<isize> {
        self.menus
            .iter()
            .rev()
            .find(|menu| menu.window.visible)
            .map(|menu| menu.window.hwnd)
    }
    pub(crate) fn sync_buttons(&mut self) {
        self.left = !self.offscreen && platform::key_down(1);
        self.right = !self.offscreen && platform::key_down(2);
        self.drag_start = None;
        self.slider_drag = None;
    }
    pub fn close(&mut self) {
        self.menus.clear();
        self.work = None;
        if let Ok(mut menu) = MENU.lock() {
            menu.areas.clear();
            menu.full = MenuKeys::new();
        }
        self.drag_start = None;
        self.slider_drag = None;
        self.slider_motion = None;
        self.keyboard_owned = false;
        MENU_POINTER_OWNED.store(false, std::sync::atomic::Ordering::Release);
    }
    pub fn invalidate(&mut self) {
        self.revision += 1;
    }
    pub fn remember_process_icon(&mut self, path: &Path) {
        if let Some(path) = path.to_str() {
            self.process_icons.remember_path(path);
        }
    }
    pub fn open(
        &mut self,
        settings: &Settings,
        pointer: &mut PointerEngine,
        x: i32,
        y: i32,
        dpi: u32,
    ) -> Result<(), String> {
        self.close();
        self.push(Page::Main, settings, pointer, x, y, dpi as f32 / 96.0)
    }
    fn push(
        &mut self,
        page: Page,
        settings: &Settings,
        pointer: &mut PointerEngine,
        x: i32,
        y: i32,
        scale: f32,
    ) -> Result<(), String> {
        if matches!(page, Page::Whitelist | Page::ProcessKeys) {
            self.process_icons.refresh();
        }
        let rows = rows(&page, settings, self.startup);
        let width = if page == Page::Main && settings.english {
            325.0
        } else {
            page_width(&page, &self.kit.textures[0], scale)
        };
        let height = match page {
            Page::Gallery => {
                if theme_number(settings) == 4 {
                    533.0
                } else {
                    521.0
                }
            }
            Page::AudioLook(id) => music::height(id),
            Page::TrailColor => music::trail_height(),
            Page::Widgets => 406.0,
            Page::Scale | Page::AudioSize | Page::AudioDelay => 104.0,
            _ => {
                (if matches!(page, Page::Main | Page::Language) {
                    24.0
                } else {
                    28.0
                }) + rows.iter().map(|r| row_height(&page, r)).sum::<f32>()
            }
        };
        let work = *self.work.get_or_insert_with(|| {
            platform::work_area(if self.offscreen {
                (x, y)
            } else {
                platform::cursor_position()
            })
        });
        let height = height.min(((work.bottom - work.top) as f32 / scale - 16.0).max(100.0));
        let (mut x, mut y) = (x, y);
        x = x.clamp(
            work.left,
            (work.right - ((width + 8.0) * scale) as i32).max(work.left),
        );
        y = y.clamp(
            work.top,
            (work.bottom - ((height + 8.0) * scale) as i32).max(work.top),
        );
        let (bg_w, bg_h, background_image) =
            self.kit.sheet_image(sheet_key(&page), width, height, scale)?;
        let canvas = crate::frontend::Canvas::new(bg_w, bg_h)?;
        let window = LayeredWindow::with_proc(
            &format!("InterestingMouse.Rust.Menu.{}", self.menus.len()),
            false,
            accessibility::menu_proc,
        )?;
        let accessible =
            accessibility::attach(window.hwnd, (page == Page::AudioLook(2)).then_some(scale));
        let fade = if page == Page::Main || self.offscreen || !platform::animations_enabled() {
            1.0
        } else {
            0.0
        };
        self.menus.push(Menu {
            page,
            window,
            canvas,
            background_image,
            rows,
            hover: None,
            x,
            y,
            width,
            height,
            scale,
            revision: u64::MAX,
            ring: None,
            pending_ring: None,
            scroll: 0.0,
            aim: aim::Aim::default(),
            fade: (fade, 0.0),
            wheel_remainders: HashMap::new(),
            accessible,
        });
        let index = self.menus.len() - 1;
        self.render(index, settings, pointer)?;
        self.refresh_areas();
        Ok(())
    }
    fn refresh_areas(&self) {
        if let Ok(mut menu) = MENU.lock() {
            menu.areas = self
                .menus
                .iter()
                .map(|m| {
                    (
                        m.x,
                        m.y,
                        (m.width * m.scale) as i32,
                        (m.height * m.scale) as i32,
                    )
                })
                .collect();
        }
    }
    fn render(
        &mut self,
        index: usize,
        settings: &Settings,
        pointer: &mut PointerEngine,
    ) -> Result<(), String> {
        let child_bg_open = self
            .menus
            .get(index + 1)
            .is_some_and(|m| m.page == Page::Background);
        let menu = &mut self.menus[index];
        if menu.page == Page::Gallery {
            let height = if theme_number(settings) == 4 {
                533.0
            } else {
                521.0
            };
            if menu.height != height {
                menu.height = height;
                let (bg_w, bg_h, bg_img) =
                    self.kit.sheet_image("gallery", menu.width, height, menu.scale)?;
                menu.background_image = bg_img;
                menu.canvas = crate::frontend::Canvas::new(bg_w, bg_h)?;
            }
        }
        let s = menu.scale;
        #[cfg(test)]
        let cache_gallery_paper = !self.gallery_chrome_inline;
        #[cfg(not(test))]
        let cache_gallery_paper = true;
        let background = if menu.page == Page::Gallery && cache_gallery_paper {
            let key = GalleryPaperKey {
                width: menu.canvas.width,
                height: menu.canvas.height,
                scale: s.to_bits(),
                theme: theme_number(settings),
                english: settings.english,
            };
            if self
                .gallery_paper
                .as_ref()
                .is_none_or(|(cached, _)| *cached != key)
            {
                let mut paper = crate::frontend::Canvas::new(key.width, key.height)?;
                paper.begin_image(menu.background_image.clone());
                presentation::gallery_chrome(&mut paper, &self.kit, settings, s);
                paper.finish()?;
                self.gallery_paper = Some((key, crate::frontend::image(&paper)));
            }
            self.gallery_paper.as_ref().unwrap().1.clone()
        } else {
            menu.background_image.clone()
        };
        menu.canvas.begin_image(background);
        if let Page::AudioLook(id) = menu.page {
            music::draw(&mut menu.canvas, &self.kit, id, settings, s, menu.hover);
        } else if menu.page == Page::TrailColor {
            music::draw_trail_color(&mut menu.canvas, &self.kit, settings, s, menu.hover);
        } else if menu.page == Page::Gallery {
            let thumb_key = GalleryThumbKey::from_settings(settings);
            if self.gallery_cache_key.as_ref() != Some(&thumb_key) {
                self.gallery_cache.clear();
                self.gallery_cache_key = Some(thumb_key);
            }
            let current = theme_number(settings);
            let grid = GalleryGrid::new(menu.width);
            if !cache_gallery_paper {
                presentation::gallery_chrome(&mut menu.canvas, &self.kit, settings, s);
            }
            let labels = cursor_labels(settings.english);
            for (i, &slot) in GALLERY_KINDS.iter().enumerate() {
                let label = labels[slot - 1];
                let (x, y) = grid.cell_origin(i);
                let hot = menu.hover == Some(slot) || menu.ring.is_some_and(|r| r.slot == slot);
                let unchosen = current == 3
                    && !settings
                        .text("customCursorStyles", "")
                        .chars()
                        .nth(slot)
                        .is_some_and(|c| matches!(c, '0' | '1' | '2' | '4'));
                if hot
                    && self.drag_start.is_none_or(|(_, sx, sy)| {
                        let p = platform::cursor_position();
                        ((p.0 - sx).abs() + (p.1 - sy).abs()) as f32 / s <= 5.0
                    })
                {
                    self.kit
                        .shape(&mut menu.canvas, "tileRing", x * s, y * s, s);
                }
                if !self.gallery_cache.contains_key(&(slot, current)) {
                    let mut preview = settings.data.clone();
                    preview["cursorTheme"] = json!(current);
                    preview["cursorScalePercent"] = json!(100);
                    let frame = pointer.preview(
                        &preview,
                        CursorKind::from_index(slot).unwrap_or(CursorKind::Normal),
                        96,
                    )?;
                    self.gallery_cache
                        .insert((slot, current), thumbnail(&frame)?);
                }
                if unchosen {
                    menu.canvas.text_aligned(
                        (x + 21.0) * s,
                        (y + 6.0) * s,
                        46.0 * s,
                        46.0 * s,
                        "+",
                        14.0 * s,
                        palette::muted(),
                        true,
                        1,
                    );
                } else if let Some(c) = self.gallery_cache.get(&(slot, current)) {
                    fit_image(
                        &mut menu.canvas,
                        c,
                        (x + (grid.cell_width() / 2.0).floor()) * s,
                        (y + 29.0) * s,
                        46.0 * s,
                    );
                }
                menu.canvas.text_layout(
                    x * s,
                    (y + 54.0) * s,
                    grid.cell_width() * s,
                    32.0 * s,
                    label,
                    12.0 * s,
                    if hot { ink() } else { palette::muted() },
                    hot,
                    "Microsoft YaHei UI",
                    0,
                    1,
                    0,
                    0,
                );
            }
            if current == 3 {
                if let Some((source, sx, sy)) = self.drag_start {
                    let p = platform::cursor_position();
                    if ((p.0 - sx).abs() + (p.1 - sy).abs()) as f32 / s > 5.0 {
                        if let Some(at) = GALLERY_KINDS.iter().position(|&v| v == source) {
                            let (x, y) = grid.cell_origin(at);
                            menu.canvas.fill_rect(
                                x * s,
                                y * s,
                                grid.cell_width() * s,
                                GalleryGrid::ROW_HEIGHT * s,
                                0x96fbf9f4,
                            );
                        }
                        if let Some(target) =
                            menu.hover.filter(|&to| can_drop(settings, source, to))
                        {
                            if let Some(at) = GALLERY_KINDS.iter().position(|&v| v == target) {
                                let (x, y) = grid.cell_origin(at);
                                self.kit
                                    .shape(&mut menu.canvas, "tileRing", x * s, y * s, s);
                            }
                        }
                        if let Some(image) = self.gallery_cache.get(&(source, 3)) {
                            menu.canvas.draw_cached_image(
                                image.clone(),
                                (
                                    (p.0 - menu.x) as f32 - 26.0 * s,
                                    (p.1 - menu.y) as f32 - 26.0 * s,
                                    52.0 * s,
                                    52.0 * s,
                                ),
                                None,
                                0.88,
                            );
                        }
                    }
                }
            }
            if current == 4 {
                if menu.hover == Some(GALLERY_ASTRA_BG_HOVER) || child_bg_open {
                    self.kit
                        .shape(&mut menu.canvas, "shade.444x38", 20.0 * s, 483.0 * s, s);
                }
                self.kit
                    .shape(&mut menu.canvas, "icon.photo", 30.0 * s, 493.0 * s, s);
                let detail = astra_background_detail(settings);
                let detail_width =
                    (menu.canvas.measure_text(detail, 12.0 * s, false) / s).min(180.0);
                menu.canvas.text(
                    60.0 * s,
                    483.0 * s,
                    (374.0 - detail_width - 12.0) * s,
                    38.0 * s,
                    settings.label("群星背景", "Astra background"),
                    14.0 * s,
                    ink(),
                    false,
                );
                menu.canvas.text_aligned(
                    (434.0 - detail_width) * s,
                    483.0 * s,
                    detail_width * s,
                    38.0 * s,
                    detail,
                    12.0 * s,
                    palette::muted(),
                    false,
                    2,
                );
                self.kit
                    .shape(&mut menu.canvas, "chevron", 446.0 * s, 496.0 * s, s);
            } else {
                let hint = if current == 3 {
                    settings.label(
                        "点击选样式，拖动可把任意图标放到别的格子，右键清除",
                        "Click for a style, drag an icon onto any other slot, right-click to clear",
                    )
                } else {
                    settings.label("25 个光标状态", "25 cursor states")
                };
                let mut hint_size = 12.0;
                while hint_size > 9.0
                    && menu.canvas.measure_text(hint, hint_size * s, false) > grid.width * s
                {
                    hint_size -= 0.5;
                }
                menu.canvas.text(
                    20.0 * s,
                    481.0 * s,
                    grid.width * s,
                    20.0 * s,
                    hint,
                    hint_size * s,
                    0xff82827a,
                    false,
                );
            }
            if current == 3 {
                if let Some(ring) = menu.ring {
                    let reveal = ring.value.clamp(0.0, 1.0) as f32;
                    let (cx, cy) = grid.ring_center(ring.slot);
                    menu.canvas.fill_rect(
                        16.0 * s,
                        47.0 * s,
                        452.0 * s,
                        430.0 * s,
                        (((200.0 * reveal) as u32) << 24) | 0x00fbf9f4,
                    );
                    let chosen = settings
                        .text("customCursorStyles", "")
                        .chars()
                        .nth(ring.slot)
                        .unwrap_or('-');
                    for (option, (id, code, zh, en)) in [
                        (0, '0', "标准", "Standard"),
                        (1, '1', "黑色", "Black"),
                        (4, '4', "群星", "Astra"),
                        (2, '2', "卡通手", "Cartoon hand"),
                    ]
                    .iter()
                    .enumerate()
                    {
                        let angle = -std::f32::consts::FRAC_PI_2
                            + option as f32 * std::f32::consts::TAU / 4.0
                            - (1.0 - reveal) * std::f32::consts::PI / 6.0;
                        let ox = cx + angle.cos() * 53.0 * reveal;
                        let oy = cy + angle.sin() * 53.0 * reveal;
                        let d = 42.0 * reveal;
                        menu.canvas.ellipse(
                            (ox - d / 2.0 + 1.0) * s,
                            (oy - d / 2.0 + 1.0) * s,
                            (d - 2.0).max(0.0) * s,
                            (d - 2.0).max(0.0) * s,
                            if chosen == *code {
                                0xffffe15c
                            } else {
                                0xfffbf9f4
                            },
                            None,
                        );
                        let ring_width = self.kit.data["shapes"]["ringOption"]["width"]
                            .as_f64()
                            .unwrap_or(42.0) as f32;
                        self.kit.shape(
                            &mut menu.canvas,
                            "ringOption",
                            (ox - d / 2.0) * s,
                            (oy - d / 2.0) * s,
                            d / ring_width * s,
                        );
                        if !self.gallery_cache.contains_key(&(ring.slot, *id)) {
                            let mut values = settings.data.clone();
                            values["cursorTheme"] = json!(id);
                            values["cursorScalePercent"] = json!(100);
                            let frame = pointer.preview(
                                &values,
                                CursorKind::from_index(ring.slot).unwrap(),
                                96,
                            )?;
                            self.gallery_cache
                                .insert((ring.slot, *id), thumbnail(&frame)?);
                        }
                        if let Some(image) = self.gallery_cache.get(&(ring.slot, *id)) {
                            fit_image(&mut menu.canvas, image, ox * s, oy * s, d * 0.72 * s);
                        }
                        if reveal > 0.6 {
                            menu.canvas.fill_rect(
                                (ox - 32.0) * s,
                                (oy + 22.0) * s,
                                64.0 * s,
                                16.0 * s,
                                0xe6fbf9f4,
                            );
                            menu.canvas.text_aligned(
                                (ox - 32.0) * s,
                                (oy + 22.0) * s,
                                64.0 * s,
                                16.0 * s,
                                settings.label(zh, en),
                                12.0 * s,
                                ink(),
                                true,
                                1,
                            );
                        }
                    }
                    let d = 26.0 * reveal;
                    menu.canvas.ellipse(
                        (cx - d / 2.0) * s,
                        (cy - d / 2.0) * s,
                        d * s,
                        d * s,
                        if chosen == '-' {
                            0xffffe15c
                        } else {
                            0xfffbf9f4
                        },
                        None,
                    );
                    let hubw = self.kit.data["shapes"]["ringHub"]["width"]
                        .as_f64()
                        .unwrap_or(26.0) as f32;
                    self.kit.shape(
                        &mut menu.canvas,
                        "ringHub",
                        (cx - d / 2.0) * s,
                        (cy - d / 2.0) * s,
                        d / hubw * s,
                    );
                    if let Some(image) = self.gallery_cache.get(&(ring.slot, 0)) {
                        fit_image(&mut menu.canvas, image, cx * s, cy * s, d * 0.68 * s);
                    }
                    menu.canvas.text_aligned(
                        (cx - 32.0) * s,
                        (cy + 14.0) * s,
                        64.0 * s,
                        16.0 * s,
                        settings.label("默认", "Default"),
                        12.0 * s,
                        ink(),
                        false,
                        1,
                    );
                }
            }
        } else if matches!(menu.page, Page::Scale | Page::AudioSize | Page::AudioDelay) {
            slider::paint(
                &mut menu.canvas,
                &self.kit,
                &menu.page,
                settings,
                12.0,
                12.0,
                menu.width - 24.0,
                s,
            );
        } else if menu.page == Page::Widgets {
            let previews = self.widget_preview_images.get_or_insert_with(|| {
                (
                    crate::frontend::image(&self.widget_previews.0),
                    crate::frontend::image(&self.widget_previews.1),
                    crate::frontend::image(&self.widget_previews.2),
                )
            });
            presentation::widgets(menu, &self.kit, settings, previews);
        } else {
            presentation::render_rows(menu, &self.kit, settings, &self.process_icons);
        }
        if self.offscreen {
            menu.canvas.finish()?;
        } else {
            menu.window.paint_retained(
                menu.canvas.width,
                menu.canvas.height,
                menu.x,
                menu.y,
                (menu.fade.0.clamp(0.0, 1.0) * 255.0).round() as u8,
                |pixels, recreated| menu.canvas.finish_into(Some(pixels), recreated),
            )?;
        }
        menu.revision = self.revision;
        accessibility::publish(menu, settings);
        Ok(())
    }
    pub fn tick(
        &mut self,
        settings: &Settings,
        pointer: &mut PointerEngine,
        dpi: u32,
    ) -> Result<Vec<Action>, String> {
        if self.process_icons.poll() {
            for menu in &mut self.menus {
                if matches!(menu.page, Page::Whitelist | Page::ProcessKeys) {
                    menu.revision = u64::MAX;
                }
            }
        }
        if palette::refresh() {
            self.gallery_paper = None;
            for menu in &mut self.menus {
                let (_, _, bg_img) =
                    self.kit
                        .sheet_image(sheet_key(&menu.page), menu.width, menu.height, menu.scale)?;
                menu.background_image = bg_img;
                menu.revision = u64::MAX;
            }
        }
        let position = if self.offscreen {
            self.last_position
        } else {
            platform::cursor_position()
        };
        #[cfg(test)]
        let position = self.test_input.map_or(position, |input| input.0);
        self.refresh_areas();
        let wheels = WHEELS
            .lock()
            .map(|mut w| w.drain(..).collect::<Vec<_>>())
            .unwrap_or_default();
        let mut wheel_actions: Vec<Action> = vec![];
        for (point, delta) in wheels {
            if let Some(menu) = self.menus.iter_mut().rev().find(|m| {
                point.0 >= m.x
                    && point.1 >= m.y
                    && point.0 < m.x + (m.width * m.scale) as i32
                    && point.1 < m.y + (m.height * m.scale) as i32
            }) {
                let y = (point.1 - menu.y) as f32 / menu.scale + menu.scroll;
                let mut top = row_start(&menu.page);
                let slider =
                    if matches!(menu.page, Page::Scale | Page::AudioSize | Page::AudioDelay) {
                        Some(menu.page.clone())
                    } else {
                        menu.rows.iter().find_map(|r| {
                            let h = row_height(&menu.page, r);
                            let pick = y >= top && y < top + h;
                            top += h;
                            if pick {
                                return row_slider(&menu.page, r);
                            }
                            None
                        })
                    };
                if let Some(p) = slider.filter(|_| {
                    menu.page != Page::Widgets
                        || (233.0..430.0).contains(&((point.0 - menu.x) as f32 / menu.scale))
                }) {
                    if !slider::enabled(&p, settings) {
                        continue;
                    }
                    self.slider_motion = None;
                    let (key, min, max, _) = slider_values(&p);
                    let step = if matches!(p, Page::AudioDelay | Page::ClusterCount) {
                        1.0
                    } else {
                        10.0
                    };
                    let remainder = menu.wheel_remainders.entry(p.clone()).or_default();
                    *remainder += delta;
                    let detents = *remainder / 120;
                    *remainder %= 120;
                    if detents == 0 {
                        continue;
                    }
                    let before = wheel_actions
                        .iter()
                        .rev()
                        .find_map(|a| {
                            if let Action::Set(k, v) = a {
                                if k == key {
                                    return v.as_f64();
                                }
                            }
                            None
                        })
                        .unwrap_or_else(|| slider::value(&p, settings));
                    wheel_actions.push(slider::setting_action(
                        &p,
                        (before + detents as f64 * step).clamp(min, max),
                    ));
                } else {
                    let content: f32 = menu.rows.iter().map(|r| row_height(&menu.page, r)).sum();
                    menu.scroll = (menu.scroll - delta as f32 / 120.0 * 102.0)
                        .clamp(0.0, (content - menu.height + 28.0).max(0.0));
                    menu.revision = u64::MAX;
                }
            }
        }
        let left = !self.offscreen && platform::key_down(1);
        let right = !self.offscreen && platform::key_down(2);
        #[cfg(test)]
        let (left, right) = self
            .test_input
            .map_or((left, right), |input| (input.1, input.2));
        let pressed = left && !self.left;
        let released = !left && self.left;
        let mut actions = wheel_actions;
        let dt = self.last_tick.elapsed().as_secs_f64().min(0.05);
        self.last_tick = Instant::now();
        if let Some(motion) = &mut self.slider_motion {
            if motion.menu < self.menus.len() {
                let value = motion.step(if platform::animations_enabled() {
                    dt
                } else {
                    0.18
                });
                if slider::value(&motion.page, settings) != value {
                    actions.push(slider::setting_action(&motion.page, value));
                }
                if motion.elapsed >= 0.18 {
                    self.slider_motion = None;
                }
            } else {
                self.slider_motion = None;
            }
        }
        for menu in &mut self.menus {
            if menu.fade.0 < 0.999 || menu.fade.1.abs() > 0.01 {
                if platform::animations_enabled() {
                    spring_step(&mut menu.fade.0, &mut menu.fade.1, 1.0, dt);
                } else {
                    menu.fade = (1.0, 0.0);
                }
                if !self.offscreen {
                    menu.window.present_retained(
                        menu.x,
                        menu.y,
                        (menu.fade.0.clamp(0.0, 1.0) * 255.0).round() as u8,
                        platform::FrameDamage::Unchanged,
                    )?;
                }
            }
            if let Some(ring) = &mut menu.ring {
                if !platform::animations_enabled() {
                    if ring.closing {
                        menu.ring = menu.pending_ring.take().map(|slot| RingState {
                            slot,
                            value: 1.0,
                            velocity: 0.0,
                            closing: false,
                        });
                    } else {
                        ring.value = 1.0;
                        ring.velocity = 0.0;
                    }
                    menu.revision = u64::MAX;
                    continue;
                }
                let target = if ring.closing { 0.0 } else { 1.0 };
                if (ring.value - target).abs() > 0.001 || ring.velocity.abs() > 0.01 {
                    let w = 420.0f64.sqrt();
                    let offset = ring.value - target;
                    let c = ring.velocity + w * offset;
                    let decay = (-w * dt).exp();
                    ring.value = target + (offset + c * dt) * decay;
                    ring.velocity = (ring.velocity - w * c * dt) * decay;
                    menu.revision = u64::MAX;
                } else if ring.closing {
                    menu.ring = menu.pending_ring.take().map(|slot| RingState {
                        slot,
                        value: 0.0,
                        velocity: 0.0,
                        closing: false,
                    });
                    menu.revision = u64::MAX;
                }
            }
        }
        let hit = self
            .menus
            .iter()
            .enumerate()
            .rev()
            .find(|(_, m)| {
                position.0 >= m.x
                    && position.1 >= m.y
                    && position.0 < m.x + (m.width * m.scale) as i32
                    && position.1 < m.y + (m.height * m.scale) as i32
            })
            .map(|(i, _)| i);
        if position != self.last_position || pressed || (right && !self.right) {
            self.keyboard_owned = false;
        }
        if !left {
            self.slider_drag = None;
        } else if let Some(drag) = &mut self.slider_drag {
            if drag.menu < self.menus.len() && position != drag.last {
                self.slider_motion = None;
                let menu = &self.menus[drag.menu];
                let x = (position.0 - menu.x) as f32 / menu.scale;
                let value =
                    slider::value_at(&drag.page, x - drag.control_x - drag.offset, drag.width);
                actions.push(slider::setting_action(&drag.page, value));
                drag.last = position;
            }
        }
        if pressed {
            if let Some(index) = hit {
                let menu = &self.menus[index];
                let x = (position.0 - menu.x) as f32 / menu.scale;
                let y = (position.1 - menu.y) as f32 / menu.scale;
                let mut top = row_start(&menu.page) - menu.scroll;
                for row in &menu.rows {
                    let h = row_height(&menu.page, row);
                    if y >= top && y < top + h {
                        if let Some(page) =
                            row_slider(&menu.page, row).filter(|p| slider::enabled(p, settings))
                        {
                            let padding = if menu.page == Page::Widgets {
                                233.0
                            } else if menu.page == Page::Main {
                                14.0
                            } else {
                                16.0
                            };
                            let width = if menu.page == Page::Widgets {
                                197.0
                            } else {
                                menu.width - 2.0 * padding
                            };
                            if page == Page::Scale && y >= top + 53.0 && x >= padding + width - 90.0
                            {
                                self.slider_motion = None;
                                actions.push(Action::Set("cursorScalePercent".into(), json!(70)));
                            } else {
                                let (cx, cy, cw) = slider::control(&page, padding, top, width);
                                if y >= cy && y < cy + 26.0 && x >= cx && x < cx + cw {
                                    let value = slider::value(&page, settings);
                                    let knob = cx + slider::center(&page, value, cw);
                                    let offset = if (x - knob).abs() <= 5.5 {
                                        x - knob
                                    } else {
                                        0.0
                                    };
                                    if offset == 0.0 {
                                        let target = slider::value_at(&page, x - cx, cw);
                                        self.slider_motion = Some(slider::Motion {
                                            menu: index,
                                            page: page.clone(),
                                            from: value,
                                            target,
                                            elapsed: 0.0,
                                        });
                                    } else {
                                        self.slider_motion = None;
                                    }
                                    self.slider_drag = Some(slider::Drag {
                                        menu: index,
                                        page,
                                        control_x: cx,
                                        width: cw,
                                        offset,
                                        last: position,
                                    });
                                }
                            }
                        }
                        break;
                    }
                    top += h;
                }
            }
        }
        MENU_POINTER_OWNED.store(
            self.slider_drag.is_some() || self.drag_start.is_some() && left,
            std::sync::atomic::Ordering::Release,
        );
        if self.is_open() && (pressed || (right && !self.right)) && hit.is_none() {
            self.close();
        }
        if !self.keyboard_owned {
            let keep_until = hit.map_or(0, |index| index + 1);
            for deeper in keep_until..self.menus.len() {
                // Only clear leaf menus that do not own an open child submenu.
                if deeper + 1 == self.menus.len() && self.menus[deeper].hover.is_some() {
                    self.menus[deeper].hover = None;
                    self.menus[deeper].revision = u64::MAX;
                }
            }
        }
        if let Some(index) = hit.filter(|_| !self.keyboard_owned) {
            let menu = &self.menus[index];
            let x = (position.0 - menu.x) as f32 / menu.scale;
            let y = (position.1 - menu.y) as f32 / menu.scale;
            if menu.page == Page::Widgets {
                // Three cards: single cover, cover cluster and note. The
                // cluster's count slider and the note's edit button sit below.
                let hover = if (20.0..255.0).contains(&y) {
                    if (22.0..219.0).contains(&x) {
                        Some(0)
                    } else if (233.0..430.0).contains(&x) {
                        Some(1)
                    } else if (444.0..641.0).contains(&x) {
                        Some(3)
                    } else {
                        None
                    }
                } else if (262.0..329.0).contains(&y) && (233.0..430.0).contains(&x) {
                    Some(2)
                } else if (262.0..296.0).contains(&y) && (444.0..641.0).contains(&x) {
                    Some(4)
                } else if (339.0..389.0).contains(&y) && (28.0..635.0).contains(&x) {
                    Some(5)
                } else {
                    None
                };
                if self.menus[index].hover != hover {
                    self.menus[index].hover = hover;
                    self.menus[index].revision = u64::MAX;
                }
                if pressed {
                    if let Some(action) = hover.and_then(widget_menu_action) {
                        actions.push(action);
                    }
                }
            } else if let Page::AudioLook(id) = menu.page {
                let hover = music::hit(id, x, y);
                if self.menus[index].hover != hover {
                    self.menus[index].hover = hover;
                    self.menus[index].revision = u64::MAX;
                }
                if let Some(pick) = hover {
                    if (id != 2 && pressed) || (id == 4 && pick == 1 && left) {
                        actions.push(music::action(id, pick, x));
                    }
                }
            } else if menu.page == Page::TrailColor {
                let hover = music::trail_hit(x, y);
                if self.menus[index].hover != hover {
                    self.menus[index].hover = hover;
                    self.menus[index].revision = u64::MAX;
                }
                if let Some(pick) = hover {
                    if pressed {
                        actions.push(music::trail_action(pick));
                    }
                }
            } else if matches!(menu.page, Page::Scale | Page::AudioSize | Page::AudioDelay)
                && left
                && y > 40.0
            {
                let (_, min, max, _) = slider_values(&menu.page);
                let value = (min + (x as f64 - 24.0) / 246.0 * (max - min))
                    .round()
                    .clamp(min, max);
                actions.push(slider::setting_action(&menu.page, value));
            } else if menu.page == Page::Gallery {
                let grid = GalleryGrid::new(menu.width);
                if let Some(ring) = menu
                    .ring
                    .filter(|_| pressed && y >= 47.0 && theme_number(settings) == 3)
                {
                    let (cx, cy) = grid.ring_center(ring.slot);
                    if (x - cx).hypot(y - cy) <= 15.0 {
                        actions.push(Action::CustomStyle(ring.slot, '-'));
                        self.gallery_cache.clear();
                        self.menus[index].ring.as_mut().unwrap().closing = true;
                        self.menus[index].revision = u64::MAX;
                    } else {
                        let mut hit = false;
                        for (i, code) in ['0', '1', '4', '2'].iter().enumerate() {
                            let angle = -std::f32::consts::FRAC_PI_2
                                + i as f32 * std::f32::consts::TAU / 4.0;
                            let (ox, oy) = (cx + angle.cos() * 53.0, cy + angle.sin() * 53.0);
                            if (x - ox).hypot(y - oy) <= 25.0 {
                                actions.push(Action::CustomStyle(ring.slot, *code));
                                self.gallery_cache.clear();
                                self.menus[index].ring.as_mut().unwrap().closing = true;
                                self.menus[index].revision = u64::MAX;
                                hit = true;
                                break;
                            }
                        }
                        if !hit {
                            self.menus[index].ring.as_mut().unwrap().closing = true;
                            self.menus[index].revision = u64::MAX;
                        }
                    }
                } else {
                    let current_theme = theme_number(settings);
                    let on_astra_bg = current_theme == 4
                        && (20.0..464.0).contains(&x)
                        && (483.0..521.0).contains(&y);
                    let slot = if on_astra_bg {
                        None
                    } else {
                        grid.slot_at(x, y)
                    };
                    let mut hovered = if on_astra_bg {
                        Some(GALLERY_ASTRA_BG_HOVER)
                    } else {
                        slot
                    };
                    let child = self
                        .menus
                        .get(index + 1)
                        .filter(|m| m.page == Page::Background)
                        .map(|m| {
                            (
                                m.x,
                                m.y,
                                (m.width * m.scale) as i32,
                                (m.height * m.scale) as i32,
                            )
                        });
                    {
                        let m = &mut self.menus[index];
                        let old = m.hover;
                        if m.aim.hold(
                            old,
                            hovered,
                            position,
                            (
                                m.x,
                                m.y,
                                (m.width * m.scale) as i32,
                                (m.height * m.scale) as i32,
                            ),
                            child,
                            m.scale,
                            pressed,
                        ) {
                            hovered = old;
                        }
                    }
                    if self.menus[index].hover != hovered {
                        self.menus[index].hover = hovered;
                        self.hover_at = Instant::now();
                        if hovered != Some(GALLERY_ASTRA_BG_HOVER) && self.menus.len() > index + 1 {
                            self.menus.truncate(index + 1);
                        }
                        self.render(index, settings, pointer)?;
                    }
                    if pressed && y < 47.0 && x >= 28.0 {
                        let mut tx = 28.0;
                        for (zh, en, theme) in [
                            ("标准", "Standard", 0),
                            ("黑色", "Black", 1),
                            ("群星", "Astra", 4),
                            ("卡通手", "Cartoon hand", 2),
                            ("自定义", "Custom", 3),
                        ] {
                            let w = self.menus[index].canvas.measure_text(
                                settings.label(zh, en),
                                14.0 * self.menus[index].scale,
                                current_theme == theme,
                            ) / self.menus[index].scale;
                            if x >= tx && x < tx + w {
                                if self.menus.len() > index + 1 {
                                    self.menus.truncate(index + 1);
                                }
                                actions.push(Action::Set("cursorTheme".into(), json!(theme)));
                                self.gallery_cache.clear();
                                break;
                            }
                            tx += w + 20.0;
                        }
                    } else if hovered == Some(GALLERY_ASTRA_BG_HOVER) && current_theme == 4 {
                        if pressed || self.hover_at.elapsed() > Duration::from_millis(300) {
                            if self
                                .menus
                                .get(index + 1)
                                .is_some_and(|m| m.page == Page::Background)
                            {
                                self.menus.truncate(index + 2);
                            } else {
                                self.menus.truncate(index + 1);
                                let next_x = self.child_x(index, &Page::Background);
                                let next_y = self.menus[index].y
                                    + (483.0 * self.menus[index].scale) as i32;
                                self.push(
                                    Page::Background,
                                    settings,
                                    pointer,
                                    next_x,
                                    next_y,
                                    dpi as f32 / 96.0,
                                )?;
                                self.render(index, settings, pointer)?;
                            }
                        }
                    } else if let Some(slot) = slot {
                        if pressed {
                            self.drag_start = Some((slot, position.0, position.1));
                        }
                        if released {
                            if let Some((source, sx, sy)) = self.drag_start.take() {
                                if ((position.0 - sx).abs() + (position.1 - sy).abs()) as f32
                                    / self.menus[index].scale
                                    > 5.0
                                    && current_theme == 3
                                {
                                    if can_drop(settings, source, slot) {
                                        actions.push(Action::CustomShape(slot, source));
                                    }
                                    self.gallery_cache.clear();
                                } else if current_theme == 3 {
                                    self.menus[index].open_ring(slot);
                                    self.menus[index].revision = u64::MAX;
                                }
                            }
                        }
                        if left && self.drag_start.is_some() {
                            self.menus[index].revision = u64::MAX;
                        }
                        if right && !self.right && current_theme == 3 {
                            actions.push(Action::CustomStyle(slot, '-'));
                        }
                    } else if (left || released) && self.drag_start.is_some() {
                        self.menus[index].revision = u64::MAX;
                    }
                }
            } else {
                let mut top = if menu.page == Page::Main || menu.page == Page::Language {
                    14.0
                } else {
                    16.0
                } - menu.scroll;
                let mut hovered = None;
                for (i, row) in menu.rows.iter().enumerate() {
                    let h = row_height(&menu.page, row);
                    if !row.separator
                        && !row.disabled
                        && !matches!(row.action, Action::None)
                        && y >= top
                        && y < top + h
                    {
                        hovered = Some(i);
                        break;
                    }
                    top += h;
                }
                let child = self.menus.get(index + 1).map(|m| {
                    (
                        m.x,
                        m.y,
                        (m.width * m.scale) as i32,
                        (m.height * m.scale) as i32,
                    )
                });
                let m = &mut self.menus[index];
                let old = m.hover;
                if m.aim.hold(
                    old,
                    hovered,
                    position,
                    (
                        m.x,
                        m.y,
                        (m.width * m.scale) as i32,
                        (m.height * m.scale) as i32,
                    ),
                    child,
                    m.scale,
                    pressed,
                ) {
                    hovered = old;
                }
                if self.menus[index].hover != hovered {
                    self.menus[index].hover = hovered;
                    self.hover_at = Instant::now();
                    if hovered.is_none_or(|i| {
                        !matches!(
                            self.menus[index].rows[i].action,
                            Action::Open(_) | Action::Effect(_) | Action::TrailLine
                        )
                    }) {
                        self.menus.truncate(index + 1);
                    }
                    self.render(index, settings, pointer)?;
                }
                if let Some(row_index) = hovered {
                    let action = self.menus[index].rows[row_index].action.clone();
                    if row_slider(&self.menus[index].page, &self.menus[index].rows[row_index])
                        .is_some()
                    {
                        // Inline module input is handled by the captured slider state above.
                    } else if pressed {
                        match action {
                            Action::Shortcut(name) => {
                                let page = if x < 146.0 {
                                    Page::ActivationKey(name.clone())
                                } else if name.is_none() {
                                    Page::TriggerButton
                                } else {
                                    return Ok(actions);
                                };
                                self.menus.truncate(index + 1);
                                self.push(
                                    page,
                                    settings,
                                    pointer,
                                    position.0,
                                    position.1 + 18,
                                    dpi as f32 / 96.0,
                                )?;
                            }
                            Action::Effect(id) => {
                                actions.push(Action::Set("musicEffect".into(), json!(id)));
                                self.menus.truncate(index + 1);
                                self.push(
                                    Page::AudioLook(id),
                                    settings,
                                    pointer,
                                    self.child_x(index, &Page::AudioLook(id)),
                                    self.menus[index].y
                                        + ((top + self.menus[index].scroll)
                                            * self.menus[index].scale)
                                            as i32,
                                    dpi as f32 / 96.0,
                                )?;
                            }
                            Action::TrailLine => {
                                actions.push(Action::Set(
                                    STYLE_KEY.into(),
                                    json!(TrailStyle::Line.name()),
                                ));
                                if self
                                    .menus
                                    .get(index + 1)
                                    .is_some_and(|m| m.page == Page::TrailColor)
                                {
                                    self.menus.truncate(index + 2);
                                } else {
                                    self.menus.truncate(index + 1);
                                    self.push(
                                        Page::TrailColor,
                                        settings,
                                        pointer,
                                        self.child_x(index, &Page::TrailColor),
                                        self.menus[index].y
                                            + ((top + self.menus[index].scroll)
                                                * self.menus[index].scale)
                                                as i32,
                                        dpi as f32 / 96.0,
                                    )?;
                                }
                            }
                            Action::Open(ref page) => {
                                if self.menus.get(index + 1).is_some_and(|m| m.page == *page) {
                                    self.menus.truncate(index + 2);
                                } else {
                                    self.menus.truncate(index + 1);
                                    let next_x = self.child_x(index, page);
                                    self.push(
                                        page.clone(),
                                        settings,
                                        pointer,
                                        next_x,
                                        self.menus[index].y
                                            + ((self.menus[index]
                                                .rows
                                                .iter()
                                                .take(row_index)
                                                .map(|r| row_height(&self.menus[index].page, r))
                                                .sum::<f32>()
                                                + 14.0
                                                - self.menus[index].scroll)
                                                * self.menus[index].scale)
                                                as i32,
                                        dpi as f32 / 96.0,
                                    )?;
                                }
                            }
                            _ => actions.push(action),
                        }
                    } else if self.hover_at.elapsed() > Duration::from_millis(300) {
                        if let Some(page) = match action {
                            Action::Open(p)
                                if !matches!(
                                    p,
                                    Page::Scale | Page::AudioDelay | Page::AudioSize
                                ) =>
                            {
                                Some(p)
                            }
                            Action::Effect(id) => Some(Page::AudioLook(id)),
                            Action::TrailLine => Some(Page::TrailColor),
                            _ => None,
                        } {
                            if self.menus.get(index + 1).is_none_or(|m| m.page != page) {
                                let toward_child = self.menus.get(index + 1).is_some_and(|m| {
                                    position.0 < self.last_position.0 && position.0 >= m.x
                                });
                                if !toward_child {
                                    self.menus.truncate(index + 1);
                                    let next_x = self.child_x(index, &page);
                                    self.push(
                                        page,
                                        settings,
                                        pointer,
                                        next_x,
                                        self.menus[index].y
                                            + ((self.menus[index]
                                                .rows
                                                .iter()
                                                .take(row_index)
                                                .map(|r| row_height(&self.menus[index].page, r))
                                                .sum::<f32>()
                                                + 14.0
                                                - self.menus[index].scroll)
                                                * self.menus[index].scale)
                                                as i32,
                                        dpi as f32 / 96.0,
                                    )?;
                                }
                            }
                        }
                    }
                }
            }
        }
        let keys = MENU
            .lock()
            .map(|mut menu| std::mem::take(&mut menu.full.pending))
            .unwrap_or_default();
        for key in keys {
            self.keyboard_owned = true;
            let Some(index) = self.menus.len().checked_sub(1) else {
                break;
            };
            if key == 0x1b {
                if self.menus[index].ring.is_some() {
                    self.menus[index].pending_ring = None;
                    self.menus[index].ring.as_mut().unwrap().closing = true;
                    self.menus[index].revision = u64::MAX;
                } else if index > 0 {
                    self.menus.pop();
                    if let Some(parent) = self.menus.last_mut() {
                        parent.revision = u64::MAX;
                    }
                } else {
                    self.close();
                }
                // Never apply the rest of this batch to a newly exposed parent.
                break;
            }
            let menu = &mut self.menus[index];
            if matches!(key, 0x0d | 0x20) && menu.hover.is_none() {
                continue;
            }
            if let Page::AudioLook(id) = menu.page {
                let count = match id {
                    0 => 4,
                    4 => 2,
                    _ => music::catalog(id).len() + 1,
                };
                let pick = menu.hover.unwrap_or(0);
                if id == 4 && pick == 1 && matches!(key, 0x21..=0x25 | 0x27) {
                    let sides = settings.number("/musicLooks/chladniSides", 24.0) as i64;
                    let current = music::SIDES.iter().position(|&v| v == sides).unwrap_or(11);
                    let next = match key {
                        0x24 => 0,
                        0x23 => music::SIDES.len() - 1,
                        0x25 | 0x22 => current.saturating_sub(1),
                        _ => (current + 1).min(music::SIDES.len() - 1),
                    };
                    actions.push(Action::Set(
                        "/musicLooks/chladniSides".into(),
                        json!(music::SIDES[next]),
                    ));
                } else if matches!(key, 0xd | 0x20) {
                    if id != 4 || pick == 0 {
                        actions.push(music::action(id, pick, 0.0));
                    }
                } else {
                    menu.hover = Some(match key {
                        0x24 => 0,
                        0x23 => count - 1,
                        0x25 | 0x26 => (pick + count - 1) % count,
                        0x27 | 0x28 | 0x9 => (pick + 1) % count,
                        _ => pick,
                    });
                }
                menu.revision = u64::MAX;
                continue;
            }
            if menu.page == Page::TrailColor {
                let count = TrailLineColor::ALL.len() + 1;
                let pick = menu.hover.unwrap_or(0);
                if matches!(key, 0xd | 0x20) {
                    actions.push(music::trail_action(pick));
                    menu.revision = u64::MAX;
                } else if key == 0x27 && index > 0 {
                    self.menus.pop();
                    if let Some(parent) = self.menus.last_mut() {
                        parent.revision = u64::MAX;
                    }
                } else {
                    menu.hover = Some(match key {
                        0x24 => 0,
                        0x23 => count - 1,
                        0x25 | 0x26 => (pick + count - 1) % count,
                        0x27 | 0x28 | 0x9 => (pick + 1) % count,
                        _ => pick,
                    });
                    menu.revision = u64::MAX;
                }
                continue;
            }
            if menu.page == Page::Widgets {
                let mut pick = menu.hover.unwrap_or(0).min(5);
                if pick == 2 && matches!(key, 0x21..=0x25 | 0x27) {
                    self.slider_motion = None;
                    let (_, min, max, _) = slider_values(&Page::ClusterCount);
                    let old = slider::value(&Page::ClusterCount, settings);
                    let value = match key {
                        0x24 => min,
                        0x23 => max,
                        0x25 => old - 1.0,
                        0x27 => old + 1.0,
                        0x21 => old + 4.0,
                        _ => old - 4.0,
                    };
                    actions.push(slider::setting_action(
                        &Page::ClusterCount,
                        value.clamp(min, max),
                    ));
                    continue;
                }
                match key {
                    0x25 | 0x26 | 0x24 => pick = pick.saturating_sub(1),
                    0x27 | 0x28 | 0x23 | 0x9 => pick = (pick + 1).min(5),
                    0xd | 0x20 => {
                        if let Some(action) = widget_menu_action(pick) {
                            actions.push(action);
                        }
                    }
                    _ => {}
                }
                menu.hover = Some(pick);
                menu.revision = u64::MAX;
                continue;
            }
            if menu.page == Page::Gallery {
                if theme_number(settings) == 4 && menu.hover == Some(GALLERY_ASTRA_BG_HOVER) {
                    if key == 0x26 {
                        menu.hover = Some(GALLERY_KINDS[20]);
                        menu.revision = u64::MAX;
                    } else if matches!(key, 0xd | 0x20 | 0x25) {
                        let next_x = self.child_x(index, &Page::Background);
                        let next_y =
                            self.menus[index].y + (483.0 * self.menus[index].scale) as i32;
                        self.menus.truncate(index + 1);
                        self.push(
                            Page::Background,
                            settings,
                            pointer,
                            next_x,
                            next_y,
                            dpi as f32 / 96.0,
                        )?;
                        self.menus[index].revision = u64::MAX;
                    } else if key == 0x27 && index > 0 {
                        self.menus.pop();
                        if let Some(parent) = self.menus.last_mut() {
                            parent.revision = u64::MAX;
                        }
                    }
                    continue;
                }
                let current = menu
                    .hover
                    .and_then(|slot| GALLERY_KINDS.iter().position(|&v| v == slot))
                    .unwrap_or(0);
                if key == 0x28 && current >= 20 && theme_number(settings) == 4 {
                    menu.hover = Some(GALLERY_ASTRA_BG_HOVER);
                    menu.revision = u64::MAX;
                    continue;
                }
                let next = match key {
                    0x25 => current.saturating_sub(1),
                    0x27 => (current + 1).min(24),
                    0x26 => current.saturating_sub(5),
                    0x28 => (current + 5).min(24),
                    _ => current,
                };
                menu.hover = Some(GALLERY_KINDS[next]);
                if matches!(key, 0xd | 0x20) && theme_number(settings) == 3 {
                    menu.open_ring(GALLERY_KINDS[next]);
                } else if matches!(key, 0x8 | 0x2e) && theme_number(settings) == 3 {
                    actions.push(Action::CustomStyle(
                        menu.ring.map(|r| r.slot).unwrap_or(GALLERY_KINDS[next]),
                        '-',
                    ));
                    menu.pending_ring = None;
                    if let Some(r) = &mut menu.ring {
                        r.closing = true;
                    }
                    self.gallery_cache.clear();
                } else if (0x31..=0x34).contains(&key) && theme_number(settings) == 3 {
                    if let Some(r) = &mut menu.ring {
                        actions.push(Action::CustomStyle(
                            r.slot,
                            ['0', '1', '4', '2'][(key - 0x31) as usize],
                        ));
                        r.closing = true;
                        menu.pending_ring = None;
                        self.gallery_cache.clear();
                    }
                }
                if matches!(key, 0xd | 0x20) && theme_number(settings) != 3 {
                    actions.push(Action::Set(
                        "cursorTheme".into(),
                        json!(theme_number(settings)),
                    ));
                }
                menu.revision = u64::MAX;
                continue;
            }
            if let Some(page) = menu
                .hover
                .and_then(|h| menu.rows.get(h))
                .and_then(|r| row_slider(&menu.page, r))
                .filter(|p| slider::enabled(p, settings))
            {
                if matches!(key, 0x21..=0x28) {
                    self.slider_motion = None;
                    let (_, min, max, _) = slider_values(&page);
                    let step = if page == Page::AudioDelay {
                        if matches!(key, 0x21 | 0x22) {
                            5.0
                        } else {
                            1.0
                        }
                    } else {
                        10.0
                    };
                    let old = slider::value(&page, settings);
                    let value = match key {
                        0x24 => min,
                        0x23 => max,
                        0x25 | 0x28 | 0x22 => old - step,
                        _ => old + step,
                    };
                    actions.push(slider::setting_action(&page, value.clamp(min, max)));
                    continue;
                } else if matches!(key, 0xd | 0x20) {
                    continue;
                }
            }
            if key == 0x27 && index > 0 {
                self.menus.pop();
                if let Some(parent) = self.menus.last_mut() {
                    parent.revision = u64::MAX;
                }
                continue;
            }
            let picks: Vec<_> = menu
                .rows
                .iter()
                .enumerate()
                .filter(|(_, r)| {
                    !r.separator
                        && !r.disabled
                        && !matches!(r.action, Action::None)
                        && row_slider(&menu.page, r).is_none_or(|p| slider::enabled(&p, settings))
                })
                .map(|(i, _)| i)
                .collect();
            if picks.is_empty() {
                continue;
            }
            let current = menu.hover.and_then(|h| picks.iter().position(|&p| p == h));
            if current.is_none() && matches!(key, 0x0d | 0x20) {
                continue;
            }
            let pos = match key {
                0x26 => current
                    .map(|i| i.checked_sub(1).unwrap_or(picks.len() - 1))
                    .unwrap_or(picks.len() - 1),
                0x28 | 0x9 => current.map(|i| (i + 1) % picks.len()).unwrap_or(0),
                0x24 => 0,
                0x23 => picks.len() - 1,
                0x21 => current.unwrap_or(0).saturating_sub(10),
                0x22 => (current.unwrap_or(0) + 10).min(picks.len() - 1),
                _ => current.unwrap_or(0),
            };
            let pick = picks[pos];
            menu.hover = Some(pick);
            let top: f32 = menu
                .rows
                .iter()
                .take(pick)
                .map(|r| row_height(&menu.page, r))
                .sum();
            let h = row_height(&menu.page, &menu.rows[pick]);
            if top < menu.scroll {
                menu.scroll = top;
            } else if top + h > menu.scroll + menu.height - 28.0 {
                menu.scroll = (top + h - menu.height + 28.0).max(0.0);
            }
            menu.revision = u64::MAX;
            if matches!(key, 0xd | 0x20 | 0x25) {
                if row_slider(&menu.page, &menu.rows[pick]).is_some() {
                    continue;
                }
                let action = menu.rows[pick].action.clone();
                let (x, y) = (
                    menu.x,
                    menu.y
                        + ((top + if menu.page == Page::Main { 14.0 } else { 16.0 } - menu.scroll)
                            * menu.scale) as i32,
                );
                match action {
                    Action::Open(p) => {
                        self.menus.truncate(index + 1);
                        let next_x = self.child_x(index, &p);
                        self.push(p.clone(), settings, pointer, next_x, y, dpi as f32 / 96.0)?;
                    }
                    Action::Shortcut(name) => {
                        self.menus.truncate(index + 1);
                        self.push(
                            Page::ActivationKey(name),
                            settings,
                            pointer,
                            x,
                            y + 42,
                            dpi as f32 / 96.0,
                        )?;
                    }
                    Action::Effect(id) => {
                        actions.push(Action::Set("musicEffect".into(), json!(id)));
                        self.menus.truncate(index + 1);
                        let next_x = self.child_x(index, &Page::AudioLook(id));
                        self.push(
                            Page::AudioLook(id),
                            settings,
                            pointer,
                            next_x,
                            y,
                            dpi as f32 / 96.0,
                        )?;
                    }
                    Action::TrailLine => {
                        actions.push(Action::Set(
                            STYLE_KEY.into(),
                            json!(TrailStyle::Line.name()),
                        ));
                        self.menus.truncate(index + 1);
                        let next_x = self.child_x(index, &Page::TrailColor);
                        self.push(
                            Page::TrailColor,
                            settings,
                            pointer,
                            next_x,
                            y,
                            dpi as f32 / 96.0,
                        )?;
                    }
                    _ => {
                        if key != 0x25 {
                            actions.push(action)
                        }
                    }
                }
            }
        }
        for (hwnd, command) in accessibility::drain() {
            let Some(index) = self.menus.iter().position(|m| m.window.hwnd == hwnd) else {
                continue;
            };
            match command {
                accessibility::Command::Focus(target) => {
                    self.keyboard_owned = true;
                    let menu = &mut self.menus[index];
                    match target {
                        accessibility::Target::Row(row) => {
                            menu.hover = Some(row);
                            let top = menu
                                .rows
                                .iter()
                                .take(row)
                                .map(|r| row_height(&menu.page, r))
                                .sum::<f32>();
                            let h = menu
                                .rows
                                .get(row)
                                .map(|r| row_height(&menu.page, r))
                                .unwrap_or(0.0);
                            if top < menu.scroll {
                                menu.scroll = top
                            } else if top + h > menu.scroll + menu.height - 28.0 {
                                menu.scroll = (top + h - menu.height + 28.0).max(0.0)
                            }
                        }
                        accessibility::Target::Slot(slot) => menu.hover = Some(slot),
                        accessibility::Target::Card(card) => menu.hover = Some(card),
                    }
                    menu.revision = u64::MAX;
                }
                accessibility::Command::Ring(slot) => {
                    self.keyboard_owned = true;
                    if theme_number(settings) == 3 {
                        self.menus[index].open_ring(slot);
                    } else {
                        actions.push(Action::Set(
                            "cursorTheme".into(),
                            json!(theme_number(settings)),
                        ));
                    }
                }
                accessibility::Command::Action(Action::Open(page)) => {
                    let menu = &self.menus[index];
                    let y = if menu.page == Page::Gallery && page == Page::Background {
                        menu.y + (483.0 * menu.scale) as i32
                    } else {
                        let at = menu
                            .rows
                            .iter()
                            .position(|r| matches!(&r.action,Action::Open(p)if *p==page))
                            .unwrap_or(0);
                        let pad = if menu.page == Page::Main { 14.0 } else { 16.0 };
                        menu.y
                            + ((pad
                                + menu
                                    .rows
                                    .iter()
                                    .take(at)
                                    .map(|r| row_height(&menu.page, r))
                                    .sum::<f32>()
                                - menu.scroll)
                                * menu.scale) as i32
                    };
                    if self.menus.get(index + 1).is_some_and(|m| m.page == page) {
                        self.menus.truncate(index + 2);
                    } else {
                        let x = self.child_x(index, &page);
                        self.menus.truncate(index + 1);
                        self.push(page, settings, pointer, x, y, dpi as f32 / 96.0)?;
                        self.menus[index].revision = u64::MAX;
                    }
                }
                accessibility::Command::Action(Action::Effect(id)) => {
                    actions.push(Action::Set("musicEffect".into(), json!(id)));
                    self.menus.truncate(index + 1);
                    let x = self.child_x(index, &Page::AudioLook(id));
                    let y = self.menus[index].y;
                    self.push(
                        Page::AudioLook(id),
                        settings,
                        pointer,
                        x,
                        y,
                        dpi as f32 / 96.0,
                    )?;
                }
                accessibility::Command::Action(Action::TrailLine) => {
                    actions.push(Action::Set(
                        STYLE_KEY.into(),
                        json!(TrailStyle::Line.name()),
                    ));
                    self.menus.truncate(index + 1);
                    let x = self.child_x(index, &Page::TrailColor);
                    let y = self.menus[index].y;
                    self.push(
                        Page::TrailColor,
                        settings,
                        pointer,
                        x,
                        y,
                        dpi as f32 / 96.0,
                    )?;
                }
                accessibility::Command::Action(Action::Shortcut(name)) => {
                    let page = Page::ActivationKey(name);
                    let x = self.child_x(index, &page);
                    let y = self.menus[index].y;
                    self.menus.truncate(index + 1);
                    self.push(page, settings, pointer, x, y, dpi as f32 / 96.0)?;
                }
                accessibility::Command::Action(action) => {
                    if matches!(
                        action,
                        Action::CustomStyle(_, _) | Action::CustomShape(_, _)
                    ) {
                        self.gallery_cache.clear();
                        self.menus[index].pending_ring = None;
                        if let Some(r) = &mut self.menus[index].ring {
                            r.closing = true;
                        }
                        self.menus[index].revision = u64::MAX;
                    }
                    if matches!(&action,Action::Set(k,_)if matches!(k.as_str(),"cursorScalePercent"|"musicScalePercent"|"astraMusicIdleSeconds"|"/desktopCoverCluster/floatingCount"))
                    {
                        self.slider_motion = None;
                        self.slider_drag = None;
                    }
                    if !matches!(action, Action::None) {
                        actions.push(action);
                    }
                }
            }
        }
        if released {
            self.drag_start = None;
        }
        for index in 0..self.menus.len() {
            if self.menus[index].revision != self.revision {
                let page = self.menus[index].page.clone();
                let new_rows = rows(&page, settings, self.startup);
                if matches!(page, Page::Whitelist | Page::ProcessKeys) {
                    let scale = self.menus[index].scale;
                    let width = self.menus[index].width;
                    let raw_h = 28.0 + new_rows.iter().map(|r| row_height(&page, r)).sum::<f32>();
                    let work = self.work.unwrap_or_else(|| {
                        platform::work_area((self.menus[index].x, self.menus[index].y))
                    });
                    let target_h =
                        raw_h.min(((work.bottom - work.top) as f32 / scale - 16.0).max(100.0));
                    if (self.menus[index].height - target_h).abs() > 0.5 {
                        let (bg_w, bg_h, bg_img) =
                            self.kit.sheet_image(sheet_key(&page), width, target_h, scale)?;
                        self.menus[index].height = target_h;
                        self.menus[index].background_image = bg_img;
                        self.menus[index].canvas = crate::frontend::Canvas::new(bg_w, bg_h)?;
                        self.menus[index].y = self.menus[index].y.clamp(
                            work.top,
                            (work.bottom - ((target_h + 8.0) * scale) as i32).max(work.top),
                        );
                    }
                }
                self.menus[index].rows = new_rows;
                self.render(index, settings, pointer)?;
            }
        }
        self.left = left;
        self.right = right;
        self.last_position = position;
        self.refresh_areas();
        Ok(actions)
    }
    fn child_x(&self, index: usize, page: &Page) -> i32 {
        let m = &self.menus[index];
        let gap = (8.0 * m.scale) as i32;
        let width = (page_width(page, &m.canvas, m.scale) * m.scale) as i32;
        let area = self.work.unwrap_or_else(|| platform::work_area((m.x, m.y)));
        let mut x = m.x - gap - width;
        if x < area.left + gap {
            x = m.x + (m.width * m.scale) as i32 + gap;
        }
        x.clamp(
            area.left + gap,
            (area.right - gap - width).max(area.left + gap),
        )
    }
    pub fn open_page(
        &mut self,
        page: Page,
        settings: &Settings,
        pointer: &mut PointerEngine,
        dpi: u32,
    ) -> Result<(), String> {
        let (x, y) = platform::cursor_position();
        self.push(page, settings, pointer, x - 220, y - 20, dpi as f32 / 96.0)
    }
    pub fn snapshot(
        &mut self,
        page: Page,
        settings: &Settings,
        pointer: &mut PointerEngine,
        path: &Path,
    ) -> Result<(), String> {
        self.close();
        self.offscreen = true;
        let result = self
            .push(page, settings, pointer, 0, 0, 1.0)
            .and_then(|_| self.menus[0].canvas.save_png(path));
        self.close();
        self.offscreen = false;
        result
    }
}
#[cfg(feature = "full")]
fn row_height(page: &Page, row: &Row) -> f32 {
    if *page == Page::Widgets {
        return 67.0;
    }
    if row.separator {
        if *page == Page::Main {
            20.0
        } else {
            12.0
        }
    } else if matches!(row.action, Action::Shortcut(_)) {
        42.0
    } else if *page == Page::Main && matches!(row.action, Action::Open(Page::Scale)) {
        79.0
    } else if *page == Page::Audio && matches!(row.action, Action::Open(Page::AudioDelay)) {
        79.0
    } else if *page == Page::Audio && matches!(row.action, Action::Open(Page::AudioSize)) {
        59.0
    } else if matches!(row.action, Action::None) {
        32.0
    } else if matches!(&row.action,Action::Set(k,_)if k=="toggleWhitelist")
        || matches!(page, Page::ActivationKey(_) | Page::TriggerButton)
    {
        34.0
    } else if matches!(&row.action, Action::Toggle(k) if
        k == "/standaloneMusic/enabled" || k == "desktopRevealHoldToFront")
    {
        62.0
    } else if *page == Page::Main && matches!(row.action, Action::Open(Page::Whitelist)) {
        50.0
    } else {
        38.0
    }
}
#[cfg(feature = "full")]
fn row_start(page: &Page) -> f32 {
    match page {
        Page::Widgets => 262.0,
        Page::Main | Page::Language => 14.0,
        _ => 16.0,
    }
}
#[cfg(feature = "full")]
fn row_slider(page: &Page, row: &Row) -> Option<Page> {
    match (&page, &row.action) {
        (Page::Widgets, Action::Open(Page::ClusterCount)) => Some(Page::ClusterCount),
        (Page::Main, Action::Open(Page::Scale)) => Some(Page::Scale),
        (Page::Audio, Action::Open(p @ Page::AudioDelay | p @ Page::AudioSize)) => Some(p.clone()),
        _ => None,
    }
}
#[cfg(feature = "full")]
fn can_drop(settings: &Settings, source: usize, target: usize) -> bool {
    if source == target || (20..=28).contains(&target) {
        return false;
    }
    let actual = settings
        .text("customCursorShapes", "")
        .chars()
        .nth(source)
        .filter(|c| ('B'..='a').contains(c))
        .map(|c| c as usize - 'A' as usize)
        .unwrap_or(source);
    !(20..=28).contains(&actual)
}
#[cfg(feature = "full")]
fn spring_step(value: &mut f64, velocity: &mut f64, target: f64, dt: f64) {
    let w = 420.0f64.sqrt();
    let offset = *value - target;
    let c = *velocity + w * offset;
    let decay = (-w * dt.clamp(0.0, 0.05)).exp();
    *value = target + (offset + c * dt) * decay;
    *velocity = (*velocity - w * c * dt) * decay;
    if (*value - target).abs() < 0.001 && velocity.abs() < 0.01 {
        *value = target;
        *velocity = 0.0;
    }
}
#[cfg(feature = "full")]
fn page_width(page: &Page, canvas: &Canvas, scale: f32) -> f32 {
    match page {
        Page::Main => 300.0,
        Page::Gallery => 484.0,
        Page::Whitelist | Page::ProcessKey(_) => 330.0,
        Page::Audio => 304.0,
        Page::Widgets => 663.0,
        Page::Background => {
            let widest = [
                "尚未导入照片",
                "桌面透视",
                "导入照片…",
                "No photo imported",
                "Desktop reveal",
                "Import photo…",
            ]
            .into_iter()
            .map(|label| canvas.measure_text(label, 14.0 * scale, true) / scale)
            .fold(0.0, f32::max);
            (widest + 86.0).ceil().clamp(236.0, 320.0)
        }
        Page::Language => 220.0,
        Page::ProcessKeys => 264.0,
        Page::ActivationKey(_) => {
            let widest = ACTIVATION_KEY_LABELS
                .into_iter()
                .flat_map(|key| {
                    [false, true].map(|en| presentation::key_label_for_language(key, en))
                })
                .map(|label| canvas.measure_text(&label, 14.0 * scale, true) / scale)
                .fold(0.0, f32::max);
            (widest + 84.0).ceil().clamp(144.0, 240.0)
        }
        Page::TriggerButton => 200.0,
        _ => 296.0,
    }
}
#[cfg(feature = "full")]
fn thumbnail(frame: &crate::pointer::PointerFrame) -> Result<crate::frontend::Image, String> {
    let (mut l, mut t, mut r, mut b) = (frame.width, frame.height, 0, 0);
    for y in 0..frame.height {
        for x in 0..frame.width {
            if frame.pixels[((y * frame.width + x) * 4 + 3) as usize] > 12 {
                l = l.min(x);
                t = t.min(y);
                r = r.max(x + 1);
                b = b.max(y + 1);
            }
        }
    }
    let mut canvas = Canvas::new(80, 80)?;
    if r <= l || b <= t {
        return Ok(crate::frontend::image(&canvas));
    }
    let mut source = Canvas::new(frame.width, frame.height)?;
    source.pixels.copy_from_slice(&frame.pixels);
    let ratio = (72.0 / (r - l) as f32).min(72.0 / (b - t) as f32);
    let (w, h) = ((r - l) as f32 * ratio, (b - t) as f32 * ratio);
    canvas.draw_image(
        &source,
        ((80.0 - w) / 2.0, (80.0 - h) / 2.0, w, h),
        Some((l as f32, t as f32, (r - l) as f32, (b - t) as f32)),
        1.0,
        7,
        false,
    );
    Ok(crate::frontend::image(&canvas))
}
#[cfg(feature = "full")]
fn fit_image(
    canvas: &mut crate::frontend::Canvas,
    image: &crate::frontend::Image,
    cx: f32,
    cy: f32,
    side: f32,
) {
    let size = image.size();
    let ratio = side / size.width.max(size.height) as f32;
    let (w, h) = (size.width as f32 * ratio, size.height as f32 * ratio);
    canvas.draw_cached_image(image.clone(), (cx - w / 2.0, cy - h / 2.0, w, h), None, 1.0);
}
#[cfg(feature = "full")]
fn sheet_key(page: &Page) -> &str {
    match page {
        Page::Main => "main",
        Page::Gallery => "gallery",
        Page::Whitelist => "white",
        Page::Opening => "open",
        Page::Audio | Page::AudioEffects | Page::AudioLook(_) | Page::TrailColor => "audio",
        Page::Widgets => "widgets",
        Page::Language => "lang",
        Page::Background => "bg",
        Page::ProcessKeys => "per",
        _ => "drop",
    }
}
#[cfg(feature = "full")]
fn widget_menu_action(index: usize) -> Option<Action> {
    match index {
        0 => Some(Action::Toggle("/desktopMusicWidget/enabled".into())),
        1 => Some(Action::Toggle("/desktopCoverCluster/enabled".into())),
        3 => Some(Action::Toggle("/desktopNote/enabled".into())),
        4 => Some(Action::EditNote),
        5 => Some(Action::Toggle("desktopWidgetMouseDodge".into())),
        _ => None,
    }
}
#[cfg(feature = "full")]
fn theme_number(s: &Settings) -> i64 {
    if let Some(v) = s.data["cursorTheme"].as_i64() {
        return v;
    }
    match s.data["cursorTheme"].as_str().unwrap_or("Black") {
        "Standard" => 0,
        "CartoonHand" => 2,
        "Custom" => 3,
        "Astra" => 4,
        _ => 1,
    }
}
#[cfg(feature = "full")]
fn slider_values(page: &Page) -> (&'static str, f64, f64, f64) {
    match page {
        Page::ClusterCount => (
            "/desktopCoverCluster/floatingCount",
            0.0,
            crate::settings::MAX_CLUSTER_COVERS as f64,
            crate::settings::DEFAULT_CLUSTER_COVERS as f64,
        ),
        Page::AudioDelay => ("astraMusicIdleSeconds", 0.0, 60.0, 10.0),
        Page::AudioSize => ("musicScalePercent", 50.0, 200.0, 70.0),
        _ => ("cursorScalePercent", 50.0, 200.0, 70.0),
    }
}
#[cfg(feature = "full")]
pub(super) fn has_astra_photo(s: &Settings) -> bool {
    let path = s.text("astraPhotoPath", "");
    !path.is_empty() && Path::new(&path).is_file()
}
#[cfg(feature = "full")]
pub(super) fn effective_astra_background(s: &Settings) -> i64 {
    match s.number("astraBackground", 0.0) as i64 {
        2 => 2,
        1 if has_astra_photo(s) => 1,
        _ => 0,
    }
}
#[cfg(feature = "full")]
pub(super) fn astra_background_detail(s: &Settings) -> &'static str {
    match effective_astra_background(s) {
        2 => s.label("桌面", "Desktop"),
        1 => s.label("照片", "Photo"),
        _ => s.label("深空", "Deep space"),
    }
}
#[cfg(feature = "full")]
fn rows(page: &Page, s: &Settings, startup: bool) -> Vec<Row> {
    let row = |zh: &str, en: &str, icon, action, checked| Row {
        label: s.label(zh, en).into(),
        icon,
        detail: String::new(),
        action,
        checked,
        separator: false,
        disabled: false,
    };
    let sep = || Row {
        label: String::new(),
        icon: "",
        detail: String::new(),
        action: Action::None,
        checked: None,
        separator: true,
        disabled: false,
    };
    let header = |zh: &str, en: &str| row(zh, en, "", Action::None, None);
    let toggle = |zh: &str, en: &str, key: &str, icon| {
        row(
            zh,
            en,
            icon,
            Action::Toggle(key.into()),
            Some(s.boolean(key, false)),
        )
    };
    let mut built = match page {
        Page::Main => vec![
            toggle(
                "动画光标",
                "Animated cursor",
                "animatedCursorEnabled",
                "icon.anim",
            ),
            row(
                "切换鼠标",
                "Switch cursor",
                "icon.swap",
                Action::Open(Page::Gallery),
                None,
            ),
            row(
                "鼠标大小",
                "Cursor size",
                "",
                Action::Open(Page::Scale),
                None,
            ),
            row(
                "鼠标拖尾",
                "Mouse trail",
                "",
                Action::Open(Page::Trail),
                None,
            ),
            sep(),
            row(
                "透视软件白名单",
                "Reveal whitelist",
                "icon.window",
                Action::Open(Page::Whitelist),
                None,
            ),
            row(
                "透视出场方式",
                "Reveal opening",
                "icon.open",
                Action::Open(Page::Opening),
                None,
            ),
            sep(),
            row(
                "音频响应",
                "Audio response",
                "icon.music",
                Action::Open(Page::Audio),
                None,
            ),
            row(
                "小组件",
                "Widgets",
                "icon.widgets",
                Action::Open(Page::Widgets),
                None,
            ),
            sep(),
            row(
                "语言 / Language",
                "语言 / Language",
                "icon.lang",
                Action::Open(Page::Language),
                None,
            ),
            row(
                "切换至轻量版",
                "Switch to lite version",
                "icon.swap",
                Action::SwitchToLite,
                None,
            ),
            row(
                "开机启动",
                "Run at startup",
                "icon.start",
                Action::Startup,
                Some(startup),
            ),
            row(
                "退出并恢复系统光标",
                "Exit and restore cursor",
                "icon.exit",
                Action::Exit,
                None,
            ),
            row(
                "导出诊断包",
                "Export diagnostics",
                "",
                Action::ExportDiagnostics,
                None,
            ),
        ],
        Page::Trail => {
            let selected = TrailStyle::read(&s.data);
            let mut items = vec![
                row(
                    "启用拖尾",
                    "Enable trail",
                    "",
                    Action::Toggle(ENABLED_KEY.into()),
                    Some(s.boolean(ENABLED_KEY, DEFAULT_ENABLED)),
                ),
                sep(),
            ];
            items.extend(TrailStyle::ALL.map(|style| {
                let (zh, en) = trail_style_label(style);
                let action = if style == TrailStyle::Line {
                    Action::TrailLine
                } else {
                    Action::Set(STYLE_KEY.into(), json!(style.name()))
                };
                row(zh, en, "", action, Some(style == selected))
            }));
            items
        }
        Page::Widgets => vec![row(
            "周边封面数量",
            "Floating covers",
            "",
            Action::Open(Page::ClusterCount),
            None,
        )],
        Page::Opening => {
            let mut v = vec![];
            for (zh, en, name) in [
                ("默认透视", "Default reveal", "Ring"),
                ("玻璃碎裂", "Glass shatter", "GlassShatter"),
                ("像素透镜", "Pixel lens", "PixelLens"),
                ("柔性气泡", "Soft bubble", "SoftBlob"),
            ] {
                v.push(row(
                    zh,
                    en,
                    "",
                    Action::Set("desktopRevealOpening".into(), json!(name)),
                    Some(s.data["desktopRevealOpening"].as_str() == Some(name)),
                ));
            }
            v.extend([
                sep(),
                header("额外动作", "Extra action"),
                toggle("按住前置", "Hold to front", "desktopRevealHoldToFront", ""),
            ]);
            v
        }
        Page::Audio => {
            let mut v = vec![
                toggle(
                    "启用音频响应",
                    "Enable audio response",
                    "astraMusicEnabled",
                    "",
                ),
                toggle(
                    "独立音频响应",
                    "Standalone audio response",
                    "/standaloneMusic/enabled",
                    "",
                ),
                row(
                    "触发时长",
                    "Trigger delay",
                    "",
                    Action::Open(Page::AudioDelay),
                    None,
                ),
                row(
                    "响应大小",
                    "Response size",
                    "",
                    Action::Open(Page::AudioSize),
                    None,
                ),
                sep(),
                header("响应效果", "Response effect"),
            ];
            v.extend(rows(&Page::AudioEffects, s, startup));
            v
        }
        Page::AudioEffects => [
            ("原有律动", "Contour", 0),
            ("光盘碎裂", "Disc fracture", 1),
            ("虹彩迸发", "Iridescent burst", 2),
            ("同心圆环", "Concentric rings", 3),
            ("克拉德尼沙板", "Chladni sand", 4),
        ]
        .iter()
        .map(|&(zh, en, id)| {
            row(
                zh,
                en,
                "",
                Action::Effect(id),
                Some(s.number("musicEffect", 0.0) == id as f64),
            )
        })
        .collect(),
        Page::Background => {
            let has_photo = has_astra_photo(s);
            let active = effective_astra_background(s);
            let mut photo = row(
                if has_photo {
                    "我的照片"
                } else {
                    "尚未导入照片"
                },
                if has_photo {
                    "My photo"
                } else {
                    "No photo imported"
                },
                "",
                Action::Set("astraBackground".into(), json!(1)),
                Some(active == 1),
            );
            photo.disabled = !has_photo;
            vec![
                row(
                    "默认",
                    "Default",
                    "",
                    Action::Set("astraBackground".into(), json!(0)),
                    Some(active == 0),
                ),
                row(
                    "桌面透视",
                    "Desktop reveal",
                    "",
                    Action::Set("astraBackground".into(), json!(2)),
                    Some(active == 2),
                ),
                photo,
                sep(),
                row(
                    "导入照片…",
                    "Import photo…",
                    "icon.photo",
                    Action::SelectPhoto,
                    None,
                ),
            ]
        }
        Page::Language => vec![
            row(
                "简体中文",
                "简体中文",
                "",
                Action::Language(false),
                Some(!s.english),
            ),
            row(
                "English",
                "English",
                "",
                Action::Language(true),
                Some(s.english),
            ),
        ],
        Page::Whitelist => {
            let mut result = vec![
                row("", "", "", Action::Shortcut(None), None),
                row(
                    "按程序设置触发键",
                    "Per-app shortcuts",
                    "",
                    Action::Open(Page::ProcessKeys),
                    None,
                ),
                sep(),
                header(
                    "勾选加入 · 取消勾选移除",
                    "Check to add · Uncheck to remove",
                ),
                row(
                    "选择程序…",
                    "Choose app…",
                    "icon.add",
                    Action::SelectProgram,
                    None,
                ),
            ];
            let saved: std::collections::BTreeSet<_> = s.data["desktopRevealWhitelist"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(crate::reveal::normalize_name)
                .collect();
            let mut names = saved.clone();
            for (_, path) in crate::native::running_applications() {
                let name = crate::reveal::normalize_executable_path(&path);
                if !name.is_empty() {
                    names.insert(name);
                }
            }
            let mut names: Vec<_> = names.into_iter().collect();
            names.sort_by_key(|n| (!saved.contains(n), n.clone()));
            for name in names {
                let label = format!("{name}.exe");
                result.push(row(
                    &label,
                    &label,
                    "",
                    Action::Set("toggleWhitelist".into(), json!(name)),
                    Some(saved.contains(&name)),
                ));
            }
            result
        }
        Page::ProcessKeys => {
            let mut names = std::collections::BTreeSet::new();
            for (_, path) in crate::native::running_applications() {
                let name = crate::reveal::normalize_executable_path(&path);
                if !name.is_empty() {
                    names.insert(name);
                }
            }
            for rule in s.data["desktopRevealProcessKeys"]
                .as_array()
                .into_iter()
                .flatten()
            {
                if let Some(name) = rule["processName"].as_str() {
                    names.insert(name.into());
                }
            }
            let mut result = vec![
                row(
                    "选择程序…",
                    "Choose app…",
                    "icon.add",
                    Action::SelectProcess,
                    None,
                ),
                sep(),
            ];
            for name in names {
                let label = format!("{name}.exe");
                result.push(row(
                    &label,
                    &label,
                    "",
                    Action::Open(Page::ProcessKey(name)),
                    None,
                ));
            }
            result
        }
        Page::ProcessKey(name) => vec![
            row("", "", "", Action::Shortcut(Some(name.clone())), None),
            row(
                "跟随全局触发键",
                "Use global activation key",
                "icon.reset",
                Action::RemoveProcessKey(name.clone()),
                None,
            ),
        ],
        Page::ActivationKey(name) => ACTIVATION_KEY_LABELS
            .into_iter()
            .chain(0x41..=0x5a)
            .chain(0x30..=0x39)
            .chain(0x70..=0x87)
            .map(|key| {
                let label = presentation::key_label(key, s);
                let action = if let Some(name) = name {
                    Action::SetProcessKey(name.clone(), key)
                } else {
                    Action::Set("desktopRevealCustomKey".into(), json!(key))
                };
                row(
                    &label,
                    &label,
                    "",
                    action,
                    Some(presentation::effective_key(s, name.as_deref()) == key),
                )
            })
            .collect(),
        Page::TriggerButton => [
            ("鼠标中键", "Middle click", "Middle"),
            ("鼠标右键", "Right click", "Right"),
        ]
        .iter()
        .map(|&(zh, en, key)| {
            row(
                zh,
                en,
                "",
                Action::Set("desktopRevealTriggerButton".into(), json!(key)),
                Some(s.text("desktopRevealTriggerButton", "Middle") == key),
            )
        })
        .collect(),
        _ => vec![],
    };
    for r in &mut built {
        r.detail = match &r.action {
            Action::Open(Page::Gallery) => s
                .label(
                    ["标准", "黑色", "卡通手", "自定义", "群星"]
                        [theme_number(s).clamp(0, 4) as usize],
                    ["Standard", "Black", "Cartoon hand", "Custom", "Astra"]
                        [theme_number(s).clamp(0, 4) as usize],
                )
                .into(),
            Action::Open(Page::Language) => {
                if s.english {
                    "English".into()
                } else {
                    "简体中文".into()
                }
            }
            Action::Open(Page::Trail) => {
                let (zh, en) = if s.boolean(ENABLED_KEY, DEFAULT_ENABLED) {
                    trail_style_label(TrailStyle::read(&s.data))
                } else {
                    ("关闭", "Off")
                };
                s.label(zh, en).into()
            }
            Action::Open(Page::Audio) => s
                .label(
                    [
                        "原有律动",
                        "光盘碎裂",
                        "虹彩迸发",
                        "同心圆环",
                        "克拉德尼沙板",
                    ][s.number("musicEffect", 0.0).clamp(0.0, 4.0) as usize],
                    [
                        "Contour",
                        "Disc fracture",
                        "Iridescent burst",
                        "Concentric rings",
                        "Chladni sand",
                    ][s.number("musicEffect", 0.0).clamp(0.0, 4.0) as usize],
                )
                .into(),
            Action::Open(Page::ProcessKey(name)) => {
                presentation::key_label(presentation::effective_key(s, Some(name)), s)
            }
            _ => String::new(),
        };
    }
    built
}
#[cfg(feature = "full")]
fn trail_style_label(style: TrailStyle) -> (&'static str, &'static str) {
    match style {
        TrailStyle::Line => ("柔和线条", "Soft line"),
        TrailStyle::Circuit => ("电路纹", "Circuit"),
        TrailStyle::Sparks => ("火花拖尾", "Sparks"),
    }
}
#[cfg(feature = "full")]
fn cursor_labels(english: bool) -> Vec<&'static str> {
    if english {
        vec![
            "Normal",
            "Busy",
            "Background",
            "Text",
            "Cross",
            "Help",
            "Unavailable",
            "Up arrow",
            "Diagonal NW/SE",
            "Diagonal NE/SW",
            "Resize W/E",
            "Resize N/S",
            "Split W/E",
            "Split N/S",
            "Link",
            "Move",
            "Grab",
            "Grabbing",
            "Link",
            "Wheel rest",
            "North",
            "North-east",
            "East",
            "South-east",
            "South",
            "South-west",
            "West",
            "North-west",
            "Handwriting",
            "Location",
            "Person",
            "Magnifier",
        ]
    } else {
        vec![
            "正常选择",
            "忙碌",
            "后台工作",
            "文本选择",
            "精确选择",
            "帮助选择",
            "不可用",
            "向上箭头",
            "斜向调整",
            "斜向调整",
            "水平调整",
            "垂直调整",
            "水平分隔",
            "垂直分隔",
            "链接选择",
            "移动",
            "抓取",
            "握紧",
            "自定义链接",
            "滚轮停驻",
            "向上滚动",
            "右上滚动",
            "向右滚动",
            "右下滚动",
            "向下滚动",
            "左下滚动",
            "向左滚动",
            "左上滚动",
            "手写",
            "位置选择",
            "人员选择",
            "放大镜",
        ]
    }
}

#[cfg(all(test, feature = "full"))]
mod tests {
    use super::*;
    #[test]
    fn authored_paper_renders_with_transparent_margin() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        let kit = PaperKit::load(&assets).unwrap();
        let c = kit.sheet("main", 300.0, 300.0, 1.0).unwrap();
        assert_eq!(c.width, 308);
        assert!(c.pixels.chunks_exact(4).any(|p| p[3] == 0));
        assert!(c.pixels.chunks_exact(4).any(|p| p[3] == 255));
    }
    #[test]
    fn polygon_hit_works_for_negative_coordinates() {
        let poly = [(-2.0, -2.0), (2.0, -2.0), (2.0, 2.0), (-2.0, 2.0)];
        assert!(inside_polygon(-1.0, -1.0, &poly));
        let concave = [
            (2.0, 2.0),
            (30.0, 4.0),
            (28.0, 14.0),
            (16.0, 12.0),
            (29.0, 24.0),
            (4.0, 27.0),
            (8.0, 15.0),
        ];
        let mut xs = Vec::new();
        for y in 0..32 {
            scanline_xs(y as f32 + 0.5, &concave, &mut xs);
            let mut row_hit = [false; 34];
            for pair in xs.chunks_exact(2) {
                let s = ((pair[0] - 0.5).ceil() as isize).clamp(0, 34) as usize;
                let e = ((pair[1] - 0.5).ceil() as isize).clamp(0, 34) as usize;
                for flag in &mut row_hit[s..e] {
                    *flag = true;
                }
            }
            for x in 0..34 {
                assert_eq!(
                    row_hit[x],
                    inside_polygon(x as f32 + 0.5, y as f32 + 0.5, &concave),
                    "scanline mismatch at ({x}, {y})"
                );
            }
        }
    }
    #[test]
    #[ignore]
    fn source_inline_previews_and_keyboard_contracts() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        let home = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/probes/ui-parity");
        std::fs::create_dir_all(&home).unwrap();
        let mut settings = Settings::load(home.clone()).unwrap();
        let mut pointer = PointerEngine::new(&assets).unwrap();
        let mut ui = TrayUi::new(&assets).unwrap();
        ui.snapshot(
            Page::Main,
            &settings,
            &mut pointer,
            &home.join("main-zh.png"),
        )
        .unwrap();
        settings.english = true;
        ui.snapshot(
            Page::Main,
            &settings,
            &mut pointer,
            &home.join("main-en.png"),
        )
        .unwrap();
        settings.english = false;
        settings.data["astraMusicEnabled"] = json!(true);
        ui.snapshot(
            Page::Audio,
            &settings,
            &mut pointer,
            &home.join("audio-enabled.png"),
        )
        .unwrap();
        settings.data["astraMusicEnabled"] = json!(false);
        settings.data["standaloneMusic"]["enabled"] = json!(false);
        ui.snapshot(
            Page::Audio,
            &settings,
            &mut pointer,
            &home.join("audio-disabled.png"),
        )
        .unwrap();
        settings.data["cursorTheme"] = json!(3);
        settings.data["customCursorStyles"] = json!("");
        ui.snapshot(
            Page::Gallery,
            &settings,
            &mut pointer,
            &home.join("gallery-empty.png"),
        )
        .unwrap();
        ui.snapshot(
            Page::Widgets,
            &settings,
            &mut pointer,
            &home.join("widgets.png"),
        )
        .unwrap();
        assert!(matches!(
            rows(&Page::Main, &settings, false)
                .last()
                .map(|r| &r.action),
            Some(Action::ExportDiagnostics)
        ));
        ui.offscreen = true;
        ui.push(Page::Main, &settings, &mut pointer, 0, 0, 1.0)
            .unwrap();
        ui.push(Page::Gallery, &settings, &mut pointer, 0, 0, 1.0)
            .unwrap();
        MENU.lock().unwrap().full.pending.push(0x27);
        ui.tick(&settings, &mut pointer, 96).unwrap();
        assert_eq!(ui.menus.len(), 2);
        assert_eq!(ui.menus[1].hover, Some(GALLERY_KINDS[1]));
        ui.close();
        ui.offscreen = true;
        ui.push(Page::Widgets, &settings, &mut pointer, 0, 0, 1.0)
            .unwrap();
        MENU.lock().unwrap().full.pending.extend([0x27, 0xd]);
        let actions = ui.tick(&settings, &mut pointer, 96).unwrap();
        assert!(actions
            .iter()
            .any(|a| matches!(a,Action::Toggle(k)if k=="/desktopCoverCluster/enabled")));
        MENU.lock().unwrap().full.pending.extend([0x28, 0x27]);
        let actions = ui.tick(&settings, &mut pointer, 96).unwrap();
        assert!(actions.iter().any(|a|matches!(a,Action::Set(k,v)if k=="/desktopCoverCluster/floatingCount"&&v.as_f64()==Some(9.0))));
        for count in [0, 24] {
            settings.data["desktopCoverCluster"]["floatingCount"] = json!(count);
            let mut widgets = crate::media::Widgets::new(&home, &settings.data);
            ui.set_widget_previews(widgets.menu_previews(&Default::default()).unwrap());
            ui.snapshot(
                Page::Widgets,
                &settings,
                &mut pointer,
                &home.join(format!("widgets-count-{count}.png")),
            )
            .unwrap();
        }
        ui.close();
    }

    #[test]
    fn gallery_thumbnails_invalidate_when_astra_background_or_cursor_colors_change() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        let home = std::env::temp_dir().join(format!(
            "interesting-rust-ui-gallery-invalidate-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&home).unwrap();
        let mut settings = Settings::load(home.clone()).unwrap();
        let mut pointer = PointerEngine::new(&assets).unwrap();
        let mut ui = TrayUi::new(&assets).unwrap();
        settings.data["cursorTheme"] = json!(0);
        settings.data["cursorBodyRgb"] = json!(0xffffff);
        let white_path = home.join("gallery-white.png");
        let red_path = home.join("gallery-red.png");
        let fresh_path = home.join("gallery-red-fresh.png");
        ui.snapshot(Page::Gallery, &settings, &mut pointer, &white_path)
            .unwrap();
        settings.data["cursorBodyRgb"] = json!(0xff2040);
        ui.invalidate();
        ui.snapshot(Page::Gallery, &settings, &mut pointer, &red_path)
            .unwrap();
        let mut fresh_ui = TrayUi::new(&assets).unwrap();
        fresh_ui
            .snapshot(Page::Gallery, &settings, &mut pointer, &fresh_path)
            .unwrap();
        let white = std::fs::read(&white_path).unwrap();
        let red = std::fs::read(&red_path).unwrap();
        let fresh = std::fs::read(&fresh_path).unwrap();
        assert_ne!(white, red, "changing cursorBodyRgb must invalidate cached gallery thumbnails");
        assert_eq!(red, fresh, "invalidated gallery cache must match a fresh UI render");
        let _ = std::fs::remove_dir_all(home);
    }
}
