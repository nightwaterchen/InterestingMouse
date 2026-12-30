use super::{CursorKind, PointerFrame};
pub const SIDE: u32 = 160;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LensShape {
    BlackHole,
    Question,
    Magnifier,
}
#[derive(Clone, Copy, Debug)]
pub struct LensRequest {
    pub shape: LensShape,
    pub presence: f64,
    pub time: f64,
    pub scale: f64,
}
impl LensRequest {
    pub(super) fn new(kind: CursorKind, presence: f64, time: f64, scale: f64) -> Option<Self> {
        let shape = match kind {
            CursorKind::No => LensShape::BlackHole,
            CursorKind::Help => LensShape::Question,
            CursorKind::Magnifier => LensShape::Magnifier,
            _ => return None,
        };
        if presence <= 0.002 {
            return None;
        }
        Some(Self {
            shape,
            presence,
            time,
            scale,
        })
    }
}
/// The original local 160x160 thin-lens warp. Input is BGRA captured locally at
/// pointer-(80,80); no image is saved or transmitted by this function.
pub fn warp(source_bgra: &[u8], request: LensRequest) -> Result<PointerFrame, String> {
    if source_bgra.len() != (SIDE * SIDE * 4) as usize {
        return Err("Astra lens source must be 160 x 160 BGRA".into());
    }
    let question = request.shape != LensShape::BlackHole;
    let hole = 27.0 * request.scale;
    let p = request.presence.clamp(0.0, 1.0);
    let e = p * p * (3.0 - 2.0 * p);
    let radius = (if question {
        19.0 * request.scale
    } else {
        hole * 2.2
    })
    .min(76.0)
        * if question {
            0.45 + 0.55 * e
        } else {
            0.3 + 0.7 * e
        };
    let curvature = e * e;
    let k = 0.42 * hole * hole * (1.0 + 0.08 * (request.time * 0.9).sin()) * curvature;
    let einstein = if request.shape == LensShape::Magnifier {
        0.14
    } else {
        0.08
    };
    let theta = einstein * radius * radius * (1.0 + 0.08 * (request.time * 0.9).sin()) * curvature;
    let inverse = 1.0 / (1.0 + 0.6 * curvature);
    let swirl = 0.1 * (request.time * 0.7).sin();
    let fade_start = radius * 0.5;
    let mut frame = PointerFrame {
        width: SIDE,
        height: SIDE,
        pixels: vec![0; (SIDE * SIDE * 4) as usize],
        hotspot_x: 80,
        hotspot_y: 80,
    };
    for y in 0..SIDE {
        for x in 0..SIDE {
            let dx = x as f64 - 80.0;
            let dy = y as f64 - 80.0;
            let r = dx.hypot(dy);
            if r >= radius {
                continue;
            }
            let (u0, v0) = if r > 0.0 {
                (dx / r, dy / r)
            } else {
                (0.0, 0.0)
            };
            let u = ((r - fade_start) / (radius - fade_start)).clamp(0.0, 1.0);
            let fade = 1.0 - u * u * (3.0 - 2.0 * u);
            let (rg, rr, rb, s, shade) = if question {
                let t = r / radius;
                let ease = ((t - 0.55) / 0.45).clamp(0.0, 1.0);
                let core = r * (inverse + (1.0 - inverse) * ease * ease * (3.0 - 2.0 * ease));
                let v = ((t - 0.6) / 0.4).clamp(0.0, 1.0);
                let ring = 16.0 * v * v * (1.0 - v) * (1.0 - v);
                let bend = theta / r.max(1.0) * ring;
                let rg = core - bend;
                (rg, rg - bend * 0.05, rg + bend * 0.05, swirl * ring, 1.0)
            } else {
                let edge = 1.0 - r / radius;
                let bend = k / r.max(1.0) * fade;
                (
                    (r - bend).abs(),
                    (r - bend * 1.05).abs(),
                    (r - bend * 0.95).abs(),
                    swirl * edge * edge,
                    1.0 - 0.35 * ((hole * 1.3 - r) / (hole * 0.55)).clamp(0.0, 1.0),
                )
            };
            let ux = u0 - s * v0;
            let uy = v0 + s * u0;
            let b = tap(source_bgra, 80.0 + rb * ux, 80.0 + rb * uy, 0);
            let g = tap(source_bgra, 80.0 + rg * ux, 80.0 + rg * uy, 1);
            let red = tap(source_bgra, 80.0 + rr * ux, 80.0 + rr * uy, 2);
            let alpha = (255.0 * ((radius - r) / 3.0).clamp(0.0, 1.0)) as u8;
            let mix = alpha as f64 * shade / 255.0;
            let i = ((y * SIDE + x) * 4) as usize;
            frame.pixels[i] = (b * mix) as u8;
            frame.pixels[i + 1] = (g * mix) as u8;
            frame.pixels[i + 2] = (red * mix) as u8;
            frame.pixels[i + 3] = alpha;
        }
    }
    Ok(frame)
}
fn tap(source: &[u8], x: f64, y: f64, channel: usize) -> f64 {
    let x = x.clamp(0.0, 158.999);
    let y = y.clamp(0.0, 158.999);
    let x0 = x as usize;
    let y0 = y as usize;
    let fx = x - x0 as f64;
    let fy = y - y0 as f64;
    let i = (y0 * 160 + x0) * 4 + channel;
    let top = source[i] as f64 + (source[i + 4] as f64 - source[i] as f64) * fx;
    let bottom = source[i + 640] as f64 + (source[i + 644] as f64 - source[i + 640] as f64) * fx;
    top + (bottom - top) * fy
}

use crate::platform::{self, Handle, LayeredWindow};
use std::ffi::c_void;
#[repr(C)]
struct DibInfo {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bits: u16,
    compression: u32,
    image_size: u32,
    x: i32,
    y: i32,
    used: u32,
    important: u32,
}
#[link(name = "user32")]
extern "system" {
    fn GetDC(window: Handle) -> Handle;
    fn ReleaseDC(window: Handle, dc: Handle) -> i32;
    fn SetWindowDisplayAffinity(window: Handle, affinity: u32) -> i32;
    fn GetWindowDisplayAffinity(window: Handle, affinity: *mut u32) -> i32;
    fn IsWindowVisible(window: Handle) -> i32;
}
#[link(name = "gdi32")]
extern "system" {
    fn CreateCompatibleDC(dc: Handle) -> Handle;
    fn DeleteDC(dc: Handle) -> i32;
    fn SelectObject(dc: Handle, object: Handle) -> Handle;
    fn DeleteObject(object: Handle) -> i32;
    // The pointer type names differ from platform's local BITMAPINFO wrapper;
    // both declarations pass the same native pointer and 40-byte header ABI.
    #[allow(clashing_extern_declarations)]
    #[link_name = "CreateDIBSection"]
    fn CreateLensDib(
        dc: Handle,
        info: *const DibInfo,
        usage: u32,
        bits: *mut *mut c_void,
        section: Handle,
        offset: u32,
    ) -> Handle;
    fn BitBlt(
        dc: Handle,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        source: Handle,
        sx: i32,
        sy: i32,
        operation: u32,
    ) -> i32;
    fn GdiFlush() -> i32;
}
struct Capture {
    dc: Handle,
    bitmap: Handle,
    old: Handle,
    bits: *mut u8,
}
impl Capture {
    fn new() -> Result<Self, String> {
        unsafe {
            let dc = CreateCompatibleDC(0);
            if dc == 0 {
                return Err("Astra lens CreateCompatibleDC failed".into());
            }
            let info = DibInfo {
                size: 40,
                width: 160,
                height: -160,
                planes: 1,
                bits: 32,
                compression: 0,
                image_size: 160 * 160 * 4,
                x: 0,
                y: 0,
                used: 0,
                important: 0,
            };
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateLensDib(dc, &info, 0, &mut bits, 0, 0);
            if bitmap == 0 || bits.is_null() {
                DeleteDC(dc);
                return Err("Astra lens CreateDIBSection failed".into());
            }
            let old = SelectObject(dc, bitmap);
            Ok(Self {
                dc,
                bitmap,
                old,
                bits: bits.cast(),
            })
        }
    }
    fn read(&mut self, x: i32, y: i32) -> Result<&[u8], String> {
        unsafe {
            std::ptr::write_bytes(self.bits, 0, (SIDE * SIDE * 4) as usize);
            let screen = GetDC(0);
            if screen == 0 {
                return Err("Astra lens GetDC failed".into());
            }
            let vl = platform::GetSystemMetrics(76);
            let vt = platform::GetSystemMetrics(77);
            let vr = vl + platform::GetSystemMetrics(78);
            let vb = vt + platform::GetSystemMetrics(79);
            let l = x.max(vl);
            let t = y.max(vt);
            let r = (x + 160).min(vr);
            let b = (y + 160).min(vb);
            let ok = if r > l && b > t {
                BitBlt(
                    self.dc,
                    l - x,
                    t - y,
                    r - l,
                    b - t,
                    screen,
                    l,
                    t,
                    0x00cc0020,
                )
            } else {
                0
            };
            ReleaseDC(0, screen);
            GdiFlush();
            if ok == 0 {
                return Err("Astra lens desktop capture failed".into());
            }
            Ok(std::slice::from_raw_parts(
                self.bits,
                (SIDE * SIDE * 4) as usize,
            ))
        }
    }
}
impl Drop for Capture {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}
/// Explicitly owned by the runtime. Does not activate a window or intercept input.
/// Both layers must be capture-excluded before reading a single desktop pixel.
pub struct LensOverlay {
    window: LayeredWindow,
    capture: Capture,
    until_frame: f64,
    origin: (i32, i32),
    shown: bool,
    excluded: bool,
    cursor: Handle,
    cursor_affinity: u32,
    lens_affinity: u32,
    pub failure: Option<String>,
    pub frames_presented: u64,
}
impl LensOverlay {
    pub fn new() -> Result<Self, String> {
        Ok(Self {
            window: LayeredWindow::new("InterestingMouse Rust Astra gravity lens", true)?,
            capture: Capture::new()?,
            until_frame: 0.0,
            origin: (i32::MIN, i32::MIN),
            shown: false,
            excluded: false,
            cursor: 0,
            cursor_affinity: 0,
            lens_affinity: 0,
            failure: None,
            frames_presented: 0,
        })
    }
    pub fn update(
        &mut self,
        request: Option<LensRequest>,
        pointer_x: i32,
        pointer_y: i32,
        cursor_window: Handle,
        seconds: f64,
    ) -> Result<(), String> {
        let Some(request) = request else {
            self.reset();
            return Ok(());
        };
        self.until_frame -= seconds.max(0.0);
        let origin = (pointer_x - 80, pointer_y - 80);
        let moved = origin != self.origin;
        if self.until_frame > 0.0 {
            if moved && self.shown {
                self.window.move_to(origin.0, origin.1);
                self.origin = origin
            }
            return Ok(());
        }
        self.until_frame = 1.0
            / if moved || request.presence < 0.999 {
                60.0
            } else {
                30.0
            };
        if self.excluded && self.cursor != cursor_window {
            self.reset()
        }
        if !self.excluded {
            unsafe {
                self.lens_affinity = 0;
                self.cursor_affinity = 0;
                GetWindowDisplayAffinity(self.window.hwnd, &mut self.lens_affinity);
                GetWindowDisplayAffinity(cursor_window, &mut self.cursor_affinity);
                if SetWindowDisplayAffinity(self.window.hwnd, 0x11) == 0 {
                    self.failure = Some("Astra lens capture exclusion unavailable".into());
                    self.window.hide();
                    return Ok(());
                }
                if cursor_window == 0 || SetWindowDisplayAffinity(cursor_window, 0x11) == 0 {
                    SetWindowDisplayAffinity(self.window.hwnd, self.lens_affinity);
                    self.failure = Some("Astra cursor capture exclusion unavailable".into());
                    self.window.hide();
                    return Ok(());
                }
                self.cursor = cursor_window;
                self.excluded = true;
            }
        }
        let pixels = match self.capture.read(origin.0, origin.1) {
            Ok(p) => p,
            Err(e) => {
                self.failure = Some(e);
                self.reset();
                return Ok(());
            }
        };
        let frame = warp(pixels, request)?;
        if let Err(error) = self
            .window
            .present(&frame.pixels, SIDE, SIDE, origin.0, origin.1, 255)
        {
            self.failure = Some(error);
            self.reset();
            return Ok(());
        }
        unsafe {
            let below = if cursor_window != 0 && IsWindowVisible(cursor_window) != 0 {
                cursor_window
            } else {
                -1
            };
            platform::SetWindowPos(self.window.hwnd, below, 0, 0, 0, 0, 1 | 2 | 0x10 | 0x40);
        }
        self.failure = None;
        self.origin = origin;
        self.shown = true;
        self.frames_presented += 1;
        Ok(())
    }
    pub fn reset(&mut self) {
        self.window.hide();
        self.shown = false;
        self.until_frame = 0.0;
        if self.excluded {
            unsafe {
                SetWindowDisplayAffinity(self.cursor, self.cursor_affinity);
                SetWindowDisplayAffinity(self.window.hwnd, self.lens_affinity);
            }
            self.excluded = false;
            self.cursor = 0;
        }
    }
}
impl Drop for LensOverlay {
    fn drop(&mut self) {
        self.reset();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lens_has_no_opaque_rectangle_outside_its_radius() {
        let source = vec![255; (SIDE * SIDE * 4) as usize];
        let frame = warp(
            &source,
            LensRequest {
                shape: LensShape::Magnifier,
                presence: 1.0,
                time: 0.0,
                scale: 1.0,
            },
        )
        .unwrap();
        assert_eq!(frame.pixels[3], 0);
        assert_eq!(frame.pixels[((80 * SIDE + 80) * 4 + 3) as usize], 255);
    }
    #[test]
    fn clear_core_is_uniformly_magnified() {
        let mut source = vec![255; (SIDE * SIDE * 4) as usize];
        for y in 0..160 {
            for x in 0..160 {
                source[(y * 160 + x) * 4] = x as u8;
            }
        }
        let f = warp(
            &source,
            LensRequest {
                shape: LensShape::Question,
                presence: 1.0,
                time: 0.0,
                scale: 1.0,
            },
        )
        .unwrap();
        assert_eq!(f.pixels[(80 * 160 + 88) * 4], 85);
    }
}
