//! Click an already-visible album without touching the real player or desktop.
use super::{
    transition_probe::{artwork, snapshot, track},
    *,
};
use crate::media::{Shared, Worker};
use std::{path::PathBuf, sync::Mutex, time::Instant};

fn fixture(name: &str) -> (PathBuf, Vec<Arc<Artwork>>, MediaSnapshot) {
    let data = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target/probes/click-transition")
        .join(format!("{name}-{}", std::process::id()));
    let covers = data.join("cover-cluster");
    std::fs::create_dir_all(&covers).unwrap();
    let arts: Vec<_> = (0..=8).map(artwork).collect();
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
    let old = snapshot(8, &arts[8], 1);
    (data, arts, old)
}

fn widgets(data: &Path, old: &MediaSnapshot) -> Widgets {
    let settings = json!({"desktopMusicWidget":{"enabled":false},"desktopCoverCluster":{"enabled":true,"bigSize":192,"x":200,"y":200,"seed":42}});
    let mut widgets = Widgets::new_with_seed(data, &settings, 42);
    widgets.tick(old, &AudioSnapshot::default(), 1.0);
    widgets.tick(old, &AudioSnapshot::default(), 1.0);
    // History[1] is track 6: hit the centre of its actual small-cover slot.
    let slot = widgets.slots.iter().find(|slot| slot.index == 1).unwrap();
    let scale = widgets.cluster.size as f32 / 192.0;
    let point = (
        widgets.cluster_shadow as f32
            + (slot.x as f32 + slot.side as f32 * 0.5 - widgets.cluster_extent.0 as f32) * scale,
        widgets.cluster_shadow as f32
            + (slot.y as f32 + slot.side as f32 * 0.5 - widgets.cluster_extent.1 as f32) * scale,
    );
    assert_eq!(
        widgets.hit_test(WidgetKind::CoverCluster, point.0, point.1),
        WidgetAction::PlayTrack {
            title: track(6).title,
            artist: track(6).artist,
            netease_id: None,
        }
    );
    widgets.set_hover(WidgetKind::CoverCluster, Some(point));
    widgets.set_pressed(WidgetKind::CoverCluster, Some(point));
    widgets.tick(old, &AudioSnapshot::default(), 0.04);
    widgets.set_pressed(WidgetKind::CoverCluster, None);
    widgets
}

fn clicked(old: &MediaSnapshot, art: Arc<Artwork>) -> MediaSnapshot {
    let mut clicked = old.clone();
    clicked.state.title = track(6).title;
    clicked.state.artist = track(6).artist;
    clicked.artwork = Some(art);
    clicked.revision += 1;
    clicked
}

#[test]
fn partial_click_publication_reproduces_duplicate_and_second_arrangement() {
    let (data, arts, old) = fixture("partial");
    let mut widgets = widgets(&data, &old);
    let mut partial = clicked(&old, arts[6].clone());
    widgets.tick(&partial, &AudioSnapshot::default(), 0.02);
    let duplicate = "切歌测试 06|synthetic album#2";
    assert!(
        widgets.scene.covers.contains_key(duplicate),
        "new title plus old history must reproduce the unwanted duplicate"
    );
    let first_reflow = widgets.reflows;
    partial.history = std::iter::once(track(8))
        .chain(
            old.history
                .iter()
                .filter(|track| track.title != partial.state.title)
                .cloned(),
        )
        .collect();
    partial.revision += 1;
    widgets.tick(&partial, &AudioSnapshot::default(), 0.02);
    assert!(widgets.scene.covers[duplicate].leaving);
    assert!(
        widgets.reflows > first_reflow,
        "publishing history separately rearranges the scene again"
    );
}

#[test]
fn history_preparation_does_not_publish_a_half_updated_clicked_track() {
    let (data, arts, old) = fixture("coherent");
    let shared = Arc::new(Mutex::new(Shared {
        snapshot: old.clone(),
        clock: Default::default(),
    }));
    let mut worker = Worker::new(&data, shared.clone(), Instant::now());
    worker.current = Some(track(8));
    worker.current_cover = Some(arts[8].clone());
    worker.history = old.history.clone();
    shared.lock().unwrap().snapshot = old.clone();
    let mut widgets = widgets(&data, &old);
    let mut pending = shared.lock().unwrap().clone();
    pending.snapshot = clicked(&old, arts[6].clone());
    pending.clock.start_track();
    let state = pending.snapshot.state.clone();
    worker.observe_history(&state, Some(arts[6].clone()), true, &mut pending.snapshot);
    // Readers remain free to animate the complete previous state while PNGs,
    // album signatures, and the new history are prepared on the worker.
    {
        let visible = shared
            .try_lock()
            .expect("history preparation must not hold the UI snapshot lock");
        assert_eq!(visible.snapshot.state.title, track(8).title);
        assert_eq!(
            serde_json::to_value(&visible.snapshot.history).unwrap(),
            serde_json::to_value(&old.history).unwrap()
        );
        assert!(Arc::ptr_eq(
            visible.snapshot.artwork.as_ref().unwrap(),
            &arts[8]
        ));
    }
    assert!(pending
        .snapshot
        .history
        .iter()
        .all(|track| track.title != state.title));
    assert!(pending
        .snapshot
        .history
        .iter()
        .any(|item| item.title == track(8).title));
    *shared.lock().unwrap() = pending;
    let complete = shared.lock().unwrap().snapshot.clone();
    widgets.tick(&complete, &AudioSnapshot::default(), 0.02);
    assert!(
        !widgets.scene.covers.keys().any(|key| key.contains("#2")),
        "a single coherent publication must not create a duplicate album"
    );
    assert_eq!(
        widgets.scene.covers["切歌测试 06|synthetic album"]
            .big
            .target,
        1.0
    );
}

#[test]
fn multi_step_click_rejects_intermediate_track_thumbnail_flash() {
    let (data, arts, old) = fixture("multi-step-reject");
    let shared = Arc::new(Mutex::new(Shared {
        snapshot: old.clone(),
        clock: Default::default(),
    }));
    let mut worker = Worker::new(&data, shared.clone(), Instant::now());
    worker.current = Some(track(8));
    worker.current_cover = Some(arts[8].clone());
    worker.art_signature = Some(arts[8].signature());
    worker.history = old.history.clone();

    let mut widgets = widgets(&data, &old);
    let target_canvas = art_canvas(&arts[6]).unwrap();
    target_canvas.flush();

    // Simulate stepping 8 -> 7 -> 6: track title reaches 6, while SMTC thumbnail
    // has only caught up to the intermediate track 7 (different from 8, but NOT 6).
    worker.push_rejected_signature(arts[8].signature());
    worker.stepped_at = Some(Instant::now());

    let mut pending = old.clone();
    pending.state.title = track(6).title;
    pending.state.artist = track(6).artist;
    pending.artwork = None;
    pending.artwork_trusted = false;
    let expected = worker.known_cover(&pending.state);
    assert!(
        expected.is_some(),
        "clicked small cover must resolve its known artwork"
    );
    pending.known_artwork = expected.clone();

    // Even at 0.0s and 0.8s (>= 0.6s), track 7's intermediate thumbnail must be rejected!
    for age in [0.0, 0.8] {
        let accepted = worker.accept_sampled_thumbnail(
            (*arts[7]).clone(),
            age,
            expected.as_ref(),
            &mut pending,
        );
        assert!(
            accepted.is_none(),
            "intermediate track 7 thumbnail must not be accepted at age={age}"
        );
        assert!(!pending.artwork_trusted);
        assert!(pending.artwork.is_none());
    }
    let state = pending.state.clone();
    worker.observe_history(&state, None, true, &mut pending);
    pending.artwork_age = 0.8;
    pending.revision += 1;

    widgets.tick(&pending, &AudioSnapshot::default(), 0.02);
    let main_cover = &widgets.scene.covers["切歌测试 06|synthetic album"];
    assert!(
        main_cover.fading.is_none(),
        "main cover must not crossfade to an intermediate track thumbnail"
    );
    let shown_pic = main_cover.picture.as_ref().unwrap();
    shown_pic.flush();
    assert_eq!(
        shown_pic.pixels, target_canvas.pixels,
        "main cover must keep track 6's cover throughout the transition"
    );

    // Once SMTC catches up and delivers track 6's thumbnail, it is trusted immediately.
    let accepted =
        worker.accept_sampled_thumbnail((*arts[6]).clone(), 1.0, expected.as_ref(), &mut pending);
    assert!(accepted.is_some());
    assert!(pending.artwork_trusted);
    assert!(pending.artwork.is_some());
}
