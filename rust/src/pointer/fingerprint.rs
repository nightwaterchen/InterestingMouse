//! Original colour hash, normalized silhouette, CSS magnifier and divider matching.
//! Callers own native cursor capture and handle-identity validation.
use super::{CursorKind, PointerFrame};
use std::ffi::c_void;
pub const BACKGROUND: u32 = 0xfff111fb;
const SIZE: usize = 24;
const MAGNIFIER: [u64; 9] = [
    0x0F80000000000000,
    0xF8007FF0003FE000,
    0x01FFFC00FFF800FF,
    0xFFFC01FFFC01FFFC,
    0xF800FFF801FFFC01,
    0x03FFE001FFF000FF,
    0x00000F000003CF80,
    0x003C00003E00001F,
    0x0000000000001800,
];
#[derive(Clone, Debug)]
pub struct Fingerprint {
    pub hash: u64,
    pub signature: Vec<u8>,
    pub axis: CursorKind,
}
pub fn framework_references() -> Vec<(CursorKind, Fingerprint)> {
    crate::bundled_assets::FRAMEWORK_FINGERPRINTS
        .iter()
        .map(|&(kind, hash, signature, axis)| {
            (
                CursorKind::from_index(kind).unwrap(),
                Fingerprint {
                    hash,
                    signature: signature.to_vec(),
                    axis: CursorKind::from_index(axis).unwrap(),
                },
            )
        })
        .collect()
}
impl Fingerprint {
    pub fn matches(&self, other: &Self) -> bool {
        self.hash == other.hash || distance(&self.signature, &other.signature) <= 12.0
    }
}
pub fn distance(a: &[u8], b: &[u8]) -> f64 {
    if a.len() != b.len() || a.is_empty() {
        f64::INFINITY
    } else {
        a.iter()
            .zip(b)
            .map(|(a, b)| a.abs_diff(*b) as u64)
            .sum::<u64>() as f64
            / a.len() as f64
    }
}
pub fn chromium_magnifier(signature: &[u8]) -> bool {
    if signature.len() != SIZE * SIZE {
        return false;
    }
    let mut differences = 0;
    for (chunk, &reference) in signature.chunks_exact(64).zip(&MAGNIFIER) {
        let mut occupied = 0u64;
        for (i, &pixel) in chunk.iter().enumerate() {
            if pixel >= 100 {
                occupied |= 1 << i
            }
        }
        differences += (occupied ^ reference).count_ones();
        if differences > 24 {
            return false;
        }
    }
    true
}
#[link(name = "gdiplus")]
extern "system" {
    fn GdipSetPixelOffsetMode(graphics: *mut c_void, mode: i32) -> i32;
    fn GdipSetInterpolationMode(graphics: *mut c_void, mode: i32) -> i32;
    fn GdipDrawImageRectRectI(
        graphics: *mut c_void,
        image: *mut c_void,
        dx: i32,
        dy: i32,
        dw: i32,
        dh: i32,
        sx: i32,
        sy: i32,
        sw: i32,
        sh: i32,
        unit: i32,
        attributes: *mut c_void,
        callback: *const c_void,
        data: *mut c_void,
    ) -> i32;
}
fn bounds(pixels: &[u32], width: usize, height: usize, background: u32) -> Option<[usize; 4]> {
    let (mut left, mut top, mut right, mut bottom) = (width, height, 0, 0);
    let mut any = false;
    for y in 0..height {
        for x in 0..width {
            if pixels[y * width + x] != background {
                any = true;
                left = left.min(x);
                top = top.min(y);
                right = right.max(x);
                bottom = bottom.max(y);
            }
        }
    }
    any.then_some([left, top, right + 1, bottom + 1])
}
/// Pixels are top-down ARGB words from the 48x48, 32px DrawIconEx pipeline.
pub fn from_argb(pixels: &[u32], width: usize, height: usize) -> Result<Fingerprint, String> {
    if width == 0 || height == 0 || pixels.len() != width * height {
        return Err("Invalid cursor fingerprint pixels".into());
    }
    let hash = pixels.iter().fold(14695981039346656037u64, |h, &p| {
        (h ^ p as u64).wrapping_mul(1099511628211)
    });
    let mut signature = vec![0; SIZE * SIZE];
    if let Some([left, top, right, bottom]) = bounds(pixels, width, height, BACKGROUND) {
        let (sw, sh) = (right - left, bottom - top);
        let scale = (20.0f32 / sw as f32).min(20.0 / sh as f32);
        let (dw, dh) = (
            ((sw as f32 * scale).round_ties_even() as i32).max(1),
            ((sh as f32 * scale).round_ties_even() as i32).max(1),
        );
        let (dx, dy) = ((24 - dw) / 2, (24 - dh) / 2);
        let source = PointerFrame {
            width: width as u32,
            height: height as u32,
            pixels: pixels.iter().flat_map(|p| p.to_le_bytes()).collect(),
            hotspot_x: 0,
            hotspot_y: 0,
        };
        let mut normalized = PointerFrame {
            width: 24,
            height: 24,
            pixels: BACKGROUND.to_le_bytes().repeat(SIZE * SIZE),
            hotspot_x: 0,
            hotspot_y: 0,
        };
        super::music::with_graphics(&mut normalized, |g| {
            let bitmap = super::music::bitmap(&source)?;
            unsafe {
                GdipSetPixelOffsetMode(g, 2);
                GdipSetInterpolationMode(g, 7);
                let status = GdipDrawImageRectRectI(
                    g,
                    bitmap.0,
                    dx,
                    dy,
                    dw,
                    dh,
                    left as i32,
                    top as i32,
                    sw as i32,
                    sh as i32,
                    2,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                );
                if status != 0 {
                    return Err(format!("Normalize cursor fingerprint GDI+: {status}"));
                }
            }
            Ok(())
        })?;
        for (dst, p) in signature.iter_mut().zip(normalized.pixels.chunks_exact(4)) {
            *dst = p[2]
                .abs_diff(241)
                .max(p[1].abs_diff(17))
                .max(p[0].abs_diff(251));
        }
    }
    Ok(Fingerprint {
        hash,
        signature,
        axis: axis_divider(pixels, width, height),
    })
}
/// More specific silhouettes precede the link hand they contain, as in the source.
pub fn classify(candidate: &Fingerprint, references: &[(CursorKind, Fingerprint)]) -> CursorKind {
    let matches = |kind| {
        references
            .iter()
            .any(|(k, f)| *k == kind && candidate.matches(f))
    };
    for kind in [
        CursorKind::LocationSelect,
        CursorKind::PersonSelect,
        CursorKind::Magnifier,
        CursorKind::Handwriting,
        CursorKind::Cross,
        CursorKind::Help,
        CursorKind::No,
        CursorKind::UpArrow,
        CursorKind::Busy,
        CursorKind::BackgroundBusy,
        CursorKind::CustomLink,
    ] {
        if matches(kind)
            || (kind == CursorKind::Magnifier && chromium_magnifier(&candidate.signature))
        {
            return kind;
        }
    }
    if let Some(kind) = CursorKind::from_pixel_hash(candidate.hash) {
        if kind.is_wheel() {
            return kind;
        }
    }
    for kind in super::KINDS.into_iter().filter(|k| k.is_wheel()).chain([
        CursorKind::SplitWe,
        CursorKind::SplitNs,
        CursorKind::ResizeWe,
        CursorKind::ResizeNs,
    ]) {
        if matches(kind) {
            return kind;
        }
    }
    if let Some(kind) = CursorKind::from_pixel_hash(candidate.hash) {
        if kind.is_grab() {
            return kind;
        }
    }
    let grab = |kind| {
        references
            .iter()
            .filter(|(k, _)| *k == kind)
            .map(|(_, f)| {
                if candidate.hash == f.hash {
                    0.0
                } else {
                    distance(&candidate.signature, &f.signature)
                }
            })
            .fold(f64::INFINITY, f64::min)
    };
    let (open, closed) = (grab(CursorKind::Grab), grab(CursorKind::Grabbing));
    if open.min(closed) <= 12.0 {
        return if closed < open {
            CursorKind::Grabbing
        } else {
            CursorKind::Grab
        };
    }
    candidate.axis
}
pub fn axis_divider(pixels: &[u32], width: usize, height: usize) -> CursorKind {
    if width == 0 || height == 0 || pixels.len() != width * height {
        return CursorKind::None;
    }
    let background = pixels[0];
    let Some(b) = bounds(pixels, width, height, background) else {
        return CursorKind::None;
    };
    let (w, h) = (b[2] - b[0], b[3] - b[1]);
    if w * 5 >= h * 6 && separated_bars(pixels, width, b, background, true) {
        CursorKind::SplitWe
    } else if h * 5 >= w * 6 && separated_bars(pixels, width, b, background, false) {
        CursorKind::SplitNs
    } else {
        CursorKind::None
    }
}
pub struct KindStabilizer {
    position: Option<(i32, i32)>,
    latched: CursorKind,
    pending: CursorKind,
    frames: u32,
}
impl Default for KindStabilizer {
    fn default() -> Self {
        Self {
            position: None,
            latched: CursorKind::None,
            pending: CursorKind::None,
            frames: 0,
        }
    }
}
fn supported(k: CursorKind) -> bool {
    matches!(
        k,
        CursorKind::Normal
            | CursorKind::Busy
            | CursorKind::BackgroundBusy
            | CursorKind::Text
            | CursorKind::Link
            | CursorKind::Move
            | CursorKind::ResizeNwSe
            | CursorKind::ResizeNeSw
            | CursorKind::ResizeWe
            | CursorKind::ResizeNs
    )
}
fn splitter(k: CursorKind) -> bool {
    matches!(k, CursorKind::SplitWe | CursorKind::SplitNs)
}
fn isolated(k: CursorKind) -> bool {
    matches!(k, CursorKind::Link | CursorKind::Move)
}
impl KindStabilizer {
    pub fn update(
        &mut self,
        resolved: CursorKind,
        point: (i32, i32),
        preserve_stationary: bool,
    ) -> CursorKind {
        let moved = self.position != Some(point);
        self.position = Some(point);
        if !moved && self.latched.is_loading() && !resolved.is_loading() {
            if self.pending != resolved {
                self.pending = resolved;
                self.frames = 1
            } else {
                self.frames += 1
            }
            if self.frames < 3 {
                return self.latched;
            }
        }
        self.pending = CursorKind::None;
        self.frames = 0;
        if splitter(resolved) {
            self.latched = CursorKind::None;
            return resolved;
        }
        if supported(resolved) {
            if !preserve_stationary
                || moved
                || !supported(self.latched)
                || isolated(resolved)
                || isolated(self.latched)
                || resolved.is_loading()
                || self.latched.is_loading()
            {
                self.latched = resolved
            }
            return self.latched;
        }
        self.latched = CursorKind::None;
        resolved
    }
}
pub struct SplitterContinuity {
    pending: CursorKind,
    exit: Option<f64>,
    indeterminate: Option<f64>,
}
impl Default for SplitterContinuity {
    fn default() -> Self {
        Self {
            pending: CursorKind::None,
            exit: None,
            indeterminate: None,
        }
    }
}
impl SplitterContinuity {
    pub fn reset(&mut self) {
        *self = Self::default()
    }
    pub fn frequent(&self) -> bool {
        self.exit.is_some() || self.indeterminate.is_some()
    }
    pub fn resolve(
        &mut self,
        hidden: CursorKind,
        mut probed: CursorKind,
        conclusive: bool,
        now: f64,
    ) -> CursorKind {
        if !splitter(hidden) || splitter(probed) {
            self.reset();
            return probed;
        }
        if !conclusive {
            let started = *self.indeterminate.get_or_insert(now);
            if now - started < 0.080 {
                return hidden;
            }
            probed = CursorKind::None
        } else {
            self.indeterminate = None
        }
        if self.pending != probed || self.exit.is_none() {
            self.pending = probed;
            self.exit = Some(now);
            return hidden;
        }
        if now - self.exit.unwrap() < 0.032 {
            return hidden;
        }
        self.reset();
        probed
    }
}
fn separated_bars(p: &[u32], width: usize, b: [usize; 4], background: u32, vertical: bool) -> bool {
    let (w, h) = (b[2] - b[0], b[3] - b[1]);
    let (axis_len, bar_len) = if vertical { (w, h) } else { (h, w) };
    if axis_len < 11 || bar_len < 7 {
        return false;
    }
    let occupancy: Vec<usize> = (0..axis_len)
        .map(|axis| {
            (0..bar_len)
                .filter(|&cross| {
                    let (x, y) = if vertical {
                        (b[0] + axis, b[1] + cross)
                    } else {
                        (b[0] + cross, b[1] + axis)
                    };
                    p[y * width + x] != background
                })
                .count()
        })
        .collect();
    let center = axis_len / 2;
    let radius = (axis_len / 5).max(2);
    let best = |start: usize, end: usize| {
        let mut result = None;
        let mut highest = 0;
        for i in start..=end {
            if result.is_none() || occupancy[i] > highest {
                result = Some(i);
                highest = occupancy[i];
            }
        }
        result
    };
    let Some(left) = best(center.saturating_sub(radius), center - 1) else {
        return false;
    };
    let Some(right) = best(center + 1, (axis_len - 1).min(center + radius)) else {
        return false;
    };
    let minimum = 5.max((bar_len * 2 + 2) / 3);
    if occupancy[left] < minimum || occupancy[right] < minimum {
        return false;
    }
    let gap = occupancy[left + 1..right]
        .iter()
        .any(|&v| v <= 1.max(bar_len / 4));
    let span = 3.max(axis_len / 5);
    gap && left >= span
        && axis_len - 1 - right >= span
        && occupancy[..left].iter().sum::<usize>() >= 4
        && occupancy[right + 1..].iter().sum::<usize>() >= 4
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_normalization_and_dividers_match_original_source() {
        let cases: serde_json::Value = serde_json::from_str(include_str!(
            "../../assets/pointer/fingerprint-reference.json"
        ))
        .unwrap();
        for case in cases.as_array().unwrap() {
            let pixels: Vec<u32> = case["pixels"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| p.as_u64().unwrap() as u32)
                .collect();
            let expected: Vec<u8> = case["signature"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| p.as_u64().unwrap() as u8)
                .collect();
            let f = from_argb(&pixels, 48, 48).unwrap();
            assert_eq!(f.hash, case["hash"].as_u64().unwrap());
            assert_eq!(f.axis as u8, case["axis"].as_u64().unwrap() as u8);
            assert_eq!(
                f.signature, expected,
                "source normalization case {}",
                case["index"]
            );
        }
    }
    #[test]
    fn css_zoom_mask_tolerates_24_occupied_pixels_only() {
        let mut signature = vec![0; 576];
        for (i, s) in signature.iter_mut().enumerate() {
            if MAGNIFIER[i / 64] & (1 << (i % 64)) != 0 {
                *s = 255
            }
        }
        assert!(chromium_magnifier(&signature));
        for s in &mut signature[..24] {
            *s = 255 - *s;
        }
        assert!(chromium_magnifier(&signature));
        signature[24] = 255 - signature[24];
        assert!(!chromium_magnifier(&signature));
    }
    #[test]
    fn badge_matching_precedes_the_link_it_contains() {
        let f = Fingerprint {
            hash: 1,
            signature: vec![100; 576],
            axis: CursorKind::None,
        };
        let references = vec![
            (CursorKind::CustomLink, f.clone()),
            (CursorKind::PersonSelect, f.clone()),
        ];
        assert_eq!(classify(&f, &references), CursorKind::PersonSelect);
    }
    #[test]
    fn loading_exit_requires_three_stationary_frames_but_movement_exits_now() {
        let mut s = KindStabilizer::default();
        assert_eq!(s.update(CursorKind::Busy, (20, 30), true), CursorKind::Busy);
        assert_eq!(
            s.update(CursorKind::Normal, (20, 30), true),
            CursorKind::Busy
        );
        assert_eq!(
            s.update(CursorKind::Normal, (20, 30), true),
            CursorKind::Busy
        );
        assert_eq!(
            s.update(CursorKind::Normal, (20, 30), true),
            CursorKind::Normal
        );
        s.update(CursorKind::Busy, (20, 30), true);
        assert_eq!(s.update(CursorKind::Text, (21, 30), true), CursorKind::Text);
    }
    #[test]
    fn transient_unknown_divider_gets_eighty_ms_then_confirmed_departure() {
        let mut g = SplitterContinuity::default();
        assert_eq!(
            g.resolve(CursorKind::SplitWe, CursorKind::None, false, 0.0),
            CursorKind::SplitWe
        );
        assert_eq!(
            g.resolve(CursorKind::SplitWe, CursorKind::None, false, 0.079),
            CursorKind::SplitWe
        );
        assert_eq!(
            g.resolve(CursorKind::SplitWe, CursorKind::None, false, 0.081),
            CursorKind::SplitWe
        );
        assert_eq!(
            g.resolve(CursorKind::SplitWe, CursorKind::None, false, 0.114),
            CursorKind::None
        );
    }
}
