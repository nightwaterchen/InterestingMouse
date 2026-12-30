//! Original cached bicubic tiles, subpixel phase, integer weights and rotation.
use super::*;
use crate::platform::Canvas;
type Key = (String, usize, i32);
struct Tile {
    canvas: Canvas,
    x: i32,
    y: i32,
}
#[derive(Default)]
pub(super) struct Cache {
    tiles: HashMap<Key, Arc<Tile>>,
    order: VecDeque<Key>,
    bytes: usize,
}
impl Cache {
    fn get(&mut self, key: &Key) -> Option<Arc<Tile>> {
        let result = self.tiles.get(key)?.clone();
        self.order.retain(|k| k != key);
        self.order.push_back(key.clone());
        Some(result)
    }
    fn insert(&mut self, key: Key, tile: Arc<Tile>) {
        if self.tiles.contains_key(&key) {
            return;
        }
        let bytes = tile.canvas.pixels.len();
        while self.bytes + bytes > 48 * 1024 * 1024 && self.order.len() > 2 {
            if let Some(old) = self.order.pop_front() {
                if let Some(tile) = self.tiles.remove(&old) {
                    self.bytes -= tile.canvas.pixels.len();
                }
            }
        }
        self.bytes += bytes;
        self.tiles.insert(key.clone(), tile);
        self.order.push_back(key);
    }
}
fn scale_key(scale: f64) -> i32 {
    ((scale as f32 * 200.).round_ties_even() as i32).max(1)
}
impl Atlas {
    fn canonical_layer(&self, layer: &Layer) -> Layer {
        let mut layer = layer.clone();
        if let Some(id) = self
            .rest_group(&layer)
            .map(|g| format!("rest.{g}"))
            .filter(|id| self.clips.contains_key(id))
        {
            layer.clip = id;
            layer.frame = 0;
            layer.mix = 0.;
        } else if let Some(c) = self.clips.get(&layer.clip) {
            layer.frame = c.aliases.get(layer.frame).copied().unwrap_or(layer.frame);
        }
        layer
    }
    /// Rest atlases may decode synchronously, exactly like GetLiveTile. Large
    /// animation atlases stay on the bounded background worker.
    pub fn live_layers(&mut self, layers: &[Layer], scale: f64) -> Result<Vec<Layer>, String> {
        if !self.manifest["groups"].is_object() {
            self.prepare_live(layers)?;
            return Ok(layers.to_vec());
        }
        self.collect_jobs();
        let key = scale_key(scale);
        let wanted: Vec<_> = layers
            .iter()
            .filter(|l| {
                let c = self.canonical_layer(l);
                !self.toon_cache.tiles.contains_key(&(c.clip, c.frame, key))
            })
            .cloned()
            .collect();
        self.prepare_live(&wanted)?;
        let mut result = vec![];
        for requested in layers {
            let mut layer = self.canonical_layer(requested);
            let clip = self.clip(&layer.clip)?.clone();
            let tile_key = (layer.clip.clone(), layer.frame, key);
            if self.toon_cache.tiles.contains_key(&tile_key)
                || self.images.contains_key(&clip.file)
                || clip.kind == "rest"
            {
                result.push(layer);
                continue;
            }
            let mut nearest = None;
            for distance in 1..clip.frames.len() {
                for index in [
                    layer.frame.checked_sub(distance),
                    layer
                        .frame
                        .checked_add(distance)
                        .filter(|i| *i < clip.frames.len()),
                ]
                .into_iter()
                .flatten()
                {
                    let candidate = self.canonical_layer(&Layer::new(
                        layer.clip.clone(),
                        index,
                        layer.rotation,
                        layer.weight,
                    ));
                    if self.toon_cache.tiles.contains_key(&(
                        candidate.clip.clone(),
                        candidate.frame,
                        key,
                    )) {
                        nearest = Some(candidate);
                        break;
                    }
                }
                if nearest.is_some() {
                    break;
                }
            }
            layer = if let Some(nearest) = nearest {
                nearest
            } else {
                let group = if clip.kind == "transition" {
                    if layer.frame * 2 < clip.frames.len() {
                        &clip.from
                    } else {
                        &clip.to
                    }
                } else {
                    &clip.group
                };
                let rest = self.manifest["groups"][group]["rest"]
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("rest.{group}"));
                self.clip(&rest)?;
                Layer::new(rest, 0, layer.rotation, layer.weight)
            };
            layer.radius_hint = layer.radius_hint.max(clip.radius);
            result.push(layer);
        }
        Ok(result)
    }
    fn tile(&mut self, layer: &Layer, key: i32) -> Result<Arc<Tile>, String> {
        let layer = self.canonical_layer(layer);
        let key_tuple = (layer.clip.clone(), layer.frame, key);
        if let Some(tile) = self.toon_cache.get(&key_tuple) {
            return Ok(tile);
        }
        let clip = self.clip(&layer.clip)?.clone();
        let f = &clip.frames[layer.frame.min(clip.frames.len() - 1)];
        let image = self.image(&clip.file)?;
        let scale = key as f32 / 200. / self.master_scale as f32;
        let pw = f.rect[2] + 4;
        let ph = f.rect[3] + 4;
        let left = 0.5 + (f.offset[0] as f32 - 2.) * scale;
        let top = 0.5 + (f.offset[1] as f32 - 2.) * scale;
        let x = left.floor() as i32 - 1;
        let y = top.floor() as i32 - 1;
        let phase_x = left - x as f32;
        let phase_y = top - y as f32;
        let width = (phase_x + pw as f32 * scale).ceil().max(0.) as u32 + 1;
        let height = (phase_y + ph as f32 * scale).ceil().max(0.) as u32 + 1;
        let mut source = Canvas::new(pw, ph)?;
        if f.rect[0] + f.rect[2] > image.width() || f.rect[1] + f.rect[3] > image.height() {
            return Err(format!("Frame outside atlas {}", clip.file));
        }
        for yy in 0..f.rect[3] {
            for xx in 0..f.rect[2] {
                let rgba = image.get_pixel(f.rect[0] + xx, f.rect[1] + yy).0;
                let a = rgba[3] as u32;
                let i = (((yy + 2) * pw + xx + 2) * 4) as usize;
                source.pixels[i..i + 4].copy_from_slice(&[
                    ((rgba[2] as u32 * a + 127) / 255) as u8,
                    ((rgba[1] as u32 * a + 127) / 255) as u8,
                    ((rgba[0] as u32 * a + 127) / 255) as u8,
                    rgba[3],
                ]);
            }
        }
        let mut canvas = Canvas::new(width.max(1), height.max(1))?;
        canvas.draw_image(
            &source,
            (phase_x, phase_y, pw as f32 * scale, ph as f32 * scale),
            None,
            1.,
            7,
            true,
        );
        canvas.flush();
        let tile = Arc::new(Tile { canvas, x, y });
        self.toon_cache.insert(key_tuple, tile.clone());
        Ok(tile)
    }
    pub(super) fn render_toon(
        &mut self,
        layers: &[Layer],
        scale: f64,
    ) -> Result<PointerFrame, String> {
        let key = scale_key(scale);
        let ratio = key as f32 / 200. / self.master_scale as f32;
        let mut radius = 0f32;
        let mut tiles = vec![];
        for layer in layers {
            let weight = (layer.weight.clamp(0., 1.) as f32 * 256.).round_ties_even() as u32;
            if weight == 0 {
                continue;
            }
            let original = self.clip(&layer.clip)?;
            radius = radius.max(original.radius.max(layer.radius_hint) as f32);
            let canonical = self.canonical_layer(layer);
            radius = radius.max(self.clip(&canonical.clip)?.radius as f32);
            let tile = self.tile(&canonical, key)?;
            tiles.push((tile, layer.rotation as f32, weight));
        }
        let hot = ((radius + 1.5) * ratio + 3.).ceil() as i32;
        let side = (2 * hot + 1) as u32;
        let mut canvas = Canvas::new(side, side)?;
        if tiles.len() == 1 && tiles[0].1.abs() > 0.01 && tiles[0].2 == 256 {
            rotate(
                &mut canvas,
                &tiles[0].0.canvas,
                hot + tiles[0].0.x,
                hot + tiles[0].0.y,
                hot,
                tiles[0].1,
            );
        } else if tiles.len() == 2
            && tiles[0].1.abs() > 0.01
            && super::super::toon::shortest(tiles[0].1 as f64, tiles[1].1 as f64).abs() <= 0.01
        {
            let mut scratch = Canvas::new(side, side)?;
            for (tile, _, weight) in &tiles {
                accumulate(
                    &mut scratch.pixels,
                    side,
                    side,
                    &tile.canvas.pixels,
                    tile.canvas.width,
                    tile.canvas.height,
                    hot + tile.x,
                    hot + tile.y,
                    *weight,
                );
            }
            rotate(&mut canvas, &scratch, 0, 0, hot, tiles[0].1);
        } else {
            for (tile, rotation, weight) in &tiles {
                if rotation.abs() <= 0.01 {
                    accumulate(
                        &mut canvas.pixels,
                        side,
                        side,
                        &tile.canvas.pixels,
                        tile.canvas.width,
                        tile.canvas.height,
                        hot + tile.x,
                        hot + tile.y,
                        *weight,
                    );
                } else {
                    let mut scratch = Canvas::new(side, side)?;
                    rotate(
                        &mut scratch,
                        &tile.canvas,
                        hot + tile.x,
                        hot + tile.y,
                        hot,
                        *rotation,
                    );
                    scratch.flush();
                    accumulate(
                        &mut canvas.pixels,
                        side,
                        side,
                        &scratch.pixels,
                        side,
                        side,
                        0,
                        0,
                        *weight,
                    );
                }
            }
        }
        canvas.flush();
        Ok(PointerFrame {
            width: side,
            height: side,
            pixels: canvas.pixels.clone(),
            hotspot_x: hot,
            hotspot_y: hot,
        })
    }
}
#[link(name = "gdiplus")]
extern "system" {
    fn GdipCreateMatrix2(
        a: f32,
        b: f32,
        c: f32,
        d: f32,
        x: f32,
        y: f32,
        matrix: *mut *mut std::ffi::c_void,
    ) -> i32;
    fn GdipTranslateMatrix(matrix: *mut std::ffi::c_void, x: f32, y: f32, order: i32) -> i32;
    fn GdipRotateMatrix(matrix: *mut std::ffi::c_void, angle: f32, order: i32) -> i32;
    fn GdipGetMatrixElements(matrix: *mut std::ffi::c_void, elements: *mut f32) -> i32;
    fn GdipDeleteMatrix(matrix: *mut std::ffi::c_void) -> i32;
}
fn rotate(target: &mut Canvas, source: &Canvas, x: i32, y: i32, hot: i32, degrees: f32) {
    // Use GDI+'s own rotation arithmetic. Its 180-degree matrix deliberately
    // retains a tiny sine/translation residue; replacing it with Rust sin/cos
    // changes the source renderer's image placement by one physical pixel.
    let pivot = hot as f32 + 0.5;
    let mut elements = [1., 0., 0., 1., 0., 0.];
    unsafe {
        let mut matrix = std::ptr::null_mut();
        if GdipCreateMatrix2(1., 0., 0., 1., 0., 0., &mut matrix) == 0 {
            GdipTranslateMatrix(matrix, pivot, pivot, 0);
            GdipRotateMatrix(matrix, degrees, 0);
            GdipTranslateMatrix(matrix, -pivot, -pivot, 0);
            GdipGetMatrixElements(matrix, elements.as_mut_ptr());
            GdipDeleteMatrix(matrix);
        }
    }
    target.with_matrix(elements, |c| {
        c.draw_image_integer(
            source,
            (x, y, source.width as i32, source.height as i32),
            None,
            7,
            true,
        )
    });
}
fn accumulate(
    target: &mut [u8],
    tw: u32,
    th: u32,
    source: &[u8],
    sw: u32,
    sh: u32,
    left: i32,
    top: i32,
    weight: u32,
) {
    let x0 = left.max(0);
    let y0 = top.max(0);
    let x1 = (left + sw as i32).min(tw as i32);
    let y1 = (top + sh as i32).min(th as i32);
    for y in y0..y1 {
        for x in x0..x1 {
            let si = (((y - top) as u32 * sw + (x - left) as u32) * 4) as usize;
            let di = ((y as u32 * tw + x as u32) * 4) as usize;
            for k in 0..4 {
                target[di + k] = (target[di + k] as u32
                    + ((source[si + k] as u32 * weight + 128) >> 8))
                    .min(255) as u8;
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mixed_toon_layers_match_original_integer_weights_and_both_rotation_paths() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        let mut atlas = Atlas::load(&root.join("toonhand"), "toonhand.json").unwrap();
        let cases: Value = serde_json::from_str(include_str!(
            "../../../assets/pointer/toon-compose-reference.json"
        ))
        .unwrap();
        for row in cases.as_array().unwrap() {
            let weight = row["weight"].as_f64().unwrap();
            let layers = [
                Layer::new(
                    row["main"].as_str().unwrap().into(),
                    row["frame"].as_u64().unwrap() as usize,
                    row["rotation"].as_f64().unwrap(),
                    1. - weight,
                ),
                Layer::new(
                    row["fade"].as_str().unwrap().into(),
                    row["fadeFrame"].as_u64().unwrap() as usize,
                    row["fadeRotation"].as_f64().unwrap(),
                    weight,
                ),
            ];
            let actual = atlas
                .render(&layers, row["scale"].as_f64().unwrap())
                .unwrap();
            let reference =
                Canvas::load(&root.join("pointer").join(row["file"].as_str().unwrap())).unwrap();
            reference.flush();
            assert_eq!(
                (actual.width, actual.height, actual.hotspot_x),
                (
                    reference.width,
                    reference.height,
                    row["hot"].as_i64().unwrap() as i32
                )
            );
            let error = actual
                .pixels
                .iter()
                .zip(&reference.pixels)
                .map(|(a, b)| a.abs_diff(*b) as u64)
                .sum::<u64>() as f64
                / actual.pixels.len() as f64;
            assert!(error < 1., "{}: {error}", row["file"]);
        }
    }
    #[test]
    fn original_toon_previews_match_bicubic_phase_and_hotspot_rotation() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        let mut atlas = Atlas::load(&root.join("toonhand"), "toonhand.json").unwrap();
        let cases: Value = serde_json::from_str(include_str!(
            "../../../assets/pointer/toon-native-reference.json"
        ))
        .unwrap();
        let mut failures = vec![];
        for row in cases.as_array().unwrap() {
            let kind =
                super::super::super::CursorKind::from_index(row["kind"].as_u64().unwrap() as usize)
                    .unwrap();
            let entry = &atlas.manifest["kinds"][kind.name()];
            let clip = entry["rest"].as_str().unwrap().to_owned();
            let rotation = entry["rot"].as_f64().unwrap_or_default();
            let frame = atlas
                .render(
                    &[Layer::new(clip, 0, rotation, 1.)],
                    row["scale"].as_f64().unwrap(),
                )
                .unwrap();
            let reference =
                Canvas::load(&root.join("pointer").join(row["file"].as_str().unwrap())).unwrap();
            reference.flush();
            assert_eq!(
                (frame.width, frame.height, frame.hotspot_x),
                (
                    reference.width,
                    reference.height,
                    row["hot"].as_i64().unwrap() as i32
                ),
                "{kind:?}"
            );
            let error = frame
                .pixels
                .iter()
                .zip(&reference.pixels)
                .map(|(a, b)| a.abs_diff(*b) as u64)
                .sum::<u64>() as f64
                / frame.pixels.len() as f64;
            if error >= 1. {
                let mut rgba = frame.pixels.clone();
                for p in rgba.chunks_exact_mut(4) {
                    if p[3] > 0 {
                        for k in 0..3 {
                            p[k] = (p[k] as u32 * 255 / p[3] as u32).min(255) as u8;
                        }
                    }
                    p.swap(0, 2);
                }
                let _ = image::save_buffer(
                    root.parent()
                        .unwrap()
                        .join("artifacts")
                        .join(format!("actual-{}", row["file"].as_str().unwrap())),
                    &rgba,
                    frame.width,
                    frame.height,
                    image::ColorType::Rgba8,
                );
                failures.push(format!("{kind:?} scale{}: {error}", row["scale"]));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }
}
