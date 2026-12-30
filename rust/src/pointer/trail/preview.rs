use super::{paint::Painter, Sample, Trail, TrailStyle};
use crate::platform::Canvas;
use serde_json::json;
use std::{path::Path, time::Duration};

pub(super) const SAMPLE_MS: u64 = 8;

pub(super) fn double_corner() -> Vec<(i32, i32)> {
    (25..=144)
        .step_by(7)
        .map(|x| (x, 109))
        .chain((1..=9).map(|i| (144, 109 - 7 * i)))
        .chain((1..=10).map(|i| (144 + 7 * i, 46)))
        .collect()
}

pub(super) fn straight() -> Vec<(i32, i32)> {
    (24..=306).step_by(6).map(|x| (x, 82)).collect()
}

pub(super) fn s_curve() -> Vec<(i32, i32)> {
    (0..=52)
        .map(|i| {
            let t = i as f32 / 52.0;
            (
                24 + i * 9,
                (108.0 + 70.0 * (t * 8.4 - 0.56).sin()).round() as i32,
            )
        })
        .collect()
}

pub(crate) fn write_previews(destination: &Path) -> Result<(), String> {
    let mut painter = Painter::default();
    for (route, points, (width, height)) in [
        ("s-curve", s_curve(), (520, 220)),
        ("double-corner", double_corner(), (250, 154)),
        ("straight", straight(), (338, 155)),
    ] {
        let directory = destination.join(route);
        std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
        let hotspot = *points.last().unwrap();
        let offsets = [0, 56, 100, 150, 200, 250, 300, 350, 376];
        let reference = json!({"sampleIntervalMs": SAMPLE_MS, "hotspot": hotspot, "points": points, "frameOffsetsMs": offsets});
        std::fs::write(
            directory.join("path.json"),
            serde_json::to_vec_pretty(&reference).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;

        let mut canvas = Canvas::new(width, height)?;
        canvas.clear(0xfff2f1ef);
        let guide: Vec<_> = points.iter().map(|&(x, y)| (x as f32, y as f32)).collect();
        canvas.polyline(&guide, 0xff9b9ea0, 1.0, true);
        for &(x, y) in &guide {
            canvas.ellipse(x - 1.1, y - 1.1, 2.2, 2.2, 0xff6a6e74, None);
        }
        canvas.ellipse(
            hotspot.0 as f32 - 5.0,
            hotspot.1 as f32 - 5.0,
            10.0,
            10.0,
            0xffc02b30,
            Some(1.5),
        );
        canvas.save_png(&directory.join("path.png"))?;

        let stop = (points.len() - 1) as u64 * SAMPLE_MS;
        for style in TrailStyle::ALL {
            let mut trail = Trail::default();
            for (i, &point) in points.iter().enumerate() {
                trail.update(
                    style,
                    Sample::desktop(point, 96, 1, Duration::from_millis(i as u64 * SAMPLE_MS)),
                    true,
                );
            }
            for offset in offsets {
                let at = Duration::from_millis(stop + offset);
                trail.update(style, Sample::desktop(hotspot, 96, 1, at), true);
                painter.draw(&mut canvas, (0, 0), &trail, style)?;
                canvas.save_png(&directory.join(format!(
                    "{}-{offset:04}ms.png",
                    style.name().to_ascii_lowercase()
                )))?;
            }
        }
    }
    Ok(())
}
