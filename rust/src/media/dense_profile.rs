//! Explicit offscreen 8/16/24-cover comparisons; no player or user-settings writes.
use super::{transition_probe::*, *};
use std::time::Instant;

#[test]
fn settled_tiles_match_fresh_rendering_through_hover_resize_and_new_art() {
    let dir = std::env::temp_dir().join(format!("im-dense-settled-{}", std::process::id()));
    let covers = dir.join("cover-cluster");
    std::fs::create_dir_all(&covers).unwrap();
    let art = artwork(8);
    image::save_buffer(
        covers.join("shared.png"),
        &art.rgba,
        art.width,
        art.height,
        image::ColorType::Rgba8,
    )
    .unwrap();
    let mut settings = json!({"desktopCoverCluster":{"enabled":true,"bigSize":192,"x":500,"y":500,"floatingCount":24}});
    let mut media = snapshot(24, &artwork(24), 1);
    media.history = (0..24).rev().map(track).collect();
    for track in &mut media.history {
        track.cover_file = Some("shared.png".into());
    }
    let mut widgets = Widgets::new_with_seed(&dir, &settings, 42);
    widgets.tick(&media, &AudioSnapshot::default(), 1.0);
    widgets.tick(&media, &AudioSnapshot::default(), 1.0);
    let keys = widgets.layout_keys.clone();
    assert_eq!(keys.len(), 24);
    widgets.draw_cluster(&media, 0.0).unwrap();
    assert!(keys
        .iter()
        .all(|key| widgets.scene.covers[key].settled_tile.is_some()));
    let slot = widgets.slots[1];
    widgets.set_hover(
        WidgetKind::CoverCluster,
        Some((
            widgets.cluster_shadow as f32
                + (slot.x - widgets.cluster_extent.0) as f32
                + slot.side as f32 / 2.0,
            widgets.cluster_shadow as f32
                + (slot.y - widgets.cluster_extent.1) as f32
                + slot.side as f32 / 2.0,
        )),
    );
    widgets.now += 0.04;
    widgets.draw_cluster(&media, 0.04).unwrap();
    widgets.now += 0.04;
    start_case();
    let cached = widgets.draw_cluster(&media, 0.04).unwrap();
    let stages = end_case();
    assert!(stages["tile_cache_hit"]["samples"].as_u64().unwrap() >= 23);
    // Freeze time and information opacity while comparing the exact same scene.
    for cover in widgets.scene.covers.values_mut() {
        cover.settled_tile = None;
    }
    let fresh = widgets.draw_cluster(&media, 0.0).unwrap();
    assert!(cached.pixels == fresh.pixels);
    assert!(widgets.scene.covers[&keys[0]].settled_tile.is_none());

    widgets.set_hover(WidgetKind::CoverCluster, None);
    widgets.now += 1.0;
    widgets.draw_cluster(&media, 0.1).unwrap();
    widgets.now += 1.0;
    widgets.draw_cluster(&media, 0.1).unwrap();
    settings["desktopCoverCluster"]["bigSize"] = json!(255);
    widgets.update_settings(&settings);
    widgets.draw_cluster(&media, 0.0).unwrap();
    let resized = widgets.scene.covers[&keys[1]]
        .settled_tile
        .as_ref()
        .unwrap();
    assert_eq!(
        resized.pixels,
        (widgets.slots[2].side as f32 * 255.0 / 192.0).round() as u32
    );

    let mut new_picture = Canvas::new(32, 32).unwrap();
    new_picture.clear(0xffc04080);
    media.history[1].cover_file = None;
    widgets
        .scene
        .show(&keys[1], Some(&new_picture), 2, widgets.now);
    assert!(widgets.scene.covers[&keys[1]].settled_tile.is_none());
    widgets.now += 0.5;
    let updated = widgets.draw_cluster(&media, 0.0).unwrap();
    assert!(widgets.scene.covers[&keys[1]].settled_tile.is_some());
    for cover in widgets.scene.covers.values_mut() {
        cover.settled_tile = None;
    }
    widgets.static_cluster_key.clear();
    let fresh = widgets.draw_cluster(&media, 0.0).unwrap();
    assert!(updated.pixels == fresh.pixels);
    let _ = std::fs::remove_dir_all(&dir);
}

fn export(frame: &WidgetFrame, path: &Path) {
    let mut image = Canvas::new(frame.width, frame.height).unwrap();
    image.pixels.copy_from_slice(&frame.pixels);
    image.save_png(path).unwrap();
}

fn phase(
    widgets: &mut Widgets,
    media: &MediaSnapshot,
    output: &Path,
    name: &str,
    frames: usize,
    dt: f64,
) -> Value {
    let mut samples = vec![];
    start_case();
    for i in 0..frames {
        // Compare the work of rendered frames, independently of idle throttling.
        widgets.force_paint = true;
        begin_frame();
        let started = Instant::now();
        let frame = widgets.tick(media, &AudioSnapshot::default(), dt).remove(0);
        samples.push(started.elapsed().as_secs_f64() * 1000.0);
        if [0, frames / 2, frames - 1].contains(&i) {
            export(&frame, &output.join(format!("{name}-{i:02}.png")));
        }
    }
    json!({"renderMs":statistics(&samples),"stages":end_case()})
}

#[test]
#[ignore = "explicit release comparison and PNG export for dense cover clusters"]
fn dense_cover_profile() {
    let label = std::env::var("DENSE_PROFILE_RUN").unwrap_or_else(|_| "run".into());
    assert!(label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target/probes/dense-cluster")
        .join(label);
    let data = root.join("fixture-data");
    let folder = data.join("cover-cluster");
    std::fs::create_dir_all(&folder).unwrap();
    let mut arts: Vec<_> = (0..=24).map(artwork).collect();
    if let Ok(real) = std::env::var("DENSE_PREVIEW_ART") {
        let mut files: Vec<_> = std::fs::read_dir(real)
            .unwrap()
            .flatten()
            .map(|f| f.path())
            .filter(|p| p.extension().is_some_and(|s| s == "png"))
            .collect();
        files.sort();
        for (i, file) in files.into_iter().take(25).enumerate() {
            let image = image::open(file).unwrap().to_rgba8();
            arts[i] = Arc::new(Artwork {
                width: image.width(),
                height: image.height(),
                rgba: image.into_raw(),
            });
        }
    }
    for (i, art) in arts.iter().enumerate() {
        image::save_buffer(
            folder.join(format!("track-{i:02}.png")),
            &art.rgba,
            art.width,
            art.height,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    let mut cases = vec![];
    let reference_compositing = std::env::var_os("DENSE_REFERENCE_RENDER").is_some();
    let reference_layout: Option<Value> = std::env::var_os("DENSE_REFERENCE_LAYOUT")
        .map(|path| serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap());
    for count in [8, 16, 24] {
        let output = root.join(count.to_string());
        std::fs::create_dir_all(&output).unwrap();
        let settings = json!({"desktopCoverCluster":{"enabled":true,"bigSize":394,"x":2000,"y":1000,"floatingCount":count}});
        let started = Instant::now();
        let mut widgets = Widgets::new_with_seed(&data, &settings, 42);
        let opening_ms = started.elapsed().as_secs_f64() * 1000.0;
        widgets.reference_cluster_compositing = reference_compositing;
        if let Some(reference) = &reference_layout {
            assert_eq!(reference["seed"], 42);
            let case = reference["cases"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["count"] == count)
                .unwrap();
            widgets.opening = case["layout"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| layout::Slot {
                    index: s["index"].as_i64().unwrap() as i32,
                    x: s["x"].as_i64().unwrap() as i32,
                    y: s["y"].as_i64().unwrap() as i32,
                    side: s["side"].as_i64().unwrap() as i32,
                })
                .collect();
        }
        let mut media = snapshot(24, &arts[24], 1);
        media.history = (24 - count..24).rev().map(track).collect();
        media.clickable_history = vec![true; count];
        widgets.tick(&media, &AudioSnapshot::default(), 1.0);
        let frame = widgets
            .tick(&media, &AudioSnapshot::default(), 1.0)
            .remove(0);
        export(&frame, &output.join("opening.png"));
        let bounds = (frame.width, frame.height);
        let layout: Vec<_> = widgets
            .slots
            .iter()
            .map(|s| json!({"index":s.index,"x":s.x,"y":s.y,"side":s.side}))
            .collect();
        let steady = phase(&mut widgets, &media, &output, "steady", 12, 1.0 / 30.0);
        let slot = *widgets.slots.last().unwrap();
        let scale = widgets.cluster.size as f32 / 192.0;
        widgets.set_hover(
            WidgetKind::CoverCluster,
            Some((
                widgets.cluster_shadow as f32
                    + (slot.x as f32 + slot.side as f32 / 2.0 - widgets.cluster_extent.0 as f32)
                        * scale,
                widgets.cluster_shadow as f32
                    + (slot.y as f32 + slot.side as f32 / 2.0 - widgets.cluster_extent.1 as f32)
                        * scale,
            )),
        );
        let hover = phase(&mut widgets, &media, &output, "hover", 16, 1.0 / 60.0);
        widgets.set_hover(WidgetKind::CoverCluster, None);
        for _ in 0..6 {
            widgets.tick(&media, &AudioSnapshot::default(), 0.1);
        }
        let selected = media.history[2].clone();
        let mut next = media.clone();
        next.state.title = selected.title;
        next.state.artist = selected.artist;
        next.artwork = Some(arts[21].clone());
        next.revision += 1;
        next.history = std::iter::once(track(24))
            .chain(
                media
                    .history
                    .iter()
                    .filter(|t| t.title != next.state.title)
                    .cloned(),
            )
            .collect();
        let transition = phase(&mut widgets, &next, &output, "transition", 72, 1.0 / 60.0);
        let case = json!({"count":count,"bigSize":394,"openingMs":opening_ms,"frameSize":bounds,"layout":layout,"steady":steady,"hover":hover,"transition":transition});
        println!("count={count} openingMs={opening_ms:.2} size={bounds:?} steady={} hover={} transition={}",case["steady"]["renderMs"],case["hover"]["renderMs"],case["transition"]["renderMs"]);
        cases.push(case);
    }
    let report = json!({"profile":if cfg!(debug_assertions){"debug"}else{"release"},"seed":42,"referenceCompositing":reference_compositing,"referenceLayout":reference_layout.is_some(),"note":"Forced rendered frames at 394px; PNG export excluded. Offscreen CPU work, not on-screen FPS. Replayed layouts do not measure original initialization cost.","cases":cases});
    std::fs::write(
        root.join("report.json"),
        serde_json::to_vec_pretty(&report).unwrap(),
    )
    .unwrap();
}
