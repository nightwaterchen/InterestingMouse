//! Zero-dependency deterministic property tests (P1–P5) and formal invariant checks (I1–I6).
//! Set `INTERESTING_PROPTEST_SEED=0x...` to replay any single seed deterministically.

use crate::{
    audio::{self, AudioSnapshot, Spectrum},
    media::{
        favorite::{FavoriteState, TestFavoriteHarness},
        lyrics::{LyricsState, TimedLyric},
        widgets::{
            cover_raster::{composite_raw_pixels, test_blend},
            layout, round_corners_pixels, WidgetKind, Widgets,
        },
        Artwork, MusicState,
    },
    native::{
        clipped_bounds, covers_screen,
        menu_routing::{MenuMouseRouting, MouseRoute},
        startup,
    },
    platform::{Canvas, Point, Rect},
    pointer::{
        portal,
        trail::{paint::Painter, Sample, Trail, TrailStyle},
    },
    reveal,
    settings::{
        self, back_up_settings, burst_color_mask, normalize_settings, parse_legacy_json,
        toggle_burst_color, MAXIMUM_UNREADABLE_BACKUPS,
    },
    ui::{slider, Action, Page},
};
use serde_json::{json, Map, Value};
use std::{
    path::Path,
    sync::Arc,
    time::Duration,
};

#[derive(Clone, Copy, Debug)]
struct SplitMix64(u64);

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn next_u32(&mut self) -> u32 {
        (self.next_u64() >> 32) as u32
    }

    fn next_u8(&mut self) -> u8 {
        (self.next_u64() >> 56) as u8
    }

    fn next_bool(&mut self) -> bool {
        self.next_u64() & 1 == 1
    }

    fn next_f32(&mut self) -> f32 {
        ((self.next_u32() >> 8) as f32) / ((1u32 << 24) as f32)
    }

    fn range_usize(&mut self, upper_exclusive: usize) -> usize {
        if upper_exclusive <= 1 {
            0
        } else {
            (self.next_u64() as usize) % upper_exclusive
        }
    }

    fn range_i32(&mut self, low: i32, high_inclusive: i32) -> i32 {
        if low >= high_inclusive {
            return low;
        }
        let span = (high_inclusive as i64 - low as i64 + 1) as u64;
        (low as i64 + (self.next_u64() % span) as i64) as i32
    }

    fn choose<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.range_usize(items.len())]
    }
}

fn configured_seed() -> Option<u64> {
    let raw = std::env::var("INTERESTING_PROPTEST_SEED").ok()?;
    let trimmed = raw.trim();
    if let Some(hex) = trimmed.strip_prefix("0x").or_else(|| trimmed.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()
    } else {
        trimmed.parse::<u64>().ok()
    }
}

fn run_property(name: &str, cases: usize, mut check: impl FnMut(u64, &mut SplitMix64) -> Result<(), String>) {
    if let Some(seed) = configured_seed() {
        let mut rng = SplitMix64::new(seed);
        if let Err(err) = check(seed, &mut rng) {
            panic!(
                "Property `{name}` failed on replay seed INTERESTING_PROPTEST_SEED=0x{seed:016x}: {err}"
            );
        }
        return;
    }
    let mut master = SplitMix64::new(
        name.bytes()
            .fold(0x243f_6a88_85a3_08d3u64, |acc, b| acc.wrapping_mul(1099511628211) ^ b as u64),
    );
    for case in 0..cases {
        let seed = master.next_u64();
        let mut rng = SplitMix64::new(seed);
        if let Err(err) = check(seed, &mut rng) {
            panic!(
                "Property `{name}` failed at case {case}/{cases} (reproduce with INTERESTING_PROPTEST_SEED=0x{seed:016x}): {err}"
            );
        }
    }
}

fn shrink_u64(mut failing: u64, mut fails: impl FnMut(u64) -> bool) -> u64 {
    if fails(0) {
        return 0;
    }
    let mut low = 0u64;
    while low + 1 < failing {
        let mid = low + (failing - low) / 2;
        if fails(mid) {
            failing = mid;
        } else {
            low = mid;
        }
    }
    failing
}

fn shrink_vec<T: Clone>(mut items: Vec<T>, mut fails: impl FnMut(&[T]) -> bool) -> Vec<T> {
    let mut chunk = items.len() / 2;
    while chunk > 0 {
        let mut i = 0;
        while i + chunk <= items.len() {
            let mut candidate = items.clone();
            candidate.drain(i..i + chunk);
            if fails(&candidate) {
                items = candidate;
            } else {
                i += chunk;
            }
        }
        chunk /= 2;
    }
    let mut i = 0;
    while i < items.len() {
        let mut candidate = items.clone();
        candidate.remove(i);
        if fails(&candidate) {
            items = candidate;
        } else {
            i += 1;
        }
    }
    items
}

fn assert_premultiplied_bgra(pixels: &[u8], context: &str) -> Result<(), String> {
    if pixels.len() % 4 != 0 {
        return Err(format!("{context}: byte length {} not divisible by 4", pixels.len()));
    }
    for (idx, px) in pixels.chunks_exact(4).enumerate() {
        if px[0] > px[3] || px[1] > px[3] || px[2] > px[3] {
            return Err(format!(
                "{context}: pixel {idx} violates premultiplied BGRA (B={}, G={}, R={}, A={})",
                px[0], px[1], px[2], px[3]
            ));
        }
    }
    Ok(())
}

#[test]
fn shrinker_reduces_counterexample_to_minimal_boundary() {
    let min_val = shrink_u64(98_765, |v| v >= 137);
    assert_eq!(min_val, 137);
    let min_seq = shrink_vec(vec![1, 9, 4, 2, 7, 8, 3], |s| {
        s.contains(&4) && s.contains(&8)
    });
    assert_eq!(min_seq, vec![4, 8]);
}

// =============================================================================
// P1: Settings Normalization, Corrupt Backup Cap, Slider Schema & Startup XML
// =============================================================================

fn random_settings_patch(rng: &mut SplitMix64) -> Value {
    let mut obj = Map::new();
    let themes = ["Standard", "Black", "CartoonHand", "Astra", "Custom", "UnknownTheme", "burn"];
    let trails = ["Line", "Circuit", "Sparks", "Sketch", "Geometry", "line", "invalid_trail"];
    if rng.next_bool() {
        obj.insert("cursorTheme".into(), json!(*rng.choose(&themes)));
    }
    if rng.next_bool() {
        obj.insert("cursorScalePercent".into(), json!(rng.range_i32(-200, 500)));
    }
    if rng.next_bool() {
        obj.insert("desktopRevealOpening".into(), json!(rng.range_i32(-3, 9)));
    }
    if rng.next_bool() {
        obj.insert("desktopRevealRadius".into(), json!(rng.range_i32(-50, 2000)));
    }
    if rng.next_bool() {
        obj.insert("musicEffect".into(), json!(rng.range_i32(-2, 12)));
    }
    if rng.next_bool() {
        obj.insert("mouseTrailEnabled".into(), if rng.next_bool() { json!(rng.next_bool()) } else { json!("bad") });
    }
    if rng.next_bool() {
        obj.insert("mouseTrailStyle".into(), json!(*rng.choose(&trails)));
    }
    if rng.next_bool() {
        obj.insert(
            "desktopCoverCluster".into(),
            json!({
                "enabled": rng.next_bool(),
                "bigSize": rng.range_i32(10, 999),
                "floatingCount": rng.range_i32(-10, 80),
                "customFutureFlag": "keep-me"
            }),
        );
    }
    if rng.next_bool() {
        obj.insert("desktopRevealDesktopPassthrough".into(), json!(true));
        obj.insert("desktopRevealPassThroughUnclippableWindows".into(), json!(false));
    }
    let unknown_key = format!("futureExtension_{}", rng.range_i32(0, 9));
    let unknown_val = json!({"nested": rng.range_i32(-100, 100), "tag": "preserved"});
    obj.insert(unknown_key, unknown_val);
    Value::Object(obj)
}

#[test]
fn p1_settings_normalization_is_idempotent_and_preserves_unknown_keys() {
    run_property("p1_settings_idempotence", 160, |_, rng| {
        let input = random_settings_patch(rng);
        let first = normalize_settings(&input)
            .map_err(|e| format!("valid patch rejected: {e}; input={input}"))?;
        let second = normalize_settings(&first)
            .map_err(|e| format!("normalized output rejected on second pass: {e}"))?;
        if first != second {
            return Err(format!("normalize is not idempotent:\nfirst={first}\nsecond={second}"));
        }
        for (k, v) in input.as_object().unwrap() {
            if k.starts_with("futureExtension_") && first.get(k) != Some(v) {
                return Err(format!("unknown top-level key `{k}` lost or altered"));
            }
        }
        if input.get("desktopCoverCluster").is_some()
            && first["desktopCoverCluster"]["customFutureFlag"] != json!("keep-me")
        {
            return Err("unknown nested key inside desktopCoverCluster was lost".into());
        }
        if first.get("desktopRevealDesktopPassthrough").is_some()
            || first.get("desktopRevealPassThroughUnclippableWindows").is_some()
        {
            return Err("retired organizer keys were not stripped".into());
        }
        let count = settings::cluster_cover_count(&first);
        if count > settings::MAX_CLUSTER_COVERS {
            return Err(format!("cluster_cover_count out of bounds: {count}"));
        }
        Ok(())
    });
}

#[test]
fn p1_corrupt_settings_backup_rotation_caps_at_three_and_never_panics() {
    let dir = std::env::temp_dir().join(format!(
        "interesting-p1-backups-{}-{}",
        std::process::id(),
        crate::native::now_ms()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let settings_file = dir.join("settings.json");

    run_property("p1_corrupt_json_and_backups", 48, |_, rng| {
        let len = rng.range_usize(180);
        let mut raw = String::with_capacity(len + 16);
        let tokens = ["{", "}", "[", "]", "\"", ":", ",", "//", "/*", "*/", "\\", "\u{feff}", "true", "1e9999"];
        for _ in 0..len {
            if rng.next_u8() < 96 {
                raw.push_str(rng.choose(&tokens));
            } else {
                raw.push((b'a' + (rng.next_u8() % 26)) as char);
            }
        }
        let _ = parse_legacy_json(&raw);
        let corrupted = format!("{{ /* broken {}", raw);
        std::fs::write(&settings_file, corrupted.as_bytes()).unwrap();
        back_up_settings(&settings_file).map_err(|e| format!("back_up failed: {e}"))?;
        let backups: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().contains(".bad-"))
            .collect();
        if backups.len() > MAXIMUM_UNREADABLE_BACKUPS {
            return Err(format!(
                "backup count {} exceeded cap {}",
                backups.len(),
                MAXIMUM_UNREADABLE_BACKUPS
            ));
        }
        Ok(())
    });

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn p1_slider_actions_always_produce_schema_valid_integers_and_round_trip() {
    let pages = [
        Page::Scale,
        Page::AudioSize,
        Page::AudioDelay,
        Page::ClusterCount,
    ];
    let base = settings::defaults();
    run_property("p1_slider_integer_schema", 160, |_, rng| {
        let mut doc = base.clone();
        for _ in 0..8 {
            let page = rng.choose(&pages);
            let width = rng.range_i32(40, 480) as f32;
            let x = (rng.range_i32(-400, 900) as f32) + rng.next_f32();
            let v = slider::value_at(page, x, width);
            if !v.is_finite() {
                return Err(format!("non-finite slider::value_at={v} for {page:?}"));
            }
            let Action::Set(key, encoded) = slider::setting_action(page, v) else {
                return Err("slider::setting_action did not emit Action::Set".into());
            };
            if *page != Page::AudioDelay && !encoded.is_i64() {
                return Err(format!("slider {page:?} emitted non-integer JSON value {encoded}"));
            }
            if let Some( rest ) = key.strip_prefix('/') {
                let parts: Vec<_> = rest.split('/').collect();
                doc[parts[0]][parts[1]] = encoded;
            } else {
                doc[key] = encoded;
            }
        }
        normalize_settings(&doc)
            .map(|_| ())
            .map_err(|e| format!("slider mutation broke settings schema: {e}"))
    });
}

#[test]
fn p1_startup_task_xml_escapes_arbitrary_paths_and_round_trips_utf16_bom() {
    let specials = ["&", "<", ">", "\"", "'", " ", "中文", "测试&目录", "a<b", "c>d"];
    run_property("p1_startup_xml_well_formed", 100, |_, rng| {
        let seg1 = rng.choose(&specials);
        let seg2 = rng.choose(&specials);
        let exe_str = format!(r"D:\Apps\{seg1}\InterestingMouse-Rust.exe");
        let data_str = format!(r"C:\Users\User\{seg2}\Data");
        let xml = startup::document(Path::new(&exe_str), Path::new(&data_str), "S-1-5-21-999-1001");
        let bytes = startup::encoded(&xml);
        if bytes.len() < 4 || bytes[..2] != [0xff, 0xfe] || bytes.len() % 2 != 0 {
            return Err("UTF-16LE BOM or alignment invalid".into());
        }
        let words: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect();
        let decoded = String::from_utf16(&words).map_err(|e| e.to_string())?;
        if decoded != xml || !decoded.contains("<Priority>5</Priority>") {
            return Err("UTF-16 round-trip mismatch or missing <Priority>5</Priority>".into());
        }
        for tag in ["Command", "Arguments", "WorkingDirectory"] {
            let open = format!("<{tag}>");
            let close = format!("</{tag}>");
            let inner = decoded
                .split_once(&open)
                .and_then(|(_, rest)| rest.split_once(&close))
                .map(|(body, _)| body)
                .ok_or_else(|| format!("missing <{tag}> element"))?;
            if inner.contains('<') || inner.contains('>') || inner.contains('"') {
                return Err(format!("unescaped XML character inside <{tag}>: {inner}"));
            }
        }
        Ok(())
    });
}

// =============================================================================
// P2: Hook Pairing, Menu Mouse Routing, Burst Bitmask & Generation Isolation
// =============================================================================

#[test]
fn p2_reveal_input_hook_never_leaves_stuck_suppression_after_release() {
    let keys = [0u32, 0xa0, 0xa2, 0xa4, 0x20, 0x41];
    run_property("p2_reveal_input_pairing", 200, |_, rng| {
        let mut state = reveal::input::InputState::default();
        let mut held_key = 0u32;
        for _ in 0..64 {
            match rng.range_usize(8) {
                0 => {
                    let k = *rng.choose(&keys);
                    held_key = k;
                    let blocked = rng.next_bool();
                    let _ = state.trigger_down(true, k, || blocked);
                }
                1 => {
                    let _ = state.trigger_up();
                }
                2 => {
                    let _ = state.resize_button(rng.next_bool());
                }
                3 => {
                    let delta = rng.range_i32(-360, 360);
                    let d = state.wheel(delta, rng.next_bool());
                    if !state.active && (d.suppress || d.detents != 0) {
                        return Err("inactive reveal swallowed wheel input".into());
                    }
                }
                4 => {
                    let _ = state.left_down(rng.next_bool());
                }
                5 => {
                    let _ = state.left_up();
                }
                6 => {
                    let k = if rng.next_bool() { held_key } else { *rng.choose(&keys) };
                    let _ = state.key(k, rng.next_bool(), rng.next_bool());
                }
                _ => {
                    let _ = state.trigger_down(false, 0, || false);
                }
            }
        }
        // Physical release of all buttons and isolated key must leave zero stuck latches.
        let _ = state.left_up();
        let _ = state.resize_button(false);
        let _ = state.trigger_up();
        if state.isolated_key != 0 {
            let iso = state.isolated_key;
            let _ = state.key(iso, false, false);
        }
        if state.active || state.trigger_suppressed || state.left_suppressed || state.isolated_key != 0 {
            return Err(format!(
                "stuck suppression after full physical release: active={} trigger={} left={} iso={}",
                state.active, state.trigger_suppressed, state.left_suppressed, state.isolated_key
            ));
        }
        Ok(())
    });
}

#[test]
fn p2_menu_mouse_routing_pairs_every_press_with_its_owner_release() {
    let buttons = [
        (0x201u32, 0x202u32, 0u32, 0usize),
        (0x204, 0x205, 0, 1),
        (0x207, 0x208, 0, 2),
        (0x20b, 0x20c, 1 << 16, 3),
        (0x20b, 0x20c, 2 << 16, 4),
    ];
    run_property("p2_menu_mouse_routing_pairing", 200, |_, rng| {
        let mut routing = MenuMouseRouting::new();
        let mut owner: [Option<MouseRoute>; 5] = [None; 5];
        for _ in 0..80 {
            let menu_hit = rng.next_bool();
            let menu_cap = rng.next_bool();
            if rng.next_u8() < 64 {
                // Move or wheel
                let msg = if rng.next_bool() { 0x200 } else { 0x20a };
                let _ = routing.route(msg, 120 << 16, menu_hit, menu_cap);
                continue;
            }
            let &(down_msg, up_msg, data, slot) = rng.choose(&buttons);
            if let Some(expected_owner) = owner[slot] {
                let actual = routing.route(up_msg, data, menu_hit, menu_cap);
                if expected_owner == MouseRoute::Reveal && actual != MouseRoute::Reveal {
                    return Err(format!(
                        "button slot {slot} swallowed by Reveal had its release hijacked by Menu"
                    ));
                }
                if actual == MouseRoute::Reveal {
                    routing.revealed(up_msg, data, true);
                }
                owner[slot] = None;
            } else {
                let route = routing.route(down_msg, data, menu_hit, menu_cap);
                if route == MouseRoute::Reveal {
                    let swallowed = rng.next_bool();
                    routing.revealed(down_msg, data, swallowed);
                    if swallowed {
                        owner[slot] = Some(MouseRoute::Reveal);
                    }
                } else {
                    owner[slot] = Some(MouseRoute::Menu);
                }
            }
        }
        // Release all held buttons
        for &( _, up_msg, data, slot) in &buttons {
            let route = routing.route(up_msg, data, false, false);
            if route == MouseRoute::Reveal {
                routing.revealed(up_msg, data, true);
            }
            owner[slot] = None;
        }
        if routing.menu_has_press() {
            return Err("menu_has_press remained true after all buttons released".into());
        }
        if routing.route(0x20a, 120 << 16, false, false) != MouseRoute::Reveal {
            return Err("wheel outside menu leaked to Menu after all buttons released".into());
        }
        Ok(())
    });
}

#[test]
fn p2_burst_color_toggles_preserve_nonzero_invariant_under_arbitrary_clicks() {
    run_property("p2_burst_nonzero_mask", 160, |_, rng| {
        let mut data = settings::defaults();
        if rng.next_bool() {
            data["musicLooks"]["burstColors"] = json!(1 << rng.range_usize(8));
        }
        let mut clicks = Vec::with_capacity(64);
        for _ in 0..64 {
            clicks.push(1u8 << rng.range_usize(8));
        }
        let fails = |seq: &[u8]| {
            let mut d = data.clone();
            for &flag in seq {
                let _ = toggle_burst_color(&mut d, flag);
                if burst_color_mask(&d["musicLooks"]["burstColors"]) == 0 {
                    return true;
                }
            }
            false
        };
        if fails(&clicks) {
            let minimal = shrink_vec(clicks, fails);
            return Err(format!("burstColors reached 0 after minimal clicks: {minimal:?}"));
        }
        Ok(())
    });
}

#[test]
fn p2_favorite_generation_isolates_late_worker_replies_across_track_switches() {
    let songs = [None, Some("Song Alpha"), Some("Song Beta"), Some("Song Gamma")];
    run_property("p2_favorite_generation_isolation", 180, |_, rng| {
        let mut harness = TestFavoriteHarness::new();
        let mut current: Option<&str> = None;
        let mut stale_gens: Vec<(u64, &str, bool)> = Vec::new();
        let mut current_truth: Option<bool> = None;

        for _ in 0..60 {
            match rng.range_usize(3) {
                0 => {
                    let next = *rng.choose(&songs);
                    if next != current {
                        if let Some(prev_song) = current {
                            stale_gens.push((harness.generation(), prev_song, rng.next_bool()));
                        }
                        current = next;
                        current_truth = None;
                    }
                    let _ = harness.poll(current);
                }
                1 => {
                    // Inject a stale reply from an older generation with opposite liked flag
                    if !stale_gens.is_empty() {
                        let &(old_gen, _, old_liked) = rng.choose(&stale_gens);
                        if old_gen != harness.generation() {
                            harness.inject_reply(old_gen, Some(FavoriteState::Known(old_liked)));
                            let out = harness.poll(current);
                            if let Some((published_title, published_state)) = out {
                                if Some(published_title.as_str()) != current {
                                    return Err(format!(
                                        "published wrong track `{published_title}` during `{current:?}`"
                                    ));
                                }
                                if current_truth.is_none() {
                                    return Err(format!(
                                        "stale generation {old_gen} leaked state {published_state:?} into fresh generation {}",
                                        harness.generation()
                                    ));
                                }
                            }
                        }
                    }
                }
                _ => {
                    if current.is_some() {
                        let _ = harness.poll(current);
                        let gen = harness.generation();
                        let liked = rng.next_bool();
                        current_truth = Some(liked);
                        harness.inject_reply(gen, Some(FavoriteState::Known(liked)));
                        let out = harness.poll(current);
                        if out != Some((current.unwrap().to_owned(), FavoriteState::Known(liked))) {
                            return Err(format!("valid generation reply mismatched: got {out:?}"));
                        }
                    }
                }
            }
        }
        Ok(())
    });
}

#[test]
fn p2_hold_ledger_recovers_only_dead_owners_and_cleans_up() {
    let dir = std::env::temp_dir().join(format!(
        "interesting-p2-hold-ledger-{}-{}",
        std::process::id(),
        crate::native::now_ms()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let ledger = dir.join("rust-desktop-hold-ledger.json");
    let pid = std::process::id();
    let live_doc = json!({
        "owner": pid,
        "start": reveal::native::process_start(pid),
        "previous": 0,
        "entries": [{"window": 12345, "pid": pid, "class": "LiveWindow", "above": 0, "minimized": false, "topmost": false}]
    });
    std::fs::write(&ledger, serde_json::to_vec(&live_doc).unwrap()).unwrap();
    assert_eq!(reveal::RevealEngine::recover_compatibility(&dir), 0);
    assert!(ledger.exists(), "live owner's hold ledger must never be deleted by recovery");

    // Simulate dead owner (impossible start timestamp 1)
    let dead_doc = json!({
        "owner": pid,
        "start": 1u64,
        "previous": 0,
        "entries": [{"window": 0, "pid": 99999999u32, "class": "Gone", "above": 0, "minimized": false, "topmost": false}]
    });
    std::fs::write(&ledger, serde_json::to_vec(&dead_doc).unwrap()).unwrap();
    assert_eq!(reveal::RevealEngine::recover_compatibility(&dir), 0);
    assert!(!ledger.exists(), "dead owner's hold ledger must be cleaned up by recovery");
    let _ = std::fs::remove_dir_all(&dir);
}

// =============================================================================
// P3: 30..=2400 px/s Speed Sweep, Hard-Cut Invariance & 0..=24 Cluster Layout
// =============================================================================

#[test]
fn p3_trail_and_portal_speed_sweep_30_to_2400_px_per_sec_plus_release_has_zero_nan() {
    // Explicit threshold sweep: 30..=2400 px/s + adversarial portal JSON
    let speeds_px_per_s: [f64; 12] = [
        30.0, 48.0, 60.0, 95.0, 140.0, 240.0, 360.0, 600.0, 960.0, 1440.0, 1920.0, 2400.0,
    ];
    let dt_ms = 8u64; // 125 Hz sample cadence
    let dt_s = dt_ms as f64 / 1000.0;

    let adversarial_portal = portal::Settings::read(&json!({
        "SparkStartTurns": 2.0,
        "PortalCompleteTurns": 1.0, // inverted!
        "SparkReadyPercent": 0.0,   // zero span!
        "RingStartPercent": 100.0,
        "MinimumRenderedRadius": 300.0,
        "MaximumRenderedRadius": 40.0, // inverted!
        "MinimumGestureRadius": 500.0,
        "MaximumGestureRadius": 20.0,  // inverted!
        "FlyingSparkLifetimePercent": 0.0, // zero denominator!
        "TipSparkLifetimePercent": -50.0,
        "PortalFadeInSeconds": 0.0,
        "PortalFadeOutSeconds": 0.0,
        "GeometryResponseSeconds": 0.0,
        "FormedGeometryResponseSeconds": 0.0,
        "OpacityRiseSeconds": 0.0
    }));
    let default_portal = portal::Settings::read(&json!({}));
    let mut portal_canvas = Canvas::new(96, 96).unwrap();
    let mut trail_canvas = Canvas::new(160, 120).unwrap();
    let mut painter = Painter::default();

    for &speed in &speeds_px_per_s {
        for style in TrailStyle::ALL {
            let mut trail = Trail::default();
            let mut gesture = portal::Gesture::default();
            let mut x = 100.0f64;
            let mut y = 100.0f64;
            let mut time_ms = 0u64;
            let mut prev_motifs = 0usize;

            // Phase A: curved + straight drag at target speed (48 frames)
            for step in 0..48 {
                let angle = (step as f64) * 0.14;
                x += speed * dt_s * angle.cos();
                y += speed * dt_s * angle.sin();
                let pt = (x.round() as i32, y.round() as i32);

                for p_cfg in [&default_portal, &adversarial_portal] {
                    let snap = gesture.update(pt.0, pt.1, dt_s, p_cfg);
                    let fields = [
                        snap.center.x,
                        snap.center.y,
                        snap.radius,
                        snap.spark,
                        snap.circle,
                        snap.ring,
                        snap.opacity,
                        snap.arc_start,
                        snap.current_angle,
                        snap.time,
                        snap.formation,
                        snap.reveal,
                    ];
                    assert!(
                        fields.iter().all(|v| v.is_finite()),
                        "Portal NaN/Inf at speed={speed} step={step}: {snap:?}"
                    );
                }

                if let Some(frame) = trail.update(
                    style,
                    Sample::desktop(pt, 96, 1, Duration::from_millis(time_ms)),
                    true,
                ) {
                    assert!(!frame.bounds.is_empty(), "empty trail bounds at speed={speed}");
                    for stroke in &trail.strokes {
                        for pair in stroke.pieces.iter().zip(stroke.pieces.iter().skip(1)) {
                            assert_eq!(
                                pair.0.to, pair.1.from,
                                "broken spine continuity at speed={speed} ({style:?})"
                            );
                            assert!(
                                pair.0.to.0.is_finite() && pair.0.to.1.is_finite(),
                                "NaN in trail piece at speed={speed}"
                            );
                        }
                        if style != TrailStyle::Line && step < 40 {
                            let motifs = stroke
                                .pieces
                                .iter()
                                .filter(|p| matches!(p.kind, crate::pointer::trail::path::Kind::Motif(_)))
                                .count();
                            // Committed motifs before the history window expires must not pop & vanish
                            if time_ms < 700 {
                                assert!(
                                    motifs >= prev_motifs,
                                    "motif popped and vanished at speed={speed} step={step}: {prev_motifs} -> {motifs}"
                                );
                                prev_motifs = motifs;
                            }
                        }
                    }
                }
                time_ms += dt_ms;
            }

            // Render active frame & verify premultiplied BGRA closure + zero-length piece safety
            let origin = (x.round() as i32 - 80, y.round() as i32 - 60);
            painter
                .draw(&mut trail_canvas, origin, &trail, style)
                .unwrap();
            assert_premultiplied_bgra(&trail_canvas.pixels, "trail_sweep").unwrap();

            // Phase B: release / pause convergence (0..=420 ms)
            let stop_pt = (x.round() as i32, y.round() as i32);
            for pause_ms in [16u64, 56, 120, 240, 380, 420] {
                let res = trail.update(
                    style,
                    Sample::desktop(stop_pt, 96, 1, Duration::from_millis(time_ms + pause_ms)),
                    true,
                );
                if pause_ms >= 380 {
                    assert!(
                        res.is_none(),
                        "trail failed to converge after pause+retract at speed={speed} ({style:?})"
                    );
                }
            }
        }
    }

    // Also render adversarial portal snapshot directly to verify zero NaN/overflow in paint
    portal_canvas.clear(0);
    let synthetic = portal::Snapshot {
        center: portal::Point { x: 48.0, y: 48.0 },
        radius: 36.0,
        spark: 1.0,
        circle: 1.0,
        ring: 1.0,
        opacity: 1.0,
        direction: 1,
        arc_start: 0.5,
        current_angle: 2.1,
        time: 3.7,
        formation: 2.0,
        reveal: 1.5,
    };
    portal::paint::draw(&mut portal_canvas, 48.0, synthetic, &adversarial_portal);
    portal_canvas.flush();
    assert_premultiplied_bgra(&portal_canvas.pixels, "adversarial_portal_paint").unwrap();
}

#[test]
fn p3_cover_cluster_0_to_24_cards_never_overlap_across_seeds_and_replacements() {
    let check_slots = |slots: &[layout::Slot], expected_len: usize, ctx: &str| -> Result<(), String> {
        if slots.len() != expected_len {
            return Err(format!("{ctx}: expected {expected_len} slots, got {}", slots.len()));
        }
        if slots[0] != (layout::Slot { index: -1, x: 0, y: 0, side: 192 }) {
            return Err(format!("{ctx}: main cover slot altered: {:?}", slots[0]));
        }
        for (i, a) in slots.iter().enumerate() {
            if a.side <= 0 {
                return Err(format!("{ctx}: non-positive card side {:?}", a));
            }
            for b in &slots[..i] {
                let separated = a.x + a.side <= b.x
                    || b.x + b.side <= a.x
                    || a.y + a.side <= b.y
                    || b.y + b.side <= a.y;
                if !separated {
                    return Err(format!("{ctx}: AABB overlap between {a:?} and {b:?}"));
                }
            }
        }
        Ok(())
    };

    // Deterministic full sweep of all 0..=24 card counts first
    for count in 0..=settings::MAX_CLUSTER_COVERS {
        let seed = 10_007 + (count as u32) * 7919;
        let opening = layout::create_with_count(seed, count);
        check_slots(&opening, count + 1, "full_count_sweep").unwrap();
    }

    run_property("p3_cluster_layout_non_overlap", 12, |_, rng| {
        let seed = (rng.next_u32() % 999_999) + 1;
        let count = rng.range_usize(settings::MAX_CLUSTER_COVERS + 1);
        let opening = layout::create_with_count(seed, count);
        check_slots(&opening, count + 1, "create_with_count")?;

        if count >= 2 {
            let mut current = opening.clone();
            for step in 1..=2u32 {
                let clicked_rank = rng.range_usize(count);
                let mut olds = Vec::with_capacity(count);
                for rank in 0..count {
                    if rank == 0 {
                        olds.push(None);
                    } else {
                        let prev_idx = if rank <= clicked_rank { rank - 1 } else { rank };
                        olds.push(current.iter().find(|s| s.index == prev_idx as i32).copied());
                    }
                }
                let freed: Vec<_> = current
                    .iter()
                    .filter(|s| s.index == clicked_rank as i32)
                    .copied()
                    .collect();
                current = layout::replace(&olds, &opening, seed, step, None, &freed);
                check_slots(&current, count + 1, "layout::replace")?;
            }
        }
        Ok(())
    });
}

// =============================================================================
// P4: Multi-Monitor Negative Coordinates & Mixed DPI (100%..=300%) Topology
// =============================================================================

#[test]
fn p4_multi_monitor_negative_origin_and_mixed_dpi_clipping_and_top_row_reachability() {
    let dpis = [96u32, 120, 144, 168, 192, 240, 288];
    run_property("p4_multi_monitor_negative_topology", 250, |_, rng| {
        let n_monitors = 1 + rng.range_usize(4);
        let mut monitors = Vec::with_capacity(n_monitors);
        let mut cursor_x = rng.range_i32(-5120, 0);
        for _ in 0..n_monitors {
            let dpi = *rng.choose(&dpis);
            let w = (rng.range_i32(800, 2560) as i64 * dpi as i64 / 96) as i32;
            let h = (rng.range_i32(600, 1600) as i64 * dpi as i64 / 96) as i32;
            let top = rng.range_i32(-2160, 2160);
            let mon = Rect {
                left: cursor_x,
                top,
                right: cursor_x + w,
                bottom: top + h,
            };
            // Top-row y == top must be reachable (row 0), bottom y == bottom must be exclusive
            if !mon.contains(Point { x: mon.left, y: mon.top }) {
                return Err(format!("top-left pixel (row 0) unreachable in {mon:?}"));
            }
            if mon.contains(Point { x: mon.left, y: mon.bottom })
                || mon.contains(Point { x: mon.right, y: mon.top })
            {
                return Err(format!("bottom/right exclusive boundary violated in {mon:?}"));
            }
            monitors.push(mon);
            cursor_x += w;
        }

        let virtual_desktop = monitors
            .iter()
            .copied()
            .fold(Rect::default(), |acc, m| acc.union(m));

        // 2-pixel tolerance boundary checks on negative-origin virtual desktop
        for delta in [0, 1, 2] {
            let tol = Rect {
                left: virtual_desktop.left + delta,
                top: virtual_desktop.top + delta,
                right: virtual_desktop.right - delta,
                bottom: virtual_desktop.bottom - delta,
            };
            if clipped_bounds(tol, virtual_desktop) {
                return Err(format!("<=2px rounding tolerance {delta} falsely triggered pointer lock"));
            }
        }
        let locked = Rect {
            left: virtual_desktop.left + 3,
            ..virtual_desktop
        };
        if !clipped_bounds(locked, virtual_desktop) {
            return Err(">=3px inward clip failed to trigger pointer lock".into());
        }

        // Fullscreen check on each monitor: pointer inside vs pointer on sibling monitor
        for (idx, &mon) in monitors.iter().enumerate() {
            let inside = (mon.left + mon.width() / 2, mon.top + mon.height() / 2);
            let slightly_inset = Rect {
                left: mon.left + 2,
                top: mon.top + 2,
                right: mon.right - 2,
                bottom: mon.bottom - 2,
            };
            if !covers_screen(slightly_inset, mon, inside) {
                return Err(format!("2px borderless window not recognized as fullscreen on {mon:?}"));
            }
            let taskbar_inset = Rect {
                bottom: mon.bottom - 3,
                ..mon
            };
            if covers_screen(taskbar_inset, mon, inside) {
                return Err("window 3px short of bottom falsely recognized as fullscreen".into());
            }
            if let Some(other) = monitors.get((idx + 1) % monitors.len()).filter(|_| monitors.len() > 1) {
                let other_pt = (other.left + 10, other.top + 10);
                if covers_screen(mon, mon, other_pt) {
                    return Err("fullscreen on monitor A falsely blocked pointer on monitor B".into());
                }
            }
        }

        // Viewport clipping across random negative-coordinate Reveal frame
        let frame_rect = Rect::from_center(
            Point {
                x: rng.range_i32(virtual_desktop.left - 300, virtual_desktop.right + 300),
                y: rng.range_i32(virtual_desktop.top - 300, virtual_desktop.bottom + 300),
            },
            rng.range_i32(32, 400),
            rng.range_i32(32, 400),
        );
        for &mon in &monitors {
            let vp = mon.intersect(frame_rect);
            if vp != frame_rect.intersect(mon) {
                return Err("Rect::intersect is not commutative".into());
            }
            if !vp.is_empty() && (!mon.contains_rect(vp) || !frame_rect.contains_rect(vp)) {
                return Err(format!("clipped viewport {vp:?} escaped monitor {mon:?} or frame {frame_rect:?}"));
            }
        }
        Ok(())
    });
}

// =============================================================================
// P5: Premultiplied BGRA Closure, Cache Equivalence & Stereo Anti-Phase Audio
// =============================================================================

#[test]
fn p5_premultiplied_bgra_closure_across_all_blenders() {
    run_property("p5_premultiplied_bgra_closure", 160, |_, rng| {
        // 1. Frontend premultiplied BGRA blend (including adversarial non-premultiplied RGBA inputs!)
        for _ in 0..32 {
            let a_dst = rng.next_u8();
            let dst = [
                rng.next_u8().min(a_dst),
                rng.next_u8().min(a_dst),
                rng.next_u8().min(a_dst),
                a_dst,
            ];
            let src = [rng.next_u8(), rng.next_u8(), rng.next_u8(), rng.next_u8()];
            let out = crate::frontend::test_bgra_blend(dst, src);
            assert_premultiplied_bgra(&out, "frontend::Bgra::blend")?;
        }

        // 2. CoverRaster::blend + round_corners_pixels + composite_raw_pixels (both <96 and >=96 parallel)
        let side = if rng.next_u8() < 32 { 100u32 } else { 24u32 };
        let len = (side * side * 4) as usize;
        let mut src = vec![0u8; len];
        let mut dst = vec![0u8; len];
        for px in src.chunks_exact_mut(4) {
            let a = rng.next_u8();
            px[0] = rng.next_u8().min(a);
            px[1] = rng.next_u8().min(a);
            px[2] = rng.next_u8().min(a);
            px[3] = a;
        }
        for px in dst.chunks_exact_mut(4) {
            let a = rng.next_u8();
            px[0] = rng.next_u8().min(a);
            px[1] = rng.next_u8().min(a);
            px[2] = rng.next_u8().min(a);
            px[3] = a;
        }
        round_corners_pixels(&mut src, side, side, rng.next_f32() * 18.0);
        assert_premultiplied_bgra(&src, "round_corners_pixels")?;

        let mut blended = dst.clone();
        test_blend(&mut blended, &src, rng.next_f32() * 8.0, rng.next_f32());
        assert_premultiplied_bgra(&blended, "cover_raster::blend")?;

        let rect = (
            rng.next_f32() * 6.0 - 2.0,
            rng.next_f32() * 6.0 - 2.0,
            (side as f32) * (0.6 + rng.next_f32() * 0.6),
            (side as f32) * (0.6 + rng.next_f32() * 0.6),
        );
        composite_raw_pixels(&mut dst, side, side, &src, side, side, rect, rng.next_f32());
        assert_premultiplied_bgra(&dst, "cover_raster::composite_raw_pixels")?;
        Ok(())
    });

    // 3. All 4 Audio Response Effects (Rings, Burst, Disc, Chladni) premultiplied BGRA check
    let mut snap = AudioSnapshot {
        audible: true,
        peak: 0.95,
        rms: 0.65,
        beat: 1.0,
        onset: 1.0,
        levels: [0.9; audio::BAND_COUNT],
        hits: [0.9; 18],
        ..Default::default()
    };
    snap.pulse_revision = 1;
    audio::effects::advance_effects(&snap, 1.25);
    for effect in 1..=4 {
        let canvas = audio::effects::render_effect_presence(
            &snap,
            effect,
            &json!({"burstColors": 255, "chladniSides": 6}),
            1.0,
            1.0,
            1.25,
        )
        .unwrap();
        assert_premultiplied_bgra(&canvas.pixels, &format!("audio_effect_{effect}")).unwrap();
    }
}

#[test]
fn p5_widget_cache_equivalence_matches_fresh_render() {
    let dir = std::env::temp_dir().join(format!(
        "interesting-p5-widget-cache-{}-{}",
        std::process::id(),
        crate::native::now_ms()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let cfg = json!({
        "desktopMusicWidget": {"enabled": true, "x": 120, "y": 140, "size": 220, "displayMode": 0, "lyricsEnabled": true, "spectrumEnabled": false},
        "desktopNote": {"enabled": true, "text": "属性测试便签", "x": 400, "y": 140, "size": 220, "displayMode": 0}
    });
    let mut cached = Widgets::new(&dir, &cfg);
    let art = Arc::new(Artwork {
        width: 8,
        height: 8,
        rgba: [180, 90, 220, 255].repeat(64),
    });

    run_property("p5_widget_cached_vs_fresh", 12, |_, rng| {
        let playing = rng.next_bool();
        let title = format!("Track {}", rng.range_usize(4));
        let pos_ms = rng.range_i32(0, 9000) as f64;
        let media = crate::media::MediaSnapshot {
            state: MusicState {
                title: title.clone(),
                artist: "Tester".into(),
                source: "TestPlayer".into(),
                playing,
                can_toggle: true,
                can_previous: true,
                can_next: true,
                is_music: true,
                nothing: false,
                ..Default::default()
            },
            artwork: Some(art.clone()),
            artwork_revision: 1,
            artwork_trusted: true,
            lyrics: LyricsState {
                track_key: title,
                lines: Arc::new(vec![
                    TimedLyric { seconds: 0.0, text: "第一行歌词".into() },
                    TimedLyric { seconds: 5.0, text: "第二行歌词".into() },
                ]),
                position_seconds: pos_ms / 1000.0,
                playing,
            },
            ..Default::default()
        };

        let nx = rng.range_i32(50, 500);
        let ny = rng.range_i32(50, 500);
        let (_, val) = cached.set_placement(WidgetKind::MusicPlayer, nx, ny, 220);
        let mut step_cfg = cfg.clone();
        step_cfg["desktopMusicWidget"] = val;
        cached.update_settings(&step_cfg);

        // Settle transitions across 40 frames (2.0s > wave decay & hover fade)
        let mut last_frames = Vec::new();
        for _ in 0..40 {
            last_frames = cached.tick(&media, &AudioSnapshot::default(), 0.05);
        }
        let before_drag = last_frames
            .iter()
            .find(|f| f.kind == WidgetKind::MusicPlayer)
            .unwrap()
            .pixels
            .clone();

        // Sub-frame pointer drag (250 Hz mouse move) or paused drag must reuse Arc buffer without redraw
        let drag_dt = if playing { 0.002 } else { 0.05 };
        let (_, moved_val) = cached.set_placement(WidgetKind::MusicPlayer, nx + 17, ny + 11, 220);
        step_cfg["desktopMusicWidget"] = moved_val;
        let after_drag = cached.tick(&media, &AudioSnapshot::default(), drag_dt);
        let player_after = after_drag
            .iter()
            .find(|f| f.kind == WidgetKind::MusicPlayer)
            .unwrap();
        if !Arc::ptr_eq(&before_drag, &player_after.pixels) {
            return Err(format!(
                "pure coordinate drag (playing={playing}, dt={drag_dt}) reallocated/redrew MusicPlayer pixels"
            ));
        }
        assert_premultiplied_bgra(&player_after.pixels, "cached_music_player")?;

        // When paused and settled, cached mutated instance must match a fresh instance byte-for-byte
        if !playing {
            let mut fresh = Widgets::new(&dir, &step_cfg);
            let mut fresh_frames = Vec::new();
            for _ in 0..40 {
                fresh_frames = fresh.tick(&media, &AudioSnapshot::default(), 0.05);
            }
            let fresh_player = fresh_frames
                .iter()
                .find(|f| f.kind == WidgetKind::MusicPlayer)
                .unwrap();
            if player_after.pixels.as_slice() != fresh_player.pixels.as_slice() {
                return Err("cached settled MusicPlayer pixels diverged from fresh full render".into());
            }
        }
        Ok(())
    });

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn p5_stereo_spectrum_handles_antiphase_nan_and_silence_within_unit_interval() {
    // 1. Deterministic anti-phase stereo proof: R = -L must NOT cancel out!
    let mut antiphase = Spectrum::default();
    let mut samples = Vec::with_capacity(audio::FFT_SIZE * 2);
    for i in 0..audio::FFT_SIZE {
        let s = (std::f64::consts::TAU * 440.0 * i as f64 / audio::SAMPLE_RATE as f64).sin() as f32 * 0.8;
        samples.push(s);
        samples.push(-s);
    }
    antiphase.feed(&samples, false, 1.0);
    antiphase.advance(0.15, 1.0);
    let max_band = antiphase.levels.iter().copied().fold(0.0f32, f32::max);
    assert!(
        max_band > 0.15 && antiphase.rms > 0.5,
        "anti-phase stereo R = -L cancelled out: max_band={max_band}, rms={}",
        antiphase.rms
    );

    // 2. Randomized fuzzing with NaN / Inf / extreme amplitudes / silence
    run_property("p5_stereo_spectrum_bounds", 100, |_, rng| {
        let mut spec = Spectrum::default();
        let mut now = 0.0;
        for _ in 0..6 {
            let frames = 256 + rng.range_usize(1024);
            let mut buf = Vec::with_capacity(frames * 2);
            for _ in 0..frames * 2 {
                let v = match rng.range_usize(16) {
                    0 => f32::NAN,
                    1 => f32::INFINITY,
                    2 => f32::NEG_INFINITY,
                    3 => (rng.next_f32() - 0.5) * 1000.0,
                    _ => (rng.next_f32() - 0.5) * 2.0,
                };
                buf.push(v);
            }
            now += 0.016;
            spec.feed(&buf, rng.next_u8() < 32, now);
            spec.advance(0.016, now);
            for (b, &lvl) in spec.levels.iter().enumerate() {
                if !lvl.is_finite() || !(0.0..=1.0).contains(&lvl) {
                    return Err(format!("band {b} out of [0, 1] or NaN: {lvl}"));
                }
            }
            for &hit in &spec.hits {
                if !hit.is_finite() || hit < 0.0 {
                    return Err(format!("invalid hit energy: {hit}"));
                }
            }
            for (label, m) in [
                ("peak", spec.peak),
                ("rms", spec.rms),
                ("onset", spec.onset),
                ("beat", spec.beat),
                ("period", spec.period),
            ] {
                if !m.is_finite() || m < 0.0 {
                    return Err(format!("spectrum metric `{label}` invalid: {m}"));
                }
            }
        }
        Ok(())
    });
}

#[test]
fn p5_idle_convergence_with_latched_pulse_and_media_timeline_revisions() {
    let dir = std::env::temp_dir().join(format!(
        "interesting-p5-idle-latched-{}-{}",
        std::process::id(),
        crate::native::now_ms()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let cfg = json!({
        "cursorTheme": 4,
        "musicEffect": 4,
        "standaloneMusic": {"enabled": true, "x": 300, "y": 300},
        "desktopCoverCluster": {"enabled": true, "x": 700, "y": 300, "bigSize": 220, "floatingCount": 8, "lyricsEnabled": true, "spectrumEnabled": true}
    });
    let mut widgets = Widgets::new(&dir, &cfg);
    let art = Arc::new(Artwork {
        width: 8,
        height: 8,
        rgba: [100, 140, 200, 255].repeat(64),
    });
    let mut media = crate::media::MediaSnapshot {
        revision: 1,
        state: MusicState {
            title: "Quiet Song".into(),
            artist: "Singer".into(),
            source: "TestPlayer".into(),
            playing: false,
            is_music: true,
            nothing: false,
            ..Default::default()
        },
        artwork: Some(art),
        artwork_revision: 1,
        artwork_trusted: true,
        artwork_age: 2.0,
        lyrics: LyricsState {
            track_key: "Quiet Song".into(),
            lines: Arc::new(vec![
                TimedLyric { seconds: 0.0, text: "静止行一".into() },
                TimedLyric { seconds: 30.0, text: "静止行二".into() },
            ]),
            position_seconds: 5.0,
            playing: false,
        },
        ..Default::default()
    };
    // Simulate a previous beat whose non-zero values stay latched in AudioSnapshot after silence
    let mut audio = AudioSnapshot {
        audible: true,
        levels: [0.5; audio::BAND_COUNT],
        hits: [0.6; 18],
        beat: 0.85,
        onset: 0.72,
        pulse_revision: 9,
        ..Default::default()
    };
    for _ in 0..10 {
        let _ = widgets.tick(&media, &audio, 0.05);
    }
    // Now sound stops, but hits/beat/onset stay latched at pulse_revision = 9 (real audio.rs behavior!)
    audio.audible = false;
    audio.levels = [0.0; audio::BAND_COUNT];
    for _ in 0..180 {
        let _ = widgets.tick(&media, &audio, 0.05);
    }
    assert_eq!(
        widgets.active_period(&media, &audio),
        None,
        "Standalone + CoverCluster must converge to active_period == None despite latched pulse values"
    );

    // Capture settled Arc buffers, then simulate 550ms SMTC timeline polls bumping media.revision
    let settled = widgets.tick(&media, &audio, 0.1);
    let cluster_before = settled
        .iter()
        .find(|f| f.kind == WidgetKind::CoverCluster)
        .unwrap()
        .pixels
        .clone();
    let standalone_before = settled
        .iter()
        .find(|f| f.kind == WidgetKind::Standalone)
        .unwrap()
        .pixels
        .clone();

    for step in 1..=10 {
        media.revision += 1;
        media.artwork_age += 0.55;
        media.lyrics.position_seconds = 5.0 + step as f64 * 0.55; // still between 0s and 30s!
        assert_eq!(widgets.active_period(&media, &audio), None);
        let next = widgets.tick(&media, &audio, 0.55);
        let cluster_after = next
            .iter()
            .find(|f| f.kind == WidgetKind::CoverCluster)
            .unwrap();
        let standalone_after = next
            .iter()
            .find(|f| f.kind == WidgetKind::Standalone)
            .unwrap();
        assert!(
            Arc::ptr_eq(&cluster_before, &cluster_after.pixels),
            "550ms timeline revision bump without visual change must not redraw CoverCluster"
        );
        assert!(
            Arc::ptr_eq(&standalone_before, &standalone_after.pixels),
            "latched silent AudioSnapshot must not redraw Standalone"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
