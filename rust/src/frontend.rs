//! Retained native UI layers rendered with Win32 and GDI+ into premultiplied BGRA buffers.
use crate::platform::{Canvas as NativeCanvas, FrameDamage, Rect, SharedBitmap};
use std::{
    ops::{Deref, DerefMut},
    sync::Arc,
};

#[cfg(test)]
pub(crate) fn test_bgra_blend(dst: [u8; 4], src_rgba: [u8; 4]) -> [u8; 4] {
    let [blue, green, red, alpha] = dst.map(u32::from);
    let sa = u32::from(src_rgba[3]);
    let inv = 255 - sa;
    let out_a = (sa + (alpha * inv + 127) / 255).min(255);
    [
        (u32::from(src_rgba[2]).min(sa) + (blue * inv + 127) / 255).min(out_a) as u8,
        (u32::from(src_rgba[1]).min(sa) + (green * inv + 127) / 255).min(out_a) as u8,
        (u32::from(src_rgba[0]).min(sa) + (red * inv + 127) / 255).min(out_a) as u8,
        out_a as u8,
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageSize {
    pub width: u32,
    pub height: u32,
}

#[derive(Clone)]
pub struct Image(Arc<SharedBitmap>);

impl Image {
    pub fn from_bgra_premultiplied(
        width: u32,
        height: u32,
        pixels: Vec<u8>,
    ) -> Result<Self, String> {
        Ok(Self(Arc::new(SharedBitmap::from_bgra_premultiplied(
            width, height, pixels,
        )?)))
    }

    pub fn from_canvas(source: &NativeCanvas) -> Result<Self, String> {
        Ok(Self(Arc::new(SharedBitmap::from_canvas(source)?)))
    }

    pub fn size(&self) -> ImageSize {
        ImageSize {
            width: self.0.width,
            height: self.0.height,
        }
    }

    pub(crate) fn bitmap(&self) -> &SharedBitmap {
        &self.0
    }
}

impl PartialEq for Image {
    fn eq(&self, other: &Self) -> bool {
        self.0.id() == other.0.id()
    }
}

impl Eq for Image {}

impl std::fmt::Debug for Image {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Image")
            .field("id", &self.0.id())
            .field("width", &self.0.width)
            .field("height", &self.0.height)
            .finish()
    }
}

pub fn image(source: &NativeCanvas) -> Image {
    Image::from_canvas(source).expect("valid source canvas for frontend::image")
}

#[derive(Clone, Debug, PartialEq)]
pub enum LayerOp {
    FillRect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        argb: u32,
    },
    LinearGradient {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        angle: f32,
        colors: Vec<u32>,
        positions: Vec<f32>,
    },
    Text {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        text: String,
        font: String,
        font_size: f32,
        bold: bool,
        argb: u32,
        flags: i32,
        halign: i32,
        valign: i32,
        trimming: i32,
    },
    Image {
        image: Image,
        dst: (f32, f32, f32, f32),
        src: (f32, f32, f32, f32),
        opacity: f32,
        interpolation: i32,
    },
    Path {
        data: Vec<f32>,
        argb: u32,
        stroke: Option<f32>,
    },
    Polyline {
        points: Vec<(f32, f32)>,
        argb: u32,
        width: f32,
        round_caps: bool,
    },
    Ellipse {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        argb: u32,
        stroke: Option<f32>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub clip: Option<(f32, f32, f32, f32)>,
    pub bounds: Rect,
    pub op: LayerOp,
}

impl Layer {
    fn new(
        canvas_w: u32,
        canvas_h: u32,
        clip: Option<(f32, f32, f32, f32)>,
        raw_bounds: (f32, f32, f32, f32),
        op: LayerOp,
    ) -> Self {
        let bounds = clamp_bounds(canvas_w, canvas_h, clip, raw_bounds);
        Self { clip, bounds, op }
    }

    fn is_full_opaque_base(&self, width: u32, height: u32) -> Option<&Image> {
        if self.clip.is_some() {
            return None;
        }
        let LayerOp::Image {
            image,
            dst,
            src,
            opacity,
            ..
        } = &self.op
        else {
            return None;
        };
        let size = image.size();
        if size.width != width || size.height != height || *opacity < 0.999 {
            return None;
        }
        let full_w = width as f32;
        let full_h = height as f32;
        if dst.0.abs() < 1e-3
            && dst.1.abs() < 1e-3
            && (dst.2 - full_w).abs() < 1e-2
            && (dst.3 - full_h).abs() < 1e-2
            && src.0.abs() < 1e-3
            && src.1.abs() < 1e-3
            && (src.2 - full_w).abs() < 1e-2
            && (src.3 - full_h).abs() < 1e-2
        {
            Some(image)
        } else {
            None
        }
    }
}

fn clamp_bounds(
    canvas_w: u32,
    canvas_h: u32,
    clip: Option<(f32, f32, f32, f32)>,
    (min_x, min_y, max_x, max_y): (f32, f32, f32, f32),
) -> Rect {
    let mut left = min_x.floor() as i32;
    let mut top = min_y.floor() as i32;
    let mut right = max_x.ceil() as i32;
    let mut bottom = max_y.ceil() as i32;
    if let Some((cx, cy, cw, ch)) = clip {
        left = left.max(cx.floor() as i32 - 1);
        top = top.max(cy.floor() as i32 - 1);
        right = right.min((cx + cw.max(0.0)).ceil() as i32 + 1);
        bottom = bottom.min((cy + ch.max(0.0)).ceil() as i32 + 1);
    }
    let max_w = canvas_w as i32;
    let max_h = canvas_h as i32;
    left = left.clamp(0, max_w);
    top = top.clamp(0, max_h);
    right = right.clamp(left, max_w);
    bottom = bottom.clamp(top, max_h);
    Rect {
        left,
        top,
        right,
        bottom,
    }
}

fn rect_empty(r: Rect) -> bool {
    r.left >= r.right || r.top >= r.bottom
}

fn rects_intersect(a: Rect, b: Rect) -> bool {
    a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top
}

fn union_rect(acc: &mut Option<Rect>, r: Rect) {
    if rect_empty(r) {
        return;
    }
    *acc = Some(match *acc {
        Some(prev) => Rect {
            left: prev.left.min(r.left),
            top: prev.top.min(r.top),
            right: prev.right.max(r.right),
            bottom: prev.bottom.max(r.bottom),
        },
        None => r,
    });
}

fn diff_damage(prev: &[Layer], next: &[Layer]) -> Option<Rect> {
    let prefix = prev
        .iter()
        .zip(next)
        .take_while(|(a, b)| a == b)
        .count();
    if prefix == prev.len() && prefix == next.len() {
        return None;
    }
    let suffix = prev[prefix..]
        .iter()
        .rev()
        .zip(next[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let prev_mid = &prev[prefix..prev.len() - suffix];
    let next_mid = &next[prefix..next.len() - suffix];
    let mut dirty = None;
    if prev_mid.len() == next_mid.len() {
        for (a, b) in prev_mid.iter().zip(next_mid) {
            if a != b {
                union_rect(&mut dirty, a.bounds);
                union_rect(&mut dirty, b.bounds);
            }
        }
    } else {
        for layer in prev_mid {
            union_rect(&mut dirty, layer.bounds);
        }
        for layer in next_mid {
            union_rect(&mut dirty, layer.bounds);
        }
    }
    dirty
}

fn path_raw_bounds(data: &[f32], stroke: Option<f32>) -> (f32, f32, f32, f32) {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut at = 0;
    while at < data.len() {
        let op = data[at] as i32;
        at += 1;
        let n = match op {
            0 | 1 => 2,
            2 => 6,
            3 => 0,
            _ => break,
        };
        if at + n > data.len() {
            break;
        }
        for pt in data[at..at + n].chunks_exact(2) {
            min_x = min_x.min(pt[0]);
            min_y = min_y.min(pt[1]);
            max_x = max_x.max(pt[0]);
            max_y = max_y.max(pt[1]);
        }
        at += n;
    }
    if !min_x.is_finite() {
        return (0.0, 0.0, 0.0, 0.0);
    }
    let pad = stroke.unwrap_or(0.0).abs() * 0.5 + 3.0;
    (min_x - pad, min_y - pad, max_x + pad, max_y + pad)
}

fn blend_premultiplied_1to1(
    dst_pixels: &mut [u8],
    dst_w: u32,
    dst_h: u32,
    src_pixels: &[u8],
    src_w: u32,
    src_h: u32,
    dx: i32,
    dy: i32,
    sx: i32,
    sy: i32,
    w: i32,
    h: i32,
    clip: Rect,
    opacity: f32,
) {
    let opacity_u32 = (opacity.clamp(0.0, 1.0) * 255.0).round() as u32;
    if opacity_u32 == 0 || w <= 0 || h <= 0 {
        return;
    }
    let x0 = dx.max(clip.left).max(0);
    let y0 = dy.max(clip.top).max(0);
    let x1 = (dx + w).min(clip.right).min(dst_w as i32);
    let y1 = (dy + h).min(clip.bottom).min(dst_h as i32);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let dst_stride = dst_w as usize * 4;
    let src_stride = src_w as usize * 4;
    for y in y0..y1 {
        let src_y = sy + (y - dy);
        if src_y < 0 || src_y >= src_h as i32 {
            continue;
        }
        let src_x0 = sx + (x0 - dx);
        let count = (x1 - x0) as usize;
        if src_x0 < 0 || (src_x0 as usize + count) > src_w as usize {
            continue;
        }
        let dst_row = &mut dst_pixels
            [y as usize * dst_stride + x0 as usize * 4..y as usize * dst_stride + x1 as usize * 4];
        let src_row = &src_pixels[src_y as usize * src_stride + src_x0 as usize * 4
            ..src_y as usize * src_stride + (src_x0 as usize + count) * 4];
        if opacity_u32 == 255 {
            for (d, s) in dst_row.chunks_exact_mut(4).zip(src_row.chunks_exact(4)) {
                let sa = s[3] as u32;
                if sa == 0 {
                    continue;
                }
                if sa == 255 {
                    d.copy_from_slice(s);
                    continue;
                }
                let inv = 255 - sa;
                let out_a = (sa + (d[3] as u32 * inv + 127) / 255).min(255);
                d[0] = (s[0] as u32 + (d[0] as u32 * inv + 127) / 255).min(out_a) as u8;
                d[1] = (s[1] as u32 + (d[1] as u32 * inv + 127) / 255).min(out_a) as u8;
                d[2] = (s[2] as u32 + (d[2] as u32 * inv + 127) / 255).min(out_a) as u8;
                d[3] = out_a as u8;
            }
        } else {
            for (d, s) in dst_row.chunks_exact_mut(4).zip(src_row.chunks_exact(4)) {
                if s[3] == 0 {
                    continue;
                }
                let sa = (s[3] as u32 * opacity_u32 + 127) / 255;
                if sa == 0 {
                    continue;
                }
                let sb = ((s[0] as u32 * opacity_u32 + 127) / 255).min(sa);
                let sg = ((s[1] as u32 * opacity_u32 + 127) / 255).min(sa);
                let sr = ((s[2] as u32 * opacity_u32 + 127) / 255).min(sa);
                let inv = 255 - sa;
                let out_a = (sa + (d[3] as u32 * inv + 127) / 255).min(255);
                d[0] = (sb + (d[0] as u32 * inv + 127) / 255).min(out_a) as u8;
                d[1] = (sg + (d[1] as u32 * inv + 127) / 255).min(out_a) as u8;
                d[2] = (sr + (d[2] as u32 * inv + 127) / 255).min(out_a) as u8;
                d[3] = out_a as u8;
            }
        }
    }
}

pub struct Surface {
    retained: Option<NativeCanvas>,
    layers: Vec<Layer>,
    #[cfg(test)]
    render_count: usize,
    #[cfg(test)]
    force_repaint: bool,
}

impl Surface {
    pub fn new() -> Result<Self, String> {
        Ok(Self {
            retained: None,
            layers: Vec::new(),
            #[cfg(test)]
            render_count: 0,
            #[cfg(test)]
            force_repaint: false,
        })
    }

    pub fn render(
        &mut self,
        width: u32,
        height: u32,
        layers: Vec<Layer>,
        destination: &mut [u8],
    ) -> Result<(), String> {
        let len = width as usize * height as usize * 4;
        let recreated = self
            .retained
            .as_ref()
            .is_none_or(|c| c.width != width || c.height != height);
        self.render_into_retained(width, height, layers, recreated)?;
        let retained = self.retained.as_ref().ok_or("Surface has no retained canvas")?;
        destination[..len].copy_from_slice(&retained.pixels[..len]);
        Ok(())
    }

    fn render_into(
        &mut self,
        width: u32,
        height: u32,
        layers: Vec<Layer>,
        destination: &mut [u8],
        recreated: bool,
    ) -> Result<FrameDamage, String> {
        let len = width as usize * height as usize * 4;
        let damage = self.render_into_retained(width, height, layers, recreated)?;
        let retained = self.retained.as_ref().ok_or("Surface has no retained canvas")?;
        match damage {
            FrameDamage::Unchanged => {}
            FrameDamage::Full => {
                destination[..len].copy_from_slice(&retained.pixels[..len]);
            }
            FrameDamage::Partial(rect) => {
                let stride = width as usize * 4;
                let x0 = rect.left.clamp(0, width as i32) as usize;
                let x1 = rect.right.clamp(x0 as i32, width as i32) as usize;
                let y0 = rect.top.clamp(0, height as i32) as usize;
                let y1 = rect.bottom.clamp(y0 as i32, height as i32) as usize;
                for y in y0..y1 {
                    let span = y * stride + x0 * 4..y * stride + x1 * 4;
                    destination[span.clone()].copy_from_slice(&retained.pixels[span]);
                }
            }
        }
        Ok(damage)
    }

    fn render_into_retained(
        &mut self,
        width: u32,
        height: u32,
        layers: Vec<Layer>,
        recreated: bool,
    ) -> Result<FrameDamage, String> {
        let resized = self
            .retained
            .as_ref()
            .is_none_or(|c| c.width != width || c.height != height);
        if resized {
            self.retained = Some(NativeCanvas::new(width, height)?);
            self.layers.clear();
        }
        #[cfg(test)]
        let force_repaint = std::mem::take(&mut self.force_repaint);
        #[cfg(not(test))]
        let force_repaint = false;

        let reset_buffer = resized || recreated;
        let full_rect = Rect {
            left: 0,
            top: 0,
            right: width as i32,
            bottom: height as i32,
        };
        let dirty = if reset_buffer || force_repaint {
            full_rect
        } else {
            match diff_damage(&self.layers, &layers) {
                Some(rect) if !rect_empty(rect) => rect,
                _ => {
                    self.layers = layers;
                    return Ok(FrameDamage::Unchanged);
                }
            }
        };

        let _trace = crate::diagnostics::TraceSpan::start("native_ui_render");
        let retained = self.retained.as_mut().unwrap();
        retained.flush();
        retained.set_pen_unit(2);

        let stride = width as usize * 4;
        let x0 = dirty.left as usize;
        let x1 = dirty.right as usize;
        let y0 = dirty.top as usize;
        let y1 = dirty.bottom as usize;

        let start_index = if let Some(base_img) =
            layers.first().and_then(|l| l.is_full_opaque_base(width, height))
        {
            let src = base_img.bitmap().pixels();
            if dirty == full_rect {
                retained.pixels.copy_from_slice(src);
            } else {
                for y in y0..y1 {
                    let span = y * stride + x0 * 4..y * stride + x1 * 4;
                    retained.pixels[span.clone()].copy_from_slice(&src[span]);
                }
            }
            1
        } else {
            if dirty == full_rect {
                retained.pixels.fill(0);
            } else {
                for y in y0..y1 {
                    retained.pixels[y * stride + x0 * 4..y * stride + x1 * 4].fill(0);
                }
            }
            0
        };

        let dirty_w = dirty.right - dirty.left;
        let dirty_h = dirty.bottom - dirty.top;
        for layer in &layers[start_index..] {
            if !rects_intersect(layer.bounds, dirty) {
                continue;
            }
            let integer_clip = match layer.clip {
                None => Some(dirty),
                Some((cx, cy, cw, ch))
                    if cx.fract() == 0.0
                        && cy.fract() == 0.0
                        && cw.fract() == 0.0
                        && ch.fract() == 0.0 =>
                {
                    Some(Rect {
                        left: dirty.left.max(cx as i32),
                        top: dirty.top.max(cy as i32),
                        right: dirty.right.min((cx + cw) as i32),
                        bottom: dirty.bottom.min((cy + ch) as i32),
                    })
                }
                _ => None,
            };

            if let (
                Some(clip_i),
                LayerOp::Image {
                    image,
                    dst,
                    src,
                    opacity,
                    ..
                },
            ) = (integer_clip, &layer.op)
            {
                let sw = src.2.round() as i32;
                let sh = src.3.round() as i32;
                let sx = src.0.round() as i32;
                let sy = src.1.round() as i32;
                if (src.0 - sx as f32).abs() < 1e-3
                    && (src.1 - sy as f32).abs() < 1e-3
                    && (src.2 - sw as f32).abs() < 1e-2
                    && (src.3 - sh as f32).abs() < 1e-2
                    && (dst.2 - sw as f32).abs() < 1e-2
                    && (dst.3 - sh as f32).abs() < 1e-2
                    && (dst.0 - dst.0.round()).abs() < 1e-2
                    && (dst.1 - dst.1.round()).abs() < 1e-2
                {
                    retained.flush();
                    let bmp = image.bitmap();
                    blend_premultiplied_1to1(
                        &mut retained.pixels,
                        width,
                        height,
                        bmp.pixels(),
                        bmp.width,
                        bmp.height,
                        dst.0.round() as i32,
                        dst.1.round() as i32,
                        sx,
                        sy,
                        sw,
                        sh,
                        clip_i,
                        *opacity,
                    );
                    continue;
                }
            }

            retained.clip_rect_i(dirty.left, dirty.top, dirty_w, dirty_h, 0);
            if let Some((cx, cy, cw, ch)) = layer.clip {
                retained.clip_rect_mode(cx, cy, cw, ch, 1);
            }
            match &layer.op {
                LayerOp::FillRect { x, y, w, h, argb } => {
                    retained.fill_rect(*x, *y, *w, *h, *argb);
                }
                LayerOp::LinearGradient {
                    x,
                    y,
                    w,
                    h,
                    angle,
                    colors,
                    positions,
                } => {
                    retained.linear_gradient_rect(*x, *y, *w, *h, *angle, colors, positions);
                }
                LayerOp::Text {
                    x,
                    y,
                    w,
                    h,
                    text,
                    font,
                    font_size,
                    bold,
                    argb,
                    flags,
                    halign,
                    valign,
                    trimming,
                } => {
                    retained.text_typographic(
                        *x, *y, *w, *h, text, *font_size, *argb, *bold, font, *flags, *halign,
                        *valign, *trimming,
                    );
                }
                LayerOp::Image {
                    image,
                    dst,
                    src,
                    opacity,
                    interpolation,
                } => {
                    retained.draw_shared_bitmap(
                        image.bitmap(),
                        *dst,
                        Some(*src),
                        *opacity,
                        *interpolation,
                    );
                }
                LayerOp::Path { data, argb, stroke } => {
                    retained.path_winding(data, 0.0, 0.0, 1.0, *argb, *stroke);
                }
                LayerOp::Polyline {
                    points,
                    argb,
                    width,
                    round_caps,
                } => {
                    retained.polyline(points, *argb, *width, *round_caps);
                }
                LayerOp::Ellipse {
                    x,
                    y,
                    w,
                    h,
                    argb,
                    stroke,
                } => {
                    retained.ellipse(*x, *y, *w, *h, *argb, *stroke);
                }
            }
        }
        retained.reset_clip();
        retained.flush();
        self.layers = layers;
        #[cfg(test)]
        {
            self.render_count += 1;
        }
        if reset_buffer {
            Ok(FrameDamage::Full)
        } else {
            Ok(FrameDamage::Partial(dirty))
        }
    }
}

/// Retained native UI drawing adapter backed by Win32 and GDI+.
pub struct Canvas {
    native: NativeCanvas,
    layers: Option<Vec<Layer>>,
    surface: Option<Surface>,
    transform: (f32, f32, f32, f32),
    clip: Option<(f32, f32, f32, f32)>,
}

impl Deref for Canvas {
    type Target = NativeCanvas;
    fn deref(&self) -> &NativeCanvas {
        &self.native
    }
}

impl DerefMut for Canvas {
    fn deref_mut(&mut self) -> &mut NativeCanvas {
        &mut self.native
    }
}

impl Canvas {
    pub fn new(w: u32, h: u32) -> Result<Self, String> {
        Ok(Self::from_native(NativeCanvas::new(w, h)?))
    }

    pub fn from_native(native: NativeCanvas) -> Self {
        Self {
            native,
            layers: None,
            surface: None,
            transform: (1.0, 1.0, 0.0, 0.0),
            clip: None,
        }
    }

    pub fn into_native(self) -> NativeCanvas {
        self.native
    }

    pub fn begin(&mut self, background: &NativeCanvas) {
        self.begin_image(image(background));
    }

    pub(crate) fn begin_image(&mut self, background: Image) {
        self.transform = (1.0, 1.0, 0.0, 0.0);
        self.clip = None;
        let size = background.size();
        let w = self.native.width as f32;
        let h = self.native.height as f32;
        let layer = Layer::new(
            self.native.width,
            self.native.height,
            None,
            (0.0, 0.0, w, h),
            LayerOp::Image {
                image: background,
                dst: (0.0, 0.0, w, h),
                src: (0.0, 0.0, size.width as f32, size.height as f32),
                opacity: 1.0,
                interpolation: 7,
            },
        );
        self.layers = Some(vec![layer]);
    }

    /// Scale subsequent logical coordinates after the full-size background has been added.
    pub(crate) fn set_content_scale(&mut self, scale: f32) {
        self.transform = (scale, scale, 0.0, 0.0);
    }

    /// Finishes a retained frame on this canvas's pixel buffer.
    pub(crate) fn finish(&mut self) -> Result<FrameDamage, String> {
        self.finish_into(None, false)
    }

    pub(crate) fn finish_into(
        &mut self,
        destination: Option<&mut [u8]>,
        recreated: bool,
    ) -> Result<FrameDamage, String> {
        let Some(layers) = self.layers.take() else {
            return Ok(FrameDamage::Unchanged);
        };
        if self.surface.is_none() {
            self.surface = Some(Surface::new()?);
        }
        self.native.flush();
        let surface = self.surface.as_mut().unwrap();
        surface.render_into(
            self.native.width,
            self.native.height,
            layers,
            destination.unwrap_or(&mut self.native.pixels),
            recreated,
        )
    }

    pub fn finish_with(&mut self, surface: &mut Option<Surface>) -> Result<(), String> {
        if let Some(layers) = self.layers.take() {
            if surface.is_none() {
                *surface = Some(Surface::new()?);
            }
            self.native.flush();
            surface.as_mut().unwrap().render(
                self.native.width,
                self.native.height,
                layers,
                &mut self.native.pixels,
            )?;
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn force_repaint(&mut self) {
        let surface = self.surface.as_mut().expect("render the scene first");
        surface.force_repaint = true;
    }

    #[cfg(test)]
    pub(crate) fn text_width_candidates(&self) -> Vec<serde_json::Value> {
        self.surface
            .as_ref()
            .into_iter()
            .flat_map(|surface| surface.layers.iter())
            .filter_map(|layer| {
                let LayerOp::Text {
                    w,
                    text,
                    font,
                    font_size,
                    bold,
                    flags,
                    ..
                } = &layer.op
                else {
                    return None;
                };
                if text.is_empty() {
                    return None;
                }
                let (width, _, _) = self
                    .native
                    .measure_text_typographic(text, *font_size, *bold, font, 4096);
                (width > *w + 1.0).then(|| {
                    serde_json::json!({
                        "text": text.as_str(),
                        "box_width_px": *w,
                        "unwrapped_gdiplus_width_px": width,
                        "wrap": flags & 4096 == 0,
                    })
                })
            })
            .collect()
    }

    fn transform_rect(&self, x: f32, y: f32, w: f32, h: f32) -> (f32, f32, f32, f32) {
        let (sx, sy, tx, ty) = self.transform;
        (x * sx + tx, y * sy + ty, w * sx, h * sy)
    }

    fn point(&self, x: f32, y: f32) -> (f32, f32) {
        let (sx, sy, tx, ty) = self.transform;
        (x * sx + tx, y * sy + ty)
    }

    fn push_layer(&mut self, raw_bounds: (f32, f32, f32, f32), op: LayerOp) {
        let layer = Layer::new(
            self.native.width,
            self.native.height,
            self.clip,
            raw_bounds,
            op,
        );
        self.layers.as_mut().unwrap().push(layer);
    }

    pub fn draw_image(
        &mut self,
        source: &NativeCanvas,
        dst: (f32, f32, f32, f32),
        src: Option<(f32, f32, f32, f32)>,
        opacity: f32,
        interpolation: i32,
        wrap_flip: bool,
    ) {
        if self.layers.is_none() {
            self.native
                .draw_image(source, dst, src, opacity, interpolation, wrap_flip);
            return;
        }
        self.draw_cached_image_with_mode(image(source), dst, src, opacity, interpolation);
    }

    pub(crate) fn draw_cached_image(
        &mut self,
        source: Image,
        dst: (f32, f32, f32, f32),
        src: Option<(f32, f32, f32, f32)>,
        opacity: f32,
    ) {
        self.draw_cached_image_with_mode(source, dst, src, opacity, 7);
    }

    fn draw_cached_image_with_mode(
        &mut self,
        source: Image,
        dst: (f32, f32, f32, f32),
        src: Option<(f32, f32, f32, f32)>,
        opacity: f32,
        interpolation: i32,
    ) {
        let (dx, dy, dw, dh) = self.transform_rect(dst.0, dst.1, dst.2, dst.3);
        let size = source.size();
        let src = src.unwrap_or((0.0, 0.0, size.width as f32, size.height as f32));
        self.push_layer(
            (dx - 2.0, dy - 2.0, dx + dw + 2.0, dy + dh + 2.0),
            LayerOp::Image {
                image: source,
                dst: (dx, dy, dw, dh),
                src,
                opacity,
                interpolation,
            },
        );
    }

    pub fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, argb: u32) {
        if self.layers.is_none() {
            self.native.fill_rect(x, y, w, h, argb);
            return;
        }
        let (rx, ry, rw, rh) = self.transform_rect(x, y, w, h);
        self.push_layer(
            (rx - 2.0, ry - 2.0, rx + rw + 2.0, ry + rh + 2.0),
            LayerOp::FillRect {
                x: rx,
                y: ry,
                w: rw,
                h: rh,
                argb,
            },
        );
    }

    pub fn text(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        text: &str,
        size: f32,
        argb: u32,
        bold: bool,
    ) {
        self.text_aligned(x, y, w, h, text, size, argb, bold, 0)
    }

    pub fn text_aligned(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        text: &str,
        size: f32,
        argb: u32,
        bold: bool,
        align: i32,
    ) {
        self.text_layout(
            x,
            y,
            w,
            h,
            text,
            size,
            argb,
            bold,
            "Microsoft YaHei UI",
            4096,
            align,
            1,
            3,
        )
    }

    pub fn text_layout(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        text: &str,
        size: f32,
        argb: u32,
        bold: bool,
        font: &str,
        flags: i32,
        halign: i32,
        valign: i32,
        trimming: i32,
    ) {
        if self.layers.is_none() {
            self.native.text_typographic(
                x, y, w, h, text, size, argb, bold, font, flags, halign, valign, trimming,
            );
            return;
        }
        let (rx, ry, rw, rh) = self.transform_rect(x, y, w, h);
        let font_size = size * self.transform.1;
        let pad_x = font_size * 0.25 + 3.0;
        let pad_y = font_size * 0.35 + 3.0;
        self.push_layer(
            (rx - pad_x, ry - pad_y, rx + rw + pad_x, ry + rh + pad_y),
            LayerOp::Text {
                x: rx,
                y: ry,
                w: rw,
                h: rh,
                text: text.to_owned(),
                font: font.to_owned(),
                font_size,
                bold,
                argb,
                flags,
                halign,
                valign,
                trimming,
            },
        );
    }

    pub fn clip_rect(&mut self, x: f32, y: f32, w: f32, h: f32) {
        if self.layers.is_none() {
            self.native.clip_rect(x, y, w, h);
        } else {
            self.clip = Some(self.transform_rect(x, y, w, h));
        }
    }

    pub fn reset_clip(&mut self) {
        self.clip = None;
        self.native.reset_clip();
    }

    pub fn path(
        &mut self,
        data: &[f32],
        x: f32,
        y: f32,
        scale: f32,
        argb: u32,
        stroke: Option<f32>,
    ) {
        if self.layers.is_none() {
            self.native.path_winding(data, x, y, scale, argb, stroke);
            return;
        }
        let mut transformed = Vec::with_capacity(data.len());
        let mut at = 0;
        while at < data.len() {
            let op = data[at] as i32;
            at += 1;
            let n = match op {
                0 | 1 => 2,
                2 => 6,
                3 => 0,
                _ => break,
            };
            if at + n > data.len() {
                break;
            }
            transformed.push(op as f32);
            for pt in data[at..at + n].chunks_exact(2) {
                let (px, py) = self.point(x + pt[0] * scale, y + pt[1] * scale);
                transformed.push(px);
                transformed.push(py);
            }
            at += n;
        }
        let stroke_px = stroke.map(|w| w * scale * self.transform.0.abs());
        let raw_bounds = path_raw_bounds(&transformed, stroke_px);
        self.push_layer(
            raw_bounds,
            LayerOp::Path {
                data: transformed,
                argb,
                stroke: stroke_px,
            },
        );
    }

    pub fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, argb: u32, width: f32) {
        self.polyline(&[(x1, y1), (x2, y2)], argb, width, true);
    }

    pub fn polyline(&mut self, points: &[(f32, f32)], argb: u32, width: f32, round_caps: bool) {
        if self.layers.is_none() {
            self.native.polyline(points, argb, width, round_caps);
            return;
        }
        if points.len() < 2 {
            return;
        }
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        let mut transformed = Vec::with_capacity(points.len());
        for &(x, y) in points {
            let (px, py) = self.point(x, y);
            min_x = min_x.min(px);
            min_y = min_y.min(py);
            max_x = max_x.max(px);
            max_y = max_y.max(py);
            transformed.push((px, py));
        }
        let width_px = width * self.transform.0.abs();
        let pad = width_px * 0.5 + 3.0;
        self.push_layer(
            (min_x - pad, min_y - pad, max_x + pad, max_y + pad),
            LayerOp::Polyline {
                points: transformed,
                argb,
                width: width_px,
                round_caps,
            },
        );
    }

    pub fn ellipse(&mut self, x: f32, y: f32, w: f32, h: f32, argb: u32, stroke: Option<f32>) {
        if self.layers.is_none() {
            self.native.ellipse(x, y, w, h, argb, stroke);
            return;
        }
        let (rx, ry, rw, rh) = self.transform_rect(x, y, w, h);
        let stroke_px = stroke.map(|sw| sw * self.transform.0.abs());
        let pad = stroke_px.unwrap_or(0.0) * 0.5 + 3.0;
        self.push_layer(
            (rx - pad, ry - pad, rx + rw + pad, ry + rh + pad),
            LayerOp::Ellipse {
                x: rx,
                y: ry,
                w: rw,
                h: rh,
                argb,
                stroke: stroke_px,
            },
        );
    }

    pub fn linear_gradient_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        angle: f32,
        colors: &[u32],
        positions: &[f32],
    ) {
        if self.layers.is_none() {
            self.native
                .linear_gradient_rect(x, y, w, h, angle, colors, positions);
            return;
        }
        if colors.len() < 2 || colors.len() != positions.len() {
            return;
        }
        let (rx, ry, rw, rh) = self.transform_rect(x, y, w, h);
        self.push_layer(
            (rx - 2.0, ry - 2.0, rx + rw + 2.0, ry + rh + 2.0),
            LayerOp::LinearGradient {
                x: rx,
                y: ry,
                w: rw,
                h: rh,
                angle,
                colors: colors.to_vec(),
                positions: positions.to_vec(),
            },
        );
    }
}

pub trait PaperSurface: Sized {
    fn kit_path(
        &mut self,
        data: &[f32],
        x: f32,
        y: f32,
        scale: f32,
        color: u32,
        stroke: Option<f32>,
    );
    fn kit_pen_unit(&mut self, unit: i32);
    fn kit_transform(&mut self, x: f32, y: f32, sx: f32, sy: f32, draw: impl FnOnce(&mut Self));
}

impl PaperSurface for NativeCanvas {
    fn kit_path(
        &mut self,
        data: &[f32],
        x: f32,
        y: f32,
        scale: f32,
        color: u32,
        stroke: Option<f32>,
    ) {
        self.path_winding(data, x, y, scale, color, stroke)
    }
    fn kit_pen_unit(&mut self, unit: i32) {
        self.set_pen_unit(unit)
    }
    fn kit_transform(&mut self, x: f32, y: f32, sx: f32, sy: f32, draw: impl FnOnce(&mut Self)) {
        self.with_transform(x, y, sx, sy, draw)
    }
}

impl PaperSurface for Canvas {
    fn kit_path(
        &mut self,
        data: &[f32],
        x: f32,
        y: f32,
        scale: f32,
        color: u32,
        stroke: Option<f32>,
    ) {
        self.path(data, x, y, scale, color, stroke)
    }
    fn kit_pen_unit(&mut self, unit: i32) {
        self.native.set_pen_unit(unit)
    }
    fn kit_transform(&mut self, x: f32, y: f32, sx: f32, sy: f32, draw: impl FnOnce(&mut Self)) {
        let old = self.transform;
        self.transform = (old.0 * sx, old.1 * sy, old.2 + old.0 * x, old.3 + old.1 * y);
        draw(self);
        self.transform = old;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_rect_layer(x: f32, y: f32, w: f32, h: f32, argb: u32) -> Layer {
        Layer::new(
            64,
            64,
            None,
            (x - 2.0, y - 2.0, x + w + 2.0, y + h + 2.0),
            LayerOp::FillRect { x, y, w, h, argb },
        )
    }

    #[test]
    fn unchanged_non_image_layers_do_not_schedule_another_render() {
        let mut surface = Surface::new().unwrap();
        let mut pixels = vec![0; 64 * 64 * 4];
        let mut layer = test_rect_layer(8.0, 8.0, 16.0, 16.0, 0xffff0000);
        assert!(matches!(
            surface
                .render_into(64, 64, vec![layer.clone()], &mut pixels, false)
                .unwrap(),
            FrameDamage::Full
        ));
        let renders = surface.render_count;
        for _ in 0..20 {
            assert!(matches!(
                surface
                    .render_into(64, 64, vec![layer.clone()], &mut pixels, false)
                    .unwrap(),
                FrameDamage::Unchanged
            ));
        }
        assert_eq!(surface.render_count, renders);
        layer = test_rect_layer(32.0, 8.0, 16.0, 16.0, 0xffff0000);
        surface
            .render_into(64, 64, vec![layer.clone()], &mut pixels, false)
            .unwrap();
        assert_eq!(surface.render_count, renders + 1);
        assert_eq!(pixels[(12 * 64 + 12) * 4 + 3], 0);
        assert_eq!(pixels[(12 * 64 + 36) * 4 + 3], 255);

        let mut fresh_destination = vec![255; pixels.len()];
        let mut shared_surface = Surface::new().unwrap();
        shared_surface
            .render(64, 64, vec![layer.clone()], &mut fresh_destination)
            .unwrap();
        fresh_destination.fill(255);
        shared_surface
            .render(64, 64, vec![layer.clone()], &mut fresh_destination)
            .unwrap();
        assert_eq!(fresh_destination, pixels);
        assert_eq!(shared_surface.render_count, 1);

        layer = test_rect_layer(32.0, 8.0, 16.0, 16.0, 0x80800000);
        let damage = surface
            .render_into(64, 64, vec![layer.clone()], &mut pixels, false)
            .unwrap();
        let FrameDamage::Partial(rect) = damage else {
            panic!("a local color change must produce partial damage, got {damage:?}");
        };
        assert!(rect.left > 0 && rect.top > 0 && rect.right < 64 && rect.bottom < 64);
        let offset = (12 * 64 + 36) * 4;
        assert_eq!(&pixels[offset..offset + 4], &[0, 0, 64, 128]);

        pixels.fill(255);
        assert!(matches!(
            surface
                .render_into(64, 64, vec![layer], &mut pixels, true)
                .unwrap(),
            FrameDamage::Full
        ));
        assert_eq!(&pixels[offset..offset + 4], &[0, 0, 64, 128]);
        assert_eq!(&pixels[..4], &[0, 0, 0, 0]);
    }

    #[test]
    fn lines_and_open_polylines_survive_native_composition() {
        let blank = NativeCanvas::new(64, 64).unwrap();
        let mut canvas = Canvas::new(64, 64).unwrap();
        canvas.begin(&blank);
        canvas.line(8.0, 16.0, 56.0, 16.0, 0xff000000, 2.0);
        canvas.polyline(
            &[(8.0, 32.0), (32.0, 40.0), (56.0, 32.0)],
            0xff000000,
            2.0,
            false,
        );
        canvas.finish().unwrap();
        assert_eq!(canvas.pixels[(16 * 64 + 24) * 4 + 3], 255);
        assert!(canvas.pixels[(36 * 64 + 20) * 4 + 3] > 128);
        assert_eq!(
            canvas.pixels[(32 * 64 + 32) * 4 + 3],
            0,
            "an open polyline must not acquire a closing edge"
        );
    }

    #[test]
    fn reused_buffer_matches_fresh_frames_after_moving_and_removing_layers() {
        let blank = NativeCanvas::new(64, 64).unwrap();
        let background = image(&blank);
        let mut reused = Canvas::new(64, 64).unwrap();
        for position in [Some(4.0), Some(32.0), None, Some(12.0)] {
            let mut fresh = Canvas::new(64, 64).unwrap();
            for c in [&mut reused, &mut fresh] {
                c.begin_image(background.clone());
                if let Some(x) = position {
                    c.fill_rect(x, 8.0, 16.0, 16.0, 0x80800000);
                }
                c.finish().unwrap();
            }
            assert_eq!(reused.pixels, fresh.pixels);
        }
    }

    #[test]
    fn authored_paths_keep_coordinates_and_clear_the_previous_frame() {
        let blank = NativeCanvas::new(64, 64).unwrap();
        let mut canvas = Canvas::new(64, 64).unwrap();
        canvas.begin(&blank);
        canvas.path(
            &[0.0, 0.0, 0.0, 1.0, 20.0, 0.0, 1.0, 0.0, 20.0, 3.0],
            12.0,
            10.0,
            1.0,
            0xffff0000,
            None,
        );
        canvas.finish().unwrap();
        let pixel = |x: usize, y: usize| &canvas.pixels[(y * 64 + x) * 4..(y * 64 + x) * 4 + 4];
        assert_eq!(pixel(14, 12), &[0, 0, 255, 255]);
        assert_eq!(pixel(56, 56), &[0, 0, 0, 0]);
        assert_eq!(pixel(2, 2), &[0, 0, 0, 0]);
        canvas.begin(&blank);
        canvas.finish().unwrap();
        assert!(canvas.pixels.iter().all(|p| *p == 0));
    }

    #[test]
    fn partial_repaint_does_not_accumulate_translucent_paths_outside_dirty_region() {
        let mut bg = NativeCanvas::new(128, 128).unwrap();
        bg.fill_rect(0.0, 0.0, 128.0, 128.0, 0xff182028);
        let background = image(&bg);
        let mut reused = Canvas::new(128, 128).unwrap();
        let draw_scene = |c: &mut Canvas, wave_y: f32| {
            c.begin_image(background.clone());
            c.clip_rect(0.0, 24.0, 128.0, 40.0);
            c.path(
                &[0.0, 0.0, wave_y, 1.0, 128.0, wave_y],
                0.0,
                0.0,
                1.0,
                0x46ffffff,
                Some(4.0),
            );
            c.reset_clip();
            c.ellipse(48.0, 88.0, 32.0, 32.0, 0x24ffffff, None);
            c.finish().unwrap();
        };
        for step in 0..40 {
            draw_scene(&mut reused, 32.0 + (step % 16) as f32);
        }
        let mut fresh = Canvas::new(128, 128).unwrap();
        draw_scene(&mut fresh, 32.0 + (39 % 16) as f32);
        assert_eq!(reused.pixels, fresh.pixels);
    }
}
