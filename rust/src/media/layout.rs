//! The 0.99.28 standard cluster grid, seeded Mulberry32 and whole-shape scoring.
use std::collections::{HashMap, HashSet};
pub const BIG_SIDE: i32 = 192;
const PITCH: i32 = 22;
const SEAM: i32 = 6;
fn max_span(index: i32) -> i32 {
    16 + (index - 6).max(0) / 2
}

/// The source app draws a new, session-local seed in [1, 1_000_000) on opening.
pub(super) fn fresh_seed() -> u32 {
    #[link(name = "bcrypt")]
    extern "system" {
        fn BCryptGenRandom(algorithm: isize, buffer: *mut u8, length: u32, flags: u32) -> i32;
    }
    let mut value = 0u32;
    if unsafe { BCryptGenRandom(0, (&mut value as *mut u32).cast(), 4, 2) } < 0 {
        value = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u32;
    }
    value % 999_999 + 1
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    pub index: i32,
    pub x: i32,
    pub y: i32,
    pub side: i32,
}
#[derive(Clone, Copy)]
struct Cell {
    x: i32,
    y: i32,
    n: i32,
    index: i32,
}
#[derive(Clone, Copy)]
struct OptionPlace {
    x: i32,
    y: i32,
    n: i32,
    score: f64,
}
#[derive(Clone, Copy)]
struct Boxed {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
}
impl Boxed {
    fn w(self) -> i32 {
        self.x1 - self.x0
    }
    fn h(self) -> i32 {
        self.y1 - self.y0
    }
}
struct Random(u32);
impl Random {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x6d2b79f5);
        let mut t = (self.0 ^ (self.0 >> 15)).wrapping_mul(1 | self.0);
        t = t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t)) ^ t;
        (t ^ (t >> 14)) as f64 / 4294967296.0
    }
    fn pick(&mut self, choices: &[i32]) -> i32 {
        choices[(self.next() * choices.len() as f64).floor() as usize]
    }
}
fn box_of(cells: &[Cell]) -> Boxed {
    let mut b = Boxed {
        x0: i32::MAX,
        y0: i32::MAX,
        x1: i32::MIN,
        y1: i32::MIN,
    };
    for c in cells {
        b.x0 = b.x0.min(c.x);
        b.y0 = b.y0.min(c.y);
        b.x1 = b.x1.max(c.x + c.n);
        b.y1 = b.y1.max(c.y + c.n);
    }
    b
}
fn occupy(occupied: &mut HashMap<(i32, i32), i32>, c: Cell) {
    for x in c.x..c.x + c.n {
        for y in c.y..c.y + c.n {
            occupied.insert((x, y), c.index);
        }
    }
}
fn vacate(occupied: &mut HashMap<(i32, i32), i32>, c: Cell) {
    for x in c.x..c.x + c.n {
        for y in c.y..c.y + c.n {
            occupied.remove(&(x, y));
        }
    }
}
fn face(x: i32, y: i32, n: i32, big: i32) -> char {
    if x >= big {
        'r'
    } else if x + n <= 0 {
        'l'
    } else if y >= big {
        'b'
    } else {
        't'
    }
}
const STEPS: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
fn enclosed(occupied: &HashMap<(i32, i32), i32>, b: Boxed, x: i32, y: i32) -> bool {
    let mut seen = HashSet::from([(x, y)]);
    let mut stack = vec![(x, y)];
    while let Some((x, y)) = stack.pop() {
        if x <= b.x0 - 1 || y <= b.y0 - 1 || x >= b.x1 || y >= b.y1 {
            return false;
        }
        for (dx, dy) in STEPS {
            let next = (x + dx, y + dy);
            if !occupied.contains_key(&next) && seen.insert(next) {
                stack.push(next)
            }
        }
    }
    true
}
fn walled(occupied: &HashMap<(i32, i32), i32>, x: i32, y: i32) -> usize {
    STEPS
        .iter()
        .filter(|&&(dx, dy)| occupied.contains_key(&(x + dx, y + dy)))
        .count()
}
fn places(
    occupied: &mut HashMap<(i32, i32), i32>,
    cells: &[Cell],
    n: i32,
    index: i32,
) -> Vec<OptionPlace> {
    let b = box_of(cells);
    let mut all = vec![];
    let faces: HashSet<_> = cells
        .iter()
        .skip(1)
        .map(|c| face(c.x, c.y, c.n, 9))
        .collect();
    let need = (n + 1) / 2;
    // Extra cards fill the silhouette around the original eight. Balance their
    // visual mass about the player rather than following the previous card.
    let (mx, my, mass) = cells.iter().skip(1).fold((0.0, 0.0, 0.0), |m, c| {
        let area = (c.n * c.n) as f64;
        (
            m.0 + area * (c.x as f64 + c.n as f64 / 2.0 - 4.5),
            m.1 + area * (c.y as f64 + c.n as f64 / 2.0 - 4.5),
            m.2 + area,
        )
    });
    for cx in b.x0 - n..=b.x1 {
        for cy in b.y0 - n..=b.y1 {
            if (cx..cx + n).any(|x| (cy..cy + n).any(|y| occupied.contains_key(&(x, y)))) {
                continue;
            }
            let (mut contact, mut big) = (0, 0);
            let (mut sideways, mut upright, mut previous) = (false, false, false);
            let mut neighbours = vec![];
            for i in 0..n {
                for (x, y, across) in [
                    (cx - 1, cy + i, true),
                    (cx + n, cy + i, true),
                    (cx + i, cy - 1, false),
                    (cx + i, cy + n, false),
                ] {
                    if let Some(&owner) = occupied.get(&(x, y)) {
                        contact += 1;
                        if !neighbours.contains(&owner) {
                            neighbours.push(owner)
                        }
                        if owner == -1 {
                            big += 1
                        }
                        if owner == index - 1 {
                            previous = true
                        }
                        if across {
                            sideways = true
                        } else {
                            upright = true
                        }
                    }
                }
            }
            if contact < need {
                continue;
            }
            let after = Boxed {
                x0: b.x0.min(cx),
                y0: b.y0.min(cy),
                x1: b.x1.max(cx + n),
                y1: b.y1.max(cy + n),
            };
            if after.w().max(after.h()) > max_span(index) {
                continue;
            }
            if index >= 3
                && after.w().max(after.h()) as f64 / after.w().min(after.h()) as f64 > 1.48
            {
                continue;
            }
            let mut line = 0;
            for owner in &neighbours {
                if *owner < 0 {
                    continue;
                }
                let u = cells[(*owner + 1) as usize];
                let across = u.x + u.n == cx || cx + n == u.x;
                let along = u.y + u.n == cy || cy + n == u.y;
                let mut here = 0;
                if across && (u.y == cy || u.y + u.n == cy + n) {
                    here += 1
                }
                if along && (u.x == cx || u.x + u.n == cx + n) {
                    here += 1
                }
                if u.n == n && here > 0 {
                    here += 1
                }
                line += here;
            }
            let f = face(cx, cy, n, 9);
            let dx = cx as f64 + n as f64 / 2.0 - 4.5;
            let dy = cy as f64 + n as f64 / 2.0 - 4.5;
            let d = (dx * dx + dy * dy).sqrt() / 9.0;
            let crumb = n <= 2 && neighbours.len() == 1 && neighbours.contains(&-1);
            let score = if index >= 8 {
                let area = (n * n) as f64;
                let lean = ((mx + area * dx).powi(2) + (my + area * dy).powi(2)).sqrt()
                    / (mass + area)
                    / 9.0;
                let center = ((after.x0 + after.x1 - 9).pow(2) + (after.y0 + after.y1 - 9).pow(2))
                    as f64
                    / 81.0;
                -1.25 * contact as f64 / n as f64
                    - if sideways && upright { 0.8 } else { 0.0 }
                    - 0.1 * line as f64
                    + 1.5 * (after.w() * after.h() - b.w() * b.h()) as f64 / 81.0
                    + 0.55 * d * d
                    + 6.0 * lean
                    + 0.7 * center
            } else {
                -(contact as f64) / n as f64
                    - if sideways && upright { 1.0 } else { 0.0 }
                    - if previous || index == 0 { 0.9 } else { 0.0 }
                    + if crumb { 1.2 } else { 0.0 }
                    + 0.7 * (1.0 - index as f64 / 8.0).max(0.0) * d
                    + 0.9 * line as f64
                    + 1.1 * (after.w() * after.h() - b.w() * b.h()) as f64 / 81.0
                    - if big >= need && !faces.contains(&f) && index >= 4 {
                        0.5
                    } else {
                        0.0
                    }
            };
            all.push(OptionPlace {
                x: cx,
                y: cy,
                n,
                score,
            });
        }
    }
    all.sort_by(|a, b| a.score.total_cmp(&b.score));
    let mut kept = vec![];
    for mut option in all {
        if kept.len() >= 14 {
            break;
        }
        let cell = Cell {
            x: option.x,
            y: option.y,
            n: option.n,
            index,
        };
        occupy(occupied, cell);
        let mut after_cells = cells.to_vec();
        after_cells.push(cell);
        let after = box_of(&after_cells);
        let (mut holes, mut crevices) = (0, 0);
        for i in -1..=option.n {
            for (x, y) in [
                (option.x + i, option.y - 1),
                (option.x + i, option.y + option.n),
                (option.x - 1, option.y + i),
                (option.x + option.n, option.y + i),
            ] {
                if occupied.contains_key(&(x, y)) {
                    continue;
                }
                if enclosed(occupied, after, x, y) {
                    holes += 1
                } else if walled(occupied, x, y) >= 3 {
                    crevices += 1
                }
            }
        }
        vacate(occupied, cell);
        if holes > 0 {
            continue;
        }
        option.score += 1.2 * crevices as f64;
        kept.push(option);
    }
    kept.sort_by(|a, b| a.score.total_cmp(&b.score));
    kept
}
fn grow(random: &mut Random) -> Option<Vec<Cell>> {
    const G: [&[i32]; 8] = [
        &[5, 5, 4],
        &[4, 4, 3],
        &[4, 3],
        &[3, 3],
        &[3, 3, 2],
        &[3, 2],
        &[2, 3],
        &[2, 2, 3],
    ];
    let mut occupied = HashMap::new();
    let mut cells = vec![Cell {
        x: 0,
        y: 0,
        n: 9,
        index: -1,
    }];
    occupy(&mut occupied, cells[0]);
    for index in 0..8 {
        let mut n = if random.next() < 0.9 {
            random.pick(G[index])
        } else {
            random.pick(&[3, 3, 4, 2])
        };
        let mut options = vec![];
        while n >= 2 && options.is_empty() {
            options = places(&mut occupied, &cells, n, index as i32);
            n -= 1;
        }
        if options.is_empty() {
            return None;
        }
        let low = options[0].score;
        let weights: Vec<_> = options
            .iter()
            .map(|p| (-(p.score - low) / 0.42).exp())
            .collect();
        let mut roll = random.next() * weights.iter().sum::<f64>();
        let mut chosen = options[0];
        for (option, weight) in options.iter().zip(weights) {
            roll -= weight;
            if roll <= 0.0 {
                chosen = *option;
                break;
            }
        }
        let cell = Cell {
            x: chosen.x,
            y: chosen.y,
            n: chosen.n,
            index: index as i32,
        };
        cells.push(cell);
        occupy(&mut occupied, cell);
    }
    Some(cells)
}
#[derive(Default)]
struct Shape {
    aspect: f64,
    longest: f64,
    lean: f64,
    fill: f64,
    faces: usize,
    lines: usize,
    wrap: f64,
}
fn meet(a: Slot, b: Slot) -> (i32, bool) {
    let ox = (a.x + a.side).min(b.x + b.side) - a.x.max(b.x);
    let oy = (a.y + a.side).min(b.y + b.side) - a.y.max(b.y);
    let gx = (b.x - a.x - a.side).max(a.x - b.x - b.side);
    let gy = (b.y - a.y - a.side).max(a.y - b.y - b.side);
    if gx == SEAM && oy > 0 {
        (oy, true)
    } else if gy == SEAM && ox > 0 {
        (ox, false)
    } else {
        (0, false)
    }
}
fn measure(slots: &[Slot]) -> Shape {
    let (x0, y0, x1, y1) = extent(slots);
    let mut area = 0f64;
    for s in slots {
        area += (s.side * s.side) as f64
    }
    let (mut mx, mut my, mut mass, mut wrap) = (0.0, 0.0, 0.0, 0.0);
    let mut faces = HashSet::new();
    for s in slots.iter().skip(1) {
        let a = (s.side * s.side) as f64;
        mx += a * (s.x as f64 + s.side as f64 / 2.0 - 96.0);
        my += a * (s.y as f64 + s.side as f64 / 2.0 - 96.0);
        mass += a;
        let (length, _) = meet(*s, slots[0]);
        if length as f64 >= s.side as f64 * 0.4 {
            faces.insert(face(s.x, s.y, s.side, 192));
        }
        wrap += length as f64;
    }
    let mut lines = 0;
    for i in 1..slots.len() {
        for j in i + 1..slots.len() {
            let a = slots[i];
            let b = slots[j];
            let (length, across) = meet(a, b);
            if length > 0
                && if across {
                    a.y == b.y || a.y + a.side == b.y + b.side
                } else {
                    a.x == b.x || a.x + a.side == b.x + b.side
                }
            {
                lines += 1
            }
        }
    }
    let (w, h) = ((x1 - x0) as f64, (y1 - y0) as f64);
    Shape {
        aspect: w.max(h) / w.min(h),
        longest: w.max(h) / 192.0,
        lean: if mass > 0.0 {
            (mx * mx + my * my).sqrt() / mass / 192.0
        } else {
            0.0
        },
        fill: area / (w * h),
        faces: faces.len(),
        lines,
        wrap: wrap / (4.0 * 192.0),
    }
}
fn judge(slots: &[Slot], cells: &[Cell]) -> f64 {
    let m = measure(slots);
    let mut value = 2.2 * (4 - m.faces) as f64
        + 6.0 * (m.aspect - 1.4).max(0.0)
        + 0.5 * (m.aspect - 1.22).abs()
        + 1.2 * (m.longest - 1.7).abs()
        + 5.0 * (m.lean - 0.26).max(0.0)
        + 1.5 * (0.04 - m.lean).max(0.0)
        + 5.0 * (0.62 - m.fill).max(0.0)
        + 2.5 * (m.wrap - 0.46).abs()
        + 0.72 * m.lines as f64;
    for n in 3..8 {
        let head = measure(&slots[..n + 1]);
        value += (head.lean - 0.26 * 1.6).max(0.0) + 0.6 * (head.aspect - 1.5).max(0.0)
    }
    let mut occupied = HashMap::new();
    for cell in cells {
        occupy(&mut occupied, *cell)
    }
    let mut ring = vec![];
    for i in -1..=9 {
        ring.push((i, -1))
    }
    for i in 0..=9 {
        ring.push((9, i))
    }
    for i in (-1..=8).rev() {
        ring.push((i, 9))
    }
    for i in (0..=8).rev() {
        ring.push((-1, i))
    }
    let runs = (0..ring.len())
        .filter(|&i| {
            occupied.contains_key(&ring[i])
                && !occupied.contains_key(&ring[(i + ring.len() - 1) % ring.len()])
        })
        .count();
    value += 0.8 * runs.saturating_sub(2) as f64;
    let b = box_of(cells);
    let mut crevices = 0;
    for x in b.x0..b.x1 {
        for y in b.y0..b.y1 {
            if !occupied.contains_key(&(x, y)) && walled(&occupied, x, y) >= 3 {
                crevices += 1
            }
        }
    }
    value + 0.6 * crevices as f64
}
pub fn create(seed: u32) -> Vec<Slot> {
    let (mut best, mut wrapped) = (None, None);
    let (mut best_score, mut wrapped_score) = (f64::INFINITY, f64::INFINITY);
    for attempt in 0u32..64 {
        let mut random = Random(seed.wrapping_mul(7919).wrapping_add((attempt + 1) * 104729));
        let Some(cells) = grow(&mut random) else {
            continue;
        };
        let slots: Vec<_> = cells
            .iter()
            .map(|c| Slot {
                index: c.index,
                x: c.x * PITCH,
                y: c.y * PITCH,
                side: c.n * PITCH - SEAM,
            })
            .collect();
        let score = judge(&slots, &cells);
        if score < best_score {
            best_score = score;
            best = Some(slots.clone())
        }
        if score < wrapped_score && measure(&slots).faces == 4 {
            wrapped_score = score;
            wrapped = Some(slots)
        }
    }
    wrapped.or(best).unwrap_or_else(|| legacy(seed))
}
pub fn extent(slots: &[Slot]) -> (i32, i32, i32, i32) {
    let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for s in slots {
        x0 = x0.min(s.x);
        y0 = y0.min(s.y);
        x1 = x1.max(s.x + s.side);
        y1 = y1.max(s.y + s.side);
    }
    if slots.is_empty() {
        (0, 0, 0, 0)
    } else {
        (x0, y0, x1, y1)
    }
}

pub fn create_with_count(seed: u32, count: usize) -> Vec<Slot> {
    let count = count.min(crate::settings::MAX_CLUSTER_COVERS);
    let mut slots = create(seed);
    if count <= 8 {
        slots.truncate(count + 1);
        return slots;
    }
    // Keep the original eight-cover opening intact and grow connected outer cards.
    let mut cells: Vec<_> = slots
        .iter()
        .map(|s| Cell {
            x: s.x / PITCH,
            y: s.y / PITCH,
            n: (s.side + SEAM) / PITCH,
            index: s.index,
        })
        .collect();
    let mut occupied = HashMap::new();
    for &c in &cells {
        occupy(&mut occupied, c);
    }
    for index in 8..count {
        let mut found = None;
        // A medium card followed by three smaller fillers gives the outer ring
        // a size rhythm without increasing its footprint on every addition.
        let preferred = if index % 4 == 0 { 3 } else { 2 };
        for n in (2..=preferred).rev() {
            if let Some(p) = places(&mut occupied, &cells, n, index as i32).first() {
                found = Some(Cell {
                    x: p.x,
                    y: p.y,
                    n: p.n,
                    index: index as i32,
                });
                break;
            }
        }
        let cell = found.unwrap_or_else(|| {
            let edge = cells.iter().max_by_key(|c| c.x + c.n).unwrap();
            Cell {
                x: edge.x + edge.n,
                y: edge.y,
                n: 2,
                index: index as i32,
            }
        });
        occupy(&mut occupied, cell);
        cells.push(cell);
        slots.push(Slot {
            index: cell.index,
            x: cell.x * PITCH,
            y: cell.y * PITCH,
            side: cell.n * PITCH - SEAM,
        });
    }
    slots
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn adjustable_openings_keep_the_original_eight_and_join_all_24_cards() {
        for seed in [0, 1, 42, 9173, 999_999] {
            let original = create(seed);
            assert_eq!(create_with_count(seed, 0), original[..1]);
            assert_eq!(create_with_count(seed, 8), original);
            let expanded = create_with_count(seed, 24);
            assert_eq!(expanded.len(), 25);
            assert_eq!(&expanded[..9], original.as_slice());
            assert_eq!(create_with_count(seed, 16), expanded[..17]);
            for (i, a) in expanded.iter().enumerate() {
                if i > 0 {
                    assert!(expanded[..i].iter().any(|b| meet(*a, *b).0 > 0));
                }
                for b in &expanded[..i] {
                    assert!(
                        a.x + a.side <= b.x
                            || b.x + b.side <= a.x
                            || a.y + a.side <= b.y
                            || b.y + b.side <= a.y
                    );
                }
            }
        }
    }
    #[test]
    fn clusters_are_separated_and_wrap() {
        let slots = create(42);
        assert_eq!(slots.len(), 9);
        assert_eq!(measure(&slots).faces, 4);
        for i in 0..slots.len() {
            for j in i + 1..slots.len() {
                let a = slots[i];
                let b = slots[j];
                assert!(
                    a.x + a.side <= b.x
                        || b.x + b.side <= a.x
                        || a.y + a.side <= b.y
                        || b.y + b.side <= a.y
                );
            }
        }
    }
}

#[path = "layout_replace.rs"]
mod replacement;
pub(crate) use replacement::replace;

#[cfg(test)]
mod source_reference {
    use super::*;
    #[test]
    fn source_opening_and_incremental_replacement_match() {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("layout-reference.json")).unwrap();
        let mut previous = vec![];
        let mut opening = vec![];
        for row in fixture.as_array().unwrap() {
            let seed = row["seed"].as_u64().unwrap() as u32;
            let step = row["step"].as_u64().unwrap() as u32;
            let actual = if step == 0 {
                opening = create(seed);
                opening.clone()
            } else {
                let olds: Vec<_> = std::iter::once(None)
                    .chain((1..8).map(|rank| {
                        previous
                            .iter()
                            .find(|s: &&Slot| s.index == rank - 1)
                            .copied()
                    }))
                    .collect();
                let freed: Vec<_> = previous.iter().filter(|s| s.index == 7).copied().collect();
                replace(&olds, &opening, seed, step, None, &freed)
            };
            let expected: Vec<_> = row["slots"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| Slot {
                    index: s["Index"].as_i64().unwrap() as i32,
                    x: s["X"].as_i64().unwrap() as i32,
                    y: s["Y"].as_i64().unwrap() as i32,
                    side: s["Side"].as_i64().unwrap() as i32,
                })
                .collect();
            assert_eq!(actual, expected, "seed {seed} step {step}");
            previous = actual;
        }
    }
}

fn legacy(seed: u32) -> Vec<Slot> {
    let mut random = Random(seed.wrapping_mul(7919));
    let mut slots = vec![Slot {
        index: -1,
        x: 0,
        y: 0,
        side: 192,
    }];
    let mut sides = HashSet::new();
    for index in 0..8 {
        let n = random.pick(if index < 2 { &[3, 3, 4] } else { &[2, 2, 3, 3] });
        let side = n * 22 - 6;
        let mut chosen = None;
        for pass in 0..2 {
            let must_big = if pass == 0 { index < 4 } else { index == 0 };
            let new_side = pass == 0 && index < 4;
            let need = side as f64 * 0.5;
            let mut best = f64::INFINITY;
            for anchor in slots.clone() {
                for f in ['l', 'r', 't', 'b'] {
                    let across = f == 'l' || f == 'r';
                    let fixed = match f {
                        'r' => anchor.x + anchor.side + 6,
                        'l' => anchor.x - 6 - side,
                        'b' => anchor.y + anchor.side + 6,
                        _ => anchor.y - 6 - side,
                    };
                    let origin = if across { anchor.y } else { anchor.x };
                    let low = origin as f64 - side as f64 + need;
                    let high = origin as f64 + anchor.side as f64 - need;
                    let mut v = origin + (((low - origin as f64) / 22.0 - 1e-6).ceil() as i32) * 22;
                    while v as f64 <= high + 1e-6 {
                        let (x, y) = if across { (fixed, v) } else { (v, fixed) };
                        v += 22;
                        let (mut contact, mut contact_big, mut sliver) = (0.0, 0.0, 0);
                        let mut free = true;
                        for other in &slots {
                            if (x as f64) < (other.x + other.side + 6) as f64 - 0.5
                                && (x + side + 6) as f64 - 0.5 > other.x as f64
                                && (y as f64) < (other.y + other.side + 6) as f64 - 0.5
                                && (y + side + 6) as f64 - 0.5 > other.y as f64
                            {
                                free = false;
                                break;
                            }
                            let ox = (x + side).min(other.x + other.side) - x.max(other.x);
                            let oy = (y + side).min(other.y + other.side) - y.max(other.y);
                            let gx = (other.x - x - side).max(x - other.x - other.side);
                            let gy = (other.y - y - side).max(y - other.y - other.side);
                            let touch = if gx == 6 && oy > 0 {
                                oy as f64
                            } else if gy == 6 && ox > 0 {
                                ox as f64
                            } else {
                                0.0
                            };
                            contact += touch;
                            if other.index < 0 {
                                contact_big += touch
                            }
                            if oy > -6 && gx > 6 && gx < 20 {
                                sliver += 1
                            }
                            if ox > -6 && gy > 6 && gy < 20 {
                                sliver += 1
                            }
                        }
                        if !free || contact < need - 0.5 || must_big && contact_big < need - 0.5 {
                            continue;
                        }
                        let (mut left, mut top, mut right, mut bottom) = (x, y, x + side, y + side);
                        for o in &slots {
                            left = left.min(o.x);
                            top = top.min(o.y);
                            right = right.max(o.x + o.side);
                            bottom = bottom.max(o.y + o.side);
                        }
                        let (w, h) = ((right - left) as f64, (bottom - top) as f64);
                        if w.max(h) > 192.0 * 1.9 {
                            continue;
                        }
                        let (cx, cy) = (
                            (x as f64 + side as f64 / 2.0 - 96.0) / 192.0,
                            (y as f64 + side as f64 / 2.0 - 96.0) / 192.0,
                        );
                        let distance = (cx * cx + cy * cy).sqrt();
                        let area = (side * side) as f64;
                        let (mut mx, mut my, mut mass) = (area * cx, area * cy, area);
                        for o in slots.iter().filter(|o| o.index >= 0) {
                            let a = (o.side * o.side) as f64;
                            mx += a * (o.x as f64 + o.side as f64 / 2.0 - 96.0) / 192.0;
                            my += a * (o.y as f64 + o.side as f64 / 2.0 - 96.0) / 192.0;
                            mass += a;
                        }
                        let lean = (mx * mx + my * my).sqrt() / mass;
                        let f = if contact_big <= 0.0 {
                            ' '
                        } else {
                            face(x, y, side, 192)
                        };
                        let score = 0.8 * w * h / (192.0 * 192.0) - 0.7 * contact / side as f64
                            + 0.35 * distance
                            + 0.45 * (w - h).abs() / w.max(h)
                            + 0.9 * sliver as f64
                            + 3.2 * lean
                            - if f != ' ' && !sides.contains(&f) {
                                0.5
                            } else {
                                0.0
                            }
                            + 0.6 * random.next();
                        if new_side && (f == ' ' || sides.contains(&f)) {
                            continue;
                        }
                        if score < best {
                            best = score;
                            chosen = Some((x, y, f));
                        }
                    }
                }
            }
            if chosen.is_some() {
                break;
            }
        }
        if let Some((x, y, f)) = chosen {
            slots.push(Slot { index, x, y, side });
            if f != ' ' {
                sides.insert(f);
            }
        }
    }
    slots
}
