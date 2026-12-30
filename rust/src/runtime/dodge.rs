use crate::{
    media::{widgets::CoverTile, WidgetFrame, WidgetKind},
    platform::{FrameDamage, LayeredWindow, Rect},
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

pub const SETTING_KEY: &str = "desktopWidgetMouseDodge";

const ENTER_PAD: i32 = 14;
const STAY_PAD: i32 = 36;
const REPEL_PAD: i32 = 32;
type Pos = (i32, i32);

fn near(r: Rect, (x, y): Pos, pad: i32) -> bool {
    x >= r.left - pad && y >= r.top - pad && x < r.right + pad && y < r.bottom + pad
}

fn square((left, top): Pos, side: i32) -> Rect {
    Rect {
        left,
        top,
        right: left + side,
        bottom: top + side,
    }
}

fn center(r: Rect) -> Pos {
    (r.left + r.width() / 2, r.top + r.height() / 2)
}

// The hook only checks the last published geometry. It never runs the layout solver.
#[derive(Default)]
struct Watch {
    homes: Vec<Rect>,
    targets: Vec<Rect>,
    armed: bool,
    open: bool,
}

impl Watch {
    fn needs_update(&self, p: Pos) -> bool {
        if self.homes.is_empty() {
            return false;
        }
        if self.open {
            !self.homes.iter().any(|&r| near(r, p, STAY_PAD))
                || self.targets.iter().any(|&r| near(r, p, REPEL_PAD))
        } else {
            self.armed == self.homes.iter().any(|&r| near(r, p, ENTER_PAD))
        }
    }
}

static WATCH_ACTIVE: AtomicBool = AtomicBool::new(false);
static WATCH: Mutex<Option<[Watch; 2]>> = Mutex::new(None);

pub(crate) fn should_wake_ui_on_move(point: Pos) -> bool {
    if !WATCH_ACTIVE.load(Ordering::Acquire) {
        return false;
    }
    WATCH.try_lock().map_or(true, |guard| {
        guard
            .as_ref()
            .is_some_and(|groups| groups.iter().any(|w| w.needs_update(point)))
    })
}

#[derive(Default)]
struct Card {
    key: String,
    home: Rect,
    target: Pos,
    offset: [f32; 2],
    velocity: [f32; 2],
}

impl Card {
    fn position(&self) -> Pos {
        (
            self.home.left + self.offset[0].round() as i32,
            self.home.top + self.offset[1].round() as i32,
        )
    }

    fn advance(&mut self, animate: bool, dt: f64, open: bool) -> bool {
        let goal = [
            (self.target.0 - self.home.left) as f32,
            (self.target.1 - self.home.top) as f32,
        ];
        let mut moving = false;
        // An idle wake can report an entire 50 ms tick. Don't spend that
        // time on a move that only began when this pointer sample arrived.
        let dt = dt.clamp(0.0001, 0.020) as f32;
        let w = if open { 39.0 } else { 26.0 };
        let decay = (-w * dt).exp();
        // Bound the spring's pull as a vector, including on a change of axis.
        let distance = (goal[0] - self.offset[0]).hypot(goal[1] - self.offset[1]);
        let pull = (2.0 * 1400.0 / w / distance.max(1.0)).min(1.0);
        for (i, target) in goal.into_iter().enumerate() {
            let err = (self.offset[i] - target) * pull;
            let c = self.velocity[i] + w * err;
            self.offset[i] += (err + c * dt) * decay - err;
            self.velocity[i] = (self.velocity[i] - w * c * dt) * decay;
            if !animate || ((self.offset[i] - target).abs() < 0.35 && self.velocity[i].abs() < 3.0)
            {
                self.offset[i] = target;
                self.velocity[i] = 0.0;
            } else {
                moving = true;
            }
        }
        moving
    }
}

#[derive(Default)]
struct Group {
    cards: Vec<Card>,
    armed: bool,
    open: bool,
    moving: bool,
    last_cursor: Option<Pos>,
}

impl Group {
    // Match by song, not by draw order: switching tracks changes the z-order.
    fn sync<'a>(&mut self, homes: impl Iterator<Item = (&'a str, Rect)>) -> bool {
        let mut n = 0;
        let mut changed = false;
        for (key, home) in homes {
            if self.cards.get(n).is_none_or(|c| c.key != key) {
                if let Some(i) = self.cards[n..].iter().position(|c| c.key == key) {
                    self.cards.swap(n, n + i);
                } else {
                    self.cards.insert(
                        n,
                        Card {
                            key: key.to_owned(),
                            home,
                            target: (home.left, home.top),
                            ..Default::default()
                        },
                    );
                }
                changed = true;
            }
            let card = &mut self.cards[n];
            changed |= card.home != home;
            card.home = home;
            n += 1;
        }
        changed |= n != self.cards.len();
        self.cards.truncate(n);
        changed
    }

    fn step(
        &mut self,
        cursor: Pos,
        geometry_changed: bool,
        animate: bool,
        dt: f64,
        obstacles: &[Rect],
        work_area_at: &impl Fn(Pos) -> Rect,
    ) {
        let was_open = self.open;
        let pad = if self.open { STAY_PAD } else { ENTER_PAD };
        let over = self.cards.iter().any(|c| near(c.home, cursor, pad));
        // After pinning, resizing or releasing the interaction key, let the
        // current gesture finish before enabling pass-through.
        self.armed |= !over;
        self.open = self.armed && over;
        let hit = self.last_cursor != Some(cursor)
            && self
                .cards
                .iter()
                .any(|c| near(square(c.target, c.home.width()), cursor, REPEL_PAD));
        if self.open && (!was_open || geometry_changed || hit) {
            let mut order: Vec<_> = (0..self.cards.len()).collect();
            order.sort_by_key(|&i| std::cmp::Reverse(self.cards[i].home.width()));
            let mut occupied = obstacles.to_vec();
            let field = self.cards[order[0]].home.width().clamp(160, 560);
            for i in order {
                let c = &mut self.cards[i];
                let work = work_area_at(center(c.home));
                c.target = scatter_target(
                    c.home,
                    cursor,
                    work,
                    &occupied,
                    field,
                    was_open.then_some(c.target),
                );
                occupied.push(square(c.target, c.home.width()));
            }
        }
        self.last_cursor = Some(cursor);
        self.moving = false;
        for card in &mut self.cards {
            if !self.open {
                card.target = (card.home.left, card.home.top);
            }
            self.moving |= card.advance(animate, dt, self.open);
        }
    }

    fn publish(&self, watch: &mut Watch) {
        watch.armed = self.armed;
        watch.open = self.open;
        watch.homes.clear();
        watch.targets.clear();
        for c in &self.cards {
            watch.homes.push(c.home);
            if self.open {
                watch.targets.push(square(c.target, c.home.width()));
            }
        }
    }
}

// Push out along the ray from the pointer. The nearest edge of a large cover
// only has to clear the click, not its entire former footprint. Project onto
// free edges when a screen boundary or an already placed card blocks that ray.
fn scatter_target(
    home: Rect,
    cursor: Pos,
    work: Rect,
    occupied: &[Rect],
    field: i32,
    previous: Option<Pos>,
) -> Pos {
    let size = home.width();
    let (cx, cy) = center(home);
    let dx = (cx - cursor.0) as f32;
    let dy = (cy - cursor.1) as f32;
    let distance = dx.hypot(dy).max(1.0);
    let field = field as f32;
    let reach = (field * 0.19).clamp(42.0, 90.0);
    let impulse = reach / (1.0 + (distance / (field * 1.2)).powi(2));
    let ideal = (
        home.left + (impulse * dx / distance).round() as i32,
        home.top + (impulse * dy / distance).round() as i32,
    );
    let gap = (field * 0.16).round().clamp(52.0, 86.0) as i32;
    // Keep some breathing room where it already exists. Never shove a
    // cover away from its saved edge just to manufacture this margin.
    let inset = gap / 2;
    let min_x = (work.left + inset).min(home.left).max(work.left);
    let min_y = (work.top + inset).min(home.top).max(work.top);
    let max_x = (work.right - inset).max(home.right).min(work.right) - size;
    let max_y = (work.bottom - inset).max(home.bottom).min(work.bottom) - size;
    let max_x = max_x.max(min_x);
    let max_y = max_y.max(min_y);
    let clamp = |(x, y): Pos| (x.clamp(min_x, max_x), y.clamp(min_y, max_y));
    let seam = (field * 0.025).round() as i32;
    let conflict = |r: Rect| {
        occupied.iter().any(|o| {
            r.left < o.right + seam
                && r.top < o.bottom + seam
                && r.right > o.left - seam
                && r.bottom > o.top - seam
        })
    };
    // Don't send an already clear neighbour back across the pointer when
    // another card needs a little more room.
    if let Some(p) = previous {
        let r = square(p, size);
        if work.contains_rect(r) && !near(r, cursor, REPEL_PAD) && !conflict(r) {
            return p;
        }
    }
    let preferred = square(clamp(ideal), size);
    if !near(preferred, cursor, gap) && !conflict(preferred) {
        return (preferred.left, preferred.top);
    }
    // near() includes the left and top pixels but excludes right and bottom.
    // Put the first pixel on the far side *past* the padded pointer, too.
    let mut xs = vec![
        ideal.0,
        cursor.0 - size - gap,
        cursor.0 + gap + 1,
        min_x,
        max_x,
    ];
    let mut ys = vec![
        ideal.1,
        cursor.1 - size - gap,
        cursor.1 + gap + 1,
        min_y,
        max_y,
    ];
    for r in occupied {
        xs.extend([r.left - size - seam, r.right + seam]);
        ys.extend([r.top - size - seam, r.bottom + seam]);
    }
    let mut best = clamp(ideal);
    let mut cost = f64::INFINITY;
    let squared = |x: i32| f64::from(x).powi(2);
    for &x in &xs {
        for &y in &ys {
            let p = clamp((x, y));
            let mut score = squared(p.0 - ideal.0) + squared(p.1 - ideal.1);
            if let Some(prev) = previous {
                score += squared(p.0 - prev.0) + squared(p.1 - prev.1);
            }
            if score >= cost {
                continue;
            }
            let r = square(p, size);
            if near(r, cursor, gap) {
                score += if near(r, cursor, REPEL_PAD) {
                    1e12
                } else {
                    1e9
                };
            }
            if score >= cost {
                continue;
            }
            for other in occupied {
                let w = (r.right.min(other.right) - r.left.max(other.left) + seam).max(0);
                let h = (r.bottom.min(other.bottom) - r.top.max(other.top) + seam).max(0);
                score += f64::from(w) * f64::from(h) * 96.0;
            }
            if score < cost {
                best = p;
                cost = score;
            }
        }
    }
    best
}

#[derive(Default)]
pub(super) struct DodgeController {
    player: Group,
    cluster: Group,
}

impl DodgeController {
    pub fn clear(&mut self) {
        *self = Self::default();
        WATCH_ACTIVE.store(false, Ordering::Release);
        *WATCH.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    pub fn is_animating(&self) -> bool {
        self.player.moving || self.cluster.moving
    }

    pub fn through(&self, kind: WidgetKind) -> bool {
        match kind {
            WidgetKind::MusicPlayer => self.player.armed,
            WidgetKind::CoverCluster => self.cluster.armed,
            _ => false,
        }
    }

    pub fn step(
        &mut self,
        frames: &mut [WidgetFrame],
        tiles: &[CoverTile],
        cursor: Pos,
        allowed: bool,
        animate: bool,
        dt: f64,
        work_area_at: impl Fn(Pos) -> Rect,
    ) {
        let pinned = |kind| {
            frames
                .iter()
                .find(|f| f.kind == kind && f.topmost && allowed)
        };
        let player = pinned(WidgetKind::MusicPlayer);
        let cluster = pinned(WidgetKind::CoverCluster).filter(|_| !tiles.is_empty());
        if player.is_none() && cluster.is_none() {
            if !self.player.cards.is_empty() || !self.cluster.cards.is_empty() {
                self.clear();
            }
            return;
        }
        let mut obstacles = Vec::new();
        if let Some(f) = pinned(WidgetKind::Note) {
            obstacles.push(Rect {
                left: f.x,
                top: f.y,
                right: f.x + f.width as i32,
                bottom: f.y + f.height as i32,
            });
        }
        if let Some(f) = player {
            let changed = self
                .player
                .sync(std::iter::once(("", square((f.x, f.y), f.width as i32))));
            if let Some(cf) = cluster {
                obstacles.extend(
                    tiles
                        .iter()
                        .map(|t| square((cf.x + t.x, cf.y + t.y), t.side as i32)),
                );
            }
            self.player
                .step(cursor, changed, animate, dt, &obstacles, &work_area_at);
            if cluster.is_some() {
                obstacles.truncate(obstacles.len() - tiles.len());
            }
            let c = &self.player.cards[0];
            obstacles.push(square(c.target, c.home.width()));
        } else {
            self.player = Group::default();
        }
        if let Some(f) = cluster {
            let changed = self.cluster.sync(tiles.iter().map(|t| {
                (
                    t.key.as_str(),
                    square((f.x + t.x, f.y + t.y), t.side as i32),
                )
            }));
            self.cluster
                .step(cursor, changed, animate, dt, &obstacles, &work_area_at);
        } else {
            self.cluster = Group::default();
        }
        if let Some(c) = self.player.cards.first() {
            if let Some(f) = frames
                .iter_mut()
                .find(|f| f.kind == WidgetKind::MusicPlayer)
            {
                (f.x, f.y) = c.position();
            }
        }
        let mut watch = WATCH.lock().unwrap_or_else(|e| e.into_inner());
        let groups = watch.get_or_insert_with(Default::default);
        self.player.publish(&mut groups[0]);
        self.cluster.publish(&mut groups[1]);
        WATCH_ACTIVE.store(true, Ordering::Release);
    }
}

// Only while scattered, let the compositor move full-size cached covers.
// The original window retains the exact desktop/reveal surface and hit geometry.
struct Layer {
    window: LayeredWindow,
    source: Arc<Vec<u8>>,
    opacity: u8,
}

#[derive(Default)]
pub(super) struct CoverLayers(Vec<Layer>);

impl CoverLayers {
    pub fn show(
        &mut self,
        ctrl: &DodgeController,
        tiles: &[CoverTile],
        size: u32,
    ) -> Result<bool, String> {
        let group = &ctrl.cluster;
        if !group.open && !group.moving {
            for layer in &mut self.0 {
                layer.window.hide();
            }
            if group.cards.is_empty() {
                self.0.clear();
            }
            return Ok(false);
        }
        let scale = size as f32 / 192.0;
        let margin = (28.0 * scale).ceil() as u32;
        self.0.truncate(tiles.len());
        for (i, (card, tile)) in group.cards.iter().zip(tiles).enumerate() {
            if i == self.0.len() {
                self.0.push(Layer {
                    window: LayeredWindow::new("InterestingMouse.Rust.Widget.CoverTile", true)?,
                    source: Arc::default(),
                    opacity: 0,
                });
            }
            let layer = &mut self.0[i];
            let (left, top) = card.position();
            let (x, y) = (left - margin as i32, top - margin as i32);
            let width = tile.side + 2 * margin;
            let opacity = (255.0 * tile.opacity).round() as u8;
            if layer.window.dimensions() != (width, width)
                || !Arc::ptr_eq(&layer.source, &tile.pixels)
            {
                layer
                    .window
                    .paint_retained(width, width, x, y, opacity, |dst, _| {
                        tile.paint_layer(dst, margin, scale);
                        Ok(FrameDamage::Full)
                    })?;
                layer.source = tile.pixels.clone();
            } else if !layer.window.visible || layer.opacity != opacity {
                layer
                    .window
                    .present_retained(x, y, opacity, FrameDamage::Unchanged)?;
            } else if (layer.window.x, layer.window.y) != (x, y) {
                layer.window.move_to(x, y);
            }
            layer.opacity = opacity;
        }
        Ok(true)
    }

    pub fn visible(&self) -> impl Iterator<Item = &LayeredWindow> {
        self.0
            .iter()
            .rev()
            .filter(|l| l.window.visible)
            .map(|l| &l.window)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(_: Pos) -> Rect {
        Rect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        }
    }

    fn frame(kind: WidgetKind) -> WidgetFrame {
        WidgetFrame {
            kind,
            x: 780,
            y: 420,
            width: 320,
            height: 320,
            pixels: Arc::default(),
            topmost: true,
            reveal_only: false,
        }
    }

    #[test]
    fn main_cover_near_top_left_never_snaps_to_an_edge() {
        let home = square((186, 168), 402);
        let area = Rect {
            left: 0,
            top: 0,
            right: 3840,
            bottom: 2080,
        };
        for speed in [30, 60, 120, 240, 480, 960, 1440, 1920, 2400] {
            for vertical in [false, true] {
                let mut group = Group::default();
                group.sync(std::iter::once(("main", home)));
                let mut prev = (home.left, home.top);
                let mut nearest = i32::MAX;
                let mut largest_step = 0.0f32;
                let mut max_target_jump = 0.0f32;
                let mut along = 270.0;
                let mut first = true;
                while along >= -270.0 {
                    let p = if vertical {
                        (387, 369 + along as i32)
                    } else {
                        (387 + along as i32, 369)
                    };
                    let dt = if first && near(home, p, ENTER_PAD) {
                        first = false;
                        0.05
                    } else {
                        1.0 / 60.0
                    };
                    let before = group.cards[0].target;
                    group.step(p, false, true, dt, &[], &|_| area);
                    let c = &group.cards[0];
                    let pos = c.position();
                    let travel = |a: Pos, b: Pos| ((a.0 - b.0) as f32).hypot((a.1 - b.1) as f32);
                    largest_step = largest_step.max(travel(pos, prev));
                    nearest = nearest.min(pos.0.min(pos.1));
                    if group.open {
                        max_target_jump = max_target_jump.max(travel(c.target, before));
                        assert!(!near(square(c.target, 402), p, REPEL_PAD - 1));
                    }
                    prev = pos;
                    along -= speed as f32 / 60.0;
                }
                println!("speed={speed} vertical={vertical} inset={nearest} max_step={largest_step:.1} max_target_change={max_target_jump:.1}");
                assert!(nearest >= 24 && largest_step <= 32.0 && max_target_jump < 402.0);
            }
        }
    }

    #[test]
    fn single_cover_clears_just_the_click_and_keeps_the_route_open_during_return() {
        let mut ctrl = DodgeController::default();
        let home = frame(WidgetKind::MusicPlayer);
        let mut step = |cursor, topmost, allowed| {
            let mut f = home.clone();
            f.topmost = topmost;
            ctrl.step(
                std::slice::from_mut(&mut f),
                &[],
                cursor,
                allowed,
                true,
                0.016,
                screen,
            );
            ((f.x, f.y), ctrl.through(f.kind), ctrl.is_animating())
        };
        let rest = ((home.x, home.y), false, false);
        let p = (800, 575);
        assert_eq!(step(p, false, true), rest);
        assert_eq!(step(p, true, true), rest); // pin under pointer
        assert!(step((40, 40), true, true).1);
        let first = step(p, true, true);
        assert!(first.1 && first.2);
        for _ in 0..40 {
            step(p, true, true);
        }
        let (pos, through, moving) = step(p, true, true);
        assert!(!moving && through && !near(square(pos, 320), p, 40));
        assert!(pos.0 > home.x && pos.0 - home.x < 120);
        assert!(step((50, 50), true, true).1);
        for _ in 0..50 {
            step((50, 50), true, true);
        }
        assert_eq!(step((50, 50), true, true), ((home.x, home.y), true, false));
        assert!(step(p, true, true).1);
        assert_eq!(step(p, true, false), rest); // hold trigger or open menu
        assert_eq!(step(p, true, true), rest);
        assert!(step((40, 40), true, true).1);
        assert!(step(p, true, true).1);
        assert_eq!(step(p, false, true), rest);
    }

    #[test]
    fn cluster_spreads_independently_keeps_art_and_tracks_the_song_through_reordering() {
        let mut ctrl = DodgeController::default();
        let mut f = [frame(WidgetKind::CoverCluster)];
        let mut tiles: Vec<_> = [
            ("a", -138, 75, 120),
            ("b", 340, 75, 120),
            ("c", 100, -140, 120),
            ("main", 0, 0, 320),
        ]
        .into_iter()
        .map(|(k, x, y, side)| CoverTile {
            key: k.to_owned(),
            x,
            y,
            side,
            opacity: 1.0,
            pixels: Arc::default(),
        })
        .collect();
        let p = (940, 580);
        ctrl.step(&mut f, &tiles, (0, 0), true, false, 0.016, screen);
        ctrl.step(&mut f, &tiles, p, true, false, 0.016, screen);
        assert!(ctrl.through(WidgetKind::CoverCluster));
        assert!(!ctrl.through(WidgetKind::Note));
        assert_eq!((f[0].x, f[0].y), (780, 420));
        let cards = &ctrl.cluster.cards;
        let homes: Vec<_> = cards.iter().map(|c| c.home).collect();
        let rects: Vec<_> = cards
            .iter()
            .map(|c| square(c.position(), c.home.width()))
            .collect();
        assert!(rects[0].left < homes[0].left && rects[1].left > homes[1].left);
        assert!(rects[2].top < homes[2].top);
        for (i, r) in rects.iter().enumerate() {
            assert!(screen(p).contains_rect(*r) && !near(*r, p, 45));
            assert!(!rects[..i].iter().any(|o| o.intersects(*r)));
        }
        let mut watch = Watch::default();
        ctrl.cluster.publish(&mut watch);
        assert!(!watch.needs_update(p));
        assert!(watch.needs_update(center(rects[3])));
        tiles.swap(1, 3);
        ctrl.step(&mut f, &tiles, p, true, true, 0.016, screen);
        assert_eq!(ctrl.cluster.cards[1].key, "main");
        assert_eq!(
            ctrl.cluster.cards[1].position(),
            (rects[3].left, rects[3].top)
        );
        ctrl.step(&mut f, &tiles, (60, 60), true, false, 0.016, screen);
        assert!(!ctrl.cluster.open);
        for c in &ctrl.cluster.cards {
            assert_eq!(c.position(), (c.home.left, c.home.top));
        }
    }

    #[test]
    #[ignore = "briefly displays native test windows without moving or clicking the mouse"]
    fn native_cover_layers_pass_hit_tests_to_window_below_and_restore() {
        use crate::{native, platform};
        use windows::Win32::Graphics::{
            Dwm::DwmFlush,
            Gdi::{GetDC, GetPixel, ReleaseDC},
        };
        use windows::Win32::UI::HiDpi::{
            SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        };
        let prior =
            unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let work = platform::work_area(platform::cursor_position());
        let p = (work.left + 180, work.top + 165);
        let mut below = LayeredWindow::new("InterestingMouse.Test.Below", false).unwrap();
        below
            .present(
                &[64, 75, 98, 255].repeat(64 * 64),
                64,
                64,
                p.0 - 32,
                p.1 - 32,
                255,
            )
            .unwrap();
        let mut original = LayeredWindow::new("InterestingMouse.Test.Cluster", false).unwrap();
        let mut f = [frame(WidgetKind::CoverCluster)];
        f[0].x = p.0 - 64;
        f[0].y = p.1 - 64;
        let tiles: Vec<_> = [(140, 0, 52), (140, 65, 52), (0, 0, 128)]
            .into_iter()
            .enumerate()
            .map(|(i, (x, y, side))| CoverTile {
                key: i.to_string(),
                x,
                y,
                side,
                opacity: 1.0,
                pixels: Arc::new([125, 95, 50, 255].repeat((side * side) as usize)),
            })
            .collect();
        original
            .present(&tiles[2].pixels, 128, 128, f[0].x, f[0].y, 255)
            .unwrap();
        assert_eq!(native::window_at(p), original.hwnd);
        let read_pixel = |x| unsafe {
            DwmFlush().unwrap();
            let dc = GetDC(None);
            let color = GetPixel(dc, x, p.1).0;
            ReleaseDC(None, dc);
            assert_ne!(color, u32::MAX);
            color
        };
        let cover_pixel = read_pixel(p.0);
        let bounds = square((p.0 - 100, p.1 - 100), 200);
        let mut stage = platform::RevealStage::diagnostic_with_monitors(vec![bounds]).unwrap();
        let mut ctrl = DodgeController::default();
        let mut layers = CoverLayers::default();
        for (cursor, allowed, count) in [
            ((work.right - 1, work.bottom - 1), true, 0),
            (p, true, 3),
            (p, false, 0),
        ] {
            if !allowed {
                stage
                    .present(&crate::reveal::RevealFrame {
                        width: 200,
                        height: 200,
                        x: bounds.left,
                        y: bounds.top,
                        pixels: [35, 145, 215, 255].repeat(200 * 200),
                        active_bounds: None,
                    })
                    .unwrap();
            }
            ctrl.step(
                &mut f,
                &tiles,
                cursor,
                allowed,
                true,
                0.016,
                platform::work_area,
            );
            let scattered = layers.show(&ctrl, &tiles, 128).unwrap();
            original.set_click_through(ctrl.through(f[0].kind));
            original.set_cloaked(scattered).unwrap();
            stage.stack_with_widgets(layers.visible().chain([&original]), None);
            assert_eq!(layers.visible().count(), count);
            assert_eq!(
                native::window_at(p),
                if allowed { below.hwnd } else { original.hwnd }
            );
        }
        let center = read_pixel(p.0);
        let outside = read_pixel(p.0 - 86);
        println!("cover before={cover_pixel:06x} during reveal={center:06x} stage={outside:06x}");
        assert_eq!(center, cover_pixel);
        assert_ne!(outside, cover_pixel);
        ctrl.clear();
        unsafe {
            SetThreadDpiAwarenessContext(prior);
        }
    }

    #[test]
    fn largest_player_on_compact_display_spreads_eight_covers_around_click() {
        use crate::media::widgets::layout;
        let area = Rect {
            left: 3840,
            top: 1071,
            right: 5760,
            bottom: 2110,
        };
        let scale = 568.0 / 192.0;
        let px = |n: i32| (n as f32 * scale).round() as i32;
        for seed in [17, 42, 217, 3021] {
            let slots = layout::create(seed);
            let e = layout::extent(&slots);
            let x = 3959.max(area.left - px(e.0)).min(area.right - px(e.2));
            let y = 1260.max(area.top - px(e.1)).min(area.bottom - px(e.3));
            let rects: Vec<_> = slots
                .iter()
                .map(|s| {
                    (
                        s.index.to_string(),
                        square((x + px(s.x), y + px(s.y)), px(s.side)),
                    )
                })
                .collect();
            let mut group = Group::default();
            group.sync(rects.iter().map(|(k, r)| (k.as_str(), *r)));
            group.step((5500, 1100), true, false, 0.016, &[], &|_| area);
            for (_, home) in &rects {
                let p = center(*home);
                group.step(p, false, false, 0.016, &[], &|_| area);
                for c in &group.cards {
                    let r = square(c.position(), c.home.width());
                    assert!(
                        area.contains_rect(r) && !near(r, p, REPEL_PAD - 1),
                        "{seed} {p:?} {r:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn dense_layouts_on_secondary_monitor_clear_pointer_and_return_without_drift() {
        use crate::media::widgets::layout;
        let area = Rect {
            left: -1920,
            top: -240,
            right: 0,
            bottom: 800,
        };
        for (seed, count) in [(42, 8), (901, 24), (5123, 0)] {
            let slots = layout::create_with_count(seed, count);
            let e = layout::extent(&slots);
            let cards: Vec<_> = slots
                .iter()
                .map(|s| {
                    (
                        s.index.to_string(),
                        square((-e.2 + s.x, 800 - e.3 + s.y), s.side),
                    )
                })
                .collect();
            let work = |_: Pos| area;
            for speed in [30, 60, 120, 240, 480, 960, 1440, 1920, 2400] {
                let mut group = Group::default();
                group.sync(cards.iter().map(|(k, r)| (k.as_str(), *r)));
                let y = cards[0].1.top + 96;
                let dt = 1.0 / 120.0;
                let mut x = cards[0].1.left as f64 - 60.0;
                group.step((-1800, 50), true, true, dt, &[], &work);
                while x < cards[0].1.right as f64 {
                    let point = (x.round() as i32, y);
                    group.step(point, false, true, dt, &[], &work);
                    for c in &group.cards {
                        assert!(c
                            .offset
                            .iter()
                            .chain(c.velocity.iter())
                            .all(|v| v.is_finite()));
                        if group.open {
                            let r = square(c.target, c.home.width());
                            assert!(
                                area.contains_rect(r) && !near(r, point, REPEL_PAD - 1),
                                "{speed} {point:?} {r:?}"
                            );
                        }
                    }
                    x += speed as f64 * dt;
                }
                for _ in 0..100 {
                    group.step((-1800, 50), false, true, dt, &[], &work);
                }
                assert!(!group.open && !group.moving);
                for c in &group.cards {
                    assert_eq!(c.position(), (c.home.left, c.home.top));
                }
            }
        }
    }
}
