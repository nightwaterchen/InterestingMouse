//! Source CursorMusicDance envelope and pixel-corner-anchored GDI+ composition.
use super::{CursorTheme, PointerEngine, PointerFrame, PointerInput};
use crate::{
    audio::{AudioSnapshot, BAND_COUNT},
    platform::Canvas,
};
use serde_json::Value;
use std::{ffi::c_void, ptr::null_mut};

pub(super) struct Dance {
    pub active: bool,
    pub presence: f32,
    pub time: f64,
    bands: [f32; BAND_COUNT],
}
impl Default for Dance {
    fn default() -> Self {
        Self {
            active: false,
            presence: 0.0,
            time: 0.0,
            bands: [0.0; BAND_COUNT],
        }
    }
}
impl Dance {
    pub fn reset(&mut self) {
        if self.presence > 0.0 {
            crate::audio::effects::reset_effects();
        }
        self.active = false;
        self.presence = 0.0;
        self.bands.fill(0.0);
    }
    pub fn update(
        &mut self,
        active: bool,
        audio: &mut AudioSnapshot,
        seconds: f64,
        animations: bool,
    ) {
        let was = self.presence > 0.0;
        let dt = seconds.clamp(0.0, 0.1);
        self.active = active;
        self.presence = if animations {
            (self.presence
                + if active {
                    (dt / 0.45) as f32
                } else {
                    -(dt / 0.20) as f32
                })
            .clamp(0.0, 1.0)
        } else if active {
            1.0
        } else {
            0.0
        };
        if self.presence > 0.0 && animations {
            self.time += dt
        } else if was && self.presence <= 0.0 {
            crate::audio::effects::reset_effects();
        }
        self.bands.copy_from_slice(&audio.levels);
    }
    pub fn shape(&self) -> f32 {
        let t = self.presence;
        if !self.active {
            t * t
        } else {
            let b = t - 1.0;
            1.0 + 2.70158 * b * b * b + 1.70158 * b * b
        }
    }
}

pub(super) fn render(
    engine: &mut PointerEngine,
    settings: &Value,
    input: PointerInput,
    audio: &AudioSnapshot,
    shape: f32,
    time: f64,
) -> Result<PointerFrame, String> {
    crate::audio::effects::advance_effects(audio, time);
    let effect = super::number(settings, "MusicEffect", 0.0) as u32;
    let astra_contour = effect == 0
        && super::selected(settings, input.kind).0 == CursorTheme::Astra
        && super::field(settings, "MusicLooks")
            .and_then(|v| super::field(v, "ContourBackground"))
            .is_none_or(|v| {
                v.as_u64() == Some(0)
                    || v.as_str()
                        .is_some_and(|s| s.eq_ignore_ascii_case("Default"))
            });
    let still = shape == 1.0 && !astra_contour && crate::audio::effects::is_still(effect);
    if still {
        if let Some((dpi, kind, data, frame)) = &engine.music_cache {
            if *dpi == input.dpi && *kind == input.kind && data == settings {
                return Ok(frame.clone());
            }
        }
    }
    let frame = render_frame(engine, settings, input, audio, shape, time)?;
    engine.music_cache = if still {
        Some((input.dpi, input.kind, settings.clone(), frame.clone()))
    } else {
        None
    };
    Ok(frame)
}
fn render_frame(
    engine: &mut PointerEngine,
    settings: &Value,
    input: PointerInput,
    audio: &AudioSnapshot,
    shape: f32,
    time: f64,
) -> Result<PointerFrame, String> {
    crate::audio::effects::advance_effects(audio, time);
    let effect = super::number(settings, "MusicEffect", 0.0) as u32;
    let scale = input.dpi.max(48) as f64 / 96.0
        * super::number(
            settings,
            "MusicScalePercent",
            super::number(settings, "CursorScalePercent", 70.0),
        )
        .clamp(50.0, 200.0)
        / 100.0;
    let looks = super::field(settings, "MusicLooks").unwrap_or(&Value::Null);
    let background = super::field(looks, "ContourBackground")
        .map(|v| {
            v.as_u64().unwrap_or_else(|| {
                match v.as_str().unwrap_or_default().to_ascii_lowercase().as_str() {
                    "black" => 1,
                    "white" => 2,
                    "transparent" => 3,
                    _ => 0,
                }
            })
        })
        .unwrap_or(0);
    let theme = super::selected(settings, input.kind).0;
    if effect == 0 {
        if theme == CursorTheme::Astra && background == 0 {
            engine.astra_painter.prepare_background(settings, true);
            return engine
                .astra_painter
                .music(&input, settings, &audio.levels, shape, time, scale);
        }
        let palette = if theme == CursorTheme::Black {
            [0, 0xffffff]
        } else {
            [
                super::number(settings, "CursorBodyRgb", 16777215.0) as u32,
                super::number(settings, "CursorOutlineRgb", 0.0) as u32,
            ]
        };
        let (body, outline) = match background {
            1 => (0xff000000, 0xffffffff),
            2 => (0xffffffff, 0xff000000),
            3 => (0, 0xff000000 | palette[1]),
            _ => (0xff000000 | palette[0], 0xff000000 | palette[1]),
        };
        let hot = (44.1 * scale + 3.0).ceil() as u32;
        let side = hot * 2 + 1;
        let mut c = Canvas::new(side, side)?;
        let path = crate::audio::effects::contour_path(&audio.levels, shape, time);
        let s = scale as f32;
        c.path(
            &path,
            hot as f32 + 1.2 * s,
            hot as f32 + 1.8 * s,
            s,
            0x34000000,
            if body >> 24 == 0 { Some(2.6) } else { None },
        );
        if body >> 24 != 0 {
            c.path(&path, hot as f32, hot as f32, s, body, None)
        }
        c.path(&path, hot as f32, hot as f32, s, outline, Some(2.6));
        return Ok(PointerFrame {
            width: side,
            height: side,
            pixels: c.into_pixels(),
            hotspot_x: hot as i32,
            hotspot_y: hot as i32,
        });
    }
    let effect = crate::audio::effects::render_effect_presence(
        audio,
        effect,
        looks,
        scale as f32,
        shape,
        time,
    )?;
    let (ew, eh) = (effect.width, effect.height);
    Ok(PointerFrame {
        width: ew,
        height: eh,
        pixels: effect.into_pixels(),
        hotspot_x: (ew - 1) as i32 / 2,
        hotspot_y: (eh - 1) as i32 / 2,
    })
}

#[link(name = "gdiplus")]
extern "system" {
    fn GdipCreateBitmapFromScan0(
        width: i32,
        height: i32,
        stride: i32,
        format: i32,
        pixels: *mut u8,
        bitmap: *mut *mut c_void,
    ) -> i32;
    fn GdipGetImageGraphicsContext(image: *mut c_void, graphics: *mut *mut c_void) -> i32;
    fn GdipDeleteGraphics(graphics: *mut c_void) -> i32;
    fn GdipDisposeImage(image: *mut c_void) -> i32;
    fn GdipSetPixelOffsetMode(graphics: *mut c_void, mode: i32) -> i32;
    fn GdipSetInterpolationMode(graphics: *mut c_void, mode: i32) -> i32;
    fn GdipSetCompositingQuality(graphics: *mut c_void, mode: i32) -> i32;
    fn GdipDrawImageRect(
        graphics: *mut c_void,
        image: *mut c_void,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) -> i32;
    fn GdipDrawImageI(graphics: *mut c_void, image: *mut c_void, x: i32, y: i32) -> i32;
    fn GdipFlush(graphics: *mut c_void, intention: i32) -> i32;
}
pub(super) struct Bitmap(pub(super) *mut c_void);
impl Drop for Bitmap {
    fn drop(&mut self) {
        unsafe {
            GdipDisposeImage(self.0);
        }
    }
}
struct Graphics(*mut c_void);
impl Drop for Graphics {
    fn drop(&mut self) {
        unsafe {
            GdipDeleteGraphics(self.0);
        }
    }
}
fn check(status: i32) -> Result<(), String> {
    if status == 0 {
        Ok(())
    } else {
        Err(format!("Music composition GDI+: {status}"))
    }
}
pub(super) fn bitmap(frame: &PointerFrame) -> Result<Bitmap, String> {
    let mut b = null_mut();
    unsafe {
        check(GdipCreateBitmapFromScan0(
            frame.width as i32,
            frame.height as i32,
            frame.width as i32 * 4,
            0x000e200b,
            frame.pixels.as_ptr() as *mut u8,
            &mut b,
        ))?;
    }
    Ok(Bitmap(b))
}
pub(super) fn with_graphics<T>(
    frame: &mut PointerFrame,
    f: impl FnOnce(*mut c_void) -> Result<T, String>,
) -> Result<T, String> {
    let _initialize = Canvas::new(1, 1)?;
    let target = bitmap(frame)?;
    let mut g = null_mut();
    unsafe {
        check(GdipGetImageGraphicsContext(target.0, &mut g))?;
    }
    let graphics = Graphics(g);
    let result = f(graphics.0);
    unsafe {
        GdipFlush(graphics.0, 1);
    }
    result
}
fn draw(
    g: *mut c_void,
    source: &PointerFrame,
    hot_x: i32,
    hot_y: i32,
    scale: f32,
) -> Result<(), String> {
    if scale <= 0.001 {
        return Ok(());
    }
    let image = bitmap(source)?;
    unsafe {
        if scale >= 0.999 && scale <= 1.001 {
            check(GdipDrawImageI(
                g,
                image.0,
                hot_x - source.hotspot_x,
                hot_y - source.hotspot_y,
            ))
        } else {
            check(GdipSetPixelOffsetMode(g, 2))?;
            check(GdipSetInterpolationMode(g, 7))?;
            check(GdipSetCompositingQuality(g, 2))?;
            check(GdipDrawImageRect(
                g,
                image.0,
                hot_x as f32 - source.hotspot_x as f32 * scale,
                hot_y as f32 - source.hotspot_y as f32 * scale,
                source.width as f32 * scale,
                source.height as f32 * scale,
            ))
        }
    }
}
fn empty(width: u32, height: u32, hotspot_x: i32, hotspot_y: i32) -> PointerFrame {
    PointerFrame {
        width,
        height,
        pixels: vec![0; (width * height * 4) as usize],
        hotspot_x,
        hotspot_y,
    }
}
pub(super) fn rescale(source: &PointerFrame, scale: f64) -> Result<PointerFrame, String> {
    let x = (source.hotspot_x as f64 * scale).round() as i32;
    let y = (source.hotspot_y as f64 * scale).round() as i32;
    let mut result = empty(
        (source.width as f64 * scale).ceil().max(1.0) as u32,
        (source.height as f64 * scale).ceil().max(1.0) as u32,
        x,
        y,
    );
    with_graphics(&mut result, |g| draw(g, source, x, y, scale as f32))?;
    Ok(result)
}
pub(super) fn compose(
    pointer: &PointerFrame,
    shape: &PointerFrame,
    amount: f32,
) -> Result<PointerFrame, String> {
    let x = pointer.hotspot_x.max(shape.hotspot_x);
    let y = pointer.hotspot_y.max(shape.hotspot_y);
    let width = (x
        + (pointer.width as i32 - pointer.hotspot_x).max(shape.width as i32 - shape.hotspot_x))
        as u32;
    let height = (y
        + (pointer.height as i32 - pointer.hotspot_y).max(shape.height as i32 - shape.hotspot_y))
        as u32;
    let mut result = empty(width, height, x, y);
    with_graphics(&mut result, |g| {
        draw(g, pointer, x, y, 1.0 - amount.clamp(0.0, 1.0))?;
        draw(g, shape, x, y, 1.0)
    })?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_bloom_overshoots_then_settles_and_exits_in_200ms() {
        let mut d = Dance::default();
        let mut a = AudioSnapshot::default();
        let mut max = 0f32;
        for _ in 0..54 {
            d.update(true, &mut a, 1.0 / 120.0, true);
            max = max.max(d.shape());
        }
        assert!(max > 1.09 && max < 1.11);
        assert!((d.shape() - 1.0).abs() < 0.001);
        for _ in 0..24 {
            d.update(false, &mut a, 1.0 / 120.0, true);
        }
        assert!(d.presence < 0.0001);
    }
    #[test]
    fn opaque_music_covers_pointer_instead_of_crossfading() {
        let pointer = PointerFrame {
            width: 1,
            height: 1,
            pixels: vec![0, 0, 255, 255],
            hotspot_x: 0,
            hotspot_y: 0,
        };
        let shape = PointerFrame {
            width: 1,
            height: 1,
            pixels: vec![255, 0, 0, 255],
            hotspot_x: 0,
            hotspot_y: 0,
        };
        let f = compose(&pointer, &shape, 0.0).unwrap();
        assert_eq!(f.pixels, [255, 0, 0, 255]);
    }
    #[test]
    fn hotspot_shrink_matches_original_gdiplus_compositor() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/pointer");
        let load = |name: &str, hot: i32| {
            let c = Canvas::load(&root.join(name)).unwrap();
            c.flush();
            PointerFrame {
                width: c.width,
                height: c.height,
                pixels: c.pixels.clone(),
                hotspot_x: hot,
                hotspot_y: hot,
            }
        };
        let trace: Value = serde_json::from_str(include_str!(
            "../../assets/pointer/music-compose-reference.json"
        ))
        .unwrap();
        for state in trace.as_array().unwrap() {
            let pointer = load(
                "music-pointer.png",
                state["pointerHot"].as_i64().unwrap() as i32,
            );
            let shape = load(
                "music-shape.png",
                state["shapeHot"].as_i64().unwrap() as i32,
            );
            let result =
                compose(&pointer, &shape, state["amount"].as_f64().unwrap() as f32).unwrap();
            let reference = load(
                state["file"].as_str().unwrap(),
                state["resultHot"].as_i64().unwrap() as i32,
            );
            assert_eq!(
                (
                    result.width,
                    result.height,
                    result.hotspot_x,
                    result.hotspot_y
                ),
                (
                    reference.width,
                    reference.height,
                    reference.hotspot_x,
                    reference.hotspot_y
                )
            );
            let error = result
                .pixels
                .iter()
                .zip(&reference.pixels)
                .map(|(a, b)| a.abs_diff(*b) as u64)
                .sum::<u64>() as f64
                / result.pixels.len() as f64;
            assert!(
                error < 0.1,
                "amount {} mean channel error {error}",
                state["amount"]
            );
        }
    }
}
