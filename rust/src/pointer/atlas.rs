use super::PointerFrame;
mod toon_render;
use image::RgbaImage;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::{mpsc, Arc, Mutex, OnceLock},
    thread,
};

fn shared_rest_images() -> &'static Mutex<HashMap<PathBuf, Arc<RgbaImage>>> {
    static REST_CACHE: OnceLock<Mutex<HashMap<PathBuf, Arc<RgbaImage>>>> = OnceLock::new();
    REST_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn prewarm_rest_images(paths: Vec<PathBuf>) {
    static PREWARMED: OnceLock<()> = OnceLock::new();
    PREWARMED.get_or_init(|| {
        let _ = thread::Builder::new()
            .name("InterestingMouse pointer rest prewarmer".into())
            .spawn(move || {
                for path in paths {
                    let already = shared_rest_images()
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .contains_key(&path);
                    if already {
                        continue;
                    }
                    if let Ok(im) = image::open(&path) {
                        let decoded = Arc::new(im.to_rgba8());
                        shared_rest_images()
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .insert(path, decoded);
                    }
                }
                crate::platform::scheduling::Target::Pointer.notify();
            });
    });
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClipFrame {
    pub rect: [u32; 4],
    pub offset: [f64; 2],
}
#[derive(Clone, Debug)]
pub struct Clip {
    pub file: String,
    pub duration: f64,
    pub cycle: f64,
    pub frames: Vec<ClipFrame>,
    pub aliases: Vec<usize>,
    pub group: String,
    pub from: String,
    pub to: String,
    pub kind: String,
    pub radius: f64,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub clip: String,
    pub frame: usize,
    pub rotation: f64,
    pub weight: f64,
    pub mix: f64,
    pub looped: bool,
    pub radius_hint: f64,
}
impl Layer {
    pub fn new(clip: String, frame: usize, rotation: f64, weight: f64) -> Self {
        Self {
            clip,
            frame,
            rotation,
            weight,
            mix: 0.0,
            looped: false,
            radius_hint: 0.0,
        }
    }
    pub fn sampled(clip: String, frame: f64, rotation: f64, weight: f64, looped: bool) -> Self {
        let position = frame.max(0.0);
        Self {
            clip,
            frame: position.floor() as usize,
            rotation,
            weight,
            mix: position.fract(),
            looped,
            radius_hint: 0.0,
        }
    }
}

/// Cache is bounded by decoded bytes, allowing the single currently used image if
/// it exceeds the budget. It holds original straight RGBA; composition below
/// interpolates premultiplied channels so transparent edges cannot acquire halos.
pub struct Atlas {
    toon_cache: toon_render::Cache,
    root: PathBuf,
    pub manifest: Value,
    pub clips: HashMap<String, Clip>,
    pub master_scale: f64,
    images: HashMap<String, Arc<RgbaImage>>,
    order: VecDeque<String>,
    bytes: usize,
    jobs: Option<(
        mpsc::SyncSender<(String, PathBuf)>,
        mpsc::Receiver<(String, Result<Arc<RgbaImage>, String>)>,
    )>,
    pending: HashSet<String>,
    errors: HashMap<String, String>,
}
impl Atlas {
    pub fn load(root: &Path, name: &str) -> Result<Self, String> {
        let bytes = std::fs::read(root.join(name))
            .map_err(|e| format!("{}: {e}", root.join(name).display()))?;
        let manifest: Value = serde_json::from_slice(&bytes)
            .map_err(|e| format!("{}: {e}", root.join(name).display()))?;
        if manifest["version"].as_i64() != Some(1) {
            return Err(format!(
                "Unsupported pointer manifest version: {}",
                root.join(name).display()
            ));
        }
        let master_scale = manifest["masterScale"]
            .as_f64()
            .filter(|v| v.is_finite() && *v > 0.0)
            .ok_or("Missing masterScale")?;
        let mut clips = HashMap::new();
        for (id, c) in manifest["clips"].as_object().ok_or("Missing clips")? {
            let filename = c["atlas"].as_str().ok_or("Missing atlas filename")?;
            // Source manifests are local data, never allow a clip to escape assets.
            if filename.contains(['/', '\\']) || filename.contains("..") {
                return Err(format!("Invalid atlas filename: {filename}"));
            }
            let mut frames = vec![];
            for f in c["frames"].as_array().ok_or("Missing clip frames")? {
                let r = f["r"]
                    .as_array()
                    .filter(|a| a.len() == 4)
                    .ok_or("Invalid frame rectangle")?;
                let o = f["o"]
                    .as_array()
                    .filter(|a| a.len() == 2)
                    .ok_or("Invalid frame offset")?;
                let mut rect = [0; 4];
                for n in 0..4 {
                    rect[n] = u32::try_from(r[n].as_u64().ok_or("Invalid rectangle coordinate")?)
                        .map_err(|_| "Rectangle too large")?;
                }
                if rect[2] == 0 || rect[3] == 0 {
                    return Err("Empty frame rectangle".into());
                }
                let offset = [
                    o[0].as_f64().ok_or("Invalid x offset")?,
                    o[1].as_f64().ok_or("Invalid y offset")?,
                ];
                if !offset.iter().all(|v| v.is_finite()) {
                    return Err("Nonfinite frame offset".into());
                }
                frames.push(ClipFrame { rect, offset });
            }
            if frames.is_empty() {
                return Err(format!("Empty clip {id}"));
            }
            let aliases = (0..frames.len())
                .map(|i| {
                    frames[..i]
                        .iter()
                        .position(|f| *f == frames[i])
                        .unwrap_or(i)
                })
                .collect();
            clips.insert(
                id.clone(),
                Clip {
                    file: filename.into(),
                    duration: c["duration"].as_f64().unwrap_or(0.0),
                    cycle: c["cycle"].as_f64().unwrap_or(0.0),
                    frames,
                    aliases,
                    group: c["group"].as_str().unwrap_or_default().into(),
                    from: c["from"].as_str().unwrap_or_default().into(),
                    to: c["to"].as_str().unwrap_or_default().into(),
                    kind: c["type"].as_str().unwrap_or_default().into(),
                    radius: c["radius"].as_f64().unwrap_or(0.0),
                },
            );
        }
        if manifest["groups"].is_object() {
            let mut rest_paths: Vec<PathBuf> = clips
                .values()
                .filter(|c| c.kind == "rest" || c.file.starts_with("rest-"))
                .map(|c| root.join(&c.file))
                .collect();
            rest_paths.sort();
            rest_paths.dedup();
            if !rest_paths.is_empty() {
                prewarm_rest_images(rest_paths);
            }
        }
        Ok(Self {
            toon_cache: Default::default(),
            root: root.into(),
            manifest,
            clips,
            master_scale,
            images: HashMap::new(),
            order: VecDeque::new(),
            bytes: 0,
            jobs: None,
            pending: HashSet::new(),
            errors: HashMap::new(),
        })
    }
    pub fn clip(&self, id: &str) -> Result<&Clip, String> {
        self.clips
            .get(id)
            .ok_or_else(|| format!("Missing pointer clip {id}"))
    }
    fn rest_group<'a>(&'a self, layer: &Layer) -> Option<&'a str> {
        let c = self.clips.get(&layer.clip)?;
        let frame = c.aliases.get(layer.frame).copied().unwrap_or(layer.frame);
        match c.kind.as_str() {
            "rest" if layer.clip == format!("rest.{}", c.group) => Some(&c.group),
            "transition" if frame == 0 => Some(&c.from),
            "transition" if frame == c.frames.len() - 1 => Some(&c.to),
            "scrub" if frame == 0 => Some(&c.group),
            "loop" if frame == 0 && matches!(layer.clip.as_str(), "loop.no" | "loop.pen") => {
                Some(&c.group)
            }
            _ => None,
        }
    }
    pub fn same_picture(&self, a: &Layer, b: &Layer) -> bool {
        (a.clip == b.clip
            && self
                .clips
                .get(&a.clip)
                .is_some_and(|c| c.aliases.get(a.frame) == c.aliases.get(b.frame)))
            || self
                .rest_group(a)
                .is_some_and(|group| Some(group) == self.rest_group(b))
    }
    pub fn progress_index(&self, id: &str, progress: f64) -> usize {
        self.clips
            .get(id)
            .map(|c| ((c.frames.len() - 1) as f64 * progress.clamp(0.0, 1.0)).round() as usize)
            .unwrap_or(0)
    }
    pub fn loop_index(&self, id: &str, time: f64) -> usize {
        self.clips
            .get(id)
            .map(|c| {
                if c.cycle > 0.0 {
                    ((time.rem_euclid(c.cycle) / c.cycle * c.frames.len() as f64) as usize)
                        .min(c.frames.len() - 1)
                } else {
                    0
                }
            })
            .unwrap_or(0)
    }
    pub fn loop_position(&self, id: &str, time: f64) -> f64 {
        self.clips
            .get(id)
            .map(|c| {
                if c.cycle > 0.0 {
                    time.rem_euclid(c.cycle) / c.cycle * c.frames.len() as f64
                } else {
                    0.0
                }
            })
            .unwrap_or(0.0)
    }
    fn add_image(&mut self, file: String, img: Arc<RgbaImage>) {
        if self.images.contains_key(&file) {
            return;
        }
        let bytes = img.as_raw().len();
        while self.bytes + bytes
            > if self.manifest["groups"].is_object() {
                4 * 1024 * 1024
            } else {
                48 * 1024 * 1024
            }
            && !self.order.is_empty()
        {
            if let Some(old) = self.order.pop_front() {
                if let Some(im) = self.images.remove(&old) {
                    self.bytes -= im.as_raw().len();
                }
            }
        }
        self.bytes += bytes;
        self.images.insert(file.clone(), img);
        self.order.push_back(file);
    }
    fn collect_jobs(&mut self) {
        let mut results = vec![];
        if let Some((_, rx)) = &self.jobs {
            while let Ok(result) = rx.try_recv() {
                results.push(result)
            }
        }
        for (file, result) in results {
            self.pending.remove(&file);
            match result {
                Ok(image) => self.add_image(file, image),
                Err(error) => {
                    self.errors.insert(file, error);
                }
            }
        }
    }
    /// Display-thread path: queue bounded decode work and keep the current
    /// visible picture until all requested atlases are ready. No PNG decoding
    /// or filesystem wait occurs on the pointer's hot path.
    pub fn prepare_live(&mut self, layers: &[Layer]) -> Result<bool, String> {
        self.collect_jobs();
        let mut files = vec![];
        for layer in layers {
            let canonical = self
                .rest_group(layer)
                .map(|g| format!("rest.{g}"))
                .filter(|id| self.clips.contains_key(id));
            let file = self
                .clip(canonical.as_deref().unwrap_or(&layer.clip))?
                .file
                .clone();
            if !files.contains(&file) {
                files.push(file)
            }
        }
        let missing: Vec<_> = files
            .into_iter()
            .filter(|file| !self.images.contains_key(file))
            .collect();
        if missing.is_empty() {
            return Ok(true);
        }
        if self.jobs.is_none() {
            let (tx, rx) = mpsc::sync_channel::<(String, PathBuf)>(4);
            let (result_tx, result_rx) = mpsc::channel();
            thread::Builder::new()
                .name("InterestingMouse pointer image decoder".into())
                .spawn(move || {
                    while let Ok((file, path)) = rx.recv() {
                        let result = image::open(&path)
                            .map(|im| Arc::new(im.to_rgba8()))
                            .map_err(|e| format!("{}: {e}", path.display()));
                        if result_tx.send((file, result)).is_err() {
                            break;
                        }
                        crate::platform::scheduling::Target::Pointer.notify();
                    }
                })
                .map_err(|e| e.to_string())?;
            self.jobs = Some((tx, result_rx));
        }
        for file in missing {
            if let Some(error) = self.errors.get(&file) {
                return Err(error.clone());
            }
            if !self.pending.contains(&file) {
                let (tx, _) = self.jobs.as_ref().unwrap();
                if tx.try_send((file.clone(), self.root.join(&file))).is_ok() {
                    self.pending.insert(file);
                }
            }
        }
        Ok(false)
    }
    fn image(&mut self, file: &str) -> Result<Arc<RgbaImage>, String> {
        self.collect_jobs();
        if let Some(img) = self.images.get(file) {
            self.order.retain(|s| s != file);
            self.order.push_back(file.into());
            return Ok(img.clone());
        }
        let full_path = self.root.join(file);
        let shareable_rest = self.manifest["groups"].is_object() && file.starts_with("rest-");
        if shareable_rest {
            if let Some(shared) = shared_rest_images()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&full_path)
                .cloned()
            {
                self.add_image(file.into(), shared.clone());
                return Ok(shared);
            }
        }
        let img = Arc::new(
            image::open(&full_path)
                .map_err(|e| format!("{}: {e}", full_path.display()))?
                .to_rgba8(),
        );
        if shareable_rest {
            shared_rest_images()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .entry(full_path)
                .or_insert_with(|| img.clone());
        }
        self.add_image(file.into(), img.clone());
        Ok(img)
    }
    pub fn render(&mut self, layers: &[Layer], scale: f64) -> Result<PointerFrame, String> {
        self.render_colored(layers, scale, None)
    }
    pub fn render_colored(
        &mut self,
        layers: &[Layer],
        scale: f64,
        palette: Option<[u32; 3]>,
    ) -> Result<PointerFrame, String> {
        if palette.is_none() && self.manifest["groups"].is_object() {
            return self.render_toon(layers, scale);
        }
        let ratio = (scale / self.master_scale).clamp(0.002, 8.0);
        let mut prepared = vec![];
        let mut radius = 1.0_f64;
        for layer in layers.iter().filter(|l| l.weight > 0.00001) {
            let canonical = self
                .rest_group(layer)
                .map(|group| format!("rest.{group}"))
                .filter(|id| self.clips.contains_key(id));
            let clip = self
                .clip(canonical.as_deref().unwrap_or(&layer.clip))?
                .clone();
            for (frame_index, fraction) in [
                (layer.frame, 1.0 - layer.mix),
                (
                    if layer.looped {
                        (layer.frame + 1) % clip.frames.len()
                    } else {
                        (layer.frame + 1).min(clip.frames.len() - 1)
                    },
                    layer.mix,
                ),
            ] {
                if fraction <= 0.00001 {
                    continue;
                }
                let f = clip.frames[frame_index.min(clip.frames.len() - 1)].clone();
                let image = self.image(&clip.file)?;
                if f.rect[0]
                    .checked_add(f.rect[2])
                    .is_none_or(|x| x > image.width())
                    || f.rect[1]
                        .checked_add(f.rect[3])
                        .is_none_or(|y| y > image.height())
                {
                    return Err(format!(
                        "Frame outside atlas {}:{}",
                        layer.clip, layer.frame
                    ));
                }
                let a = layer.rotation.to_radians();
                let (s, c) = a.sin_cos();
                for (x, y) in [
                    (f.offset[0], f.offset[1]),
                    (f.offset[0] + f.rect[2] as f64, f.offset[1]),
                    (f.offset[0], f.offset[1] + f.rect[3] as f64),
                    (
                        f.offset[0] + f.rect[2] as f64,
                        f.offset[1] + f.rect[3] as f64,
                    ),
                ] {
                    radius = radius
                        .max(((x * c - y * s) * ratio).abs())
                        .max(((x * s + y * c) * ratio).abs());
                }
                prepared.push((image, f, layer.weight.clamp(0.0, 1.0) * fraction, s, c));
            }
        }
        let hotspot = radius.ceil() as i32 + 3;
        let size = (hotspot * 2 + 1) as u32;
        let mut frame = PointerFrame {
            width: size,
            height: size,
            pixels: vec![0; (size * size * 4) as usize],
            hotspot_x: hotspot,
            hotspot_y: hotspot,
        };
        // Layers are additive weights of the same cursor picture, as in the
        // original premultiplied interpolation. This avoids opacity pumping.
        for y in 0..size {
            for x in 0..size {
                let dx = (x as f64 - hotspot as f64) / ratio;
                let dy = (y as f64 - hotspot as f64) / ratio;
                let mut rgba = [0.0; 4];
                for (image, f, w, s, c) in &prepared {
                    let tx = dx * c + dy * s - f.offset[0];
                    let ty = -dx * s + dy * c - f.offset[1];
                    if tx < -1.0 || ty < -1.0 || tx > f.rect[2] as f64 || ty > f.rect[3] as f64 {
                        continue;
                    }
                    let sx = tx.floor() as i32;
                    let sy = ty.floor() as i32;
                    let fx = tx - sx as f64;
                    let fy = ty - sy as f64;
                    for (ox, oy, weight) in [
                        (0, 0, (1.0 - fx) * (1.0 - fy)),
                        (1, 0, fx * (1.0 - fy)),
                        (0, 1, (1.0 - fx) * fy),
                        (1, 1, fx * fy),
                    ] {
                        let ix = sx + ox;
                        let iy = sy + oy;
                        if ix < 0 || iy < 0 || ix >= f.rect[2] as i32 || iy >= f.rect[3] as i32 {
                            continue;
                        }
                        let p = image
                            .get_pixel(f.rect[0] + ix as u32, f.rect[1] + iy as u32)
                            .0;
                        let factor = weight * w;
                        let alpha = p[3] as f64 / 255.0;
                        for k in 0..3 {
                            rgba[k] += p[k] as f64 * alpha * factor
                        }
                        rgba[3] += p[3] as f64 * factor;
                    }
                }
                if let Some(colors) = palette {
                    let weights = [rgba[0] / 255.0, rgba[1] / 255.0, rgba[2] / 255.0];
                    for c in 0..3 {
                        rgba[c] = colors
                            .iter()
                            .enumerate()
                            .map(|(p, color)| ((color >> (16 - c * 8)) & 255) as f64 * weights[p])
                            .sum();
                    }
                }
                let i = ((y * size + x) * 4) as usize;
                frame.pixels[i] = rgba[2].round().clamp(0.0, 255.0) as u8;
                frame.pixels[i + 1] = rgba[1].round().clamp(0.0, 255.0) as u8;
                frame.pixels[i + 2] = rgba[0].round().clamp(0.0, 255.0) as u8;
                frame.pixels[i + 3] = rgba[3].round().clamp(0.0, 255.0) as u8;
            }
        }
        Ok(frame)
    }
}

pub fn blend(a: &PointerFrame, b: &PointerFrame, amount: f64) -> PointerFrame {
    let left = a.hotspot_x.max(b.hotspot_x);
    let top = a.hotspot_y.max(b.hotspot_y);
    let right = (a.width as i32 - a.hotspot_x).max(b.width as i32 - b.hotspot_x);
    let bottom = (a.height as i32 - a.hotspot_y).max(b.height as i32 - b.hotspot_y);
    let width = (left + right) as u32;
    let height = (top + bottom) as u32;
    let mut f = PointerFrame {
        width,
        height,
        pixels: vec![0; (width * height * 4) as usize],
        hotspot_x: left,
        hotspot_y: top,
    };
    for (src, w) in [
        (a, 1.0 - amount.clamp(0.0, 1.0)),
        (b, amount.clamp(0.0, 1.0)),
    ] {
        let dx = left - src.hotspot_x;
        let dy = top - src.hotspot_y;
        for y in 0..src.height {
            for x in 0..src.width {
                let si = ((y * src.width + x) * 4) as usize;
                let di = (((y + dy as u32) * width + x + dx as u32) * 4) as usize;
                for c in 0..4 {
                    f.pixels[di + c] = ((f.pixels[di + c] as f64) + (src.pixels[si + c] as f64) * w)
                        .round()
                        .min(255.0) as u8;
                }
            }
        }
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn blend_aligns_real_hotspots() {
        let a = PointerFrame {
            width: 1,
            height: 1,
            pixels: vec![0, 0, 255, 255],
            hotspot_x: 0,
            hotspot_y: 0,
        };
        let b = PointerFrame {
            width: 3,
            height: 3,
            pixels: vec![0; 36],
            hotspot_x: 1,
            hotspot_y: 1,
        };
        let f = blend(&a, &b, 0.5);
        assert_eq!((f.hotspot_x, f.hotspot_y), (1, 1));
        assert_eq!(f.pixels[18], 128);
    }
}
