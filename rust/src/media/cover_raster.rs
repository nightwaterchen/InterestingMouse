//! Bounded, uncoloured cover resampling followed by one premultiplied blend.
use crate::platform::Canvas;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    source_id: u64,
    width: u32,
    height: u32,
    interpolation: i32,
}

struct Prepared {
    key: Key,
    pixels: Vec<u8>,
    opaque: bool,
}

struct SamplingImage {
    source_id: u64,
    image: Canvas,
}

/// At most two output sizes and eight prefiltered motion sources are held.
/// The least recently used output image is first.
/// The owner must clear this cache when the source image changes, including when
/// an allocator could reuse an old source pixel address.
#[derive(Default)]
pub(super) struct CoverRaster {
    prepared: Vec<Prepared>,
    sampling: Vec<SamplingImage>,
}

impl CoverRaster {
    pub(super) fn clear(&mut self) {
        self.prepared.clear();
        self.sampling.clear();
    }

    pub(super) fn paint(
        &mut self,
        destination: &mut Canvas,
        source: &Canvas,
        age: f32,
        opacity: f32,
        interpolation: i32,
    ) -> Result<(), String> {
        self.paint_over(destination, source, age, opacity, interpolation, |_| {})
    }

    pub(super) fn paint_pixels(
        &mut self,
        destination_pixels: &mut [u8],
        destination_width: u32,
        destination_height: u32,
        source: &Canvas,
        age: f32,
        opacity: f32,
        interpolation: i32,
    ) -> Result<(), String> {
        self.paint_over_pixels(
            destination_pixels,
            destination_width,
            destination_height,
            source,
            age,
            opacity,
            interpolation,
            |_| {},
        )
    }

    pub(super) fn paint_over(
        &mut self,
        destination: &mut Canvas,
        source: &Canvas,
        age: f32,
        opacity: f32,
        interpolation: i32,
        background: impl FnOnce(&mut Canvas),
    ) -> Result<(), String> {
        let (width, height) = (destination.width, destination.height);
        let opacity = opacity.clamp(0.0, 1.0);
        if opacity <= 0.0 || width == 0 || height == 0 {
            background(destination);
            return Ok(());
        }
        self.prepare_entry(source, width, height, interpolation)?;
        let prepared = self.prepared.last().unwrap();
        if prepared.opaque && opacity == 1.0 {
            destination.flush();
            if age == 0.0 {
                destination.pixels.copy_from_slice(&prepared.pixels);
            } else {
                blend_opaque(&mut destination.pixels, &prepared.pixels, age);
            }
        } else {
            background(destination);
            destination.flush();
            blend(
                &mut destination.pixels,
                &prepared.pixels,
                age,
                opacity,
            );
        }
        Ok(())
    }

    pub(super) fn paint_over_pixels(
        &mut self,
        destination_pixels: &mut [u8],
        destination_width: u32,
        destination_height: u32,
        source: &Canvas,
        age: f32,
        opacity: f32,
        interpolation: i32,
        background: impl FnOnce(&mut [u8]),
    ) -> Result<(), String> {
        let opacity = opacity.clamp(0.0, 1.0);
        if opacity <= 0.0 || destination_width == 0 || destination_height == 0 {
            background(destination_pixels);
            return Ok(());
        }
        self.prepare_entry(source, destination_width, destination_height, interpolation)?;
        let prepared = self.prepared.last().unwrap();
        let len = destination_width as usize * destination_height as usize * 4;
        if prepared.opaque && opacity == 1.0 {
            if age == 0.0 {
                destination_pixels[..len].copy_from_slice(&prepared.pixels[..len]);
            } else {
                blend_opaque(&mut destination_pixels[..len], &prepared.pixels[..len], age);
            }
        } else {
            background(&mut destination_pixels[..len]);
            blend(
                &mut destination_pixels[..len],
                &prepared.pixels[..len],
                age,
                opacity,
            );
        }
        Ok(())
    }

    fn prepare_entry(
        &mut self,
        source: &Canvas,
        dest_width: u32,
        dest_height: u32,
        interpolation: i32,
    ) -> Result<(), String> {
        source.flush();
        let key = Key {
            source_id: source.id(),
            width: dest_width,
            height: dest_height,
            interpolation,
        };
        if let Some(index) = self.prepared.iter().position(|image| image.key == key) {
            // Move the hit to the most recently used end without copying pixels.
            let image = self.prepared.remove(index);
            self.prepared.push(image);
        } else {
            let side = source.width.min(source.height);
            if side == 0 {
                return Err("cover raster source is empty".into());
            }
            let width = i32::try_from(dest_width)
                .map_err(|_| "cover raster destination width exceeds GDI+ bounds")?;
            let height = i32::try_from(dest_height)
                .map_err(|_| "cover raster destination height exceeds GDI+ bounds")?;
            let source_side =
                i32::try_from(side).map_err(|_| "cover raster source exceeds GDI+ bounds")?;
            let source_x = i32::try_from((source.width - side) / 2)
                .map_err(|_| "cover raster source x exceeds GDI+ bounds")?;
            let source_y = i32::try_from((source.height - side) / 2)
                .map_err(|_| "cover raster source y exceeds GDI+ bounds")?;
            let pixels = if interpolation == 6 {
                // Motion changes the card size every frame. Keep a bounded
                // prefiltered source, then sample it directly into a reused Vec<u8>
                // without allocating a GDI+ bitmap or Graphics context per frame.
                let mut sample_side = side;
                while sample_side / 2 >= dest_width.max(dest_height) {
                    sample_side /= 2;
                }
                let sampled = if sample_side < side {
                    let at = self.sampling.iter().position(|sample| {
                        sample.source_id == key.source_id && sample.image.width == sample_side
                    });
                    let at = if let Some(at) = at {
                        at
                    } else {
                        let mut sample = Canvas::new(sample_side, sample_side)?;
                        sample.draw_image_integer(
                            source,
                            (0, 0, sample_side as i32, sample_side as i32),
                            Some((source_x, source_y, source_side, source_side)),
                            7,
                            true,
                        );
                        if self.sampling.len() == 8 {
                            self.sampling.remove(0);
                        }
                        self.sampling.push(SamplingImage {
                            source_id: key.source_id,
                            image: sample,
                        });
                        self.sampling.len() - 1
                    };
                    &self.sampling[at].image
                } else {
                    source
                };
                let ratio_x = width as f32 / sampled.width.min(sampled.height) as f32;
                let ratio_y = height as f32 / sampled.width.min(sampled.height) as f32;
                let crop_x = (sampled.width - sampled.width.min(sampled.height)) / 2;
                let crop_y = (sampled.height - sampled.width.min(sampled.height)) / 2;
                let len = dest_width as usize * dest_height as usize * 4;
                let mut buf = if self.prepared.len() == 2 {
                    let mut recycled = self.prepared.remove(0).pixels;
                    recycled.clear();
                    recycled.resize(len, 0);
                    recycled
                } else {
                    vec![0; len]
                };
                composite_pixels(
                    &mut buf,
                    dest_width,
                    dest_height,
                    sampled,
                    (
                        -(crop_x as f32) * ratio_x,
                        -(crop_y as f32) * ratio_y,
                        sampled.width as f32 * ratio_x,
                        sampled.height as f32 * ratio_y,
                    ),
                    1.0,
                );
                buf
            } else {
                // Integer division and bounds match DrawCover's Rectangle crop.
                let mut image = Canvas::new(dest_width, dest_height)?;
                image.draw_image_integer(
                    source,
                    (0, 0, width, height),
                    Some((source_x, source_y, source_side, source_side)),
                    interpolation,
                    true,
                );
                if self.prepared.len() == 2 {
                    self.prepared.remove(0);
                }
                image.into_pixels()
            };
            let opaque = pixels.chunks_exact(4).all(|p| p[3] == 255);
            self.prepared.push(Prepared {
                key,
                pixels,
                opaque,
            });
        }
        Ok(())
    }
}

fn blend_opaque(destination: &mut [u8], source: &[u8], age: f32) {
    let saturation = (1.0 - 0.07 * age).max(0.0);
    let brightness = (1.0 - 0.045 * age).max(0.0);
    for (out, pixel) in destination.chunks_exact_mut(4).zip(source.chunks_exact(4)) {
        let grey = pixel[2] as f32 * 0.213 + pixel[1] as f32 * 0.715 + pixel[0] as f32 * 0.072;
        for channel in 0..3 {
            out[channel] = ((grey + (pixel[channel] as f32 - grey) * saturation) * brightness)
                .clamp(0.0, 255.0) as u8;
        }
        out[3] = 255;
    }
}

fn blend(destination: &mut [u8], source: &[u8], age: f32, opacity: f32) {
    let saturation = (1.0 - 0.07 * age).max(0.0);
    let brightness = (1.0 - 0.045 * age).max(0.0);
    for (out, pixel) in destination.chunks_exact_mut(4).zip(source.chunks_exact(4)) {
        let source_alpha = (pixel[3] as f32 * opacity + 0.5) as u16;
        if source_alpha == 0 {
            continue;
        }
        let remainder = 255 - source_alpha;
        let out_alpha = source_alpha + (out[3] as u16 * remainder + 127) / 255;
        let grey = pixel[2] as f32 * 0.213 + pixel[1] as f32 * 0.715 + pixel[0] as f32 * 0.072;
        for channel in 0..3 {
            // A linear colour transform also applies to premultiplied values.
            // Retain the original CPU age pass's truncation before opacity.
            let aged = ((grey + (pixel[channel] as f32 - grey) * saturation) * brightness)
                .clamp(0.0, pixel[3] as f32) as u8;
            let incoming = (aged as f32 * opacity + 0.5) as u16;
            let retained = (out[channel] as u16 * remainder + 127) / 255;
            out[channel] = (incoming + retained).min(out_alpha) as u8;
        }
        out[3] = out_alpha as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::{blend, blend_opaque, CoverRaster};

    #[test]
    fn an_opaque_cover_replaces_the_background_and_transparent_pixels_use_it() {
        let mut raster = CoverRaster::default();
        let opaque = image::RgbaImage::from_pixel(16, 16, image::Rgba([10, 20, 30, 255]));
        let source = crate::platform::Canvas::from_rgba(&opaque).unwrap();
        let mut destination = crate::platform::Canvas::new(16, 16).unwrap();
        raster
            .paint_over(&mut destination, &source, 0.0, 1.0, 7, |_| {
                panic!("opaque cover already replaces the background")
            })
            .unwrap();
        assert_eq!(&destination.pixels[..4], &[30, 20, 10, 255]);

        let transparent = image::RgbaImage::from_pixel(16, 16, image::Rgba([10, 20, 30, 0]));
        let source = crate::platform::Canvas::from_rgba(&transparent).unwrap();
        raster
            .paint_over(&mut destination, &source, 0.0, 1.0, 7, |canvas| {
                canvas.clear(0xff000001);
            })
            .unwrap();
        assert_eq!(&destination.pixels[..4], &[1, 0, 0, 255]);
    }

    #[test]
    fn opaque_age_fast_path_matches_general_source_over() {
        let source: Vec<u8> = (0..=255u8)
            .flat_map(|v| [v, v.wrapping_mul(37), v.wrapping_add(53), 255])
            .collect();
        for age in [0.1, 0.75, 3.25, 7.5, 30.0] {
            let mut general = vec![41u8; source.len()];
            let mut opaque = general.clone();
            blend(&mut general, &source, age, 1.0);
            blend_opaque(&mut opaque, &source, age);
            assert_eq!(opaque, general);
        }
    }
    use crate::platform::Canvas;

    #[test]
    fn changing_motion_sizes_reuse_prefilter_and_clear_with_source() {
        let source = Canvas::from_rgba(&image::RgbaImage::from_pixel(
            512,
            512,
            image::Rgba([80, 120, 200, 128]),
        ))
        .unwrap();
        let mut cache = CoverRaster::default();
        for size in [90, 94, 110] {
            let mut target = Canvas::new(size, size).unwrap();
            cache.paint(&mut target, &source, 3.25, 0.8, 6).unwrap();
            assert!(target
                .pixels
                .chunks_exact(4)
                .all(|p| p[..3].iter().all(|c| *c <= p[3])));
            assert_eq!(cache.sampling.len(), 1);
            assert_eq!(cache.sampling[0].image.width, 128);
        }
        assert_eq!(cache.prepared.len(), 2);
        cache.clear();
        assert!(cache.prepared.is_empty() && cache.sampling.is_empty());
    }

    #[test]
    fn settled_raster_keeps_native_bicubic_crop_after_motion() {
        let source = Canvas::from_rgba(&image::RgbaImage::from_fn(37, 31, |x, y| {
            image::Rgba([(x * 6) as u8, (y * 7) as u8, 80, 255])
        }))
        .unwrap();
        let mut cache = CoverRaster::default();
        let mut target = Canvas::new(18, 18).unwrap();
        cache.paint(&mut target, &source, 0.0, 1.0, 6).unwrap();
        cache.paint(&mut target, &source, 0.0, 1.0, 7).unwrap();
        let mut expected = Canvas::new(18, 18).unwrap();
        expected.draw_image_integer(&source, (0, 0, 18, 18), Some((3, 0, 31, 31)), 7, true);
        expected.flush();
        assert_eq!(target.pixels, expected.pixels);
    }

    #[test]
    fn prepared_images_reuse_pixels_and_evict_the_least_recently_used() {
        let rgba = image::RgbaImage::from_pixel(9, 7, image::Rgba([90, 130, 210, 255]));
        let source = Canvas::from_rgba(&rgba).unwrap();
        let mut cache = CoverRaster::default();
        let mut small = Canvas::new(16, 16).unwrap();
        let mut medium = Canvas::new(24, 24).unwrap();
        let mut large = Canvas::new(32, 32).unwrap();
        cache.paint(&mut small, &source, 0.0, 1.0, 6).unwrap();
        let small_pixels = cache.prepared[0].pixels.as_ptr();
        cache.paint(&mut medium, &source, 3.25, 0.8, 6).unwrap();
        assert_eq!(cache.prepared.len(), 2);
        cache.paint(&mut small, &source, 4.0, 0.5, 6).unwrap();
        assert_eq!(cache.prepared[0].key.width, 24);
        assert_eq!(cache.prepared[1].key.width, 16);
        assert_eq!(cache.prepared[1].pixels.as_ptr(), small_pixels);
        cache.paint(&mut large, &source, 0.0, 1.0, 6).unwrap();
        assert_eq!(cache.prepared.len(), 2);
        assert_eq!(cache.prepared[0].key.width, 16);
        assert_eq!(cache.prepared[1].key.width, 32);
        // Interpolation changes also invalidate the prepared image.
        cache.paint(&mut large, &source, 0.0, 1.0, 7).unwrap();
        assert_eq!(cache.prepared.len(), 2);
        assert_eq!(cache.prepared[0].key.interpolation, 6);
        assert_eq!(cache.prepared[1].key.interpolation, 7);
        cache.clear();
        assert!(cache.prepared.is_empty());
    }

    #[test]
    fn zero_opacity_does_not_prepare_or_modify_pixels() {
        let source = Canvas::new(9, 7).unwrap();
        let mut destination = Canvas::new(16, 16).unwrap();
        destination.clear(0x80604020);
        destination.flush();
        let previous = destination.pixels.clone();
        let mut cache = CoverRaster::default();
        cache
            .paint(&mut destination, &source, 3.25, 0.0, 7)
            .unwrap();
        assert!(cache.prepared.is_empty());
        assert_eq!(destination.pixels, previous);
    }

    #[test]
    fn transparent_cover_leaves_destination_and_opaque_cover_replaces_it() {
        let mut destination = [20, 40, 60, 100];
        blend(&mut destination, &[0, 0, 0, 0], 3.25, 0.8);
        assert_eq!(destination, [20, 40, 60, 100]);
        blend(&mut destination, &[80, 120, 200, 255], 0.0, 1.0);
        assert_eq!(destination, [80, 120, 200, 255]);
    }

    #[test]
    fn half_alpha_cover_source_over_is_premultiplied() {
        let mut destination = [40, 60, 80, 128];
        blend(&mut destination, &[20, 40, 60, 128], 0.0, 0.5);
        assert_eq!(destination, [40, 65, 90, 160]);
    }

    #[test]
    fn fractional_age_and_opacity_keep_colour_inside_alpha() {
        for alpha in [0u8, 1, 31, 128, 254, 255] {
            for age in [0.0, 3.25, 7.5, 30.0] {
                let mut destination = [17, 20, 29, 51];
                let source = [alpha / 3, alpha / 2, alpha, alpha];
                blend(&mut destination, &source, age, 0.8);
                assert!(destination[..3].iter().all(|c| *c <= destination[3]));
            }
        }
    }
}

/// Blend only the clipped destination rectangle, sampling premultiplied BGRA at
/// pixel centres. Bilinear source coordinates clamp to the source image edges.
pub(super) fn composite(
    destination: &mut Canvas,
    source: &Canvas,
    dst: (f32, f32, f32, f32),
    opacity: f32,
) {
    destination.flush();
    let (dst_w, dst_h) = (destination.width, destination.height);
    composite_pixels(&mut destination.pixels, dst_w, dst_h, source, dst, opacity);
}

pub(super) fn composite_pixels(
    destination_pixels: &mut [u8],
    destination_width_px: u32,
    destination_height_px: u32,
    source: &Canvas,
    dst: (f32, f32, f32, f32),
    opacity: f32,
) {
    source.flush();
    composite_raw_pixels(
        destination_pixels,
        destination_width_px,
        destination_height_px,
        &source.pixels,
        source.width,
        source.height,
        dst,
        opacity,
    );
}

#[allow(clippy::too_many_arguments)]
#[cfg(test)]
pub(crate) fn test_blend(destination: &mut [u8], source: &[u8], age: f32, opacity: f32) {
    blend(destination, source, age, opacity);
}
pub(crate) fn composite_raw_pixels(
    destination_pixels: &mut [u8],
    destination_width_px: u32,
    destination_height_px: u32,
    source_pixels: &[u8],
    source_width_px: u32,
    source_height_px: u32,
    dst: (f32, f32, f32, f32),
    opacity: f32,
) {
    let (x, y, width, height) = dst;
    if source_width_px == 0
        || source_height_px == 0
        || destination_width_px == 0
        || destination_height_px == 0
        || width <= 0.0
        || height <= 0.0
        || ![x, y, width, height].iter().all(|v| v.is_finite())
    {
        return;
    }
    let opacity = (opacity.clamp(0.0, 1.0) * 256.0).round() as u32;
    if opacity == 0 {
        return;
    }
    // GDI+ bilinear image rectangles select pixel-centred bounds. floor/ceil
    // would add a fully opaque fringe outside a fractionally placed card.
    let left = (x - 0.5).ceil().clamp(0.0, destination_width_px as f32) as usize;
    let top = (y - 0.5).ceil().clamp(0.0, destination_height_px as f32) as usize;
    let right = (x + width - 0.5)
        .ceil()
        .clamp(0.0, destination_width_px as f32) as usize;
    let bottom = (y + height - 0.5)
        .ceil()
        .clamp(0.0, destination_height_px as f32) as usize;
    if left >= right || top >= bottom {
        return;
    }
    let source_width = source_width_px as usize;
    let destination_width = destination_width_px as usize;
    if width == source_width_px as f32
        && height == source_height_px as f32
        && x.fract() == 0.0
        && y.fract() == 0.0
    {
        // Exact 1:1 placement needs no resampling or column table.
        let source_x = (left as f32 - x) as usize;
        for row in top..bottom {
            let source_y = (row as f32 - y) as usize;
            let start = (source_y * source_width + source_x) * 4;
            let target = (row * destination_width + left) * 4;
            for (out, input) in destination_pixels[target..target + (right - left) * 4]
                .chunks_exact_mut(4)
                .zip(source_pixels[start..start + (right - left) * 4].chunks_exact(4))
            {
                composite_pixel(
                    out,
                    [
                        input[0] as u32,
                        input[1] as u32,
                        input[2] as u32,
                        input[3] as u32,
                    ],
                    opacity,
                );
            }
        }
        return;
    }
    // These byte indices and 8-bit fractions are reused for every target row.
    let scale_x = source_width_px as f32 / width;
    let columns: Vec<_> = (left..right)
        .map(|column| {
            let coordinate = ((column as f32 + 0.5 - x) * scale_x - 0.5)
                .clamp(0.0, source_width_px.saturating_sub(1) as f32);
            let first = (coordinate.floor() as usize).min(source_width - 1);
            (
                first * 4,
                (first + 1).min(source_width - 1) * 4,
                ((coordinate - first as f32) * 256.0).round() as u32,
            )
        })
        .collect();
    let scale_y = source_height_px as f32 / height;
    #[cfg(target_arch = "x86_64")]
    let blocks = if columns.len() >= 16
        && source_width <= (i32::MAX as usize) / 4
        && std::is_x86_feature_detected!("avx2")
    {
        // SAFETY: AVX2 is checked above, and each column fits a signed byte offset.
        unsafe { avx2::groups(&columns) }
    } else {
        Vec::new()
    };
    // A cluster can composite several tiles per frame. Avoid starting and
    // joining fresh workers for each tile on the UI thread.
    let stride = destination_width * 4;
    let rows = &mut destination_pixels[top * stride..bottom * stride];
    for (offset, row_slice) in rows.chunks_exact_mut(stride).enumerate() {
        let row = top + offset;
        let coordinate = ((row as f32 + 0.5 - y) * scale_y - 0.5)
            .clamp(0.0, source_height_px.saturating_sub(1) as f32);
        let first = coordinate.floor() as usize;
        let weight_y = ((coordinate - first as f32) * 256.0).round() as u32;
        let upper = first * source_width * 4;
        let lower = (first + 1).min(source_height_px as usize - 1) * source_width * 4;
        let dst = &mut row_slice[left * 4..right * 4];
        #[cfg(not(target_arch = "x86_64"))]
        let done = 0;
        #[cfg(target_arch = "x86_64")]
        let done = if blocks.is_empty() {
            0
        } else {
            // SAFETY: nonempty blocks imply AVX2. Both sample offsets were
            // clamped to source_width; pass complete rows and four-pixel blocks.
            unsafe {
                avx2::paint(
                    dst,
                    &source_pixels[upper..upper + source_width * 4],
                    &source_pixels[lower..lower + source_width * 4],
                    &blocks,
                    weight_y,
                    opacity,
                );
            }
            blocks.len() * 4
        };
        for (out, &(first_x, second_x, weight_x)) in
            dst[done * 4..].chunks_exact_mut(4).zip(&columns[done..])
        {
            let pixel = bilinear_pixel(
                load_pixel(source_pixels, upper + first_x),
                load_pixel(source_pixels, upper + second_x),
                load_pixel(source_pixels, lower + first_x),
                load_pixel(source_pixels, lower + second_x),
                weight_x,
                weight_y,
            );
            composite_pixel(out, pixel, opacity);
        }
    }
}

#[inline]
fn load_pixel(pixels: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(pixels[offset..offset + 4].try_into().unwrap())
}

#[inline]
fn bilinear_pixel(p00: u32, p01: u32, p10: u32, p11: u32, wx: u32, wy: u32) -> [u32; 4] {
    #[inline]
    fn pair(pixel: u32) -> u64 {
        let pixel = pixel as u64;
        (pixel & 0xff) | ((pixel & 0x00ff0000) << 16)
    }
    #[inline]
    fn mix(p00: u64, p01: u64, p10: u64, p11: u64, wx: u32, wy: u32) -> u64 {
        let wx = wx as u64;
        let wy = wy as u64;
        let top = p00 * (256 - wx) + p01 * wx;
        let bottom = p10 * (256 - wx) + p11 * wx;
        // Each 32-bit lane stays below 2^24. Round only after both axes,
        // exactly as the former four-channel scalar 16-bit formula did.
        ((top * (256 - wy) + bottom * wy + (32768 | (32768u64 << 32))) >> 16) & 0x000000ff000000ff
    }
    let br = mix(pair(p00), pair(p01), pair(p10), pair(p11), wx, wy);
    let ga = mix(
        pair(p00 >> 8),
        pair(p01 >> 8),
        pair(p10 >> 8),
        pair(p11 >> 8),
        wx,
        wy,
    );
    [
        br as u32 & 0xff,
        ga as u32 & 0xff,
        (br >> 32) as u32,
        (ga >> 32) as u32,
    ]
}

#[inline]
fn composite_pixel(destination: &mut [u8], pixel: [u32; 4], opacity: u32) {
    let alpha = (pixel[3] * opacity + 128) >> 8;
    if alpha == 0 {
        return;
    }
    if alpha == 255 {
        destination.copy_from_slice(&[pixel[0] as u8, pixel[1] as u8, pixel[2] as u8, 255]);
        return;
    }
    let remainder = 255 - alpha;
    let out_alpha = alpha + (destination[3] as u32 * remainder + 127) / 255;
    for channel in 0..3 {
        let incoming = (pixel[channel] * opacity + 128) >> 8;
        destination[channel] =
            (incoming + (destination[channel] as u32 * remainder + 127) / 255).min(out_alpha) as u8;
    }
    destination[3] = out_alpha as u8;
}

// Process four BGRA pixels together. All interpolation and compositing use
// the same fixed-point weights and rounding as the scalar tail.
#[cfg(target_arch = "x86_64")]
mod avx2 {
    use std::arch::x86_64::*;

    pub(super) struct Group {
        left: __m128i,
        right: __m128i,
        weight: __m256i,
        adjacent: bool,
    }

    #[target_feature(enable = "avx2")]
    pub(super) fn groups(columns: &[(usize, usize, u32)]) -> Vec<Group> {
        columns
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| {
                let x = c.map(|(a, _, _)| a as i32);
                let y = c.map(|(_, b, _)| b as i32);
                let w = c.map(|(_, _, w)| (w as i64) * 0x0001000100010001);
                Group {
                    left: _mm_setr_epi32(x[0], x[1], x[2], x[3]),
                    right: _mm_setr_epi32(y[0], y[1], y[2], y[3]),
                    weight: _mm256_setr_epi64x(w[0], w[1], w[2], w[3]),
                    adjacent: (0..4)
                        .all(|i| x[i] == x[0].wrapping_add(4 * i as i32) && y[i] == x[i] + 4),
                }
            })
            .collect()
    }

    #[target_feature(enable = "avx2")]
    unsafe fn horizontal(row: &[u8], group: &Group) -> __m256i {
        // Both offsets in each tap are clamped to the source row. Contiguous
        // taps need just two overlapping loads, even with fractional placement.
        let (a, b) = if group.adjacent {
            let p = row.as_ptr().add(_mm_cvtsi128_si32(group.left) as usize);
            (_mm_loadu_si128(p.cast()), _mm_loadu_si128(p.add(4).cast()))
        } else {
            let p = row.as_ptr().cast();
            (
                _mm_i32gather_epi32::<1>(p, group.left),
                _mm_i32gather_epi32::<1>(p, group.right),
            )
        };
        let a = _mm256_cvtepu8_epi16(a);
        let b = _mm256_cvtepu8_epi16(b);
        _mm256_add_epi16(
            _mm256_slli_epi16::<8>(a),
            _mm256_mullo_epi16(_mm256_sub_epi16(b, a), group.weight),
        )
    }

    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn paint(
        dst: &mut [u8],
        top: &[u8],
        bottom: &[u8],
        groups: &[Group],
        wy: u32,
        opacity: u32,
    ) {
        let y = _mm256_set1_epi32(((wy << 16) | (256 - wy)) as i32);
        let bias = _mm256_set1_epi16(i16::MIN);
        let half = _mm256_set1_epi16(128);
        let opacity16 = _mm256_set1_epi16(opacity as i16);
        for (out, group) in dst.as_chunks_mut::<16>().0.iter_mut().zip(groups) {
            // Signed multiply-add on centred 8.8 values. Restore the bias
            // after rounding once, after both axes have been interpolated.
            let a = _mm256_xor_si256(horizontal(top, group), bias);
            let b = _mm256_xor_si256(horizontal(bottom, group), bias);
            let vertical = |v| {
                _mm256_srai_epi32::<16>(_mm256_add_epi32(
                    _mm256_madd_epi16(v, y),
                    _mm256_set1_epi32(32768),
                ))
            };
            let lo = vertical(_mm256_unpacklo_epi16(a, b));
            let hi = vertical(_mm256_unpackhi_epi16(a, b));
            let src = _mm256_add_epi16(_mm256_packs_epi32(lo, hi), half);
            let scaled =
                _mm256_srli_epi16::<8>(_mm256_add_epi16(_mm256_mullo_epi16(src, opacity16), half));
            let alpha = _mm256_shufflehi_epi16::<255>(_mm256_shufflelo_epi16::<255>(scaled));
            let inv = _mm256_sub_epi16(_mm256_set1_epi16(255), alpha);
            let dst = _mm256_cvtepu8_epi16(_mm_loadu_si128(out.as_ptr().cast()));
            // Exact round(n / 255) for products of two bytes.
            let retained = _mm256_mulhi_epu16(
                _mm256_add_epi16(_mm256_mullo_epi16(dst, inv), half),
                _mm256_set1_epi16(257),
            );
            let rgba = _mm256_add_epi16(scaled, retained);
            let out_alpha = _mm256_shufflehi_epi16::<255>(_mm256_shufflelo_epi16::<255>(rgba));
            let rgba = _mm256_blendv_epi8(
                _mm256_min_epu16(rgba, out_alpha),
                dst,
                _mm256_cmpeq_epi16(alpha, _mm256_setzero_si256()),
            );
            let bytes = _mm_packus_epi16(
                _mm256_castsi256_si128(rgba),
                _mm256_extracti128_si256::<1>(rgba),
            );
            _mm_storeu_si128(out.as_mut_ptr().cast(), bytes);
        }
    }
}

#[cfg(test)]
mod composite_tests {
    use super::{bilinear_pixel, composite};
    use crate::platform::Canvas;

    fn sample_source() -> Canvas {
        Canvas::from_rgba(&image::RgbaImage::from_fn(2, 2, |x, y| {
            image::Rgba([
                if x == 0 { 0 } else { 200 },
                if y == 0 { 0 } else { 100 },
                40,
                255,
            ])
        }))
        .unwrap()
    }

    fn pixel(canvas: &Canvas, x: usize, y: usize) -> [u8; 4] {
        canvas.pixels[(y * canvas.width as usize + x) * 4..][..4]
            .try_into()
            .unwrap()
    }

    fn scalar_bilinear(pixels: [u32; 4], wx: u32, wy: u32) -> [u32; 4] {
        std::array::from_fn(|channel| {
            let c = |pixel: u32| (pixel >> (channel * 8)) & 0xff;
            let top = c(pixels[0]) * (256 - wx) + c(pixels[1]) * wx;
            let bottom = c(pixels[2]) * (256 - wx) + c(pixels[3]) * wx;
            (top * (256 - wy) + bottom * wy + 32768) >> 16
        })
    }

    #[test]
    fn wide_rows_match_scalar_sampling_including_clips_and_partial_alpha() {
        // Widths cover adjacent taps, repeated edge pixels, scattered samples
        // and every four-pixel tail. Keep the reference independent of SIMD.
        let (sw, sh, dw, dh) = (37usize, 19usize, 47usize, 23usize);
        let mut seed = 0x9c6a25b1u32;
        let mut bytes = |length| -> Vec<u8> {
            (0..length)
                .map(|_| {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    (seed >> 24) as u8
                })
                .collect()
        };
        let src = bytes(sw * sh * 4);
        let bg = bytes(dw * dh * 4);
        for (x, y, w, h) in [
            (0.25f32, 0.5f32, 37.0f32, 19.0f32),
            (1.5, -1.0, 38.0, 23.0),
            (-3.125, 2.25, 42.0, 21.0),
            (0.0, 0.0, 20.0, 12.0),
            (-10.75, -5.625, 66.5, 34.5),
        ] {
            let sample = |pos: usize, origin: f32, size: f32, n: usize| {
                let at = ((pos as f32 + 0.5 - origin) * (n as f32 / size) - 0.5)
                    .clamp(0.0, (n - 1) as f32);
                let a = at as usize;
                (
                    a,
                    (a + 1).min(n - 1),
                    ((at - a as f32) * 256.0).round() as u32,
                )
            };
            for opacity in [1u32, 63, 128, 255, 256] {
                let mut expected = bg.clone();
                let mut actual = bg.clone();
                super::composite_raw_pixels(
                    &mut actual,
                    dw as u32,
                    dh as u32,
                    &src,
                    sw as u32,
                    sh as u32,
                    (x, y, w, h),
                    opacity as f32 / 256.0,
                );
                for (i, dst) in expected.chunks_exact_mut(4).enumerate() {
                    let (col, row) = (i % dw, i / dw);
                    if !(x..x + w).contains(&(col as f32 + 0.5))
                        || !(y..y + h).contains(&(row as f32 + 0.5))
                    {
                        continue;
                    }
                    let (l, r, wx) = sample(col, x, w, sw);
                    let (t, b, wy) = sample(row, y, h, sh);
                    let get = |a, b| super::load_pixel(&src, (b * sw + a) * 4);
                    let px = scalar_bilinear([get(l, t), get(r, t), get(l, b), get(r, b)], wx, wy);
                    super::composite_pixel(dst, px, opacity);
                }
                assert!(actual == expected, "{x} {y} {w} {h} opacity={opacity}");
            }
        }
    }

    #[test]
    fn packed_bilinear_is_byte_exact_at_boundary_weights() {
        let cases = [
            [0; 4],
            [u32::MAX; 4],
            [0, u32::MAX, u32::MAX, 0],
            [0xff00ff00, 0x00ff00ff, 0x00ff00ff, 0xff00ff00],
            [0x000000ff, 0x0000ff00, 0x00ff0000, 0xff000000],
            [0x01020304, 0x7f80feff, 0xfffe807f, 0x04030201],
        ];
        for pixels in cases {
            for wx in [0, 1, 127, 128, 129, 255, 256] {
                for wy in [0, 1, 127, 128, 129, 255, 256] {
                    assert_eq!(
                        bilinear_pixel(pixels[0], pixels[1], pixels[2], pixels[3], wx, wy),
                        scalar_bilinear(pixels, wx, wy),
                        "pixels={pixels:x?}, wx={wx}, wy={wy}",
                    );
                }
            }
        }
    }

    #[test]
    fn packed_bilinear_is_byte_exact_for_seeded_random_pixels_and_weights() {
        let mut seed = 0x19d3b62au32;
        let mut next = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            seed
        };
        for _ in 0..4096 {
            let pixels = [next(), next(), next(), next()];
            let wx = next() % 257;
            let wy = next() % 257;
            assert_eq!(
                bilinear_pixel(pixels[0], pixels[1], pixels[2], pixels[3], wx, wy),
                scalar_bilinear(pixels, wx, wy),
                "pixels={pixels:x?}, wx={wx}, wy={wy}",
            );
        }
    }

    #[test]
    fn integer_one_to_one_copy_and_clip_touch_only_the_destination_rectangle() {
        let source = sample_source();
        source.flush();
        let mut destination = Canvas::new(4, 4).unwrap();
        composite(&mut destination, &source, (1.0, 1.0, 2.0, 2.0), 1.0);
        for y in 0..4 {
            for x in 0..4 {
                assert_eq!(
                    pixel(&destination, x, y),
                    if (1..3).contains(&x) && (1..3).contains(&y) {
                        pixel(&source, x - 1, y - 1)
                    } else {
                        [0; 4]
                    }
                );
            }
        }
        let mut clipped = Canvas::new(1, 1).unwrap();
        composite(&mut clipped, &source, (-1.0, -1.0, 2.0, 2.0), 1.0);
        assert_eq!(pixel(&clipped, 0, 0), pixel(&source, 1, 1));
    }

    #[test]
    fn half_pixel_translation_averages_the_two_source_columns() {
        let source = sample_source();
        let mut destination = Canvas::new(4, 3).unwrap();
        composite(&mut destination, &source, (0.5, 0.0, 2.0, 2.0), 1.0);
        assert_eq!(pixel(&destination, 1, 0), [40, 0, 100, 255]);
        assert_eq!(pixel(&destination, 3, 0), [0; 4]);
    }

    #[test]
    fn bilinear_upscale_and_downscale_sample_pixel_centres() {
        let source = sample_source();
        let mut enlarged = Canvas::new(4, 4).unwrap();
        composite(&mut enlarged, &source, (0.0, 0.0, 4.0, 4.0), 1.0);
        assert_eq!(pixel(&enlarged, 1, 1), [40, 25, 50, 255]);
        let mut reduced = Canvas::new(1, 1).unwrap();
        composite(&mut reduced, &source, (0.0, 0.0, 1.0, 1.0), 1.0);
        assert_eq!(pixel(&reduced, 0, 0), [40, 50, 100, 255]);
    }

    #[test]
    fn transparent_rounded_edges_remain_premultiplied_after_resize_and_blend() {
        let source = Canvas::from_rgba(&image::RgbaImage::from_fn(3, 3, |x, y| {
            image::Rgba([255, 100, 60, if x == 1 && y == 1 { 255 } else { 0 }])
        }))
        .unwrap();
        let mut destination = Canvas::new(7, 7).unwrap();
        destination.clear(0x80302010);
        composite(&mut destination, &source, (0.5, 0.5, 5.0, 5.0), 0.8);
        assert!(destination
            .pixels
            .chunks_exact(4)
            .all(|p| p[..3].iter().all(|c| *c <= p[3])));
        assert_eq!(pixel(&destination, 6, 6), [8, 16, 24, 128]);
    }
}
