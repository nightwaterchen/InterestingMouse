//! Live Astra painting using the source's star, galaxy, binary orbit, gravity
//! sheet, and comet formulas. Bitmap assets are used only where the source does.
use super::astra::{AstraModel, V2};
use super::{CursorKind, PointerFrame, PointerInput};
use crate::platform::{scheduling::Target, BitmapView, Canvas, SharedPixels};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::f64::consts::TAU;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
mod shapes;
const COLORS: [u32; 4] = [0xdcedff, 0xff9a77, 0x7fc2ff, 0xffffff];

#[derive(Default)]
struct PhotoStore {
    ready: HashMap<PathBuf, Result<Arc<SharedPixels>, String>>,
    loading: HashSet<PathBuf>,
}

struct SharedPhotoCache {
    state: Mutex<PhotoStore>,
    cond: Condvar,
}

fn photo_cache() -> &'static SharedPhotoCache {
    static CACHE: OnceLock<SharedPhotoCache> = OnceLock::new();
    CACHE.get_or_init(|| SharedPhotoCache {
        state: Mutex::new(PhotoStore::default()),
        cond: Condvar::new(),
    })
}

impl SharedPhotoCache {
    fn request_async(&'static self, path: PathBuf, retain_default: Option<&Path>) {
        let should_spawn = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if guard.ready.contains_key(&path) || guard.loading.contains(&path) {
                false
            } else {
                if guard.ready.len() > 3 {
                    let keep = retain_default.map(Path::to_path_buf);
                    guard.ready.retain(|k, _| Some(k) == keep.as_ref());
                }
                guard.loading.insert(path.clone());
                true
            }
        };
        if should_spawn {
            let _ = std::thread::Builder::new()
                .name("InterestingMouse Astra photo decoder".into())
                .spawn(move || {
                    let decoded = SharedPixels::load_photo(&path);
                    {
                        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
                        guard.loading.remove(&path);
                        guard.ready.insert(path, decoded);
                    }
                    self.cond.notify_all();
                    Target::Pointer.notify();
                    Target::Ui.notify();
                });
        }
    }

    fn try_get(&'static self, path: &Path) -> Option<Result<Arc<SharedPixels>, String>> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.ready.get(path).cloned()
    }

    fn get_blocking(
        &'static self,
        path: &Path,
        retain_default: Option<&Path>,
    ) -> Result<Arc<SharedPixels>, String> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(result) = guard.ready.get(path) {
                return result.clone();
            }
            if !guard.loading.contains(path) {
                break;
            }
            guard = self.cond.wait(guard).unwrap_or_else(|e| e.into_inner());
        }
        if guard.ready.len() > 3 {
            let keep = retain_default.map(Path::to_path_buf);
            guard.ready.retain(|k, _| Some(k) == keep.as_ref());
        }
        let target = path.to_path_buf();
        guard.loading.insert(target.clone());
        drop(guard);
        let decoded = SharedPixels::load_photo(&target);
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.loading.remove(&target);
        guard.ready.insert(target, decoded.clone());
        self.cond.notify_all();
        decoded
    }
}

pub struct AstraPainter {
    root: PathBuf,
    sky: Option<BitmapView>,
    sky_path: Option<PathBuf>,
    sky_revision: u64,
    async_sky: bool,
    photo: String,
    pub failure: Option<String>,
    desktop: super::desktop::DesktopBackground,
    black_hole: Option<Canvas>,
    question_frames: Option<Vec<u8>>,
    question_tile: Option<(usize, Canvas)>,
    #[cfg(test)]
    pub(super) rasterizations: u64,
}
impl AstraPainter {
    pub fn new(root: &Path) -> Self {
        let default_sky = root.join("astra/deep-sky.jpg");
        photo_cache().request_async(default_sky.clone(), Some(&default_sky));
        Self {
            root: root.into(),
            sky: None,
            sky_path: None,
            sky_revision: 0,
            async_sky: false,
            photo: String::new(),
            failure: None,
            desktop: Default::default(),
            black_hole: None,
            question_frames: None,
            question_tile: None,
            #[cfg(test)]
            rasterizations: 0,
        }
    }
    pub fn set_async_sky(&mut self, enabled: bool) {
        self.async_sky = enabled;
    }
    pub fn prepare_background(&mut self, settings: &Value, active: bool) {
        let selected = super::field(settings, "AstraBackground").is_some_and(|v| {
            v.as_i64() == Some(2)
                || v.as_str()
                    .is_some_and(|s| s.eq_ignore_ascii_case("Desktop"))
        });
        self.desktop.update(active && selected);
        if selected {
            self.failure = self.desktop.failure.clone();
        } else if active && self.async_sky {
            let _ = self.refresh_sky_nonblocking(settings);
        }
    }
    pub(super) fn background_revision(
        &self,
        input: &PointerInput,
    ) -> super::astra_schedule::Background {
        (
            self.desktop
                .revision()
                .wrapping_add(self.sky_revision.rotate_left(32)),
            crate::native::desktop_revision(),
            monitor_bounds(input.x, input.y),
        )
    }
    pub(super) fn music(
        &mut self,
        input: &PointerInput,
        settings: &Value,
        bands: &[f32],
        shape: f32,
        time: f64,
        scale: f64,
    ) -> Result<PointerFrame, String> {
        let hot = (44.0 * scale + 3.0).ceil() as i32;
        let side = (hot * 2 + 1) as u32;
        let mut c = Canvas::new(side, side)?;
        c.set_pen_unit(0);
        let mut p = Paint {
            canvas: &mut c,
            hot: hot as f32,
            scale: scale as f32,
        };
        self.fill(
            &mut p,
            &crate::audio::effects::contour_path(bands, shape, time),
            input,
            settings,
            None,
        )?;
        let flash = 4.0 * shape as f64 * (1.0 - shape as f64);
        if flash > 0.02 {
            p.star(
                0.0,
                0.0,
                1.2 + 2.4 * flash,
                0xffffff,
                0.25 + 0.5 * flash,
                1.6,
                0.0,
            )
        }
        Ok(PointerFrame {
            width: side,
            height: side,
            pixels: c.into_pixels(),
            hotspot_x: hot as i32,
            hotspot_y: hot as i32,
        })
    }
    pub fn render(
        &mut self,
        state: &AstraModel,
        input: &PointerInput,
        kind: CursorKind,
        closure: f64,
        scale: f64,
        settings: &Value,
        axis: f64,
        presence: f64,
    ) -> Result<Option<PointerFrame>, String> {
        #[cfg(test)]
        {
            self.rasterizations += 1;
        }
        let reach = if kind.is_grab() {
            92.0
        } else if matches!(kind, CursorKind::LocationSelect | CursorKind::PersonSelect) {
            62.0
        } else {
            44.0
        };
        let hot = (reach * scale + 3.0).ceil() as i32;
        let side = (hot * 2 + 1) as u32;
        let mut c = Canvas::new(side, side)?;
        c.set_pen_unit(0);
        let mut paint = Paint {
            canvas: &mut c,
            hot: hot as f32,
            scale: scale as f32,
        };
        let depth = state.grid_depth
            + if kind.is_grab() {
                (1.0 - super::models::smooth(presence)) * 0.75
            } else {
                0.0
            };
        if state.grid_opacity > 0.01 {
            paint.grid(state, state.grid_opacity, depth.max(0.0));
        }
        let matrix = shapes::motion(
            &paint,
            kind,
            presence,
            state.grid_warp(0.0, 0.0, depth.max(0.0)).0,
        );
        let hot = paint.hot;
        let scale = paint.scale;
        let mut result: Result<(), String> = Ok(());
        paint.canvas.with_matrix(matrix, |canvas| {
            let mut paint = Paint { canvas, hot, scale };
            result = (|| {
                if kind.is_loading() {
                    let positions = state.binary_positions(kind == CursorKind::BackgroundBusy);
                    for pass in 0..2 {
                        if pass == 1 && kind == CursorKind::BackgroundBusy {
                            self.fill_lit(
                                &mut paint,
                                &rounded(
                                    &[(0.0, 0.0), (26.0, 18.0), (14.0, 21.0), (8.0, 33.0)],
                                    1.7,
                                ),
                                input,
                                settings,
                                None,
                                Some((state, &positions)),
                            )?;
                        }
                        if pass == 1 && kind == CursorKind::Busy {
                            paint.star(0.0, 0.0, 0.5, COLORS[0], 0.3, 1.0, 0.8)
                        }
                        paint.binary(state, &positions, pass);
                    }
                } else if kind.is_link() {
                    paint.galaxy(state);
                } else if kind.is_grab() {
                    if state.grid_opacity <= 0.01 && closure > 0.5 {
                        paint.grid(state, closure, closure)
                    }
                    let points = grab_points(closure, false);
                    let path = polygon(&points);
                    self.fill(&mut paint, &path, input, settings, None)?;
                    let crease = grab_points(closure, true);
                    paint.polyline(&crease, 0xffe6eef3, 0.8, true);
                } else if kind.is_wheel() {
                    let points = state.comet_points();
                    self.fill(&mut paint, &polygon(&points), input, settings, Some(state))?;
                    if state.comet_amount > 0.01 {
                        let glow = state.comet_amount;
                        paint.star(
                            0.0,
                            0.0,
                            1.3 + 0.9 * glow,
                            0xffffff,
                            0.35 + 0.55 * glow,
                            1.5,
                            0.0,
                        )
                    }
                } else if !shapes::draw(
                    self, &mut paint, state, input, kind, axis, presence, settings,
                )? {
                    self.fill(
                        &mut paint,
                        &rounded(&[(0.0, 0.0), (26.0, 18.0), (14.0, 21.0), (8.0, 33.0)], 1.7),
                        input,
                        settings,
                        None,
                    )?;
                }
                Ok(())
            })();
        });
        result?;
        let mut paint = Paint {
            canvas: &mut c,
            hot: hot as f32,
            scale: scale as f32,
        };
        if state.binary_leaving() && !kind.is_loading() {
            let positions =
                state.binary_positions(state.binary_last_kind == CursorKind::BackgroundBusy);
            paint.binary(state, &positions, 0);
            paint.binary(state, &positions, 1);
        }
        Ok(Some(PointerFrame {
            width: side,
            height: side,
            pixels: c.into_pixels(),
            hotspot_x: hot as i32,
            hotspot_y: hot as i32,
        }))
    }
    fn desired_photo(settings: &Value) -> String {
        if super::field(settings, "AstraBackground").is_some_and(|v| {
            v.as_str().is_some_and(|s| s.eq_ignore_ascii_case("Photo")) || v.as_i64() == Some(1)
        }) {
            super::string(settings, "AstraPhotoPath")
        } else {
            String::new()
        }
    }
    fn install_sky(&mut self, path: PathBuf, pixels: Arc<SharedPixels>) -> Result<(), String> {
        if self
            .sky
            .as_ref()
            .is_some_and(|view| self.sky_path.as_ref() == Some(&path) && view.shares(&pixels))
        {
            return Ok(());
        }
        self.sky = Some(BitmapView::new(pixels)?);
        self.sky_path = Some(path);
        self.sky_revision = self.sky_revision.wrapping_add(1);
        Ok(())
    }
    fn refresh_sky_nonblocking(&mut self, settings: &Value) -> Result<Option<&BitmapView>, String> {
        let photo = Self::desired_photo(settings);
        let default_path = self.root.join("astra/deep-sky.jpg");
        let cache = photo_cache();
        if self.photo != photo {
            self.photo = photo.clone();
            self.failure = None;
        }
        if !photo.is_empty() {
            let custom_path = PathBuf::from(&photo);
            match cache.try_get(&custom_path) {
                Some(Ok(pixels)) => {
                    self.failure = None;
                    self.install_sky(custom_path, pixels)?;
                    return Ok(self.sky.as_ref());
                }
                Some(Err(err)) => {
                    self.failure = Some(err);
                }
                None => {
                    cache.request_async(custom_path, Some(&default_path));
                    return Ok(self.sky.as_ref());
                }
            }
        }
        match cache.try_get(&default_path) {
            Some(Ok(pixels)) => {
                self.install_sky(default_path, pixels)?;
                Ok(self.sky.as_ref())
            }
            Some(Err(err)) => Err(format!("Astra sky: {err}")),
            None => {
                cache.request_async(default_path.clone(), Some(&default_path));
                Ok(self.sky.as_ref())
            }
        }
    }
    fn sky(&mut self, settings: &Value) -> Result<Option<&BitmapView>, String> {
        if self.async_sky {
            return self.refresh_sky_nonblocking(settings);
        }
        let photo = Self::desired_photo(settings);
        let default_path = self.root.join("astra/deep-sky.jpg");
        let cache = photo_cache();
        if self.sky.is_none() || self.photo != photo {
            self.photo = photo.clone();
            self.failure = None;
            let chosen = if photo.is_empty() {
                None
            } else {
                let custom_path = PathBuf::from(&photo);
                match cache.get_blocking(&custom_path, Some(&default_path)) {
                    Ok(pixels) => Some((custom_path, pixels)),
                    Err(e) => {
                        self.failure = Some(e);
                        None
                    }
                }
            };
            let (target_path, pixels) = match chosen {
                Some(pair) => pair,
                None => {
                    let pixels = cache
                        .get_blocking(&default_path, Some(&default_path))
                        .map_err(|e| format!("Astra sky: {e}"))?;
                    (default_path, pixels)
                }
            };
            self.install_sky(target_path, pixels)?;
        }
        Ok(self.sky.as_ref())
    }
    fn fill(
        &mut self,
        p: &mut Paint<'_>,
        path: &[f32],
        input: &PointerInput,
        settings: &Value,
        flow: Option<&AstraModel>,
    ) -> Result<(), String> {
        self.fill_lit(p, path, input, settings, flow, None)
    }
    fn fill_lit(
        &mut self,
        p: &mut Paint<'_>,
        path: &[f32],
        input: &PointerInput,
        settings: &Value,
        flow: Option<&AstraModel>,
        light: Option<(&AstraModel, &[(V2, f64); 2])>,
    ) -> Result<(), String> {
        let side = p.canvas.width;
        let hot = p.hot;
        let scale = p.scale;
        let inverse = inverse(p.canvas.matrix());
        p.canvas.path(path, hot, hot, scale, 0x69000000, Some(3.2));
        let desktop = self
            .desktop
            .tile(input.x - hot as i32, input.y - hot as i32, side, side)?;
        let sky_view = if desktop.is_some() {
            None
        } else {
            self.sky(settings)?
        };
        let bounds = monitor_bounds(input.x, input.y);
        let sample = sky_view.map(|sky| {
            let cover =
                (bounds.2 as f64 / sky.width as f64).max(bounds.3 as f64 / sky.height as f64);
            let sx = bounds.0 as f64 + (bounds.2 as f64 - sky.width as f64 * cover) / 2.0;
            let sy = bounds.1 as f64 + (bounds.3 as f64 - sky.height as f64 * cover) / 2.0;
            (
                ((input.x as f64 - hot as f64 - sx) / cover) as f32,
                ((input.y as f64 - hot as f64 - sy) / cover) as f32,
                side as f32 / cover as f32,
                side as f32 / cover as f32,
            )
        });
        p.canvas.with_clip_path(path, hot, hot, scale, |canvas| {
            canvas.with_matrix(inverse, |c| {
                if let Some(tile) = desktop.as_ref() {
                    c.draw_image(
                        tile,
                        (0.0, 0.0, side as f32, side as f32),
                        None,
                        1.0,
                        7,
                        false,
                    );
                } else if let Some(sky) = sky_view {
                    c.draw_bitmap_view(
                        sky,
                        (0.0, 0.0, side as f32, side as f32),
                        sample,
                        1.0,
                        7,
                    );
                } else {
                    c.fill_rect(0.0, 0.0, side as f32, side as f32, 0xff010306);
                }
            });
            let mut starpaint = Paint { canvas, hot, scale };
            if let Some(state) = flow {
                if state.comet_amount > 0.02 {
                    let dir = V2 {
                        x: state.comet_angle.cos(),
                        y: state.comet_angle.sin(),
                    };
                    for i in 0..160 {
                        let x =
                            (i as f64 * 23.731 + state.stars.x + dir.x * state.comet_flow_phase)
                                .rem_euclid(64.0)
                                - 32.0;
                        let y = ((i * i) as f64 * 9.173
                            + state.stars.y
                            + dir.y * state.comet_flow_phase)
                            .rem_euclid(64.0)
                            - 32.0;
                        let r = if i % 17 == 0 {
                            0.95
                        } else if i % 5 == 0 {
                            0.6
                        } else {
                            0.4
                        };
                        let fade = ((8.5 + 13.0 * state.comet_amount - x * dir.x - y * dir.y)
                            / 5.0)
                            .clamp(0.0, 1.0);
                        if fade <= 0.02 {
                            continue;
                        }
                        let alpha = if i % 17 == 0 { 1.0 } else { 0.85 } * fade;
                        let streak = 3.2 * state.comet_amount * if r > 0.5 { 1.2 } else { 0.8 };
                        if streak > 0.3 {
                            starpaint.polyline(
                                &[
                                    ((x - dir.x * streak) as f32, (y - dir.y * streak) as f32),
                                    (x as f32, y as f32),
                                ],
                                argb(COLORS[i % 4], 115.0 * alpha / 255.0),
                                r as f32 * 1.1,
                                true,
                            )
                        }
                        starpaint.star(x, y, r, COLORS[i % 4], alpha, 1.0, 0.0)
                    }
                }
            }
            if let Some((state, positions)) = light {
                for (i, &(pos, depth)) in positions.iter().enumerate() {
                    let near = (depth + 1.0) / 2.0;
                    if near >= 0.5 {
                        starpaint.radial(
                            pos.x,
                            pos.y,
                            11.0,
                            if i == 0 { COLORS[2] } else { COLORS[1] },
                            0.32 * (near - 0.5)
                                * 2.0
                                * super::models::smooth(state.binary_presence),
                            0.0,
                        );
                    }
                }
            }
        });
        p.canvas.path(path, hot, hot, scale, 0x4af2f5f7, Some(2.5));
        p.canvas.path(path, hot, hot, scale, 0xf5f2f5f7, Some(1.25));
        Ok(())
    }
}
struct Paint<'a> {
    canvas: &'a mut Canvas,
    hot: f32,
    scale: f32,
}
impl Paint<'_> {
    fn ellipse(&mut self, x: f64, y: f64, w: f64, h: f64, color: u32) {
        self.canvas.ellipse(
            self.hot + x as f32 * self.scale,
            self.hot + y as f32 * self.scale,
            w as f32 * self.scale,
            h as f32 * self.scale,
            color,
            None,
        )
    }
    fn radial(&mut self, x: f64, y: f64, r: f64, color: u32, opacity: f64, focus: f32) {
        self.canvas.radial_ellipse(
            self.hot + (x - r) as f32 * self.scale,
            self.hot + (y - r) as f32 * self.scale,
            (2.0 * r) as f32 * self.scale,
            (2.0 * r) as f32 * self.scale,
            argb(color, opacity),
            color,
            focus,
        );
    }
    fn polyline(&mut self, points: &[(f32, f32)], color: u32, width: f32, round_caps: bool) {
        let points: Vec<_> = points
            .iter()
            .map(|&(x, y)| (self.hot + x * self.scale, self.hot + y * self.scale))
            .collect();
        self.canvas
            .polyline(&points, color, width * self.scale, round_caps);
    }
    fn star(
        &mut self,
        x: f64,
        y: f64,
        mut radius: f64,
        color: u32,
        opacity: f64,
        halo: f64,
        contrast: f64,
    ) {
        if contrast > 0.01 && opacity > 0.02 {
            let pit = (radius * 2.6 * halo).max(2.2);
            self.radial(
                x,
                y,
                pit,
                0x05090f,
                (215.0 * opacity * contrast / 255.0).clamp(0.0, 1.0),
                0.5,
            );
        }
        if radius > 0.6 {
            self.radial(
                x,
                y,
                radius * 3.0 * halo,
                color,
                115.0 * opacity / 255.0,
                0.0,
            )
        }
        let r = ((color >> 16) & 255).saturating_add(40).min(255);
        let g = ((color >> 8) & 255).saturating_add(40).min(255);
        let b = (color & 255).saturating_add(40).min(255);
        if radius > 0.6 {
            radius *= 0.65
        }
        self.ellipse(
            x - radius,
            y - radius,
            radius * 2.0,
            radius * 2.0,
            argb(r << 16 | g << 8 | b, 245.0 * opacity / 255.0),
        );
    }
    fn binary(&mut self, state: &AstraModel, positions: &[(V2, f64); 2], pass: usize) {
        let presence = super::models::smooth(state.binary_presence);
        let born = 0.3 + 0.7 * presence;
        for i in 0..2 {
            let (pos, depth) = positions[i];
            if (depth >= 0.0) != (pass == 1) {
                continue;
            }
            let near = (depth + 1.0) / 2.0;
            let size = if i == 0 { 1.9 } else { 2.1 } * (0.78 + 0.37 * near) * born;
            let color = if i == 0 { COLORS[2] } else { COLORS[1] };
            let lag = state.binary_lag[i];
            let stretch = lag.x.hypot(lag.y) / 10.5;
            if stretch > 0.15 {
                for k in 1..=3 {
                    self.star(
                        pos.x + lag.x * k as f64 * 0.28,
                        pos.y + lag.y * k as f64 * 0.28,
                        size * (0.72 - k as f64 * 0.17),
                        color,
                        stretch * (0.42 - k as f64 * 0.1),
                        1.0,
                        0.7,
                    )
                }
            }
            self.star(
                pos.x,
                pos.y,
                size,
                color,
                (0.5 + 0.5 * near) * presence,
                if pass == 1 { 1.25 } else { 1.0 },
                1.0,
            );
        }
    }
    fn galaxy(&mut self, state: &AstraModel) {
        let scale = 1.0 + 0.12 * (1.0 - state.link_gather()) - 0.18 * state.link_press;
        let wind = 1.0 + 0.3 * state.link_press.max(0.0);
        let life = if state.link_burst >= 0.0 {
            1.0 - state.link_burst_age / 0.5
        } else {
            0.0
        };
        let mut dust = Vec::with_capacity(240);
        for i in 0..240 {
            let t = ((i / 3) as f64 + 0.5) / 80.0;
            let r = (2.0 + 21.0 * t) * scale;
            let a = (i % 3) as f64 * TAU / 3.0 + t * 5.2 * wind - state.link_angle;
            let scatter = (i as f64 * 71.7).sin() * (0.2 + r * 0.045);
            let blot = ((if i % 19 == 0 {
                0.7
            } else {
                0.22 + (1.0 - t) * 0.23
            }) * 2.9
                + 0.5)
                * (1.0 - t * 0.6);
            dust.push((
                self.hot + ((r + scatter) * a.cos() - blot) as f32 * self.scale,
                self.hot + ((r + scatter) * a.sin() * 0.85 - blot) as f32 * self.scale,
                (blot * 2.0) as f32 * self.scale,
                (blot * 2.0) as f32 * self.scale,
            ));
        }
        self.canvas.ellipses(&dust, 0x6905090f, None);
        for i in 0..240 {
            let t = ((i / 3) as f64 + 0.5) / 80.0;
            let r = (2.0 + 21.0 * t) * scale;
            let a = (i % 3) as f64 * TAU / 3.0 + t * 5.2 * wind - state.link_angle;
            let scatter = (i as f64 * 71.7).sin() * (0.2 + r * 0.045);
            let bump = if life > 0.0 {
                life * (-((r - state.link_burst) / 4.5).powi(2)).exp() * 1.2
            } else {
                0.0
            };
            let size = if i % 19 == 0 {
                0.7
            } else {
                0.22 + (1.0 - t) * 0.23
            } * (1.0 + bump * 0.6);
            self.star(
                (r + scatter) * a.cos(),
                (r + scatter) * a.sin() * 0.85,
                size,
                COLORS[i % 4],
                ((1.0 - t * 0.72) * (1.0 + bump)).min(1.0),
                1.0,
                0.0,
            );
        }
        self.ellipse(-2.2, -2.2, 4.4, 4.4, 0x82070c13);
        let flare = state.link_glow();
        if flare > 0.01 {
            self.star(
                0.0,
                0.0,
                1.6 + 2.4 * flare,
                0xffffff,
                (flare * 1.4).min(1.0),
                1.6,
                0.0,
            )
        }
        self.star(
            0.0,
            0.0,
            1.6 * (1.0 + 0.35 * flare),
            0xffffff,
            1.0,
            1.0,
            1.0,
        );
        self.ellipse(-0.85, -0.85, 1.7, 1.7, 0xffffffff);
    }
    fn grid(&mut self, state: &AstraModel, opacity: f64, depth: f64) {
        if opacity <= 0.01 {
            return;
        }
        if depth > 0.01 {
            let (p, _) = state.grid_warp(0.0, 0.0, depth);
            self.radial(
                p.x,
                p.y,
                12.0 * 1.9,
                0,
                0.25 * opacity * depth.min(1.0) * 0.8,
                0.0,
            )
        }
        for pass in 0..2 {
            let pa = if pass == 0 { 0.35 } else { 0.65 };
            let width = if pass == 0 { 1.8 } else { 0.8 };
            let color = if pass == 0 { 0x040812 } else { 0xacd1f6 };
            for axis in 0..2 {
                for line in -4_i32..=4 {
                    let line_fade = 1.0 - line.abs() as f64 / 5.0;
                    let mut points = vec![];
                    let mut alphas = vec![];
                    for j in 0..=43 {
                        let t = -64.0 + j as f64 * 3.0;
                        let (x, y) = if axis == 0 {
                            (t, line as f64 * 9.5)
                        } else {
                            (line as f64 * 9.5, t)
                        };
                        let (p, well) = state.grid_warp(x, y, depth);
                        let fade = (1.0 - t.abs() / 64.0).max(0.0).powi(3) * line_fade * opacity;
                        points.push((p.x as f32, p.y as f32));
                        alphas.push(
                            (fade * pa * if pass == 0 { 1.0 } else { 1.0 + well * 0.6 }).min(1.0),
                        );
                    }
                    let mut level = -1_i32;
                    let mut run = vec![];
                    for j in 0..43 {
                        let segment = (((alphas[j] + alphas[j + 1]) / 2.0) * 16.0).round() as i32;
                        if segment != level {
                            if run.len() >= 2 && level > 0 {
                                self.polyline(
                                    &run,
                                    ((level * 255 / 16).min(255) as u32) << 24 | color,
                                    width,
                                    false,
                                )
                            }
                            run.clear();
                            level = segment;
                            run.push(points[j]);
                        }
                        run.push(points[j + 1]);
                    }
                    if run.len() >= 2 && level > 0 {
                        self.polyline(
                            &run,
                            ((level * 255 / 16).min(255) as u32) << 24 | color,
                            width,
                            false,
                        )
                    }
                }
            }
        }
        for i in -4_i32..=4 {
            for k in -4_i32..=4 {
                let x = i as f64 * 9.5;
                let y = k as f64 * 9.5;
                let (p, well) = state.grid_warp(x, y, depth);
                let fade =
                    (1.0 - x.abs() / 64.0).powi(3) * (1.0 - y.abs() / 64.0).powi(3) * opacity;
                let alpha = fade * 0.6 * (0.35 + 0.65 * well);
                if alpha < 0.02 {
                    continue;
                }
                let r = 0.6 * (0.6 + well * 0.8);
                self.ellipse(p.x - r, p.y - r, r * 2.0, r * 2.0, argb(0xffffff, alpha));
            }
        }
    }
}
fn argb(color: u32, opacity: f64) -> u32 {
    ((opacity * 255.0).clamp(0.0, 255.0) as u32) << 24 | color & 0xffffff
}
fn polygon(points: &[(f32, f32)]) -> Vec<f32> {
    let mut p = vec![];
    for (i, &(x, y)) in points.iter().enumerate() {
        p.extend([if i == 0 { 0.0 } else { 1.0 }, x, y]);
    }
    p.push(3.0);
    p
}
fn rounded(vertices: &[(f32, f32)], radius: f32) -> Vec<f32> {
    let mut p = vec![];
    for i in 0..vertices.len() {
        let v = vertices[i];
        let near = |to: (f32, f32)| {
            let d = (to.0 - v.0).hypot(to.1 - v.1);
            let t = (radius / d.max(0.001)).min(0.25);
            (v.0 + (to.0 - v.0) * t, v.1 + (to.1 - v.1) * t)
        };
        let a = near(vertices[(i + vertices.len() - 1) % vertices.len()]);
        let b = near(vertices[(i + 1) % vertices.len()]);
        p.extend([
            if i == 0 { 0.0 } else { 1.0 },
            a.0,
            a.1,
            2.0,
            v.0,
            v.1,
            v.0,
            v.1,
            b.0,
            b.1,
        ]);
    }
    p.push(3.0);
    p
}
pub(super) fn grab_points(amount: f64, crease: bool) -> Vec<(f32, f32)> {
    super::grab_geometry::points(amount, crease)
}
fn inverse(m: [f32; 6]) -> [f32; 6] {
    let d = m[0] * m[3] - m[1] * m[2];
    if d.abs() < 0.000001 {
        return [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    }
    [
        m[3] / d,
        -m[1] / d,
        -m[2] / d,
        m[0] / d,
        (m[2] * m[5] - m[3] * m[4]) / d,
        (m[1] * m[4] - m[0] * m[5]) / d,
    ]
}
pub(super) fn preview_position() -> (i32, i32) {
    let (x, y, w, h) = monitor_bounds(0, 0);
    (x + w / 2, y + h / 2)
}
#[cfg(test)]
thread_local! {static TEST_MONITOR:std::cell::Cell<Option<(i32,i32,i32,i32)>>=const{std::cell::Cell::new(None)};}
fn monitor_bounds(x: i32, y: i32) -> (i32, i32, i32, i32) {
    #[cfg(test)]
    if let Some(bounds) = TEST_MONITOR.get() {
        return bounds;
    }
    let r = crate::platform::monitor_bounds((x, y));
    (r.left, r.top, r.width().max(1), r.height().max(1))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_astra_geometry_matches_original_over_independent_orbits_and_presence() {
        TEST_MONITOR.set(Some((-960, -540, 1920, 1080)));
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        let mut painter = AstraPainter::new(&root);
        let cases: Value = serde_json::from_str(include_str!(
            "../../assets/pointer/astra-native-reference.json"
        ))
        .unwrap();
        let mut failures = vec![];
        for case in cases.as_array().unwrap() {
            let kind = CursorKind::from_index(case["kind"].as_u64().unwrap() as usize).unwrap();
            let mut state = AstraModel::default();
            state.time = case["time"].as_f64().unwrap();
            state.vertical_roll = 0.73;
            state.horizontal_roll = 1.18;
            let frame = painter
                .render(
                    &state,
                    &PointerInput::default(),
                    kind,
                    0.,
                    case["scale"].as_f64().unwrap(),
                    &Value::Null,
                    super::super::axis_angle(kind),
                    case["presence"].as_f64().unwrap(),
                )
                .unwrap()
                .unwrap();
            let reference =
                Canvas::load(&root.join("pointer").join(case["file"].as_str().unwrap())).unwrap();
            reference.flush();
            assert_eq!(
                (frame.width, frame.height, frame.hotspot_x),
                (
                    reference.width,
                    reference.height,
                    case["hot"].as_i64().unwrap() as i32
                )
            );
            let error = frame
                .pixels
                .iter()
                .zip(&reference.pixels)
                .map(|(a, b)| a.abs_diff(*b) as u64)
                .sum::<u64>() as f64
                / frame.pixels.len() as f64;
            if error >= 1.0 {
                failures.push(format!("{}: {error:.4}", case["file"]));
                let mut actual = Canvas::new(frame.width, frame.height).unwrap();
                actual.pixels.clone_from(&frame.pixels);
                let path = root
                    .parent()
                    .unwrap()
                    .join("artifacts")
                    .join(format!("actual-{}", case["file"].as_str().unwrap()));
                let mut rgba = actual.pixels.clone();
                for p in rgba.chunks_exact_mut(4) {
                    if p[3] > 0 {
                        for k in 0..3 {
                            p[k] = (p[k] as u32 * 255 / p[3] as u32).min(255) as u8;
                        }
                    }
                    p.swap(0, 2);
                }
                let _ = image::save_buffer(
                    path,
                    &rgba,
                    frame.width,
                    frame.height,
                    image::ColorType::Rgba8,
                );
            }
        }
        TEST_MONITOR.set(None);
        assert!(
            failures.is_empty(),
            "Original Astra drawing discrepancies:\n{}",
            failures.join("\n")
        );
    }

    #[test]
    fn astra_painters_share_single_decoded_sky_and_async_mode_never_fails() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        let mut a = AstraPainter::new(&root);
        let mut b = AstraPainter::new(&root);
        b.set_async_sky(true);
        let state = AstraModel::default();
        let frame_a = a
            .render(
                &state,
                &PointerInput::default(),
                CursorKind::Normal,
                0.0,
                1.0,
                &Value::Null,
                0.0,
                1.0,
            )
            .unwrap()
            .unwrap();
        assert!(frame_a.width > 0 && frame_a.pixels.iter().any(|&v| v > 0));
        b.prepare_background(&Value::Null, true);
        let frame_b = b
            .render(
                &state,
                &PointerInput::default(),
                CursorKind::Normal,
                0.0,
                1.0,
                &Value::Null,
                0.0,
                1.0,
            )
            .unwrap()
            .unwrap();
        assert_eq!(frame_a.pixels, frame_b.pixels);
        let default_path = root.join("astra/deep-sky.jpg");
        let cached = photo_cache().try_get(&default_path).unwrap().unwrap();
        assert!(a.sky.as_ref().unwrap().shares(&cached));
        assert!(b.sky.as_ref().unwrap().shares(&cached));
    }
}
