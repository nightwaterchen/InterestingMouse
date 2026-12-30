use super::{
    distance,
    path::{Kind, Piece},
    Point, Trail, TrailStyle,
};
use crate::platform::{Canvas, Rect};
use std::collections::HashMap;

// Keep the fine strokes legible over both light paper and a dark desktop.
const LINE: u32 = 0x6597c4;
const PCB_TRACE_RGB: u32 = 0x627c85;
const PCB_TRACE: u32 = 0xff00_0000 | PCB_TRACE_RGB;
const PCB_SUB: u32 = 0xdc79_939c;
const PCB_PAD: u32 = 0xffeb_b04b;
const PCB_CORE: u32 = 0xfff5_f2eb;
const PCB_SILK: u32 = 0xf035_ab95;
const PCB_BODY: u32 = 0xff43_545c;

/// Motif tiles are drawn at this multiple of the desktop resolution before
/// they are bent, so resampling does not soften their hairlines.
const TILE_SCALE: f32 = 2.0;

#[derive(Clone, Copy)]
struct Cut {
    at: Point,
    direction: Point,
}

impl Cut {
    fn on(piece: &Piece, distance: f32) -> Self {
        let (at, direction) = piece.point_at(distance);
        Self { at, direction }
    }

    fn allows(self, x: f32, y: f32) -> bool {
        (x - self.at.0) * self.direction.0 + (y - self.at.1) * self.direction.1 >= 0.0
    }
}

/// A motif bent along its spine, in desktop pixels.
struct Art {
    left: i32,
    top: i32,
    width: usize,
    height: usize,
    /// Premultiplied pixels.
    pixels: Vec<u8>,
    /// Distance along the spine for each pixel, used by the retraction cut.
    along: Vec<f32>,
    generation: u64,
}

type ArtKey = (u8, u32, [u32; 4]);

pub(crate) struct Painter {
    tile: Option<Canvas>,
    art: HashMap<ArtKey, Art>,
    generation: u64,
    line_rgb: u32,
}

impl Default for Painter {
    fn default() -> Self {
        Self {
            tile: None,
            art: HashMap::new(),
            generation: 0,
            line_rgb: LINE,
        }
    }
}

impl Painter {
    pub(crate) fn set_line_color(&mut self, color: super::TrailLineColor) -> bool {
        let next = color.rgb();
        if self.line_rgb == next {
            return false;
        }
        self.line_rgb = next;
        true
    }

    pub(crate) fn draw(
        &mut self,
        canvas: &mut Canvas,
        origin: (i32, i32),
        trail: &Trail,
        style: TrailStyle,
    ) -> Result<(), String> {
        let clear = Rect {
            left: 0,
            top: 0,
            right: canvas.width as i32,
            bottom: canvas.height as i32,
        };
        self.draw_into(
            &mut canvas.pixels,
            canvas.width,
            canvas.height,
            Some(clear),
            origin,
            trail,
            style,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_into(
        &mut self,
        pixels: &mut [u8],
        width: u32,
        height: u32,
        clear: Option<Rect>,
        origin: (i32, i32),
        trail: &Trail,
        style: TrailStyle,
    ) -> Result<(), String> {
        if let Some(rect) = clear {
            clear_region(pixels, width, height, rect);
        }
        self.generation = self.generation.wrapping_add(1);
        for stroke in &trail.strokes {
            let cut = stroke
                .cut
                .zip(stroke.pieces.front())
                .map(|(at, piece)| Cut::on(piece, at));
            let mut distance_from_cut = -stroke.cut.unwrap_or_default();
            for (index, piece) in stroke.pieces.iter().enumerate() {
                // Clip adjoining round caps, but leave later passes through this
                // location alone when the user's path loops back.
                let clip = cut.filter(|_| distance_from_cut < 3.0 * piece.scale);
                if style == TrailStyle::Sparks {
                    SparkBrush {
                        pixels,
                        width,
                        height,
                        origin,
                        scale: piece.scale,
                        cut: cut.filter(|_| distance_from_cut < super::SPARK_PAD * piece.scale),
                    }
                    .draw(piece, stroke.last_motion);
                    distance_from_cut += piece.length();
                    continue;
                }
                match piece.kind {
                    Kind::Stroke => {
                        stroke_piece(
                            pixels,
                            width,
                            height,
                            origin,
                            piece,
                            style,
                            self.line_rgb,
                            clip,
                        );
                    }
                    Kind::Motif(seed) => {
                        // The front motif is cut along its own bend.
                        let along = stroke.cut.filter(|_| index == 0);
                        self.draw_motif(
                            pixels, width, height, origin, piece, style, seed, clip, along,
                        )?;
                    }
                }
                distance_from_cut += piece.length();
            }
        }
        let generation = self.generation;
        self.art.retain(|_, art| art.generation == generation);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_motif(
        &mut self,
        pixels: &mut [u8],
        width: u32,
        height: u32,
        origin: (i32, i32),
        piece: &Piece,
        style: TrailStyle,
        seed: u32,
        clip: Option<Cut>,
        along: Option<f32>,
    ) -> Result<(), String> {
        let bits = |p: Point| [p.0.to_bits(), p.1.to_bits()];
        let (from, to) = (bits(piece.from), bits(piece.to));
        let key = (style as u8, seed, [from[0], from[1], to[0], to[1]]);
        if !self.art.contains_key(&key) {
            let art = self.bend(piece, style, seed)?;
            self.art.insert(key, art);
        }
        let art = self.art.get_mut(&key).unwrap();
        art.generation = self.generation;
        let x = art.left - origin.0;
        let y = art.top - origin.1;
        for row in (-y).max(0)..(art.height as i32).min(height as i32 - y) {
            for col in (-x).max(0)..(art.width as i32).min(width as i32 - x) {
                let index = row as usize * art.width + col as usize;
                let source = &art.pixels[index * 4..index * 4 + 4];
                let alpha = u32::from(source[3]);
                if alpha == 0 {
                    continue;
                }
                let erased = match along {
                    Some(cut) => art.along[index] < cut,
                    None => clip.is_some_and(|cut| {
                        !cut.allows(
                            (art.left + col) as f32 + 0.5,
                            (art.top + row) as f32 + 0.5,
                        )
                    }),
                };
                if erased {
                    continue;
                }
                let dst = ((y + row) as usize * width as usize + (x + col) as usize) * 4;
                let inv = 255 - alpha;
                let out_a = (alpha + (u32::from(pixels[dst + 3]) * inv + 127) / 255).min(255);
                for c in 0..3 {
                    pixels[dst + c] = (u32::from(source[c]).min(alpha)
                        + (u32::from(pixels[dst + c]) * inv + 127) / 255)
                        .min(out_a) as u8;
                }
                pixels[dst + 3] = out_a as u8;
            }
        }
        Ok(())
    }

    /// Draws the motif straight, then maps every desktop pixel near the spine
    /// back onto the straight drawing by its distance along and across the
    /// spine. Shapes keep their proportions while the rail follows the curve.
    fn bend(&mut self, piece: &Piece, style: TrailStyle, seed: u32) -> Result<Art, String> {
        let scale = piece.scale;
        let length = piece.length().max(0.001);
        let pad = 23.0 * scale;
        let tile_width = ((length + 2.0 * pad) * TILE_SCALE).ceil() as u32 + 2;
        let tile_height = (2.0 * pad * TILE_SCALE).ceil() as u32 + 2;
        if self
            .tile
            .as_ref()
            .is_none_or(|c| c.width < tile_width || c.height < tile_height)
        {
            let (old_w, old_h) = self.tile.as_ref().map_or((0, 0), |c| (c.width, c.height));
            self.tile = Some(Canvas::new(
                tile_width.max(old_w).next_multiple_of(32),
                tile_height.max(old_h).next_multiple_of(32),
            )?);
        }
        let tile = self.tile.as_mut().unwrap();
        tile.clear(0);
        tile.set_pen_unit(0);
        // Motif units run 0..32 along the piece and one unit per DPI step across it.
        tile.with_matrix(
            [
                length / 32.0 * TILE_SCALE,
                0.0,
                0.0,
                scale * TILE_SCALE,
                pad * TILE_SCALE,
                pad * TILE_SCALE,
            ],
            |canvas| match style {
                TrailStyle::Circuit => circuit(canvas, seed),
                TrailStyle::Sparks | TrailStyle::Line => unreachable!(),
            },
        );
        tile.flush();

        let fallback = [piece.from, piece.to];
        let spine = piece.spine.as_deref().unwrap_or(&fallback);
        let mut segments = Vec::with_capacity(spine.len().saturating_sub(1));
        let mut walked = 0.0;
        for pair in spine.windows(2) {
            let seg = distance(pair[0], pair[1]);
            if seg > 1e-4 {
                segments.push((pair[0], pair[1], walked, seg));
                walked += seg;
            }
        }
        let bounds = piece.bounds(style);
        let width = (bounds.right - bounds.left).max(1) as usize;
        let height = (bounds.bottom - bounds.top).max(1) as usize;
        let mut pixels = vec![0; width * height * 4];
        let mut along = vec![0.0; width * height];
        for row in 0..height {
            let py = (bounds.top + row as i32) as f32 + 0.5;
            for col in 0..width {
                let px = (bounds.left + col as i32) as f32 + 0.5;
                let Some((u, v)) = nearest_on_spine(&segments, (px, py), length, pad) else {
                    continue;
                };
                let index = row * width + col;
                along[index] = u;
                let tx = (pad + u) * TILE_SCALE - 0.5;
                let ty = (pad + v) * TILE_SCALE - 0.5;
                let sample = bilinear(tile, tx, ty);
                if sample[3] != 0 {
                    pixels[index * 4..index * 4 + 4].copy_from_slice(&sample);
                }
            }
        }
        Ok(Art {
            left: bounds.left,
            top: bounds.top,
            width,
            height,
            pixels,
            along,
            generation: self.generation,
        })
    }
}

fn clear_region(pixels: &mut [u8], width: u32, height: u32, rect: Rect) {
    let left = rect.left.clamp(0, width as i32) as usize;
    let right = rect.right.clamp(0, width as i32) as usize;
    let top = rect.top.clamp(0, height as i32) as usize;
    let bottom = rect.bottom.clamp(0, height as i32) as usize;
    if left >= right || top >= bottom {
        return;
    }
    let stride = width as usize * 4;
    if left == 0 && right == width as usize {
        pixels[top * stride..bottom * stride].fill(0);
    } else {
        for row in top..bottom {
            let start = row * stride + left * 4;
            let end = row * stride + right * 4;
            pixels[start..end].fill(0);
        }
    }
}

/// Projects `point` onto the curved spine; pixels beyond the ends stay empty so
/// adjacent motifs meet cleanly without doubling their shared joint.
fn nearest_on_spine(
    segments: &[(Point, Point, f32, f32)],
    point: Point,
    length: f32,
    limit: f32,
) -> Option<(f32, f32)> {
    let mut best = (limit * limit, 0.0, 0.0, false);
    let last = segments.len().saturating_sub(1);
    for (i, &(a, b, start, seg)) in segments.iter().enumerate() {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let raw_t = ((point.0 - a.0) * dx + (point.1 - a.1) * dy) / (seg * seg);
        if (i == 0 && raw_t < -0.5 / seg) || (i == last && raw_t > 1.0 + 0.5 / seg) {
            continue;
        }
        let t = raw_t.clamp(0.0, 1.0);
        let closest = (a.0 + dx * t, a.1 + dy * t);
        let d2 = (point.0 - closest.0).powi(2) + (point.1 - closest.1).powi(2);
        if d2 < best.0 {
            let signed = ((point.1 - closest.1) * dx - (point.0 - closest.0) * dy) / seg;
            let across = d2.sqrt().copysign(signed);
            best = (d2, (start + seg * t).clamp(0.0, length), across, true);
        }
    }
    best.3.then_some((best.1, best.2))
}

fn bilinear(canvas: &Canvas, x: f32, y: f32) -> [u8; 4] {
    let (x0, y0) = (x.floor() as i32, y.floor() as i32);
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let mut sum = [0.0f32; 4];
    for (ox, oy, weight) in [
        (0, 0, (1.0 - fx) * (1.0 - fy)),
        (1, 0, fx * (1.0 - fy)),
        (0, 1, (1.0 - fx) * fy),
        (1, 1, fx * fy),
    ] {
        let (px, py) = (x0 + ox, y0 + oy);
        if px < 0 || py < 0 || px >= canvas.width as i32 || py >= canvas.height as i32 {
            continue;
        }
        let i = (py as usize * canvas.width as usize + px as usize) * 4;
        for (channel, &value) in sum.iter_mut().zip(&canvas.pixels[i..i + 4]) {
            *channel += f32::from(value) * weight;
        }
    }
    let mut px = sum.map(|value| value.round().clamp(0.0, 255.0) as u8);
    for c in 0..3 {
        px[c] = px[c].min(px[3]);
    }
    px
}

#[allow(clippy::too_many_arguments)]
fn stroke_piece(
    pixels: &mut [u8],
    width: u32,
    height: u32,
    origin: (i32, i32),
    piece: &Piece,
    style: TrailStyle,
    line_rgb: u32,
    cut: Option<Cut>,
) {
    let dx = piece.to.0 - piece.from.0;
    let dy = piece.to.1 - piece.from.1;
    let length_squared = dx * dx + dy * dy;
    let (rgb, radius) = match style {
        TrailStyle::Line => (line_rgb, 2.15),
        TrailStyle::Circuit => (PCB_TRACE_RGB, 0.70),
        TrailStyle::Sparks => unreachable!(),
    };
    let radius = radius * piece.scale;
    let bounds = piece.bounds(style);
    let left = (bounds.left - origin.0).max(0);
    let top = (bounds.top - origin.1).max(0);
    let right = (bounds.right - origin.0).min(width as i32);
    let bottom = (bounds.bottom - origin.1).min(height as i32);
    for y in top..bottom {
        for x in left..right {
            let px = (origin.0 + x) as f32 + 0.5;
            let py = (origin.1 + y) as f32 + 0.5;
            if cut.is_some_and(|cut| !cut.allows(px, py)) {
                continue;
            }
            let ox = px - piece.from.0;
            let oy = py - piece.from.1;
            let t = if length_squared > 1e-8 {
                ((ox * dx + oy * dy) / length_squared).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let coverage = (radius + 0.5 - (ox - dx * t).hypot(oy - dy * t)).clamp(0.0, 1.0);
            let alpha = (coverage * 255.0).round() as u16;
            let offset = (y as usize * width as usize + x as usize) * 4;
            let pixel = &mut pixels[offset..offset + 4];
            // A shared cap should have the same coverage as the rest of a stroke.
            if alpha > u16::from(pixel[3]) {
                pixel.copy_from_slice(&[
                    ((rgb & 255) as u16 * alpha / 255) as u8,
                    (((rgb >> 8) & 255) as u16 * alpha / 255) as u8,
                    (((rgb >> 16) & 255) as u16 * alpha / 255) as u8,
                    alpha as u8,
                ]);
            }
        }
    }
}

pub(super) fn mix(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^ (x >> 16)
}

fn unit(hash: u32, shift: u32) -> f32 {
    ((hash >> shift) & 0xff) as f32 / 255.0
}

fn wire(canvas: &mut Canvas, points: &[Point], ink: u32, width: f32) {
    canvas.polyline(points, ink, width, true);
}

fn track(canvas: &mut Canvas, from: f32, to: f32, ink: u32) {
    wire(canvas, &[(from, 0.0), (to, 0.0)], ink, 1.38);
}

/// Plated PCB via: gold annular ring, slate border, drilled light core.
fn pcb_via(canvas: &mut Canvas, x: f32, y: f32, outer: f32) {
    canvas.ellipse(
        x - outer,
        y - outer,
        outer * 2.0,
        outer * 2.0,
        PCB_PAD,
        None,
    );
    canvas.ellipse(
        x - outer,
        y - outer,
        outer * 2.0,
        outer * 2.0,
        PCB_TRACE,
        Some(0.85),
    );
    let drill = (outer * 0.42).max(0.45);
    canvas.ellipse(
        x - drill,
        y - drill,
        drill * 2.0,
        drill * 2.0,
        PCB_CORE,
        None,
    );
}

/// Rectangular gold SMD land with crisp copper outline.
fn pcb_pad(canvas: &mut Canvas, cx: f32, cy: f32, w: f32, h: f32) {
    let (x0, y0) = (cx - w * 0.5, cy - h * 0.5);
    canvas.fill_rect(x0, y0, w, h, PCB_PAD);
    canvas.polygon(
        &[(x0, y0), (x0 + w, y0), (x0 + w, y0 + h), (x0, y0 + h)],
        PCB_TRACE,
        Some(0.75),
    );
}

/// Chamfered octagonal/diamond fiducial pad so PCB landmarks vary in shape and scale.
fn pcb_oct_pad(canvas: &mut Canvas, cx: f32, cy: f32, r: f32) {
    let c = r * 0.45;
    let pts = [
        (cx - r, cy - c),
        (cx - c, cy - r),
        (cx + c, cy - r),
        (cx + r, cy - c),
        (cx + r, cy + c),
        (cx + c, cy + r),
        (cx - c, cy + r),
        (cx - r, cy + c),
    ];
    canvas.polygon(&pts, PCB_PAD, None);
    canvas.polygon(&pts, PCB_TRACE, Some(0.75));
}

/// Original micro-PCB copper routing with 45-degree chamfers, differential pairs,
/// asymmetric SOT/SMD footprints, plated vias and breathing trace spans.
fn circuit(canvas: &mut Canvas, seed: u32) {
    let h = mix(seed);
    let h2 = mix(seed ^ 0x9e37_79b9);
    let side = if h & 1 == 0 { 1.0 } else { -1.0 };
    let shift = (unit(h, 1) - 0.5) * 2.6;

    match (h >> 9) % 8 {
        // 0: 45-degree chamfered differential trace pair with micro-via transitions
        0 => {
            let y = (3.4 + unit(h, 12) * 1.6) * side;
            let x1 = (4.8 + shift).clamp(3.0, 7.2);
            let x2 = x1 + y.abs();
            let x3 = (22.5 + shift * 0.6).clamp(19.5, 24.5);
            let x4 = (x3 + y.abs()).min(29.2);
            wire(
                canvas,
                &[
                    (0.0, 0.0),
                    (x1, 0.0),
                    (x2, y),
                    (x3, y),
                    (x4, 0.0),
                    (32.0, 0.0),
                ],
                PCB_TRACE,
                1.38,
            );
            let inner_y = y + 2.0 * side;
            wire(
                canvas,
                &[
                    (x1 + 1.2, 1.8 * side),
                    (x2 + 0.6, inner_y),
                    (x3 - 0.6, inner_y),
                    (x4 - 1.2, 1.8 * side),
                ],
                PCB_SUB,
                0.9,
            );
            pcb_via(canvas, x1 + 1.2, 1.8 * side, 1.15);
            pcb_via(canvas, x4 - 1.2, 1.8 * side, 1.15);
        }
        // 1: Split SMD decoupler / air-gap coupler pads with asymmetric silkscreen marker
        1 => {
            let cx = 16.0 + shift * 0.7;
            let gap = 1.9;
            track(canvas, 0.0, cx - gap - 1.5, PCB_TRACE);
            track(canvas, cx + gap + 1.5, 32.0, PCB_TRACE);
            pcb_pad(canvas, cx - gap - 0.9, 0.0, 2.2, 4.6);
            pcb_pad(canvas, cx + gap + 0.9, 0.0, 2.2, 4.6);
            // Silkscreen courtyard bracket on one side only (keeps the centre isolation gap clear)
            let sy = 4.2 * side;
            wire(
                canvas,
                &[
                    (cx - 4.4, sy * 0.55),
                    (cx - 4.4, sy),
                    (cx + 4.4, sy),
                    (cx + 4.4, sy * 0.55),
                ],
                PCB_SILK,
                0.85,
            );
        }
        // 2: Asymmetric 3-lead SOT-23 transistor package offset beside the main trunk
        2 => {
            track(canvas, 0.0, 32.0, PCB_TRACE);
            let cx = 15.8 + shift;
            let py = 6.8 * side;
            // Two source/gate 45-degree leads tapping the trunk, one drain stub outward
            wire(
                canvas,
                &[(cx - 5.2, 0.0), (cx - 2.6, 2.6 * side), (cx - 2.2, py - 1.6 * side)],
                PCB_TRACE,
                1.0,
            );
            wire(
                canvas,
                &[(cx + 5.2, 0.0), (cx + 2.6, 2.6 * side), (cx + 2.2, py - 1.6 * side)],
                PCB_TRACE,
                1.0,
            );
            wire(
                canvas,
                &[(cx, py + 1.8 * side), (cx + 2.2, py + 4.0 * side)],
                PCB_SUB,
                0.95,
            );
            pcb_pad(canvas, cx - 2.2, py - 1.7 * side, 1.6, 1.5);
            pcb_pad(canvas, cx + 2.2, py - 1.7 * side, 1.6, 1.5);
            pcb_pad(canvas, cx, py + 1.8 * side, 1.8, 1.5);
            pcb_via(canvas, cx + 2.4, py + 4.2 * side, 1.2);
            let (bx, by) = (cx - 3.9, py - 1.5);
            canvas.fill_rect(bx, by, 7.8, 3.0, PCB_BODY);
            wire(
                canvas,
                &[(bx + 0.9, py), (bx + 2.3, py)],
                PCB_SILK,
                0.95,
            );
        }
        // 3: High-speed unequal chamfered serpentine delay line
        3 => {
            let a = (3.8 + unit(h, 16) * 1.5) * side;
            let b = -(2.2 + unit(h2, 4) * 1.3) * side;
            let x0 = (4.2 + shift * 0.5).clamp(2.8, 5.8);
            wire(
                canvas,
                &[
                    (0.0, 0.0),
                    (x0, 0.0),
                    (x0 + 2.6, a),
                    (x0 + 8.4, a),
                    (x0 + 11.0, 0.0),
                    (x0 + 13.0, b),
                    (x0 + 16.8, b),
                    (x0 + 18.8, 0.0),
                    (32.0, 0.0),
                ],
                PCB_TRACE,
                1.32,
            );
            pcb_oct_pad(canvas, x0 + 14.9, -b * 1.65, 1.35);
        }
        // 4: Dual plated-via layer-swap bridge with inner-layer silkscreen trace
        4 => {
            let v1 = (8.4 + shift * 0.6).clamp(6.8, 10.2);
            let v2 = (23.6 + shift * 0.6).clamp(21.8, 25.4);
            let by = (3.5 + unit(h2, 8) * 1.4) * side;
            track(canvas, 0.0, v1, PCB_TRACE);
            track(canvas, v2, 32.0, PCB_TRACE);
            wire(
                canvas,
                &[(v1, 0.0), (v1 + 3.4, by), (v2 - 3.4, by), (v2, 0.0)],
                PCB_SILK,
                1.22,
            );
            wire(
                canvas,
                &[(v1 + 1.8, -0.4 * side), (v2 - 1.8, -0.4 * side)],
                PCB_SUB,
                0.8,
            );
            pcb_via(canvas, v1, 0.0, 1.9);
            pcb_via(canvas, v2, 0.0, 1.65);
        }
        // 5: 45-degree bus fan-out with staggered branch lengths and mixed pad shapes
        5 => {
            track(canvas, 0.0, 32.0, PCB_TRACE);
            let b1 = (7.5 + shift * 0.6).clamp(5.5, 9.8);
            let b2 = b1 + 5.2 + unit(h, 20) * 2.4;
            let len1 = 6.2 + unit(h2, 10) * 3.4;
            let len2 = 3.6 + unit(h2, 18) * 2.2;
            wire(
                canvas,
                &[
                    (b1, 0.0),
                    (b1 + len1 * 0.72, len1 * 0.72 * side),
                    (b1 + len1 * 0.72 + 2.8, len1 * 0.72 * side),
                ],
                PCB_TRACE,
                1.05,
            );
            pcb_pad(
                canvas,
                b1 + len1 * 0.72 + 3.4,
                len1 * 0.72 * side,
                2.2,
                1.9,
            );
            wire(
                canvas,
                &[(b2, 0.0), (b2 + len2 * 0.75, len2 * 0.75 * side)],
                PCB_SUB,
                0.95,
            );
            pcb_via(canvas, b2 + len2 * 0.75, len2 * 0.75 * side, 1.3);
        }
        // 6: Inline SMD resistor/inductor chip bridged cleanly across gold lands
        6 => {
            let cx = 16.0 + shift * 0.8;
            let half = 3.8 + unit(h2, 2) * 1.1;
            track(canvas, 0.0, cx - half, PCB_TRACE);
            track(canvas, cx + half, 32.0, PCB_TRACE);
            pcb_pad(canvas, cx - half + 0.7, 0.0, 2.1, 3.6);
            pcb_pad(canvas, cx + half - 0.7, 0.0, 2.1, 3.6);
            canvas.fill_rect(cx - half + 1.3, -1.65, (half - 1.3) * 2.0, 3.3, PCB_BODY);
            wire(
                canvas,
                &[(cx - 1.1, -0.7), (cx + 0.5, 0.7)],
                PCB_SILK,
                0.9,
            );
        }
        // 7: Breathing sparse copper span — subtle chamfer jog + lone fiducial mark
        _ => {
            let jog = (1.8 + unit(h, 16) * 1.1) * side;
            let x1 = (9.0 + shift).clamp(6.5, 11.5);
            wire(
                canvas,
                &[
                    (0.0, 0.0),
                    (x1, 0.0),
                    (x1 + 2.2, jog),
                    (x1 + 10.4, jog),
                    (x1 + 12.6, 0.0),
                    (32.0, 0.0),
                ],
                PCB_TRACE,
                1.35,
            );
            if h2 & 2 != 0 {
                let fx = x1 + 6.3;
                let fy = -3.6 * side;
                wire(canvas, &[(fx - 1.2, fy), (fx + 1.2, fy)], PCB_SILK, 0.8);
                wire(canvas, &[(fx, fy - 1.2), (fx, fy + 1.2)], PCB_SILK, 0.8);
            }
        }
    }

    // Occasional short 45-degree test stub on the opposite side for organic asymmetry
    if (h2 >> 24) % 5 == 0 {
        let sx = if h2 & 0x100 != 0 { 6.2 } else { 25.4 };
        let dir = if sx < 16.0 { 1.0 } else { -1.0 };
        let sy = -side * (4.2 + unit(h2, 12) * 2.4);
        wire(
            canvas,
            &[(sx, 0.0), (sx + dir * sy.abs(), sy)],
            PCB_SUB,
            0.92,
        );
        pcb_oct_pad(canvas, sx + dir * sy.abs(), sy, 1.3);
    }
}

/// Each committed span uses the portal tip's original emission sequence. Its
/// local tangent and birth time stay fixed as the pointer turns away.
struct SparkBrush<'a> {
    pixels: &'a mut [u8],
    width: u32,
    height: u32,
    origin: (i32, i32),
    scale: f32,
    cut: Option<Cut>,
}

impl SparkBrush<'_> {
    fn draw(&mut self, piece: &Piece, now: std::time::Duration) {
        use crate::pointer::portal::paint::{emission, motion};
        let age = now.saturating_sub(piece.end_at).as_secs_f64();
        let heat = (1.0 - age as f32 / 0.79).clamp(0.0, 1.0);
        let line = [piece.from, piece.to];
        for pair in piece.spine.as_deref().unwrap_or(&line).windows(2) {
            self.streak(pair[0], pair[1], 0.40 + 0.53 * heat, 0.26 + 0.74 * heat);
        }
        let Kind::Motif(seed) = piece.kind else {
            return;
        };
        if age >= 0.56 {
            return;
        }
        for i in 0..(4 + seed as usize % 5) {
            let e = emission(i, seed as i32);
            let life = 0.22 + 0.34 * unit(mix(seed ^ i as u32), 8) as f64;
            if age >= life {
                continue;
            }
            let t = age / life;
            let fade = (1.0 - super::ease(t as f32)) * e[6] as f32;
            let (spawn, tangent) = piece.point_at(piece.length() * (e[0] as f32 - 0.23));
            let len = tangent.0.hypot(tangent.1).max(0.001);
            let (tx, ty) = (tangent.0 / len, tangent.1 / len);
            let side = if (seed as usize ^ i) & 1 == 0 {
                -1.0
            } else {
                1.0
            };
            let flight = motion(t) as f32;
            let travel = self.scale * flight;
            let back = e[3] as f32 * 0.25 * travel;
            let spread = side * (e[1] as f32 * 0.80 * self.scale + e[2] as f32 * 0.42 * travel);
            let drop = e[4] as f32 * 0.20 * travel * flight;
            let (dx, dy) = (-tx * back - ty * spread, -ty * back + tx * spread + drop);
            let head = (spawn.0 + dx, spawn.1 + dy);
            let length = e[5] as f32 * self.scale * fade.sqrt();
            let fraction = (length / dx.hypot(dy).max(0.001)).min(1.0);
            let tail = (head.0 - dx * fraction, head.1 - dy * fraction);
            self.streak(tail, head, 0.22 + e[7] as f32 * 0.15, fade);
        }
    }

    // Draw the amber halo and the hot core together, only inside this streak.
    fn streak(&mut self, a: Point, b: Point, core: f32, energy: f32) {
        use crate::pointer::portal::paint::blend;
        let radius = (core + 1.85) * self.scale;
        let pad = radius.ceil() as i32 + 1;
        let left = (a.0.min(b.0).floor() as i32 - self.origin.0 - pad).max(0);
        let top = (a.1.min(b.1).floor() as i32 - self.origin.1 - pad).max(0);
        let right = (a.0.max(b.0).ceil() as i32 - self.origin.0 + pad).min(self.width as i32);
        let bottom = (a.1.max(b.1).ceil() as i32 - self.origin.1 + pad).min(self.height as i32);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let inv = 1.0 / (dx * dx + dy * dy).max(0.0001);
        for y in top..bottom {
            for x in left..right {
                let px = (self.origin.0 + x) as f32 + 0.5;
                let py = (self.origin.1 + y) as f32 + 0.5;
                if self.cut.is_some_and(|cut| !cut.allows(px, py)) {
                    continue;
                }
                let (ox, oy) = (px - a.0, py - a.1);
                let u = ((ox * dx + oy * dy) * inv).clamp(0.0, 1.0);
                let (ex, ey) = (ox - dx * u, oy - dy * u);
                let d2 = ex * ex + ey * ey;
                if d2 >= radius * radius {
                    continue;
                }
                let d = d2.sqrt();
                let halo = ((radius - d) / (1.85 * self.scale)).min(1.0);
                let hot = (core * self.scale + 0.5 - d).clamp(0.0, 1.0);
                let index = (y as usize * self.width as usize + x as usize) * 4;
                blend(self.pixels, index, 0xff5303, (172.0 * energy * halo) as u32);
                blend(self.pixels, index, 0xffe591, (248.0 * energy * hot) as u32);
            }
        }
    }
}
