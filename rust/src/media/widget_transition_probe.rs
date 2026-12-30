//! Opt-in, offscreen cover-transition timing. No player control, HWND, or user settings writes.
use crate::{
    audio::AudioSnapshot,
    media::{Artwork, CoverTrack, MediaSnapshot, MusicState, WidgetFrame, WidgetKind, Widgets},
    platform::Canvas,
};
use serde_json::{json, Value};
use std::{cell::RefCell, collections::BTreeMap, path::Path, sync::Arc, time::Instant};

struct Timings {
    previous: Instant,
    stages: BTreeMap<&'static str, Vec<f64>>,
}
thread_local! {static TIMINGS: RefCell<Option<Timings>>=const{RefCell::new(None)};}

/// Records milliseconds since the previous mark (or this frame's reset), under `label`.
/// Disabled outside this test. Production rendering does not need a timer or dependency.
pub(super) fn mark(label: &'static str) {
    TIMINGS.with(|timings| {
        if let Some(timing) = timings.borrow_mut().as_mut() {
            let now = Instant::now();
            let elapsed = now.duration_since(timing.previous).as_secs_f64() * 1000.0;
            timing.stages.entry(label).or_default().push(elapsed);
            timing.previous = now;
        }
    });
}
pub(super) fn start_case() {
    TIMINGS.with(|timings| {
        *timings.borrow_mut() = Some(Timings {
            previous: Instant::now(),
            stages: BTreeMap::new(),
        });
    });
}
pub(super) fn begin_frame() {
    TIMINGS.with(|timings| {
        if let Some(timing) = timings.borrow_mut().as_mut() {
            timing.previous = Instant::now();
        }
    });
}
fn stage_count(label: &'static str) -> usize {
    TIMINGS.with(|timings| {
        timings
            .borrow()
            .as_ref()
            .and_then(|t| t.stages.get(label))
            .map_or(0, Vec::len)
    })
}
pub(super) fn end_case() -> Value {
    TIMINGS.with(|timings| {
        let timing = timings.borrow_mut().take().unwrap();
        timing
            .stages
            .into_iter()
            .map(|(label, samples)| (label.to_owned(), statistics(&samples)))
            .collect::<serde_json::Map<_, _>>()
            .into()
    })
}
pub(super) fn statistics(samples: &[f64]) -> Value {
    if samples.is_empty() {
        return json!({"samples":0});
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let percentile = |p: f64| sorted[((sorted.len() - 1) as f64 * p).ceil() as usize];
    json!({"samples":samples.len(),"p50Ms":percentile(0.5),"p95Ms":percentile(0.95),"maxMs":sorted[sorted.len()-1],"meanMs":samples.iter().sum::<f64>()/samples.len()as f64})
}
pub(super) fn artwork(index: usize) -> Arc<Artwork> {
    let image = image::RgbaImage::from_fn(512, 512, |x, y| {
        let stripe = ((x / 48 + y / 64 + index as u32) % 3) as u8;
        image::Rgba([
            ((x / 3 + index as u32 * 31) % 200 + 30) as u8,
            ((y / 3 + index as u32 * 53) % 200 + 20) as u8,
            40 + stripe * 60,
            255,
        ])
    });
    Arc::new(Artwork {
        width: 512,
        height: 512,
        rgba: image.into_raw(),
    })
}
pub(super) fn track(index: usize) -> CoverTrack {
    CoverTrack {
        title: format!("切歌测试 {index:02}"),
        artist: "Synthetic album".into(),
        source: "transition-probe.player".into(),
        cover_file: Some(format!("track-{index:02}.png")),
        cover_url: None,
        netease_id: None,
    }
}
pub(super) fn snapshot(current: usize, art: &Arc<Artwork>, revision: u64) -> MediaSnapshot {
    let current_track = track(current);
    MediaSnapshot {
        state: MusicState {
            title: current_track.title.clone(),
            artist: current_track.artist.clone(),
            source: current_track.source.clone(),
            playing: true,
            can_toggle: true,
            can_previous: true,
            can_next: true,
            nothing: false,
            ..Default::default()
        },
        artwork: Some(art.clone()),
        artwork_revision: revision,
        artwork_trusted: true,
        artwork_age: 2.0,
        history: (current - 8..current).rev().map(track).collect(),
        revision,
        clickable_history: vec![true; 8],
        ..Default::default()
    }
}
fn save(frame: &WidgetFrame, path: &Path) {
    assert!(frame
        .pixels
        .chunks_exact(4)
        .all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]));
    let mut canvas = Canvas::new(frame.width, frame.height).unwrap();
    canvas.pixels.copy_from_slice(&frame.pixels);
    canvas.save_png(path).unwrap();
}

#[test]
#[ignore = "offscreen release timing and transition PNGs; run explicitly"]
fn cover_cluster_transition_timing() {
    transition_timing(false);
}

#[test]
#[ignore = "offscreen timing of clicks on already-visible small covers; run explicitly"]
fn clicked_cover_transition_timing() {
    transition_timing(true);
}

fn transition_timing(clicked: bool) {
    const ROUNDS: usize = 3;
    const FRAMES: usize = 48;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/probes/widget-transition");
    let suffix = std::env::var("WIDGET_TRANSITION_SUFFIX")
        .unwrap_or_else(|_| "run".into())
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(*c, '-' | '_'))
        .take(64)
        .collect::<String>();
    let output = root.join(if suffix.is_empty() { "run" } else { &suffix });
    let data = output.join("fixture-data");
    let covers = data.join("cover-cluster");
    std::fs::create_dir_all(&covers).unwrap();
    let arts: Vec<_> = (0..=8 + ROUNDS).map(artwork).collect();
    // Fixture I/O happens before timing. The renderer still exercises real cold history-image loads.
    for (index, art) in arts.iter().enumerate() {
        image::save_buffer(
            covers.join(format!("track-{index:02}.png")),
            &art.rgba,
            512,
            512,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    let mut audio = AudioSnapshot::default();
    audio.levels = std::array::from_fn(|i| 0.3 + 0.2 * (i as f32 * 0.3).sin());
    let mut cases = Vec::new();
    for size in [192u32, 394, 568] {
        let settings = json!({"desktopMusicWidget":{"enabled":false},"desktopCoverCluster":{"enabled":true,"bigSize":size,"x":200,"y":200,"seed":42},"standaloneMusic":{"enabled":false}});
        let mut widgets = Widgets::new_with_seed(&data, &settings, 42);
        // An offscreen fixture must keep the requested size even on a smaller physical monitor.
        widgets.cluster.size = size;
        let initial = snapshot(8, &arts[8], 1);
        let mut previous_media = initial.clone();
        widgets.tick(&initial, &audio, 1.0);
        widgets.tick(&initial, &audio, 1.0);
        let mut elapsed = Vec::with_capacity(ROUNDS * FRAMES);
        let mut paint_elapsed = Vec::with_capacity(ROUNDS * FRAMES);
        let mut samples = Vec::with_capacity(ROUNDS * FRAMES);
        let mut pixels_total = 0u64;
        let mut maximum_pixels = 0u64;
        start_case();
        for round in 0..ROUNDS {
            let (previous_key, previous_pixels) = widgets
                .scene
                .covers
                .iter()
                .find(|(_, cover)| cover.big.target > 0.5)
                .map(|(key, cover)| (key.clone(), cover.picture.as_ref().unwrap().pixels.as_ptr()))
                .unwrap();
            // Its previous current cover becomes history[0]; old history[7] leaves the scene.
            let current = if clicked { [6, 4, 8][round] } else { 9 + round };
            let mut media = snapshot(8.max(current), &arts[current], 2 + round as u64);
            if clicked {
                media.state.title = track(current).title;
                media.history = std::iter::once(CoverTrack {
                    title: previous_media.state.title.clone(),
                    artist: previous_media.state.artist.clone(),
                    source: previous_media.state.source.clone(),
                    cover_file: Some(format!(
                        "track-{:02}.png",
                        if round == 0 { 8 } else { [6, 4, 8][round - 1] }
                    )),
                    cover_url: None,
                    netease_id: None,
                })
                .chain(
                    previous_media
                        .history
                        .iter()
                        .filter(|t| t.title != media.state.title)
                        .cloned(),
                )
                .take(8)
                .collect();
                let at = previous_media
                    .history
                    .iter()
                    .position(|t| t.title == media.state.title)
                    .unwrap();
                let slot = widgets
                    .slots
                    .iter()
                    .find(|s| s.index as usize == at)
                    .unwrap();
                let scale = size as f32 / 192.0;
                let point = (
                    widgets.cluster_shadow as f32
                        + (slot.x as f32 + slot.side as f32 / 2.0
                            - widgets.cluster_extent.0 as f32)
                            * scale,
                    widgets.cluster_shadow as f32
                        + (slot.y as f32 + slot.side as f32 / 2.0
                            - widgets.cluster_extent.1 as f32)
                            * scale,
                );
                assert_eq!(
                    widgets.hit_test(WidgetKind::CoverCluster, point.0, point.1),
                    super::WidgetAction::PlayTrack {
                        title: media.state.title.clone(),
                        artist: media.state.artist.clone(),
                        netease_id: None,
                    }
                );
                widgets.set_hover(WidgetKind::CoverCluster, Some(point));
                widgets.set_pressed(WidgetKind::CoverCluster, Some(point));
                widgets.tick(&previous_media, &audio, 0.04);
                widgets.set_pressed(WidgetKind::CoverCluster, None);
            }
            assert_eq!(media.history[0].title, previous_media.state.title);
            for frame_index in 0..FRAMES {
                let before_paint = stage_count("frame_copy");
                begin_frame();
                let started = Instant::now();
                let frames = widgets.tick(&media, &audio, 1.0 / 60.0);
                if frame_index == 0 {
                    assert_eq!(
                        widgets.scene.covers[&previous_key]
                            .picture
                            .as_ref()
                            .unwrap()
                            .pixels
                            .as_ptr(),
                        previous_pixels,
                        "the departing cover must retain its already-decoded picture"
                    );
                }
                let tick_ms = started.elapsed().as_secs_f64() * 1000.0;
                mark("tick_tail");
                let painted = stage_count("frame_copy") > before_paint;
                if frame_index < FRAMES / 2 {
                    assert!(painted, "moving covers skipped a complete 60 Hz interval");
                }
                if painted {
                    paint_elapsed.push(tick_ms);
                }
                assert_eq!(frames.len(), 1);
                let frame = &frames[0];
                assert_eq!(frame.kind, WidgetKind::CoverCluster);
                let pixels = frame.width as u64 * frame.height as u64;
                pixels_total += pixels;
                maximum_pixels = maximum_pixels.max(pixels);
                elapsed.push(tick_ms);
                samples.push(json!({"round":round+1,"frame":frame_index,"seconds":(frame_index+1)as f64/60.0,"tickMs":tick_ms,"painted":painted,"width":frame.width,"height":frame.height,"pixels":pixels}));
                if [0, FRAMES / 2 - 1, FRAMES - 1].contains(&frame_index) {
                    let position = if frame_index == 0 {
                        "start"
                    } else if frame_index == FRAMES - 1 {
                        "end"
                    } else {
                        "middle"
                    };
                    save(
                        frame,
                        &output.join(format!("s{size}-r{}-{position}.png", round + 1)),
                    );
                }
            }
            previous_media = media;
        }
        let stages = end_case();
        let summary = statistics(&elapsed);
        let paint_summary = statistics(&paint_elapsed);
        println!("cluster size={size} frames={} ticks={} pixels_total={pixels_total} max_pixels={maximum_pixels}",ROUNDS*FRAMES,summary);
        println!("cluster size={size} stages={stages}");
        println!(
            "cluster size={size} painted={}/{} paint_only={paint_summary}",
            paint_elapsed.len(),
            ROUNDS * FRAMES
        );
        cases.push(json!({"bigSize":size,"rounds":ROUNDS,"framesPerRound":FRAMES,"logicalDurationPerRound":0.8,"tick":summary,"paintOnlyTick":paint_summary,"paintedFrames":paint_elapsed.len(),"stages":stages,"totalPixels":pixels_total,"maximumFramePixels":maximum_pixels,"samples":samples}));
    }
    let report = json!({"profile":if cfg!(debug_assertions){"debug"}else{"release"},"fixture":if clicked {"512px synthetic covers; click already-visible history covers 6,4,8; CoverCluster only"}else{"512px synthetic covers; current moves into 8-history list; CoverCluster only"},"cadenceHz":60,"requestedSizes":[192,394,568],"stageConvention":"each mark records time since previous mark; frame reset is immediately before Widgets::tick; tick_tail includes remaining tick work","pngTiming":"exports and fixture generation excluded from tick timings","note":"0.8 s is the requested observation interval; the original delayed leaving fade may finish after that interval","cases":cases});
    let path = output.join("report.json");
    std::fs::write(&path, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    println!("transition timing report {}", path.display());
}

/// The pre-candidate crop path, with the first resampling mode supplied by the probe.
/// Its final, unscaled draw retains the original HighQualityBicubic mode (7).
fn cpu_crop_cover(
    destination: &mut Canvas,
    art: &Canvas,
    age: f32,
    opacity: f32,
    interpolation: i32,
) {
    let side = destination.width;
    let source_side = art.width.min(art.height) as f32;
    let mut tile = Canvas::new(side, side).unwrap();
    tile.draw_image(
        art,
        (0.0, 0.0, side as f32, side as f32),
        Some((
            (art.width as f32 - source_side) / 2.0,
            (art.height as f32 - source_side) / 2.0,
            source_side,
            source_side,
        )),
        1.0,
        interpolation,
        true,
    );
    tile.flush();
    let saturation = (1.0 - 0.07 * age).max(0.0);
    let brightness = (1.0 - 0.045 * age).max(0.0);
    for pixel in tile.pixels.chunks_exact_mut(4) {
        let grey = pixel[2] as f32 * 0.213 + pixel[1] as f32 * 0.715 + pixel[0] as f32 * 0.072;
        for channel in 0..3 {
            pixel[channel] = ((grey + (pixel[channel] as f32 - grey) * saturation) * brightness)
                .clamp(0.0, 255.0) as u8;
        }
    }
    destination.draw_image(
        &tile,
        (0.0, 0.0, side as f32, side as f32),
        None,
        opacity,
        7,
        true,
    );
}

#[test]
#[ignore = "offscreen release crop-path microbenchmark; run explicitly"]
fn cover_raster_path_timing() {
    const ITERATIONS: usize = 10;
    const AGE: f32 = 3.25;
    const OPACITY: f32 = 0.8;
    type CropPath = fn(&mut Canvas, &Canvas, f32, f32, i32);
    let paths: [(&str, CropPath); 2] = [
        ("cpu_two_draw", cpu_crop_cover),
        ("single_sample_cpu", super::drawing::crop_cover),
    ];
    let art = artwork(0);
    let rgba = image::RgbaImage::from_raw(art.width, art.height, art.rgba.clone()).unwrap();
    let source = Canvas::from_rgba(&rgba).unwrap();
    source.flush();
    let mut cases = Vec::new();
    for side in [96u32, 192, 394, 568] {
        for interpolation in [6, 7] {
            let mut samples = [
                Vec::with_capacity(ITERATIONS),
                Vec::with_capacity(ITERATIONS),
            ];
            // Warm both paths once. Destination allocation is excluded from both paths;
            // the CPU path's intermediate allocation remains inside its measured helper.
            for (_, draw) in paths {
                let mut target = Canvas::new(side, side).unwrap();
                draw(&mut target, &source, AGE, OPACITY, interpolation);
                target.flush();
            }
            for iteration in 0..ITERATIONS {
                // Alternate which path runs first, avoiding a fixed ordering advantage.
                for order in 0..2 {
                    let path_index = (iteration + order) % 2;
                    let (_, draw) = paths[path_index];
                    let mut target = Canvas::new(side, side).unwrap();
                    let started = Instant::now();
                    draw(&mut target, &source, AGE, OPACITY, interpolation);
                    target.flush();
                    samples[path_index].push(started.elapsed().as_secs_f64() * 1000.0);
                    std::hint::black_box(&target.pixels);
                }
            }
            for (path_index, (name, _)) in paths.iter().enumerate() {
                let summary = statistics(&samples[path_index]);
                println!(
                    "raster side={side} interpolation={interpolation} path={name} timing={summary}"
                );
                cases.push(json!({"side":side,"interpolation":interpolation,"path":name,"timing":summary,"samplesMs":samples[path_index]}));
            }
        }
    }
    let suffix = std::env::var("WIDGET_TRANSITION_SUFFIX")
        .unwrap_or_else(|_| "run".into())
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(*c, '-' | '_'))
        .take(64)
        .collect::<String>();
    let output = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target/probes/widget-transition")
        .join(if suffix.is_empty() { "run" } else { &suffix });
    std::fs::create_dir_all(&output).unwrap();
    let report = json!({"profile":if cfg!(debug_assertions){"debug"}else{"release"},"fixture":"512px synthetic opaque source","age":AGE,"opacity":OPACITY,"iterationsPerPath":ITERATIONS,"warmupIterationsPerPath":1,"timing":"crop helper plus final destination flush; destination allocation, fixture generation, and report I/O excluded; CPU intermediate allocation included","cases":cases});
    let path = output.join("raster-report.json");
    std::fs::write(&path, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    println!("cover raster timing report {}", path.display());
}

#[test]
#[ignore = "offscreen native bilinear fractional-edge comparison; run explicitly"]
fn native_bilinear_edges() {
    let mut source = Canvas::new(16, 16).unwrap();
    source.clear(0xff4080c0);
    super::round_corners(&mut source, 4.0);
    let alpha = |canvas: &Canvas, x: usize, y: usize| {
        canvas.pixels[(y * canvas.width as usize + x) * 4 + 3]
    };
    for x in [4.25f32, 4.5, 4.75] {
        for y in [4.25f32, 4.5, 4.75] {
            let dst = (x, y, 16.0, 16.0);
            let mut native = Canvas::new(32, 32).unwrap();
            native.draw_image(&source, dst, None, 1.0, 3, true);
            native.flush();
            let mut cpu = Canvas::new(32, 32).unwrap();
            super::cover_raster::composite(&mut cpu, &source, dst, 1.0);
            cpu.flush();
            let native_horizontal: Vec<_> = (3..=22).map(|p| alpha(&native, p, 12)).collect();
            let cpu_horizontal: Vec<_> = (3..=22).map(|p| alpha(&cpu, p, 12)).collect();
            let native_vertical: Vec<_> = (3..=22).map(|p| alpha(&native, 12, p)).collect();
            let cpu_vertical: Vec<_> = (3..=22).map(|p| alpha(&cpu, 12, p)).collect();
            let differences: Vec<_> = native
                .pixels
                .chunks_exact(4)
                .zip(cpu.pixels.chunks_exact(4))
                .map(|(a, b)| a[3].abs_diff(b[3]) as u32)
                .collect();
            let mean = differences.iter().sum::<u32>() as f64 / differences.len() as f64;
            let maximum = differences.iter().copied().max().unwrap_or(0);
            println!("bilinear_edges dst={dst:?} native x=3..22/y=12 {native_horizontal:?}");
            println!("bilinear_edges dst={dst:?} cpu    x=3..22/y=12 {cpu_horizontal:?}");
            println!("bilinear_edges dst={dst:?} native y=3..22/x=12 {native_vertical:?}");
            println!("bilinear_edges dst={dst:?} cpu    y=3..22/x=12 {cpu_vertical:?}");
            assert_eq!(
                native_horizontal, cpu_horizontal,
                "horizontal card edges changed"
            );
            assert_eq!(native_vertical, cpu_vertical, "vertical card edges changed");
            println!(
                "bilinear_edges dst={dst:?} alpha_abs_diff all_32x32 mean={mean:.6} max={maximum}"
            );
        }
    }
}
