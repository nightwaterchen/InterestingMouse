use super::{
    note_edit::{Cursor, LineKind, NoteEditorState},
    *,
};
use crate::{frontend::PaperSurface, platform::FontMeasurer};

pub(super) const MIN_WIDTH_DIP: f32 = 264.0;
pub(super) const MIN_HEIGHT_DIP: f32 = 160.0;
pub(super) const DEFAULT_WIDTH_DIP: f32 = 320.0;
pub(super) const DEFAULT_FONT_SIZE: f32 = 18.0;
pub(super) const MIN_FONT_SIZE: f32 = 12.0;
pub(super) const MAX_FONT_SIZE: f32 = 44.0;
pub(super) const FONT_SIZE_STEP: f32 = 2.0;

const SHADOW_DIP: f32 = 8.0;
const HEADER_BOTTOM_DIP: f32 = 48.0;
const BODY_TOP_DIP: f32 = 58.0;
const BODY_BOTTOM_PAD_DIP: f32 = 16.0;
const PAD_X_DIP: f32 = 18.0;
const BLANK_RATIO: f32 = 0.72;
const PARA_GAP_DIP: f32 = 6.0;

const TITLE_FONT_DIP: f32 = 16.0;
const BUTTON_FONT_DIP: f32 = 13.0;

const INK: u32 = 0xff1e1e1e;
const MUTED: u32 = 0xff82827a;
const PAPER_FALLBACK: u32 = 0xfffbf9f4;
const HIGHLIGHT: u32 = 0xffffe15c;
const SELECTION_BG: u32 = 0x88ffe15c;
const SHADE: u32 = 0x1e1e1e1e;
const DISABLED_INK: u32 = 0xffb5b5ad;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct TodoHit {
    pub(super) line_index: usize,
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) w: f32,
    pub(super) h: f32,
}

/// Client-pixel regions on the note window where a left click should natively activate
/// the window (`MA_ACTIVATE`) for direct typing and IME input.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NoteActivatableZones {
    pub add_todo: (i32, i32, i32, i32),
    pub body: (i32, i32, i32, i32),
    pub corner_cutout: (i32, i32, i32, i32),
    pub todo_boxes: Vec<(i32, i32, i32, i32)>,
}

impl NoteActivatableZones {
    fn in_rect(x: i32, y: i32, r: (i32, i32, i32, i32)) -> bool {
        r.2 > 0 && r.3 > 0 && x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
    }

    pub fn should_activate(&self, x: i32, y: i32) -> bool {
        if Self::in_rect(x, y, self.add_todo) {
            return true;
        }
        if !Self::in_rect(x, y, self.body) || Self::in_rect(x, y, self.corner_cutout) {
            return false;
        }
        !self
            .todo_boxes
            .iter()
            .any(|&box_rect| Self::in_rect(x, y, box_rect))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NoteHoverZone {
    None,
    AddTodo,
    FontDown,
    FontUp,
    Pin,
    DesktopPin,
    Todo(usize),
}

pub(super) struct NotePaperCache {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) scale_bits: u32,
    pub(super) canvas: Canvas,
}

#[derive(Clone, Debug)]
pub(super) struct VisualRow {
    pub(super) line_index: usize,
    pub(super) todo: Option<bool>,
    pub(super) is_first_row: bool,
    pub(super) text: String,
    pub(super) byte_start: usize,
    pub(super) byte_end: usize,
    pub(super) ime_start_in_row: Option<usize>,
    pub(super) ime_len_in_row: usize,
    pub(super) x_left: f32,
    pub(super) y_doc: f32,
    pub(super) width: f32,
    pub(super) height: f32,
}

#[derive(Clone, Debug)]
pub(super) struct NoteLayoutCache {
    key: (u64, u32, u32, u32, bool, String, usize),
    pub(super) rows: Vec<VisualRow>,
    pub(super) content_height: f32,
}

pub(super) fn scale_for_dpi(dpi: u32) -> f32 {
    (dpi as f32 / 96.0).clamp(1.0, 3.0)
}

pub(super) fn min_width(scale: f32) -> u32 {
    (MIN_WIDTH_DIP * scale).round().max(220.0) as u32
}

pub(super) fn min_height(scale: f32) -> u32 {
    (MIN_HEIGHT_DIP * scale).round().max(150.0) as u32
}

pub(super) fn max_width(work: crate::platform::Rect, scale: f32) -> u32 {
    let min_w = min_width(scale);
    let avail = work.width().max(min_w as i32) as u32;
    let preferred = ((avail as f32 * 0.78).round() as u32).max((900.0 * scale).round() as u32);
    preferred.clamp(min_w, avail)
}

pub(super) fn max_height(work: crate::platform::Rect, scale: f32) -> u32 {
    let min_h = min_height(scale);
    let avail = work.height().max(min_h as i32) as u32;
    let preferred = ((avail as f32 * 0.90).round() as u32).max((900.0 * scale).round() as u32);
    preferred.clamp(min_h, avail)
}

pub(super) fn font_size_from_settings(settings: &Value) -> f32 {
    settings["desktopNote"]["fontSize"]
        .as_f64()
        .map(|v| v as f32)
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(DEFAULT_FONT_SIZE)
        .clamp(MIN_FONT_SIZE, MAX_FONT_SIZE)
}

pub(super) fn default_height(width: u32, scale: f32) -> u32 {
    let min_h = min_height(scale);
    (width * 3 / 4).max(min_h)
}

pub(super) fn effective_height(p: &Placement, scale: f32) -> u32 {
    let min_h = min_height(scale);
    if p.height > 0 {
        p.height.max(min_h)
    } else {
        default_height(p.size, scale)
    }
}

pub(super) fn placement(settings: &Value, dpi_override: Option<u32>) -> Placement {
    let value = &settings["desktopNote"];
    let (cx, cy) = crate::platform::cursor_position();
    let coordinate = |key: &str| {
        value[key]
            .as_i64()
            .and_then(|n| i32::try_from(n).ok())
            .filter(|n| *n != i32::MIN)
    };
    let (x, y) = (coordinate("x"), coordinate("y"));
    let anchor = (x.unwrap_or(cx), y.unwrap_or(cy));
    let dpi = dpi_override.unwrap_or_else(|| crate::platform::dpi_at(anchor));
    let scale = scale_for_dpi(dpi);
    let work = crate::platform::work_area(anchor);
    let min_w = min_width(scale);
    let max_w = max_width(work, scale);
    let min_h = min_height(scale);
    let max_h = max_height(work, scale);
    let default_w = (DEFAULT_WIDTH_DIP * scale).round() as u32;
    let raw_w = value["size"].as_u64().filter(|v| *v > 0).map(|v| v as u32);
    let width = match raw_w {
        // Freshly enabled default settings scale up to match monitor DPI.
        Some(280 | 320) if x.is_none() && y.is_none() => default_w.clamp(min_w, max_w),
        Some(w) => w.clamp(min_w, max_w),
        None => default_w.clamp(min_w, max_w),
    };
    let raw_h = value["height"].as_u64().unwrap_or(0) as u32;
    let height = if raw_h > 0 {
        raw_h.clamp(min_h, max_h)
    } else {
        default_height(width, scale).clamp(min_h, max_h)
    };
    let px = x
        .unwrap_or(work.right - width as i32 - (24.0 * scale).round() as i32)
        .clamp(work.left, (work.right - width as i32).max(work.left));
    let py = y
        .unwrap_or(work.top + (24.0 * scale).round() as i32)
        .clamp(work.top, (work.bottom - height as i32).max(work.top));
    Placement {
        enabled: value["enabled"].as_bool().unwrap_or(false),
        x: px,
        y: py,
        size: width,
        height,
        display_mode: Placement::read_display_mode(value),
    }
}

fn paper_size_px(width: u32, height: u32, scale: f32) -> (f32, f32) {
    let sh = SHADOW_DIP * scale;
    ((width as f32 - sh).max(1.0), (height as f32 - sh).max(1.0))
}

fn add_todo_rect(scale: f32) -> (f32, f32, f32, f32) {
    (68.0 * scale, 10.0 * scale, 62.0 * scale, 28.0 * scale)
}

fn font_rects(paper_w: f32, scale: f32, reveal: bool) -> [(f32, f32, f32, f32); 2] {
    let compact = reveal && paper_w < 280.0 * scale;
    let (left, width, step) = if compact {
        (132.0, 24.0, 26.0)
    } else {
        (138.0, 32.0, 36.0)
    };
    [left, left + step].map(|x| (x * scale, 10.0 * scale, width * scale, 28.0 * scale))
}

fn pin_rect(paper_w: f32, scale: f32) -> (f32, f32, f32, f32) {
    (
        (paper_w - 40.0 * scale).max(210.0 * scale),
        10.0 * scale,
        28.0 * scale,
        28.0 * scale,
    )
}
fn desktop_pin_rect(paper_w: f32, scale: f32) -> (f32, f32, f32, f32) {
    let (left, y, width, height) = pin_rect(paper_w, scale);
    (left - 32.0 * scale, y, width, height)
}

fn check_metrics(font_size_dip: f32, scale: f32) -> (f32, f32, f32) {
    let font_px = font_size_dip * scale;
    let line_h = (font_size_dip * 1.54).max(24.0) * scale;
    let check_size = (font_size_dip * 1.02).clamp(16.0, 32.0) * scale;
    (font_px, line_h, check_size)
}

fn todo_text_x(check_size: f32, scale: f32) -> f32 {
    PAD_X_DIP * scale + check_size + 10.0 * scale
}

pub(super) fn activatable_zones(
    width: u32,
    height: u32,
    scale: f32,
    todo_hits: &[TodoHit],
) -> NoteActivatableZones {
    let (paper_w, paper_h) = paper_size_px(width, height, scale);
    let add = add_todo_rect(scale);
    let header_bottom = HEADER_BOTTOM_DIP * scale;
    let right_edge = (paper_w - 10.0 * scale).max(0.0);
    let bottom_edge = (paper_h - 12.0 * scale).max(header_bottom);
    let corner = 24.0 * scale;
    let to_i32 = |r: (f32, f32, f32, f32)| {
        (
            r.0.floor() as i32,
            r.1.floor() as i32,
            r.2.ceil().max(0.0) as i32,
            r.3.ceil().max(0.0) as i32,
        )
    };
    NoteActivatableZones {
        add_todo: to_i32(add),
        body: to_i32((
            0.0,
            header_bottom,
            right_edge,
            (bottom_edge - header_bottom).max(0.0),
        )),
        corner_cutout: to_i32((
            (paper_w - corner).max(0.0),
            (paper_h - corner).max(0.0),
            corner,
            corner,
        )),
        todo_boxes: todo_hits
            .iter()
            .map(|hit| to_i32((hit.x, hit.y, hit.w, hit.h)))
            .collect(),
    }
}

pub(super) fn hover_zone(
    width: u32,
    height: u32,
    scale: f32,
    todo_hits: &[TodoHit],
    pointer: Option<(f32, f32)>,
    reveal: bool,
) -> NoteHoverZone {
    let Some((x, y)) = pointer else {
        return NoteHoverZone::None;
    };
    let (paper_w, paper_h) = paper_size_px(width, height, scale);
    if !contains(x, y, 0.0, 0.0, paper_w, paper_h) {
        return NoteHoverZone::None;
    }
    let add = add_todo_rect(scale);
    if contains(x, y, add.0, add.1, add.2, add.3) {
        return NoteHoverZone::AddTodo;
    }
    let [down, up] = font_rects(paper_w, scale, reveal);
    if contains(x, y, down.0, down.1, down.2, down.3) {
        return NoteHoverZone::FontDown;
    }
    if contains(x, y, up.0, up.1, up.2, up.3) {
        return NoteHoverZone::FontUp;
    }
    let pin = pin_rect(paper_w, scale);
    if contains(x, y, pin.0, pin.1, pin.2, pin.3) {
        return NoteHoverZone::Pin;
    }
    let desktop = desktop_pin_rect(paper_w, scale);
    if reveal && contains(x, y, desktop.0, desktop.1, desktop.2, desktop.3) {
        return NoteHoverZone::DesktopPin;
    }
    let body_top = BODY_TOP_DIP * scale;
    let body_bottom = paper_h - BODY_BOTTOM_PAD_DIP * scale;
    if y >= body_top && y < body_bottom {
        for hit in todo_hits {
            if contains(x, y, hit.x, hit.y, hit.w, hit.h) {
                return NoteHoverZone::Todo(hit.line_index);
            }
        }
    }
    NoteHoverZone::None
}

pub(super) fn hit_test(
    width: u32,
    height: u32,
    scale: f32,
    todo_hits: &[TodoHit],
    x: f32,
    y: f32,
    reveal: bool,
) -> WidgetAction {
    let (paper_w, paper_h) = paper_size_px(width, height, scale);
    if !contains(x, y, 0.0, 0.0, paper_w, paper_h) {
        return WidgetAction::None;
    }
    let add = add_todo_rect(scale);
    if contains(x, y, add.0, add.1, add.2, add.3) {
        return WidgetAction::AddNoteTodo;
    }
    let [down, up] = font_rects(paper_w, scale, reveal);
    if contains(x, y, down.0, down.1, down.2, down.3) {
        return WidgetAction::NoteFontDelta(-FONT_SIZE_STEP as i32);
    }
    if contains(x, y, up.0, up.1, up.2, up.3) {
        return WidgetAction::NoteFontDelta(FONT_SIZE_STEP as i32);
    }
    let pin = pin_rect(paper_w, scale);
    if contains(x, y, pin.0, pin.1, pin.2, pin.3) {
        return WidgetAction::Pin;
    }
    let desktop = desktop_pin_rect(paper_w, scale);
    if reveal && contains(x, y, desktop.0, desktop.1, desktop.2, desktop.3) {
        return WidgetAction::DesktopPin;
    }
    let header_bottom = HEADER_BOTTOM_DIP * scale;
    if y < header_bottom {
        return WidgetAction::Drag;
    }
    let corner = 24.0 * scale;
    if x >= paper_w - corner && y >= paper_h - corner {
        return WidgetAction::Resize;
    }
    if y >= paper_h - 12.0 * scale && x >= 16.0 * scale {
        return WidgetAction::ResizeHeight;
    }
    if x >= paper_w - 10.0 * scale && y >= header_bottom {
        return WidgetAction::ResizeWidth;
    }
    let body_top = BODY_TOP_DIP * scale;
    let body_bottom = paper_h - BODY_BOTTOM_PAD_DIP * scale;
    if y >= body_top && y < body_bottom {
        for hit in todo_hits {
            if contains(x, y, hit.x, hit.y, hit.w, hit.h) {
                return WidgetAction::ToggleNoteItem(hit.line_index);
            }
        }
    }
    WidgetAction::EditNote
}

/// A rounded rectangle as path data for `Canvas::path`.
#[rustfmt::skip]
fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> Vec<f32> {
    let r = r.min(w * 0.5).min(h * 0.5);
    let k = r * (1.0 - 0.552_284_8);
    let (right, bottom) = (x + w, y + h);
    vec![
        0.0, x + r, y,
        1.0, right - r, y,
        2.0, right - k, y, right, y + k, right, y + r,
        1.0, right, bottom - r,
        2.0, right, bottom - k, right - k, bottom, right - r, bottom,
        1.0, x + r, bottom,
        2.0, x + k, bottom, x, bottom - k, x, bottom - r,
        1.0, x, y + r,
        2.0, x, y + k, x + k, y, x + r, y,
        3.0,
    ]
}

fn sketch_unit(seed: u32, salt: u32) -> f32 {
    let mut h = seed.wrapping_mul(0x9e37_79b9) ^ salt.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 15;
    h = h.wrapping_mul(0xc2b2_ae35);
    h ^= h >> 16;
    ((h & 0xffff) as f32 / 32767.5) - 1.0
}

/// Hand-drawn double-pass ink frame matching `PaperKit` `picker.*` strokes (no uniform geometric capsule).
#[allow(clippy::too_many_arguments)]
fn draw_sketch_button_box(
    c: &mut Canvas,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    scale: f32,
    seed: u32,
    primary_ink: u32,
    secondary_ink: u32,
) {
    let inset_x = 1.0 * scale;
    let inset_y = 2.0 * scale;
    let x0 = x + inset_x;
    let y0 = y + inset_y;
    let x1 = x + w - inset_x;
    let y1 = y + h - inset_y;
    let j = |salt: u32, amp: f32| sketch_unit(seed, salt) * amp * scale;

    for (pass, color, stroke_w, spread) in [
        (0u32, primary_ink, 1.08 * scale, 0.55),
        (20u32, secondary_ink, 0.72 * scale, 0.85),
    ] {
        let mut d = Vec::with_capacity(44);
        // Top stroke
        d.extend_from_slice(&[
            0.0,
            x0 - 0.5 * scale + j(pass + 1, 0.6),
            y0 + j(pass + 2, spread),
            2.0,
            x0 + (x1 - x0) * 0.33,
            y0 + j(pass + 3, 0.75),
            x0 + (x1 - x0) * 0.68,
            y0 + j(pass + 4, 0.75),
            x1 + 0.6 * scale + j(pass + 5, 0.6),
            y0 + j(pass + 6, spread),
        ]);
        // Right stroke
        d.extend_from_slice(&[
            0.0,
            x1 + j(pass + 7, spread),
            y0 - 0.3 * scale + j(pass + 8, 0.5),
            2.0,
            x1 + j(pass + 9, 0.65),
            y0 + (y1 - y0) * 0.36,
            x1 + j(pass + 10, 0.65),
            y0 + (y1 - y0) * 0.70,
            x1 + j(pass + 11, spread),
            y1 + 0.5 * scale + j(pass + 12, 0.5),
        ]);
        // Bottom stroke
        d.extend_from_slice(&[
            0.0,
            x1 + 0.5 * scale + j(pass + 13, 0.6),
            y1 + j(pass + 14, spread),
            2.0,
            x0 + (x1 - x0) * 0.65,
            y1 + j(pass + 15, 0.75),
            x0 + (x1 - x0) * 0.30,
            y1 + j(pass + 16, 0.75),
            x0 - 0.6 * scale + j(pass + 17, 0.6),
            y1 + j(pass + 18, spread),
        ]);
        // Left stroke
        d.extend_from_slice(&[
            0.0,
            x0 + j(pass + 19, spread),
            y1 + 0.4 * scale + j(pass + 20, 0.5),
            2.0,
            x0 + j(pass + 21, 0.65),
            y0 + (y1 - y0) * 0.66,
            x0 + j(pass + 22, 0.65),
            y0 + (y1 - y0) * 0.32,
            x0 + j(pass + 23, spread),
            y0 - 0.4 * scale + j(pass + 24, 0.5),
        ]);
        c.path(&d, 0.0, 0.0, 1.0, color, Some(stroke_w));
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_header_text_button(
    c: &mut Canvas,
    kit: Option<&crate::ui::PaperKit>,
    rect: (f32, f32, f32, f32),
    scale: f32,
    seed: u32,
    caption: &str,
    enabled: bool,
    hovered: bool,
) {
    let active_hover = hovered && enabled;
    if active_hover {
        if let Some(kit) = kit {
            let w_dip = (rect.2 / scale).round().max(16.0) as u32;
            let h_dip = ((rect.3 - 2.0 * scale) / scale).round().max(16.0) as u32;
            kit.shape(
                c,
                &format!("shade.{w_dip}x{h_dip}"),
                rect.0,
                rect.1 + 1.0 * scale,
                scale,
            );
        } else {
            let fill = rounded(
                rect.0 + 1.0 * scale,
                rect.1 + 2.0 * scale,
                rect.2 - 2.0 * scale,
                rect.3 - 4.0 * scale,
                2.5 * scale,
            );
            c.path(&fill, 0.0, 0.0, 1.0, SHADE, None);
        }
    }
    let (primary, secondary) = if active_hover {
        (0x981e1e1e, 0x4c1e1e1e)
    } else if enabled {
        (0x4a1e1e1e, 0x241e1e1e)
    } else {
        (0x221e1e1e, 0x101e1e1e)
    };
    draw_sketch_button_box(c, rect.0, rect.1, rect.2, rect.3, scale, seed, primary, secondary);
    c.text_aligned(
        rect.0,
        rect.1,
        rect.2,
        rect.3,
        caption,
        BUTTON_FONT_DIP * scale,
        if enabled { INK } else { DISABLED_INK },
        false,
        1,
    );
}

fn draw_tinted_icon(c: &mut Canvas, name: &str, x: f32, y: f32, size: f32, rgb: u32, opacity: f32) {
    if opacity <= 0.0 {
        return;
    }
    let Some((width, paths)) = crate::bundled_assets::widget_icon(name) else {
        return;
    };
    let scale = size / width;
    for path in paths {
        c.kit_path(
            path.data,
            x,
            y,
            scale,
            alpha(rgb, opacity * path.opacity),
            path.stroke,
        );
    }
}

fn draw_fallback_check(c: &mut Canvas, x: f32, y: f32, size: f32, checked: bool) {
    let s = size / 16.0;
    let box_path = rounded(x + 1.5 * s, y + 1.5 * s, 13.0 * s, 13.0 * s, 2.5 * s);
    if checked {
        c.path(&box_path, 0.0, 0.0, 1.0, HIGHLIGHT, None);
    }
    c.path(&box_path, 0.0, 0.0, 1.0, INK, Some(1.4 * s));
    if checked {
        c.polyline(
            &[
                (x + 4.0 * s, y + 8.5 * s),
                (x + 7.0 * s, y + 11.5 * s),
                (x + 12.5 * s, y + 4.5 * s),
            ],
            INK,
            1.7 * s,
            true,
        );
    }
}

/// Pure-CPU 3-slice / 9-slice resample of an already rendered paper sheet used only while actively
/// dragging resize handles. Runs in < 0.4ms even at 4K DPI, then settles to an exact PaperKit sheet.
fn stretch_paper_9slice(src: &Canvas, dst_w: u32, dst_h: u32, scale: f32) -> Result<Canvas, String> {
    src.flush();
    let mut dst = Canvas::new(dst_w, dst_h)?;
    let (sw, sh) = (src.width as usize, src.height as usize);
    let (dw, dh) = (dst_w as usize, dst_h as usize);
    let top_cap = ((48.0 * scale).round() as usize).min(sh / 2).min(dh / 2);
    let bot_cap = ((36.0 * scale).round() as usize)
        .min(sh.saturating_sub(top_cap))
        .min(dh.saturating_sub(top_cap));
    let left_cap = ((28.0 * scale).round() as usize).min(sw / 2).min(dw / 2);
    let right_cap = ((28.0 * scale).round() as usize)
        .min(sw.saturating_sub(left_cap))
        .min(dw.saturating_sub(left_cap));

    let map_axis = |pos: usize, dst_len: usize, src_len: usize, head: usize, tail: usize| -> usize {
        if pos < head {
            pos
        } else if pos >= dst_len - tail {
            src_len - (dst_len - pos)
        } else {
            let dst_mid = (dst_len - head - tail).max(1);
            let src_mid = (src_len - head - tail).max(1);
            head + (pos - head) * src_mid / dst_mid
        }
    };

    if sw == dw {
        let stride = dw * 4;
        for dy in 0..dh {
            let sy = map_axis(dy, dh, sh, top_cap, bot_cap);
            let s_off = sy * stride;
            let d_off = dy * stride;
            dst.pixels[d_off..d_off + stride].copy_from_slice(&src.pixels[s_off..s_off + stride]);
        }
    } else {
        let mut x_map = Vec::with_capacity(dw);
        for dx in 0..dw {
            x_map.push(map_axis(dx, dw, sw, left_cap, right_cap));
        }
        let s_stride = sw * 4;
        let d_stride = dw * 4;
        for dy in 0..dh {
            let sy = map_axis(dy, dh, sh, top_cap, bot_cap);
            let s_row = &src.pixels[sy * s_stride..(sy + 1) * s_stride];
            let d_row = &mut dst.pixels[dy * d_stride..(dy + 1) * d_stride];
            if left_cap > 0 {
                d_row[..left_cap * 4].copy_from_slice(&s_row[..left_cap * 4]);
            }
            for dx in left_cap..(dw - right_cap) {
                let sx = x_map[dx] * 4;
                let dst_i = dx * 4;
                d_row[dst_i..dst_i + 4].copy_from_slice(&s_row[sx..sx + 4]);
            }
            if right_cap > 0 {
                let d_start = (dw - right_cap) * 4;
                let s_start = (sw - right_cap) * 4;
                d_row[d_start..].copy_from_slice(&s_row[s_start..]);
            }
        }
    }
    Ok(dst)
}

/// Fast O(log N)-per-row word wrapper supporting a hanging continuation width so indented
/// paragraphs and checklists align cleanly along an implicit vertical guide.
fn wrap_text_fast(
    canvas: &Canvas,
    measurer: &FontMeasurer,
    text: &str,
    first_width: f32,
    cont_width: f32,
) -> Vec<(usize, usize, f32)> {
    if text.is_empty() {
        return vec![(0, 0, 0.0)];
    }
    let first_width = first_width.max(24.0);
    let cont_width = cont_width.max(24.0);
    let full_w = measurer.measure(canvas, text);
    if full_w <= first_width {
        return vec![(0, text.len(), full_w)];
    }
    let mut bounds: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    bounds.push(text.len());
    let mut rows = Vec::new();
    let mut start_idx = 0usize;
    let total_chars = bounds.len() - 1;
    while start_idx < total_chars {
        let max_width = if rows.is_empty() {
            first_width
        } else {
            cont_width
        };
        let start_b = bounds[start_idx];
        let rest_w = measurer.measure(canvas, &text[start_b..]);
        if rest_w <= max_width {
            rows.push((start_b, text.len(), rest_w));
            break;
        }
        let mut lo = start_idx + 1;
        let mut hi = total_chars;
        let mut best_idx = start_idx + 1;
        let mut best_w = measurer.measure(canvas, &text[start_b..bounds[best_idx]]);
        while lo <= hi {
            let mid = lo + (hi - lo) / 2;
            let w = measurer.measure(canvas, &text[start_b..bounds[mid]]);
            if w <= max_width {
                best_idx = mid;
                best_w = w;
                lo = mid + 1;
            } else {
                if mid == start_idx + 1 {
                    best_idx = mid;
                    best_w = w;
                    break;
                }
                hi = mid - 1;
            }
        }
        // Prefer breaking after the last whitespace inside the fitted slice for clean Latin words.
        let mut break_idx = best_idx;
        if best_idx < total_chars {
            let slice = &text[start_b..bounds[best_idx]];
            if let Some((sp_rel, sp_ch)) = slice
                .char_indices()
                .rev()
                .find(|(_, ch)| ch.is_whitespace())
            {
                let abs_after_space = start_b + sp_rel + sp_ch.len_utf8();
                // Do not break immediately after leading paragraph indentation on row 0.
                let only_leading_ws =
                    rows.is_empty() && text[start_b..abs_after_space].trim().is_empty();
                if !only_leading_ws && abs_after_space > start_b && abs_after_space < bounds[best_idx]
                {
                    if let Ok(idx) = bounds.binary_search(&abs_after_space) {
                        break_idx = idx;
                        best_w = measurer.measure(canvas, &text[start_b..bounds[break_idx]]);
                    }
                }
            }
        }
        rows.push((start_b, bounds[break_idx], best_w));
        start_idx = break_idx;
    }
    if rows.is_empty() {
        rows.push((0, 0, 0.0));
    }
    rows
}

/// Finds the byte offset within `text` closest to horizontal position `target_x`.
fn hit_test_byte_in_row(
    canvas: &Canvas,
    measurer: &FontMeasurer,
    text: &str,
    target_x: f32,
) -> usize {
    if text.is_empty() || target_x <= 0.0 {
        return 0;
    }
    let mut bounds: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    bounds.push(text.len());
    let total_w = measurer.measure(canvas, text);
    if target_x >= total_w {
        return text.len();
    }
    let mut lo = 0usize;
    let mut hi = bounds.len() - 1;
    while lo + 1 < hi {
        let mid = lo + (hi - lo) / 2;
        let w = measurer.measure(canvas, &text[..bounds[mid]]);
        if w <= target_x {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let left_w = measurer.measure(canvas, &text[..bounds[lo]]);
    let right_w = measurer.measure(canvas, &text[..bounds[hi]]);
    if (target_x - left_w) <= (right_w - target_x) {
        bounds[lo]
    } else {
        bounds[hi]
    }
}

fn build_layout(
    canvas: &Canvas,
    measurer: &FontMeasurer,
    editor: &NoteEditorState,
    paper_w: f32,
    font_size_dip: f32,
    scale: f32,
    english: bool,
) -> NoteLayoutCache {
    let (font_px, line_h, check_size) = check_metrics(font_size_dip, scale);
    let pad_x = PAD_X_DIP * scale;
    let todo_x = todo_text_x(check_size, scale);
    let para_gap = PARA_GAP_DIP * scale;
    let blank_h = (line_h * BLANK_RATIO).max(14.0 * scale);
    let plain_w = (paper_w - pad_x * 2.0).max(24.0);
    let todo_w = (paper_w - todo_x - pad_x).max(24.0);

    let empty_hint = !editor.active && editor.is_empty();
    let mut rows = Vec::new();
    let mut cursor_y = 0.0f32;

    if empty_hint {
        let hint = if english {
            "Click here to type directly, or press + Task above…"
        } else {
            "点击这里直接在画布上输入，或点上方「+ 待办」…"
        };
        for (idx, (s, e, w)) in wrap_text_fast(canvas, measurer, hint, plain_w, plain_w)
            .into_iter()
            .enumerate()
        {
            rows.push(VisualRow {
                line_index: 0,
                todo: None,
                is_first_row: idx == 0,
                text: hint[s..e].to_owned(),
                byte_start: 0,
                byte_end: 0,
                ime_start_in_row: None,
                ime_len_in_row: 0,
                x_left: pad_x,
                y_doc: cursor_y,
                width: w,
                height: line_h,
            });
            cursor_y += line_h;
        }
    } else {
        for (line_index, line) in editor.lines.iter().enumerate() {
            let todo = match line.kind {
                LineKind::Plain => None,
                LineKind::Todo { checked } => Some(checked),
            };
            let has_ime = editor.active
                && !editor.ime_preedit.is_empty()
                && editor.caret.line == line_index;
            let (display_buf, ime_byte_start, ime_byte_len) = if has_ime {
                let mut combined =
                    String::with_capacity(line.text.len() + editor.ime_preedit.len());
                let split = editor.caret.byte.min(line.text.len());
                combined.push_str(&line.text[..split]);
                combined.push_str(&editor.ime_preedit);
                combined.push_str(&line.text[split..]);
                (combined, split, editor.ime_preedit.len())
            } else {
                (line.text.clone(), 0, 0)
            };

            if todo.is_none() && display_buf.is_empty() && !editor.active {
                rows.push(VisualRow {
                    line_index,
                    todo: None,
                    is_first_row: true,
                    text: String::new(),
                    byte_start: 0,
                    byte_end: 0,
                    ime_start_in_row: None,
                    ime_len_in_row: 0,
                    x_left: pad_x,
                    y_doc: cursor_y,
                    width: 0.0,
                    height: blank_h,
                });
                cursor_y += blank_h;
                continue;
            }

            let base_x = if todo.is_some() { todo_x } else { pad_x };
            let first_w = if todo.is_some() { todo_w } else { plain_w };
            // Implicit hanging alignment for indented plain paragraphs (e.g. Tab-indented sub-lines).
            let cont_indent = if todo.is_none() {
                let ws_bytes = display_buf
                    .bytes()
                    .take_while(|&b| b == b' ' || b == b'\t')
                    .count();
                if ws_bytes > 0 && ws_bytes < display_buf.len() {
                    measurer
                        .measure(canvas, &display_buf[..ws_bytes])
                        .min(first_w * 0.35)
                } else {
                    0.0
                }
            } else {
                0.0
            };
            let cont_w = (first_w - cont_indent).max(24.0);
            let wrapped = wrap_text_fast(canvas, measurer, &display_buf, first_w, cont_w);
            for (r_idx, (s, e, w)) in wrapped.into_iter().enumerate() {
                let map_to_logical = |b: usize| -> usize {
                    if !has_ime {
                        b
                    } else if b <= ime_byte_start {
                        b
                    } else if b <= ime_byte_start + ime_byte_len {
                        ime_byte_start
                    } else {
                        b - ime_byte_len
                    }
                };
                let (ime_start_in_row, ime_len_in_row) = if has_ime {
                    let ov_s = s.max(ime_byte_start);
                    let ov_e = e.min(ime_byte_start + ime_byte_len);
                    if ov_e > ov_s {
                        (Some(ov_s - s), ov_e - ov_s)
                    } else {
                        (None, 0)
                    }
                } else {
                    (None, 0)
                };
                let x_left = if r_idx == 0 {
                    base_x
                } else {
                    base_x + cont_indent
                };
                rows.push(VisualRow {
                    line_index,
                    todo,
                    is_first_row: r_idx == 0,
                    text: display_buf[s..e].to_owned(),
                    byte_start: map_to_logical(s),
                    byte_end: map_to_logical(e),
                    ime_start_in_row,
                    ime_len_in_row,
                    x_left,
                    y_doc: cursor_y,
                    width: w,
                    height: line_h,
                });
                cursor_y += line_h;
            }
            cursor_y += para_gap;
        }
        if cursor_y > para_gap {
            cursor_y -= para_gap;
        }
    }

    NoteLayoutCache {
        key: (
            editor.revision,
            paper_w.to_bits(),
            font_px.to_bits(),
            scale.to_bits(),
            editor.active,
            editor.ime_preedit.clone(),
            editor.ime_cursor,
        ),
        rows,
        content_height: cursor_y,
    }
}

struct RenderedNote {
    canvas: Canvas,
    max_scroll: f32,
    scroll: f32,
    todo_hits: Vec<TodoHit>,
    caret_pixel: Option<(f32, f32, f32)>,
}

impl Widgets {
    pub(super) fn note_scale(&self) -> f32 {
        let dpi = self
            .note_dpi_override
            .unwrap_or_else(|| crate::platform::dpi_at((self.note.x, self.note.y)));
        scale_for_dpi(dpi)
    }

    pub(super) fn note_font_size(&self) -> f32 {
        font_size_from_settings(&self.settings)
    }

    fn note_paper_base(
        &mut self,
        width: u32,
        height: u32,
        scale: f32,
        resizing: bool,
    ) -> Result<Canvas, String> {
        let scale_bits = scale.to_bits();
        if let Some(cached) = &self.note_paper {
            if cached.width == width && cached.height == height && cached.scale_bits == scale_bits {
                let mut copy = Canvas::new(width, height)?;
                cached.canvas.flush();
                copy.pixels.copy_from_slice(&cached.canvas.pixels);
                return Ok(copy);
            }
            if resizing && cached.scale_bits == scale_bits {
                return stretch_paper_9slice(&cached.canvas, width, height, scale);
            }
        }
        let (paper_w_px, paper_h_px) = paper_size_px(width, height, scale);
        let paper_w_dip = paper_w_px / scale;
        let paper_h_dip = paper_h_px / scale;
        let sheet = if let Some(kit) = &self.paper_kit {
            let rendered = kit.sheet("bg", paper_w_dip, paper_h_dip, scale)?;
            rendered.flush();
            if rendered.width == width && rendered.height == height {
                rendered
            } else {
                let mut exact = Canvas::new(width, height)?;
                exact.draw_image(
                    &rendered,
                    (0.0, 0.0, rendered.width as f32, rendered.height as f32),
                    None,
                    1.0,
                    7,
                    false,
                );
                exact.flush();
                exact
            }
        } else {
            let mut fallback = Canvas::new(width, height)?;
            let paper = rounded(
                1.0 * scale,
                1.0 * scale,
                paper_w_px - 2.0 * scale,
                paper_h_px - 2.0 * scale,
                4.0 * scale,
            );
            fallback.path(&paper, 4.0 * scale, 5.0 * scale, 1.0, 0x24000000, None);
            fallback.path(&paper, 0.0, 0.0, 1.0, PAPER_FALLBACK, None);
            fallback.path(&paper, 0.0, 0.0, 1.0, INK, Some(1.6 * scale));
            fallback.flush();
            fallback
        };
        let mut copy = Canvas::new(width, height)?;
        copy.pixels.copy_from_slice(&sheet.pixels);
        self.note_paper = Some(NotePaperCache {
            width,
            height,
            scale_bits,
            canvas: sheet,
        });
        Ok(copy)
    }

    fn ensure_note_layout(
        &mut self,
        canvas: &Canvas,
        measurer: &FontMeasurer,
        paper_w: f32,
        font_size_dip: f32,
        scale: f32,
    ) {
        let font_px = font_size_dip * scale;
        let want_key = (
            self.note_editor.revision,
            paper_w.to_bits(),
            font_px.to_bits(),
            scale.to_bits(),
            self.note_editor.active,
            self.note_editor.ime_preedit.clone(),
            self.note_editor.ime_cursor,
        );
        if self
            .note_layout
            .as_ref()
            .is_some_and(|cached| cached.key == want_key)
        {
            return;
        }
        self.note_layout = Some(build_layout(
            canvas,
            measurer,
            &self.note_editor,
            paper_w,
            font_size_dip,
            scale,
            self.note_english,
        ));
    }

    fn caret_row_and_x(
        canvas: &Canvas,
        measurer: &FontMeasurer,
        rows: &[VisualRow],
        editor: &NoteEditorState,
    ) -> Option<(usize, f32)> {
        if rows.is_empty() {
            return None;
        }
        let target = editor.caret;
        let has_ime = !editor.ime_preedit.is_empty();
        let mut matched: Option<usize> = None;
        for (idx, row) in rows.iter().enumerate() {
            if row.line_index != target.line {
                continue;
            }
            if has_ime && row.ime_start_in_row.is_some() {
                matched = Some(idx);
                break;
            }
            if target.byte >= row.byte_start && target.byte <= row.byte_end {
                matched = Some(idx);
                if target.byte < row.byte_end {
                    break;
                }
            }
        }
        let row_idx = matched.or_else(|| rows.iter().rposition(|r| r.line_index == target.line))?;
        let row = &rows[row_idx];
        let x = if has_ime {
            if let Some(ime_s) = row.ime_start_in_row {
                let mut ime_byte = 0usize;
                for (c_idx, (b_idx, ch)) in editor.ime_preedit.char_indices().enumerate() {
                    if c_idx == editor.ime_cursor {
                        ime_byte = b_idx;
                        break;
                    }
                    ime_byte = b_idx + ch.len_utf8();
                }
                let local_byte = (ime_s + ime_byte.min(row.ime_len_in_row)).min(row.text.len());
                row.x_left + measurer.measure(canvas, &row.text[..local_byte])
            } else {
                row.x_left + row.width
            }
        } else {
            let rel = target
                .byte
                .saturating_sub(row.byte_start)
                .min(row.text.len());
            let mut safe = rel;
            while safe > 0 && !row.text.is_char_boundary(safe) {
                safe -= 1;
            }
            row.x_left + measurer.measure(canvas, &row.text[..safe])
        };
        Some((row_idx, x))
    }

    pub(super) fn note_cursor_from_point(&mut self, px: f32, py: f32) -> Cursor {
        if self.note_editor.is_empty() {
            return Cursor::default();
        }
        let scale = self.note_scale();
        let width = self.note.size;
        let height = effective_height(&self.note, scale);
        let (paper_w, _) = paper_size_px(width, height, scale);
        let font_size_dip = self.note_font_size();
        let font_px = font_size_dip * scale;
        let measurer = FontMeasurer::new(font_px, false);
        let Ok(probe) = Canvas::new(16, 16) else {
            return self.note_editor.caret;
        };
        self.ensure_note_layout(&probe, &measurer, paper_w, font_size_dip, scale);
        let Some(layout) = &self.note_layout else {
            return self.note_editor.caret;
        };
        if layout.rows.is_empty() {
            return Cursor::default();
        }
        let doc_y = py - BODY_TOP_DIP * scale + self.note_scroll;
        // Clicking in the empty canvas below the last row places the caret cleanly at document end.
        if let Some(last_row) = layout.rows.last() {
            if doc_y >= last_row.y_doc + last_row.height {
                let last_line = self.note_editor.lines.len().saturating_sub(1);
                return Cursor {
                    line: last_line,
                    byte: self.note_editor.lines[last_line].text.len(),
                };
            }
        }
        let row_idx = if doc_y <= layout.rows[0].y_doc {
            0
        } else {
            layout
                .rows
                .iter()
                .position(|r| doc_y < r.y_doc + r.height)
                .unwrap_or(layout.rows.len() - 1)
        };
        let row = &layout.rows[row_idx];
        let rel_byte = hit_test_byte_in_row(&probe, &measurer, &row.text, px - row.x_left);
        let logical_byte = (row.byte_start + rel_byte)
            .min(self.note_editor.lines[row.line_index].text.len());
        Cursor {
            line: row.line_index,
            byte: logical_byte,
        }
    }

    pub(super) fn note_move_vertical(&mut self, delta_rows: isize, extend: bool) {
        let scale = self.note_scale();
        let width = self.note.size;
        let height = effective_height(&self.note, scale);
        let (paper_w, _) = paper_size_px(width, height, scale);
        let font_size_dip = self.note_font_size();
        let font_px = font_size_dip * scale;
        let measurer = FontMeasurer::new(font_px, false);
        let Ok(probe) = Canvas::new(16, 16) else {
            return;
        };
        self.ensure_note_layout(&probe, &measurer, paper_w, font_size_dip, scale);
        let Some(layout) = &self.note_layout else {
            return;
        };
        let Some((cur_row, cur_x)) =
            Self::caret_row_and_x(&probe, &measurer, &layout.rows, &self.note_editor)
        else {
            return;
        };
        let pref_x = self.note_editor.preferred_x.unwrap_or(cur_x);
        let next_row_idx = (cur_row as isize + delta_rows)
            .clamp(0, layout.rows.len().saturating_sub(1) as isize)
            as usize;
        let target_row = &layout.rows[next_row_idx];
        let rel_byte = hit_test_byte_in_row(
            &probe,
            &measurer,
            &target_row.text,
            pref_x - target_row.x_left,
        );
        let line_len = self.note_editor.lines[target_row.line_index].text.len();
        let next_cursor = Cursor {
            line: target_row.line_index,
            byte: (target_row.byte_start + rel_byte).min(line_len),
        };
        self.note_editor.caret = next_cursor;
        if !extend {
            self.note_editor.anchor = next_cursor;
        }
        self.note_editor.preferred_x = Some(pref_x);
        self.note_editor.blink_epoch = self.now;
        self.note_editor.scroll_to_caret = true;
    }

    /// Paints the note at `width × height` (physical pixels) scaled by `scale` (`dpi / 96.0`).
    fn draw_note(
        &mut self,
        width: u32,
        height: u32,
        scale: f32,
        scroll: f32,
        reveal_active: bool,
        hover: NoteHoverZone,
        resizing: bool,
    ) -> Result<RenderedNote, String> {
        let mut c = self.note_paper_base(width, height, scale, resizing)?;
        let (paper_w, paper_h) = paper_size_px(width, height, scale);
        let label = |zh, en| if self.note_english { en } else { zh };
        let font_size_dip = self.note_font_size();
        let pad_x = PAD_X_DIP * scale;

        // Header title (16 DIP), vertically centered on y = 24 DIP with all header controls.
        c.text_aligned(
            pad_x,
            10.0 * scale,
            48.0 * scale,
            28.0 * scale,
            label("便签", "Note"),
            TITLE_FONT_DIP * scale,
            INK,
            true,
            0,
        );

        // Unified hand-drawn header text buttons: "+ 待办", "A−", "A+".
        let add = add_todo_rect(scale);
        let [down, up] = font_rects(paper_w, scale, reveal_active);
        for (seed, rect, zone, caption, enabled) in [
            (
                1u32,
                add,
                NoteHoverZone::AddTodo,
                label("+ 待办", "+ Task"),
                true,
            ),
            (
                2u32,
                down,
                NoteHoverZone::FontDown,
                "A\u{2212}",
                font_size_dip > MIN_FONT_SIZE + 0.1,
            ),
            (
                3u32,
                up,
                NoteHoverZone::FontUp,
                "A+",
                font_size_dip < MAX_FONT_SIZE - 0.1,
            ),
        ] {
            draw_header_text_button(
                &mut c,
                self.paper_kit.as_ref(),
                rect,
                scale,
                seed,
                caption,
                enabled,
                hover == zone,
            );
        }

        for (pin, zone, reveal_only) in [
            (pin_rect(paper_w, scale), NoteHoverZone::Pin, reveal_active),
            (desktop_pin_rect(paper_w, scale), NoteHoverZone::DesktopPin, false),
        ] {
            if zone == NoteHoverZone::DesktopPin && !reveal_active {
                continue;
            }
            let (icon, selected) = self.note.pin_icon(reveal_only);
            let hovered = hover == zone;
            if selected {
                c.ellipse(
                    pin.0 + 1.5 * scale,
                    pin.1 + 1.5 * scale,
                    pin.2 - 3.0 * scale,
                    pin.3 - 3.0 * scale,
                    HIGHLIGHT,
                    None,
                );
            } else if hovered {
                if let Some(kit) = &self.paper_kit {
                    kit.shape(
                        &mut c,
                        "shade.24x24",
                        pin.0 + 2.0 * scale,
                        pin.1 + 2.0 * scale,
                        scale,
                    );
                } else {
                    c.ellipse(pin.0, pin.1, pin.2, pin.3, SHADE, None);
                }
            }
            if selected || hovered {
                if let Some(kit) = &self.paper_kit {
                    kit.shape(
                        &mut c,
                        "ringHub",
                        pin.0 + 1.0 * scale,
                        pin.1 + 1.0 * scale,
                        (26.0 / 26.0) * scale,
                    );
                }
            }
            draw_tinted_icon(
                &mut c,
                icon,
                pin.0 + 5.0 * scale,
                pin.1 + 5.0 * scale,
                18.0 * scale,
                INK & 0x00ff_ffff,
                if selected || hovered { 1.0 } else { 0.72 },
            );
        }

        // Hand-drawn header divider.
        let header_bottom = HEADER_BOTTOM_DIP * scale;
        let rule_w_dip = ((paper_w / scale) - 28.0).max(32.0);
        if let Some(kit) = &self.paper_kit {
            kit.shape(
                &mut c,
                &format!("rule.{}", rule_w_dip.round() as u32),
                14.0 * scale,
                header_bottom,
                scale,
            );
        } else {
            c.line(
                14.0 * scale,
                header_bottom,
                paper_w - 14.0 * scale,
                header_bottom,
                0x441e1e1e,
                1.0 * scale,
            );
        }

        // Body layout (reusable FontMeasurer + cached wrap layout).
        let (font_px, line_h, check_size) = check_metrics(font_size_dip, scale);
        let measurer = FontMeasurer::new(font_px, false);
        self.ensure_note_layout(&c, &measurer, paper_w, font_size_dip, scale);
        let layout = self.note_layout.as_ref().unwrap().clone();

        let viewport_top = BODY_TOP_DIP * scale;
        let viewport_bottom = (paper_h - BODY_BOTTOM_PAD_DIP * scale).max(viewport_top + line_h);
        let viewport_h = viewport_bottom - viewport_top;
        let max_scroll = (layout.content_height - viewport_h).max(0.0);
        let mut scroll = scroll.clamp(0.0, max_scroll);

        // Auto-scroll to keep active caret inside the viewport.
        let caret_pos = if self.note_editor.active {
            Self::caret_row_and_x(&c, &measurer, &layout.rows, &self.note_editor)
        } else {
            None
        };
        if self.note_editor.scroll_to_caret {
            if let Some((row_idx, _)) = caret_pos {
                let row = &layout.rows[row_idx];
                if row.y_doc < scroll {
                    scroll = row.y_doc;
                } else if row.y_doc + row.height > scroll + viewport_h {
                    scroll = (row.y_doc + row.height - viewport_h).max(0.0);
                }
                scroll = scroll.clamp(0.0, max_scroll);
            }
            self.note_editor.scroll_to_caret = false;
        }

        let empty_hint = !self.note_editor.active && self.note_editor.is_empty();
        let selection = self
            .note_editor
            .active
            .then(|| {
                self.note_editor
                    .has_selection()
                    .then(|| self.note_editor.ordered_selection())
            })
            .flatten();
        let mut todo_hits = Vec::new();
        let mut caret_pixel = None;

        c.clip_rect(
            10.0 * scale,
            viewport_top,
            (paper_w - 20.0 * scale).max(1.0),
            viewport_h,
        );

        for (row_idx, row) in layout.rows.iter().enumerate() {
            let draw_y = viewport_top + row.y_doc - scroll;
            if draw_y + row.height < viewport_top - 4.0 * scale
                || draw_y > viewport_bottom + 4.0 * scale
            {
                continue;
            }

            // Selection highlight behind text.
            if let Some((sel_s, sel_e)) = selection {
                if row.line_index >= sel_s.line && row.line_index <= sel_e.line {
                    let r_start = if row.line_index == sel_s.line {
                        sel_s.byte.clamp(row.byte_start, row.byte_end)
                    } else {
                        row.byte_start
                    };
                    let r_end = if row.line_index == sel_e.line {
                        sel_e.byte.clamp(row.byte_start, row.byte_end)
                    } else {
                        row.byte_end
                    };
                    if r_end > r_start || (row.line_index < sel_e.line && row.byte_end == r_end) {
                        let s_rel = r_start.saturating_sub(row.byte_start).min(row.text.len());
                        let e_rel = r_end.saturating_sub(row.byte_start).min(row.text.len());
                        let x0 = row.x_left + measurer.measure(&c, &row.text[..s_rel]);
                        let mut x1 = row.x_left + measurer.measure(&c, &row.text[..e_rel]);
                        if x1 <= x0 && row.line_index < sel_e.line {
                            x1 = x0 + 6.0 * scale;
                        }
                        if x1 > x0 {
                            c.fill_rect(
                                x0,
                                draw_y + 1.5 * scale,
                                x1 - x0,
                                row.height - 3.0 * scale,
                                SELECTION_BG,
                            );
                        }
                    }
                }
            }

            // Hand-drawn checkbox on first visual row of a todo item.
            if let Some(checked) = row.todo {
                if row.is_first_row {
                    let hit_top = draw_y.max(viewport_top);
                    let hit_bottom = (draw_y + row.height).min(viewport_bottom);
                    if hit_bottom > hit_top {
                        todo_hits.push(TodoHit {
                            line_index: row.line_index,
                            x: pad_x - 4.0 * scale,
                            y: hit_top,
                            w: check_size + 10.0 * scale,
                            h: hit_bottom - hit_top,
                        });
                    }
                    let check_y = draw_y + (row.height - check_size) * 0.5;
                    if hover == NoteHoverZone::Todo(row.line_index) {
                        c.ellipse(
                            pad_x - 3.0 * scale,
                            check_y - 3.0 * scale,
                            check_size + 6.0 * scale,
                            check_size + 6.0 * scale,
                            SHADE,
                            None,
                        );
                    }
                    if let Some(kit) = &self.paper_kit {
                        kit.shape(
                            &mut c,
                            if checked { "check.on" } else { "check.off" },
                            pad_x,
                            check_y,
                            check_size / 16.0,
                        );
                    } else {
                        draw_fallback_check(&mut c, pad_x, check_y, check_size, checked);
                    }
                }
            }

            // Text glyphs (using identical typographic FontMeasurer so caret & strikethrough align).
            if !row.text.is_empty() {
                let ink = if empty_hint || row.todo == Some(true) {
                    MUTED
                } else {
                    INK
                };
                measurer.draw(
                    &mut c,
                    row.x_left,
                    draw_y,
                    (paper_w - row.x_left - pad_x + 12.0 * scale).max(20.0),
                    row.height,
                    &row.text,
                    ink,
                );
                // Underline live IME preedit segment.
                if let Some(ime_s) = row.ime_start_in_row {
                    let ime_e = (ime_s + row.ime_len_in_row).min(row.text.len());
                    if ime_e > ime_s {
                        let ux0 = row.x_left + measurer.measure(&c, &row.text[..ime_s]);
                        let ux1 = row.x_left + measurer.measure(&c, &row.text[..ime_e]);
                        let uy = draw_y + row.height - 2.0 * scale;
                        c.line(ux0, uy, ux1, uy, 0xcc1e1e1e, 1.4 * scale);
                    }
                }
                // Strikethrough across completed checklist items.
                if row.todo == Some(true) && row.width > 1.0 {
                    let strike_y = draw_y + row.height * 0.50;
                    let strike_w = row.width.min((paper_w - row.x_left - pad_x).max(0.0));
                    c.line(
                        row.x_left,
                        strike_y,
                        row.x_left + strike_w,
                        strike_y,
                        MUTED,
                        1.35 * scale,
                    );
                }
            }

            // Caret directly on the paper canvas.
            if let Some((c_row_idx, caret_x)) = caret_pos {
                if c_row_idx == row_idx {
                    let clamped_x = caret_x.clamp(row.x_left, paper_w - pad_x);
                    caret_pixel = Some((clamped_x, draw_y, row.height));
                    if self.note_editor.caret_visible(self.now) {
                        c.fill_rect(
                            clamped_x,
                            draw_y + 2.5 * scale,
                            (1.8 * scale).max(1.5),
                            (row.height - 5.0 * scale).max(10.0),
                            INK,
                        );
                    }
                }
            }
        }
        c.reset_clip();

        // Subtle hand-drawn corner resize grip placed cleanly inside the corner.
        c.line(
            paper_w - 19.0 * scale,
            paper_h - 12.0 * scale,
            paper_w - 12.0 * scale,
            paper_h - 19.0 * scale,
            0x661e1e1e,
            1.1 * scale,
        );
        c.line(
            paper_w - 15.0 * scale,
            paper_h - 12.0 * scale,
            paper_w - 12.0 * scale,
            paper_h - 15.0 * scale,
            0x661e1e1e,
            1.1 * scale,
        );

        Ok(RenderedNote {
            canvas: c,
            max_scroll,
            scroll,
            todo_hits,
            caret_pixel,
        })
    }

    pub(super) fn note_frame(&mut self) -> Result<WidgetFrame, String> {
        let topmost = self.note.display_mode == 2;
        let reveal_only = self.note.display_mode == 3;
        let scale = self.note_scale();
        let width = self.note.size.max(min_width(scale));
        let height = effective_height(&self.note, scale);
        let caret_on = self.note_editor.caret_visible(self.now);
        if self.note_editor.active && self.note_caret_drawn != caret_on {
            self.note_frame = None;
        }
        if let Some(cached) = &mut self.note_frame {
            if cached.width == width
                && cached.height == height
                && cached.topmost == topmost
                && cached.reveal_only == reveal_only
            {
                cached.x = self.note.x;
                cached.y = self.note.y;
                return Ok(cached.clone());
            }
        }
        let hover = hover_zone(
            width,
            height,
            scale,
            &self.note_todo_hits,
            self.note_hover,
            self.reveal_active,
        );
        let rendered = self.draw_note(
            width,
            height,
            scale,
            self.note_scroll,
            self.reveal_active,
            hover,
            self.note_resizing,
        )?;
        self.note_max_scroll = rendered.max_scroll;
        self.note_scroll = rendered.scroll;
        self.note_todo_hits = rendered.todo_hits;
        self.note_editor.caret_pixel = rendered.caret_pixel;
        self.note_caret_drawn = caret_on;
        let frame = WidgetFrame {
            width: rendered.canvas.width,
            height: rendered.canvas.height,
            pixels: Arc::new(rendered.canvas.into_pixels()),
            x: self.note.x,
            y: self.note.y,
            topmost,
            reveal_only,
            kind: WidgetKind::Note,
        };
        self.note_frame = Some(frame.clone());
        Ok(frame)
    }

    pub(super) fn note_preview(&mut self) -> Result<Canvas, String> {
        let scale = 1.0;
        let base_w = self.note.size.clamp(264, 360);
        let base_h = effective_height(&self.note, scale).clamp(180, 420);
        let rendered = self.draw_note(base_w, base_h, 1.0, 0.0, false, NoteHoverZone::None, false)?;
        let mut preview = Canvas::new(168, 168)?;
        let fit = (160.0 / rendered.canvas.width as f32).min(160.0 / rendered.canvas.height as f32);
        let dw = rendered.canvas.width as f32 * fit;
        let dh = rendered.canvas.height as f32 * fit;
        preview.draw_image(
            &rendered.canvas,
            ((168.0 - dw) * 0.5, (168.0 - dh) * 0.5, dw, dh),
            None,
            1.0,
            7,
            true,
        );
        preview.flush();
        Ok(preview)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn note_edits_survive_move_resize_reveal_pin_and_reload() {
        let dir = std::env::temp_dir().join(format!("interesting-note-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut settings = crate::settings::Settings::load(dir.clone()).unwrap();
        let kind = WidgetKind::Note;
        let mut widgets = Widgets::new(&dir, &settings.data);
        widgets.set_note_dpi_override(Some(96));
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        if assets.join("paper/kit.json").is_file() {
            widgets.set_assets_directory(&assets);
        }
        let media = MediaSnapshot::default();
        let audio = AudioSnapshot::default();
        let render = |w: &mut Widgets| {
            w.tick(&media, &audio, 0.1)
                .into_iter()
                .find(|f| f.kind == kind)
        };
        assert!(render(&mut widgets).is_none());
        settings.data["desktopNote"]["enabled"] = json!(true);
        widgets.update_settings(&settings.data);
        let blank = render(&mut widgets).unwrap();
        let text = "带上相机\n- [ ] 检查电池\n- [x] 整理镜头\n\nMeet at the bookshop";
        settings.data["desktopNote"]["text"] = json!(text);
        widgets.update_settings(&settings.data);
        let written = render(&mut widgets).unwrap();
        assert_ne!(blank.pixels, written.pixels);
        let (key, value) = widgets.set_note_placement(40, 80, written.width, written.height);
        settings.data[key] = value;
        let moved = render(&mut widgets).unwrap();
        assert!(Arc::ptr_eq(&written.pixels, &moved.pixels));
        assert_eq!((moved.x, moved.y), (40, 80));

        // Free width & height elongation.
        let (key, value) = widgets.set_note_placement(40, 80, 340, 480);
        settings.data[key] = value;
        let elongated = render(&mut widgets).unwrap();
        assert_eq!((elongated.width, elongated.height), (340, 480));

        let save_preview = |frame: &WidgetFrame, name: &str| {
            if let Some(out) = std::env::var_os("INTERESTING_MOUSE_RUST_NOTE_PREVIEW_DIR") {
                let dir = PathBuf::from(out);
                let _ = std::fs::create_dir_all(&dir);
                let mut canvas = Canvas::new(frame.width, frame.height).unwrap();
                canvas.pixels.copy_from_slice(&frame.pixels);
                canvas.save_png(&dir.join(format!("{name}.png"))).unwrap();
            }
        };
        save_preview(&written, "note-default");
        save_preview(&elongated, "note-elongated-desktop");

        // Header buttons: + 待办, A-, A+, bottom edge resize, right edge resize, checkbox toggle.
        let (paper_w, paper_h) = paper_size_px(340, 480, 1.0);
        let add = add_todo_rect(1.0);
        assert_eq!(
            widgets.hit_test(kind, add.0 + 8.0, add.1 + 8.0),
            WidgetAction::AddNoteTodo
        );
        let [down, up] = font_rects(paper_w, 1.0, false);
        assert_eq!(
            widgets.hit_test(kind, down.0 + 8.0, down.1 + 8.0),
            WidgetAction::NoteFontDelta(-FONT_SIZE_STEP as i32)
        );
        assert_eq!(
            widgets.hit_test(kind, up.0 + 8.0, up.1 + 8.0),
            WidgetAction::NoteFontDelta(FONT_SIZE_STEP as i32)
        );
        assert_eq!(
            widgets.hit_test(kind, paper_w * 0.5, paper_h - 4.0),
            WidgetAction::ResizeHeight
        );
        assert_eq!(
            widgets.hit_test(kind, paper_w - 4.0, paper_h * 0.5),
            WidgetAction::ResizeWidth
        );
        let todo_hit = widgets.note_todo_hits[0];
        assert_eq!(todo_hit.line_index, 1);
        assert_eq!(
            widgets.hit_test(kind, todo_hit.x + 8.0, todo_hit.y + 8.0),
            WidgetAction::ToggleNoteItem(1)
        );

        // Native click-activation zones match hit_test strictly.
        let zones = widgets.note_activatable_zones();
        assert!(zones.should_activate((add.0 + 10.0) as i32, (add.1 + 10.0) as i32));
        assert!(!zones.should_activate(24, 20)); // header drag
        assert!(!zones.should_activate((down.0 + 10.0) as i32, (down.1 + 10.0) as i32)); // A-
        assert!(!zones.should_activate((todo_hit.x + 6.0) as i32, (todo_hit.y + 6.0) as i32)); // checkbox
        assert!(zones.should_activate(120, 120)); // body text
        assert!(!zones.should_activate((paper_w - 4.0) as i32, (paper_h - 4.0) as i32)); // corner resize

        let (tkey, tval) = widgets.toggle_note_todo(1).unwrap();
        assert_eq!(tkey, "/desktopNote/text");
        assert!(tval.as_str().unwrap().contains("- [x] 检查电池"));
        let (tkey, tval) = widgets.toggle_note_todo(1).unwrap();
        assert_eq!(tkey, "/desktopNote/text");
        assert!(tval.as_str().unwrap().contains("- [ ] 检查电池"));

        // Font size defaults to 18 DIP and scales across 12..=44 DIP.
        assert_eq!(widgets.note_font_size(), 18.0);
        let (fkey, fval) = widgets.adjust_note_font_size(2.0).unwrap();
        assert_eq!(fkey, "/desktopNote/fontSize");
        assert_eq!(fval, json!(20));
        settings.data["desktopNote"]["fontSize"] = fval;
        let larger_font = render(&mut widgets).unwrap();
        assert_ne!(larger_font.pixels, elongated.pixels);
        let (_, max_fval) = widgets.adjust_note_font_size(100.0).unwrap();
        assert_eq!(max_fval, json!(44));
        let (_, min_fval) = widgets.adjust_note_font_size(-100.0).unwrap();
        assert_eq!(min_fval, json!(12));
        let (_, reset_fval) = widgets.reset_note_font_size().unwrap();
        assert_eq!(reset_fval, json!(18));
        settings.data["desktopNote"]["fontSize"] = reset_fval;

        // The same header hit area toggles desktop pinning outside Reveal.
        let pin = pin_rect(paper_w, 1.0);
        widgets.set_hover(kind, Some((pin.0 + 10.0, pin.1 + 10.0)));
        assert_eq!(
            widgets.hit_test(kind, pin.0 + 10.0, pin.1 + 10.0),
            WidgetAction::Pin
        );
        assert!(!zones.should_activate((pin.0 + 10.0) as i32, (pin.1 + 10.0) as i32));
        assert!(render(&mut widgets).unwrap().topmost);
        let (key, value) = widgets.cycle_display_mode(kind);
        assert_eq!(value["displayMode"], json!(0));
        settings.data[key] = value;
        settings.save().unwrap();
        let loaded = crate::settings::Settings::load(dir.clone()).unwrap();
        widgets.update_settings(&loaded.data);
        let unpinned = render(&mut widgets).unwrap();
        assert!(!unpinned.topmost && !unpinned.reveal_only);
        save_preview(&unpinned, "note-desktop-off");
        let (key, value) = widgets.cycle_display_mode(kind);
        assert_eq!(value["displayMode"], json!(2));
        settings.data[key] = value;
        settings.save().unwrap();
        let loaded = crate::settings::Settings::load(dir.clone()).unwrap();
        widgets.update_settings(&loaded.data);
        let pinned = render(&mut widgets).unwrap();
        save_preview(&pinned, "note-desktop-on");
        assert!(pinned.topmost && !pinned.reveal_only);
        assert_ne!(pinned.pixels, unpinned.pixels);
        let (_, value) = widgets.cycle_display_mode(kind);
        assert_eq!(value["displayMode"], json!(0));
        assert!(!render(&mut widgets).unwrap().topmost);
        widgets.cycle_display_mode(kind);

        // A desktop pin can switch directly to reveal-only, then back to unpinned.
        widgets.set_reveal_active(true);
        let reveal_off = render(&mut widgets).unwrap();
        save_preview(&reveal_off, "note-reveal-off");
        assert_ne!(reveal_off.pixels, pinned.pixels);
        assert_eq!(
            widgets.hit_test(kind, pin.0 + 10.0, pin.1 + 10.0),
            WidgetAction::Pin
        );
        let (key, value) = widgets.cycle_display_mode(kind);
        assert_eq!(value["displayMode"], json!(3));
        settings.data[key] = value;
        let reveal_on = render(&mut widgets).unwrap();
        save_preview(&reveal_on, "note-reveal-on");
        assert_ne!(reveal_off.pixels, reveal_on.pixels);
        assert!(reveal_on.reveal_only);
        assert!(!reveal_on.topmost);

        // Leaving reveal hides reveal-only note.
        widgets.set_reveal_active(false);
        assert!(render(&mut widgets).is_none());

        // Toggle back to desktop and verify persistence across reload.
        widgets.set_reveal_active(true);
        let desktop_pin = desktop_pin_rect(paper_w, 1.0);
        assert_eq!(widgets.hit_test(kind, desktop_pin.0 + 10.0, desktop_pin.1 + 10.0), WidgetAction::DesktopPin);
        assert_eq!(widgets.toggle_pin(kind, false).1["displayMode"], json!(2));
        let from_reveal = render(&mut widgets).unwrap();
        save_preview(&from_reveal, "note-reveal-desktop-pin");
        assert!(from_reveal.topmost && !from_reveal.reveal_only);
        widgets.set_reveal_active(false);
        assert!(render(&mut widgets).unwrap().topmost);
        widgets.set_reveal_active(true);
        assert_eq!(widgets.toggle_pin(kind, false).1["displayMode"], json!(0));
        assert_eq!(widgets.cycle_display_mode(kind).1["displayMode"], json!(3));
        let (key, value) = widgets.cycle_display_mode(kind);
        assert_eq!(value["displayMode"], json!(0));
        settings.data[key] = value;
        widgets.set_reveal_active(false);
        widgets.set_hover(kind, None);
        let desktop = render(&mut widgets).unwrap();
        settings.data[key]["enabled"] = json!(false);
        widgets.update_settings(&settings.data);
        assert!(render(&mut widgets).is_none());
        settings.save().unwrap();
        let mut restored = crate::settings::Settings::load(dir.clone()).unwrap();
        assert_eq!(restored.data[key]["text"], text);
        assert_eq!(restored.data[key]["height"], 480);
        assert_eq!(restored.data[key]["fontSize"], 18);
        restored.data[key]["enabled"] = json!(true);
        let mut reopened_widgets = Widgets::new(&dir, &restored.data);
        reopened_widgets.set_note_dpi_override(Some(96));
        if assets.join("paper/kit.json").is_file() {
            reopened_widgets.set_assets_directory(&assets);
        }
        let reopened = render(&mut reopened_widgets).unwrap();
        assert_eq!(desktop.pixels, reopened.pixels);
        assert_eq!((reopened.x, reopened.y), (40, 80));
        for scale in [1.0, 1.5, 2.0] {
            let width = min_width(scale);
            let height = min_height(scale);
            let (paper_w, _) = paper_size_px(width, height, scale);
            let (x, y, w, h) = pin_rect(paper_w, scale);
            let point = (x + w * 0.5, y + h * 0.5);
            assert_eq!(
                hover_zone(width, height, scale, &[], Some(point), false),
                NoteHoverZone::Pin
            );
            assert_eq!(
                hit_test(width, height, scale, &[], point.0, point.1, false),
                WidgetAction::Pin
            );
            let desktop = desktop_pin_rect(paper_w, scale);
            let x = desktop.0 + desktop.2 / 2.0;
            let (_, y) = point;
            assert_eq!(hover_zone(width, height, scale, &[], Some((x, y)), true), NoteHoverZone::DesktopPin);
            assert_eq!(hit_test(width, height, scale, &[], x, y, true), WidgetAction::DesktopPin);
            let [_, up] = font_rects(paper_w, scale, true);
            assert!(up.0 + up.2 < desktop.0);
            assert_eq!(hit_test(width, height, scale, &[], up.0 + up.2 / 2.0, y, true), WidgetAction::NoteFontDelta(2));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn note_inline_typing_selection_undo_redo_and_4k_dpi_resize_stay_fast() {
        let dir =
            std::env::temp_dir().join(format!("interesting-note-inline-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut settings = crate::settings::Settings::load(dir.clone()).unwrap();
        settings.data["desktopNote"]["enabled"] = json!(true);
        settings.data["desktopNote"]["x"] = json!(200);
        settings.data["desktopNote"]["y"] = json!(100);
        settings.data["desktopNote"]["size"] = json!(600);
        settings.data["desktopNote"]["height"] = json!(540);
        settings.data["desktopNote"]["fontSize"] = json!(18);
        settings.data["desktopNote"]["text"] =
            json!("第一行笔记 hello world\n- [ ] 待办 A\n- [x] 已完成 B");

        let mut widgets = Widgets::new(&dir, &settings.data);
        widgets.set_note_dpi_override(Some(192)); // 4K 200% DPI
        widgets.note_work_area_override = Some(crate::platform::Rect {
            right: 3840,
            bottom: 2160,
            ..Default::default()
        });
        widgets.set_note_placement(200, 100, 600, 540);
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        if assets.join("paper/kit.json").is_file() {
            widgets.set_assets_directory(&assets);
        }
        let media = MediaSnapshot::default();
        let audio = AudioSnapshot::default();
        let initial = widgets
            .tick(&media, &audio, 0.1)
            .into_iter()
            .find(|f| f.kind == WidgetKind::Note)
            .unwrap();
        assert_eq!((initial.width, initial.height), (600, 540));

        // Direct inline editing + Chinese IME preedit & commit + + 待办 + Enter auto-continue.
        widgets.begin_note_edit_at(140.0, 140.0, false);
        assert!(widgets.is_note_editing());
        widgets.note_ime_preedit("nihao".into(), 5);
        let with_ime = widgets
            .tick(&media, &audio, 0.016)
            .into_iter()
            .find(|f| f.kind == WidgetKind::Note)
            .unwrap();
        assert_ne!(with_ime.pixels, initial.pixels);
        assert!(widgets.note_caret_pixel().is_some());

        if let Some(out) = std::env::var_os("INTERESTING_MOUSE_RUST_NOTE_PREVIEW_DIR") {
            let dir = PathBuf::from(out);
            let _ = std::fs::create_dir_all(&dir);
            let mut canvas = Canvas::new(with_ime.width, with_ime.height).unwrap();
            canvas.pixels.copy_from_slice(&with_ime.pixels);
            canvas.save_png(&dir.join("note-4k-inline-ime.png")).unwrap();
        }

        let committed = widgets.note_ime_commit("你好").unwrap();
        assert!(committed.1.as_str().unwrap().contains("你好"));
        // Undo & Redo roundtrip.
        let undone = widgets.note_key_down(0x5A, false, true).unwrap();
        assert!(!undone.1.as_str().unwrap().contains("你好"));
        let redone = widgets.note_key_down(0x59, false, true).unwrap();
        assert!(redone.1.as_str().unwrap().contains("你好"));

        // Double-click word selection & triple-click paragraph selection.
        widgets.select_note_word_at(140.0, 140.0);
        assert!(widgets.note_editor.has_selection());
        widgets.select_note_line_at(140.0, 140.0);
        assert_eq!(
            widgets.note_editor.selected_text().as_deref(),
            Some(widgets.note_editor.lines[0].text.as_str())
        );

        // Clicking empty bottom canvas places caret cleanly at document end without creating floating boxes.
        widgets.begin_note_edit_at(300.0, 500.0, false);
        let last_idx = widgets.note_editor.lines.len() - 1;
        assert_eq!(widgets.note_editor.caret.line, last_idx);
        assert_eq!(
            widgets.note_editor.caret.byte,
            widgets.note_editor.lines[last_idx].text.len()
        );

        // Tab & Shift+Tab paragraph indentation.
        let added = widgets.add_note_todo_inline();
        assert!(added.1.as_str().unwrap().contains("- [ ] "));
        let typed = widgets.note_insert_text("买咖啡").unwrap();
        assert!(typed.1.as_str().unwrap().contains("- [ ] 买咖啡"));
        let enter_next = widgets.note_key_down(0x0D, false, false).unwrap();
        assert!(enter_next.1.as_str().unwrap().contains("- [ ] 买咖啡\n- [ ] "));
        // Empty todo Enter exits checklist cleanly.
        let exit_todo = widgets.note_key_down(0x0D, false, false).unwrap();
        assert!(!exit_todo.1.as_str().unwrap().ends_with("- [ ] "));
        let indented = widgets.note_key_down(0x09, false, false).unwrap();
        assert!(indented.1.as_str().unwrap().ends_with("\n    "));
        let outdented = widgets.note_key_down(0x09, true, false).unwrap();
        assert!(!outdented.1.as_str().unwrap().ends_with("    "));

        // Simulate 40 frames of bottom-edge drag at 4K 200% DPI and verify smooth latency.
        widgets.set_note_resizing(true);
        let started = Instant::now();
        for step in 0..40u32 {
            let h = 540 + step * 12;
            widgets.set_note_placement(200, 100, 600, h);
            let frame = widgets
                .tick(&media, &audio, 0.016)
                .into_iter()
                .find(|f| f.kind == WidgetKind::Note)
                .unwrap();
            assert_eq!(frame.height, h);
        }
        let drag_avg_ms = started.elapsed().as_secs_f64() * 1000.0 / 40.0;
        widgets.set_note_resizing(false);
        let settled = widgets
            .tick(&media, &audio, 0.016)
            .into_iter()
            .find(|f| f.kind == WidgetKind::Note)
            .unwrap();
        assert_eq!(settled.height, 540 + 39 * 12);
        assert!(
            drag_avg_ms < 40.0,
            "4K bottom-edge drag averaged {drag_avg_ms:.2} ms/frame (too slow!)"
        );

        // At the same DPI a smaller desktop must clamp both the saved and drawn height.
        widgets.note_work_area_override = Some(crate::platform::Rect {
            right: 1280,
            bottom: 720,
            ..Default::default()
        });
        for (requested, expected) in [(708, 708), (720, 720), (732, 720), (696, 696)] {
            let (_, placement) = widgets.set_note_placement(200, 0, 600, requested);
            assert_eq!(placement["height"], expected);
            let frame = widgets
                .tick(&media, &audio, 0.016)
                .into_iter()
                .find(|f| f.kind == WidgetKind::Note)
                .unwrap();
            assert_eq!(frame.height, expected);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn note_scrolls_smoothly_without_scrollbar_and_keeps_checkbox_hits_aligned() {
        let dir =
            std::env::temp_dir().join(format!("interesting-note-scroll-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut settings = crate::settings::Settings::load(dir.clone()).unwrap();
        let lines: Vec<String> = (0..18).map(|i| format!("- [ ] 待办事项 {i:02}")).collect();
        settings.data["desktopNote"]["enabled"] = json!(true);
        settings.data["desktopNote"]["size"] = json!(300);
        settings.data["desktopNote"]["height"] = json!(220);
        settings.data["desktopNote"]["text"] = json!(lines.join("\n"));

        let mut widgets = Widgets::new(&dir, &settings.data);
        widgets.set_note_dpi_override(Some(96));
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        if assets.join("paper/kit.json").is_file() {
            widgets.set_assets_directory(&assets);
        }
        let media = MediaSnapshot::default();
        let audio = AudioSnapshot::default();
        let top_frame = widgets
            .tick(&media, &audio, 0.1)
            .into_iter()
            .find(|f| f.kind == WidgetKind::Note)
            .unwrap();
        assert!(widgets.note_max_scroll > 100.0);
        assert_eq!(widgets.note_todo_hits[0].line_index, 0);

        assert!(widgets.scroll_note(-240));
        let mid_frame = widgets
            .tick(&media, &audio, 0.1)
            .into_iter()
            .find(|f| f.kind == WidgetKind::Note)
            .unwrap();
        assert_ne!(top_frame.pixels, mid_frame.pixels);
        let first_visible = widgets
            .note_todo_hits
            .iter()
            .copied()
            .find(|hit| hit.h >= 12.0)
            .unwrap_or(widgets.note_todo_hits[0]);
        assert!(first_visible.line_index >= 2);
        assert_eq!(
            widgets.hit_test(
                WidgetKind::Note,
                first_visible.x + first_visible.w * 0.5,
                first_visible.y + first_visible.h * 0.5,
            ),
            WidgetAction::ToggleNoteItem(first_visible.line_index)
        );

        assert!(widgets.scroll_note(1200));
        assert_eq!(widgets.note_scroll, 0.0);
        assert!(!widgets.scroll_note(120));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn note_header_text_buttons_share_hand_drawn_sketch_style_and_hover_shading() {
        let dir = std::env::temp_dir().join(format!(
            "interesting-note-header-style-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let mut settings = crate::settings::Settings::load(dir.clone()).unwrap();
        settings.data["desktopNote"]["enabled"] = json!(true);
        settings.data["desktopNote"]["size"] = json!(320);
        settings.data["desktopNote"]["height"] = json!(240);

        let mut widgets = Widgets::new(&dir, &settings.data);
        widgets.set_note_dpi_override(Some(96));
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        widgets.set_assets_directory(&assets);
        let media = MediaSnapshot::default();
        let audio = AudioSnapshot::default();

        let base = widgets
            .tick(&media, &audio, 0.1)
            .into_iter()
            .find(|f| f.kind == WidgetKind::Note)
            .unwrap();
        let (paper_w, _) = paper_size_px(320, 240, 1.0);
        let add = add_todo_rect(1.0);
        let [down, up] = font_rects(paper_w, 1.0, false);

        for rect in [add, down, up] {
            widgets.set_hover(
                WidgetKind::Note,
                Some((rect.0 + rect.2 * 0.5, rect.1 + rect.3 * 0.5)),
            );
            let hovered = widgets
                .tick(&media, &audio, 0.016)
                .into_iter()
                .find(|f| f.kind == WidgetKind::Note)
                .unwrap();
            assert_ne!(
                base.pixels, hovered.pixels,
                "hovering header button {:?} must render hand-drawn paper shading",
                rect
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
