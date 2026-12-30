//! Song-keyed source cluster movement, source easing and picture crossfades.
use super::cover_raster::CoverRaster;
use crate::platform::Canvas;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
const MOVE_SECONDS: f64 = 1.0;
const PICTURE_FADE_SECONDS: f64 = 0.4;
#[derive(Clone, Copy)]
pub struct Tween {
    from: f32,
    pub target: f32,
    start: f64,
    delay: f64,
    duration: f64,
    gentle: bool,
}
impl Tween {
    pub fn new(v: f32) -> Self {
        Self {
            from: v,
            target: v,
            start: 0.0,
            delay: 0.0,
            duration: 0.0,
            gentle: false,
        }
    }
    pub fn at(&self, now: f64) -> f32 {
        if self.duration <= 0.0 {
            return self.target;
        }
        let t = ((now - self.start - self.delay) / self.duration).clamp(0.0, 1.0);
        self.from
            + (self.target - self.from)
                * bezier(
                    if self.gentle {
                        (0.25, 0.1, 0.25, 1.0)
                    } else {
                        (0.32, 0.72, 0.0, 1.0)
                    },
                    t,
                ) as f32
    }
    pub fn done(&self, now: f64) -> bool {
        self.duration <= 0.0 || now - self.start - self.delay >= self.duration
    }
    pub fn to(&mut self, v: f32, now: f64, duration: f64, delay: f64, gentle: bool) {
        if v == self.target && (!self.done(now) || self.at(now) == v) {
            return;
        }
        self.from = self.at(now);
        self.target = v;
        self.start = now;
        self.duration = duration;
        self.delay = delay;
        self.gentle = gentle
    }
    pub fn snap(&mut self, v: f32) {
        self.from = v;
        self.target = v;
        self.duration = 0.0;
    }
}
pub fn bezier(c: (f64, f64, f64, f64), x: f64) -> f64 {
    if x <= 0.0 || x >= 1.0 {
        return x.clamp(0.0, 1.0);
    }
    let sample = |a: f64, b: f64, s: f64| {
        3.0 * (1.0 - s).powi(2) * s * a + 3.0 * (1.0 - s) * s * s * b + s * s * s
    };
    let mut s = x;
    for _ in 0..8 {
        let error = sample(c.0, c.2, s) - x;
        if error.abs() < 1e-6 {
            return sample(c.1, c.3, s);
        }
        let slope = 3.0 * (1.0 - s).powi(2) * c.0
            + 6.0 * (1.0 - s) * s * (c.2 - c.0)
            + 3.0 * s * s * (1.0 - c.2);
        if slope.abs() < 1e-6 {
            break;
        }
        s -= error / slope
    }
    let (mut low, mut high) = (0.0, 1.0);
    s = x;
    for _ in 0..30 {
        let value = sample(c.0, c.2, s);
        if (value - x).abs() < 1e-6 {
            break;
        }
        if value < x {
            low = s
        } else {
            high = s
        }
        s = (low + high) / 2.0
    }
    sample(c.1, c.3, s)
}
pub struct Cover {
    pub x: Tween,
    pub y: Tween,
    pub side: Tween,
    pub age: Tween,
    pub big: Tween,
    pub opacity: Tween,
    pub scale: Tween,
    pub hover: Tween,
    pub press: Tween,
    pub picture: Option<Canvas>,
    pub picture_opaque: bool,
    pub fading: Option<Canvas>,
    pub raster: CoverRaster,
    pub fading_raster: CoverRaster,
    pub settled_tile: Option<SettledTile>,
    source: u64,
    picture_since: f64,
    pub leaving: bool,
    pub order: usize,
}
pub struct SettledTile {
    pub pixels: u32,
    pub radius: f32,
    pub age: f32,
    pub interpolation: i32,
    pub data: Arc<Vec<u8>>,
}
impl Cover {
    pub fn bounds(&self, now: f64) -> (f32, f32, f32) {
        let full = self.side.at(now);
        let side = full * self.scale.at(now) * (1.0 - 0.06 * self.press.at(now));
        (
            self.x.at(now) + (full - side) / 2.0,
            self.y.at(now) + (full - side) / 2.0,
            side,
        )
    }
    pub fn fade(&self, now: f64) -> f32 {
        if self.fading.is_none() {
            1.0
        } else {
            bezier(
                (0.25, 0.1, 0.25, 1.0),
                ((now - self.picture_since) / PICTURE_FADE_SECONDS).clamp(0.0, 1.0),
            ) as f32
        }
    }
    pub fn moving(&self, now: f64) -> bool {
        [
            self.x,
            self.y,
            self.side,
            self.age,
            self.big,
            self.opacity,
            self.scale,
            self.hover,
            self.press,
        ]
        .iter()
        .any(|v| !v.done(now))
            || self.fading.is_some()
            || self.leaving
    }
}
pub struct Place {
    pub key: String,
    pub x: f32,
    pub y: f32,
    pub side: f32,
    pub age: f32,
    pub big: bool,
    pub order: usize,
}
#[derive(Default)]
pub struct Scene {
    pub covers: HashMap<String, Cover>,
}
impl Scene {
    pub fn arrange(
        &mut self,
        places: &[Place],
        now: f64,
        animate: bool,
        squeeze: Option<(f32, f32, f32)>,
    ) {
        let wanted: HashSet<_> = places.iter().map(|p| p.key.as_str()).collect();
        let delay = |c: &Cover| {
            squeeze
                .map(|s| {
                    let (x, y, side) = c.bounds(now);
                    ((x + side / 2.0 - s.0).powi(2) + (y + side / 2.0 - s.1).powi(2)).sqrt() as f64
                        / s.2 as f64
                        / 3.0
                        * 0.05
                })
                .unwrap_or(0.0)
        };
        for (key, c) in &mut self.covers {
            if wanted.contains(key.as_str()) || c.leaving {
                continue;
            }
            c.leaving = true;
            if !animate {
                c.opacity.snap(0.0);
                continue;
            }
            if let Some(s) = squeeze.filter(|_| c.big.target == 0.0) {
                let d = delay(c);
                let (x, y, side) = c.bounds(now);
                let (cx, cy) = (x + side / 2.0, y + side / 2.0);
                let (dx, dy) = (cx - s.0, cy - s.1);
                let length = (dx * dx + dy * dy).sqrt().max(1.0);
                let reach = 0.3 * side;
                let newside = side * 0.55;
                c.x.to(cx + dx / length * reach - newside / 2.0, now, 0.75, d, true);
                c.y.to(cy + dy / length * reach - newside / 2.0, now, 0.75, d, true);
                c.side.to(newside, now, 0.75, d, true);
                c.opacity.to(0.0, now, 0.75, d, true);
            } else {
                c.opacity.to(0.0, now, 0.4, MOVE_SECONDS - 0.4, true);
            }
        }
        for p in places {
            if let Some(c) = self.covers.get_mut(&p.key) {
                if c.leaving {
                    c.leaving = false;
                    c.opacity.to(1.0, now, 0.75, 0.0, true);
                    c.scale.to(1.0, now, 0.75, 0.0, true);
                }
                c.order = p.order;
                let moved = c.x.target != p.x || c.y.target != p.y || c.side.target != p.side;
                if !animate {
                    c.x.snap(p.x);
                    c.y.snap(p.y);
                    c.side.snap(p.side);
                    c.age.snap(p.age);
                    c.big.snap(p.big as i32 as f32);
                } else if moved && !p.big && c.big.target == 0.0 {
                    let d = delay(c);
                    c.x.to(p.x, now, MOVE_SECONDS, d, true);
                    c.y.to(p.y, now, MOVE_SECONDS, d, true);
                    c.side.to(p.side, now, MOVE_SECONDS, d, true);
                    c.age.to(p.age, now, MOVE_SECONDS, d, true);
                } else {
                    c.x.to(p.x, now, MOVE_SECONDS, 0.0, true);
                    c.y.to(p.y, now, MOVE_SECONDS, 0.0, true);
                    c.side.to(p.side, now, MOVE_SECONDS, 0.0, true);
                    c.age.to(p.age, now, MOVE_SECONDS, 0.0, true);
                    c.big.to(p.big as i32 as f32, now, MOVE_SECONDS, 0.0, true);
                }
                continue;
            }
            let mut c = Cover {
                x: Tween::new(p.x),
                y: Tween::new(p.y),
                side: Tween::new(p.side),
                age: Tween::new(p.age),
                big: Tween::new(p.big as i32 as f32),
                opacity: Tween::new(1.0),
                scale: Tween::new(1.0),
                hover: Tween::new(0.0),
                press: Tween::new(0.0),
                picture: None,
                picture_opaque: false,
                fading: None,
                raster: CoverRaster::default(),
                fading_raster: CoverRaster::default(),
                settled_tile: None,
                source: 0,
                picture_since: f64::NEG_INFINITY,
                leaving: false,
                order: p.order,
            };
            if animate && p.big {
                c.scale.snap(0.94);
                c.scale.to(1.0, now, MOVE_SECONDS, 0.0, true);
            } else if animate {
                c.opacity.snap(0.0);
                c.scale.snap(0.82);
                c.opacity.to(1.0, now, 0.75, 0.12, true);
                c.scale.to(1.0, now, 0.75, 0.12, true);
            }
            self.covers.insert(p.key.clone(), c);
        }
    }
    pub fn show(&mut self, key: &str, picture: Option<&Canvas>, source: u64, now: f64) {
        let Some(picture) = picture else { return };
        let Some(c) = self.covers.get_mut(key) else {
            return;
        };
        if c.source == source && source != 0 {
            return;
        }
        let side = picture.width.min(picture.height).min(512).max(1);
        let mut opaque = false;
        let mut copy = Canvas::new(side, side).ok();
        if let Some(copy) = &mut copy {
            if picture.width == side && picture.height == side {
                picture.flush();
                copy.pixels.copy_from_slice(&picture.pixels);
            } else {
                let source_side = picture.width.min(picture.height) as f32;
                copy.draw_image(
                    picture,
                    (0.0, 0.0, side as f32, side as f32),
                    Some((
                        (picture.width as f32 - source_side) / 2.0,
                        (picture.height as f32 - source_side) / 2.0,
                        source_side,
                        source_side,
                    )),
                    1.0,
                    7,
                    true,
                );
                copy.flush();
            }
            opaque = copy.pixels.chunks_exact(4).all(|p| p[3] == 255);
            if let Some(old) = &c.picture {
                old.flush();
                if old.width == copy.width
                    && old.height == copy.height
                    && old.pixels == copy.pixels
                {
                    c.source = source;
                    return;
                }
            }
        }
        if c.picture.is_some() {
            c.fading = c.picture.take();
            c.picture_since = now
        }
        c.fading_raster = std::mem::take(&mut c.raster);
        c.settled_tile = None;
        c.picture = copy;
        c.picture_opaque = opaque;
        c.source = source;
    }
    pub fn settle(&mut self, now: f64) -> bool {
        self.covers
            .retain(|_, c| !c.leaving || !c.opacity.done(now));
        for c in self.covers.values_mut() {
            if c.fading.is_some() && now - c.picture_since >= PICTURE_FADE_SECONDS {
                c.fading = None;
                c.fading_raster.clear();
            }
        }
        self.covers.values().any(|c| c.moving(now))
    }
    pub fn keys(&self, now: f64) -> Vec<String> {
        let mut keys: Vec<_> = self.covers.keys().cloned().collect();
        keys.sort_by(|a, b| {
            let a = &self.covers[a];
            let b = &self.covers[b];
            let rank = |c: &Cover| if c.leaving { 0 } else { 1 };
            let depth = |c: &Cover| {
                if c.big.target == 0.0 && c.big.at(now) > 0.0 {
                    2
                } else if c.big.target > 0.0 {
                    1
                } else {
                    0
                }
            };
            rank(a)
                .cmp(&rank(b))
                .then_with(|| depth(a).cmp(&depth(b)))
                .then_with(|| b.order.cmp(&a.order))
        });
        keys
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changing_a_tween_midway_keeps_its_current_position() {
        let mut t = Tween::new(0.0);
        t.to(100.0, 0.0, 0.56, 0.0, false);
        let p = t.at(0.2);
        t.to(0.0, 0.2, 0.56, 0.0, false);
        assert_eq!(t.at(0.2), p);
        assert!(t.at(0.76).abs() < 0.0001);
    }
    #[test]
    fn song_cover_moves_from_middle_to_history_without_losing_picture() {
        let mut s = Scene::default();
        let p = |x, big| Place {
            key: "a".into(),
            x,
            y: 0.0,
            side: if big { 192.0 } else { 82.0 },
            age: 0.0,
            big,
            order: 0,
        };
        s.arrange(&[p(0.0, true)], 0.0, false, None);
        s.arrange(&[p(-88.0, false)], 1.0, true, None);
        assert_eq!(s.covers["a"].bounds(1.0), (0.0, 0.0, 192.0));
        assert!(s.covers["a"].moving(1.56));
        assert_eq!(s.covers["a"].bounds(2.0), (-88.0, 0.0, 82.0));
    }

    #[test]
    fn cached_picture_survives_loading_and_late_art_fades_during_the_move() {
        let mut s = Scene::default();
        let mut cached = Canvas::new(16, 16).unwrap();
        cached.clear(0xff335577);
        let mut loaded = Canvas::new(32, 32).unwrap();
        loaded.clear(0xff7799bb);
        let place = |big| Place {
            key: "cached".into(),
            x: if big { 0.0 } else { -88.0 },
            y: 0.0,
            side: if big { 192.0 } else { 82.0 },
            age: 0.0,
            big,
            order: 0,
        };
        s.arrange(&[place(false)], 0.0, false, None);
        s.show("cached", Some(&cached), 1, 0.0);
        s.arrange(&[place(true)], 1.0, true, None);
        s.show("cached", None, 0, 1.3);
        assert!(s.covers["cached"].picture.is_some());
        assert!(s.covers["cached"].moving(1.6));
        s.show("cached", Some(&loaded), 2, 1.6);
        assert_eq!(s.covers["cached"].fade(1.6), 0.0);
        assert!((0.0..1.0).contains(&s.covers["cached"].fade(1.8)));
        s.settle(2.01);
        assert!(s.covers["cached"].fading.is_none());
        assert_eq!(s.covers["cached"].picture.as_ref().unwrap().width, 32);
        assert_eq!(s.covers["cached"].bounds(2.01), (0.0, 0.0, 192.0));
    }
}
