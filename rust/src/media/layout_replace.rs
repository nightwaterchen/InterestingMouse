//! Source v0.9.166 Replace, mending only disconnected covers/closed pockets, with rare Reflow fallback.
use super::*;
fn cell_of(s: Slot) -> Cell {
    Cell {
        x: s.x / PITCH,
        y: s.y / PITCH,
        n: (s.side + SEAM) / PITCH,
        index: s.index,
    }
}
fn slots(cells: &[Cell]) -> Vec<Slot> {
    let mut result: Vec<_> = cells
        .iter()
        .map(|c| Slot {
            index: c.index,
            x: c.x * PITCH,
            y: c.y * PITCH,
            side: c.n * PITCH - SEAM,
        })
        .collect();
    result.sort_by_key(|s| s.index);
    result
}
fn side_of(x: i32, y: i32, n: i32) -> Option<char> {
    let ax = x < 9 && x + n > 0;
    let ay = y < 9 && y + n > 0;
    if x + n <= 0 && ay {
        Some('l')
    } else if x >= 9 && ay {
        Some('r')
    } else if y + n <= 0 && ax {
        Some('t')
    } else if y >= 9 && ax {
        Some('b')
    } else {
        None
    }
}
fn inside(room: Option<(i32, i32, i32, i32)>, x: i32, y: i32, n: i32) -> bool {
    room.is_none_or(|r| x >= r.0 && y >= r.1 && x + n <= r.2 && y + n <= r.3)
}
fn ring(occupied: &HashMap<(i32, i32), i32>) -> (usize, f64) {
    let mut p = vec![];
    for i in -1..=9 {
        p.push((i, -1))
    }
    for i in 0..=9 {
        p.push((9, i))
    }
    for i in (-1..=8).rev() {
        p.push((i, 9))
    }
    for i in (0..=8).rev() {
        p.push((-1, i))
    }
    let runs = (0..p.len())
        .filter(|&i| {
            occupied.contains_key(&p[i]) && !occupied.contains_key(&p[(i + p.len() - 1) % p.len()])
        })
        .count();
    let mut filled = 0;
    for i in 0..9 {
        for q in [(i, -1), (i, 9), (-1, i), (9, i)] {
            filled += occupied.contains_key(&q) as i32
        }
    }
    (runs, filled as f64 / 36.0)
}
fn lean(cells: &[Cell]) -> f64 {
    let (mut x, mut y, mut mass) = (0.0, 0.0, 0.0);
    for c in cells.iter().filter(|c| c.index >= 0) {
        let a = (c.n * c.n) as f64;
        x += a * (c.x as f64 + c.n as f64 / 2.0 - 4.5);
        y += a * (c.y as f64 + c.n as f64 / 2.0 - 4.5);
        mass += a
    }
    if mass > 0.0 {
        (x * x + y * y).sqrt() / mass / 9.0
    } else {
        0.0
    }
}
fn candidates(
    occupied: &mut HashMap<(i32, i32), i32>,
    cells: &[Cell],
    old: Cell,
    n: i32,
    rank: i32,
    room: Option<(i32, i32, i32, i32)>,
    arrival: Option<char>,
) -> Vec<OptionPlace> {
    let b = box_of(cells);
    let need = (n + 1) / 2;
    let mut all = vec![];
    for cx in b.x0 - n..=b.x1 {
        for cy in b.y0 - n..=b.y1 {
            if !inside(room, cx, cy, n)
                || arrival.is_some_and(|s| side_of(cx, cy, n) != Some(s))
                || (cx..cx + n).any(|x| (cy..cy + n).any(|y| occupied.contains_key(&(x, y))))
            {
                continue;
            }
            let (mut contact, mut big, mut line) = (0, 0, 0);
            let (mut sideways, mut upright) = (false, false);
            let mut neighbours = HashSet::new();
            for i in 0..n {
                for (x, y, across) in [
                    (cx - 1, cy + i, true),
                    (cx + n, cy + i, true),
                    (cx + i, cy - 1, false),
                    (cx + i, cy + n, false),
                ] {
                    if let Some(&owner) = occupied.get(&(x, y)) {
                        contact += 1;
                        neighbours.insert(owner);
                        if owner == -1 {
                            big += 1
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
            if after.w().max(after.h())
                > max_span(
                    cells
                        .iter()
                        .map(|c| c.index)
                        .max()
                        .unwrap_or(rank)
                        .max(rank),
                )
            {
                continue;
            }
            for owner in neighbours {
                if owner < 0 {
                    continue;
                }
                let Some(u) = cells.iter().find(|c| c.index == owner) else {
                    continue;
                };
                let across = u.x + u.n == cx || cx + n == u.x;
                let along = u.y + u.n == cy || cy + n == u.y;
                if across && (u.y == cy || u.y + u.n == cy + n) {
                    line += 1
                }
                if along && (u.x == cx || u.x + u.n == cy + n) {
                    line += 1
                }
            }
            let (mx, my) = (cx as f64 + n as f64 / 2.0, cy as f64 + n as f64 / 2.0);
            let (gx, gy) = (mx - 4.5, my - 4.5);
            let drift = ((mx - old.x as f64 - old.n as f64 / 2.0).powi(2)
                + (my - old.y as f64 - old.n as f64 / 2.0).powi(2))
            .sqrt();
            let gravity = (gx * gx + gy * gy).sqrt();
            let score = if arrival.is_some() {
                -0.8 * contact as f64 / n as f64
                    - 0.6 * (sideways && upright) as i32 as f64
                    - 0.9 * (big >= need) as i32 as f64
                    + 0.25 * gravity / 9.0 * 4.0
                    + 0.3 * line as f64
                    + 1.5 * (after.w() * after.h() - b.w() * b.h()) as f64 / 81.0
            } else {
                0.6 * drift + 0.35 * gravity
                    - 0.8 * contact as f64 / n as f64
                    - 0.6 * (sideways && upright) as i32 as f64
                    + 0.3 * line as f64
                    + 1.5 * (after.w() * after.h() - b.w() * b.h()) as f64 / 81.0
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
    let mut best = f64::INFINITY;
    for (i, mut option) in all.into_iter().enumerate() {
        if arrival.is_some() {
            if kept.len() >= 14 {
                break;
            }
        } else if i >= 24 || option.score >= best {
            break;
        }
        let cell = Cell {
            x: option.x,
            y: option.y,
            n,
            index: rank,
        };
        occupy(occupied, cell);
        let mut with = cells.to_vec();
        with.push(cell);
        let after = box_of(&with);
        let (mut holes, mut crevices) = (0, 0);
        for j in -1..=n {
            for (x, y) in [
                (cell.x + j, cell.y - 1),
                (cell.x + j, cell.y + n),
                (cell.x - 1, cell.y + j),
                (cell.x + n, cell.y + j),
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
        let (runs, fill) = ring(occupied);
        let shape = if arrival.is_some() {
            0.8 * runs.saturating_sub(2) as f64 + 2.5 * (fill - 0.62).max(0.0) + 4.0 * lean(&with)
        } else {
            0.0
        };
        vacate(occupied, cell);
        if holes > 0 {
            continue;
        }
        option.score += 1.2 * crevices as f64 + shape;
        if arrival.is_some() {
            kept.push(option)
        } else if option.score < best {
            best = option.score;
            kept.clear();
            kept.push(option)
        }
    }
    kept.sort_by(|a, b| a.score.total_cmp(&b.score));
    kept
}
fn nearest(
    occupied: &mut HashMap<(i32, i32), i32>,
    cells: &[Cell],
    old: Cell,
    n: i32,
    rank: i32,
    room: Option<(i32, i32, i32, i32)>,
) -> Option<Cell> {
    candidates(occupied, cells, old, n, rank, room, None)
        .first()
        .map(|o| Cell {
            x: o.x,
            y: o.y,
            n,
            index: rank,
        })
}
fn arrive(
    occupied: &mut HashMap<(i32, i32), i32>,
    cells: &[Cell],
    n: i32,
    side: char,
    random: &mut Random,
    room: Option<(i32, i32, i32, i32)>,
) -> Option<Cell> {
    let kept = candidates(occupied, cells, cells[0], n, 0, room, Some(side));
    let low = kept.first()?.score;
    let weights: Vec<_> = kept
        .iter()
        .map(|o| (-(o.score - low) / 0.42).exp())
        .collect();
    let mut roll = random.next() * weights.iter().sum::<f64>();
    let mut chosen = kept[0];
    for (o, w) in kept.iter().zip(weights) {
        roll -= w;
        if roll <= 0.0 {
            chosen = *o;
            break;
        }
    }
    Some(Cell {
        x: chosen.x,
        y: chosen.y,
        n,
        index: 0,
    })
}
fn loose(cells: &[Cell]) -> Vec<Cell> {
    let mut occupied = HashSet::new();
    for c in cells {
        for x in c.x..c.x + c.n {
            for y in c.y..c.y + c.n {
                occupied.insert((x, y));
            }
        }
    }
    let mut seen = HashSet::from([(0, 0)]);
    let mut stack = vec![(0, 0)];
    while let Some((x, y)) = stack.pop() {
        for (dx, dy) in STEPS {
            let q = (x + dx, y + dy);
            if occupied.contains(&q) && seen.insert(q) {
                stack.push(q)
            }
        }
    }
    cells
        .iter()
        .copied()
        .filter(|c| !seen.contains(&(c.x, c.y)))
        .collect()
}
fn hole(occupied: &HashMap<(i32, i32), i32>, cells: &[Cell]) -> Option<(i32, i32)> {
    let b = box_of(cells);
    for x in b.x0..b.x1 {
        for y in b.y0..b.y1 {
            if !occupied.contains_key(&(x, y)) && enclosed(occupied, b, x, y) {
                return Some((x, y));
            }
        }
    }
    None
}
fn around(occupied: &HashMap<(i32, i32), i32>, cells: &[Cell], start: (i32, i32)) -> Vec<Cell> {
    let b = box_of(cells);
    let mut seen = HashSet::from([start]);
    let mut stack = vec![start];
    let mut owners = HashSet::new();
    while let Some((x, y)) = stack.pop() {
        for (dx, dy) in STEPS {
            let q = (x + dx, y + dy);
            if let Some(&owner) = occupied.get(&q) {
                if owner >= 0 {
                    owners.insert(owner);
                }
                continue;
            }
            if q.0 < b.x0 || q.1 < b.y0 || q.0 >= b.x1 || q.1 >= b.y1 || !seen.insert(q) {
                continue;
            }
            stack.push(q)
        }
    }
    let mut v: Vec<_> = cells
        .iter()
        .copied()
        .filter(|c| owners.contains(&c.index))
        .collect();
    v.sort_by_key(|c| -c.index);
    v
}
fn put(
    occupied: &mut HashMap<(i32, i32), i32>,
    cells: &mut Vec<Cell>,
    sizes: &mut Vec<i32>,
    cell: Cell,
) {
    cells.push(cell);
    occupy(occupied, cell);
    if let Some(i) = sizes.iter().position(|n| *n == cell.n) {
        sizes.remove(i);
    }
}
fn lift(
    occupied: &mut HashMap<(i32, i32), i32>,
    cells: &mut Vec<Cell>,
    sizes: &mut Vec<i32>,
    cell: Cell,
) {
    vacate(occupied, cell);
    cells.retain(|c| c.index != cell.index);
    sizes.push(cell.n);
}
fn drop_near(
    occupied: &mut HashMap<(i32, i32), i32>,
    cells: &mut Vec<Cell>,
    sizes: &mut Vec<i32>,
    cell: Cell,
    room: Option<(i32, i32, i32, i32)>,
) {
    for n in (2..=cell.n).rev() {
        if let Some(found) = nearest(occupied, cells, cell, n, cell.index, room) {
            put(occupied, cells, sizes, found);
            return;
        }
    }
}
fn reflow(
    olds: &[Option<Slot>],
    profile: &[i32],
    opening: &[Slot],
    random: &mut Random,
    room: Option<(i32, i32, i32, i32)>,
) -> Vec<Slot> {
    let mut occupied = HashMap::new();
    let mut cells = vec![Cell {
        x: 0,
        y: 0,
        n: 9,
        index: -1,
    }];
    occupy(&mut occupied, cells[0]);
    for rank in 0..olds.len() {
        let mut placed = None;
        if rank == 0 && olds[0].is_none() {
            let n = profile[0];
            let side = ['l', 'r', 't', 'b'][(random.next() * 4.0) as usize];
            let need = (n + 1) / 2;
            let mut spots = vec![];
            for v in need - n..=9 - need {
                let (x, y) = match side {
                    'l' => (-n, v),
                    'r' => (9, v),
                    't' => (v, -n),
                    _ => (v, 9),
                };
                if inside(room, x, y, n) {
                    spots.push((x, y))
                }
            }
            if !spots.is_empty() {
                let (x, y) = spots[(random.next() * spots.len() as f64) as usize];
                placed = Some(Cell { x, y, n, index: 0 })
            }
        }
        let old = olds[rank].map(cell_of).unwrap_or(if rank == 0 {
            cells[0]
        } else {
            cell_of(opening[rank + 1])
        });
        for n in (2..=profile[rank]).rev() {
            if placed.is_some() {
                break;
            }
            placed = nearest(&mut occupied, &cells, old, n, rank as i32, room)
        }
        let Some(c) = placed else { break };
        cells.push(c);
        occupy(&mut occupied, c)
    }
    slots(&cells)
}
pub fn replace(
    olds: &[Option<Slot>],
    opening: &[Slot],
    seed: u32,
    step: u32,
    room: Option<(i32, i32, i32, i32)>,
    freed: &[Slot],
) -> Vec<Slot> {
    let mut profile: Vec<_> = opening
        .iter()
        .skip(1)
        .map(|s| (s.side + SEAM) / PITCH)
        .collect();
    profile.sort_by(|a, b| b.cmp(a));
    let mut sizes = profile.clone();
    let mut random = Random(seed.wrapping_mul(7919).wrapping_add(step.wrapping_mul(31)));
    let mut occupied = HashMap::new();
    let mut cells = vec![Cell {
        x: 0,
        y: 0,
        n: 9,
        index: -1,
    }];
    occupy(&mut occupied, cells[0]);
    for (rank, old) in olds.iter().enumerate() {
        if let Some(old) = old {
            let c = Cell {
                index: rank as i32,
                ..cell_of(*old)
            };
            put(&mut occupied, &mut cells, &mut sizes, c)
        }
    }
    for _ in 0..4 {
        let mut hanging = loose(&cells);
        hanging.sort_by_key(|c| c.index);
        if !hanging.is_empty() {
            for c in hanging {
                lift(&mut occupied, &mut cells, &mut sizes, c);
                drop_near(&mut occupied, &mut cells, &mut sizes, c, room)
            }
            continue;
        }
        let Some(pocket) = hole(&occupied, &cells) else {
            break;
        };
        let mut opened = None;
        for c in around(&occupied, &cells, pocket) {
            lift(&mut occupied, &mut cells, &mut sizes, c);
            if !enclosed(&occupied, box_of(&cells), pocket.0, pocket.1) {
                opened = Some(c);
                break;
            }
            put(&mut occupied, &mut cells, &mut sizes, c)
        }
        if let Some(c) = opened {
            drop_near(&mut occupied, &mut cells, &mut sizes, c, room)
        } else {
            break;
        }
    }
    if !olds.is_empty() && olds[0].is_none() {
        let n = sizes
            .iter()
            .copied()
            .max()
            .unwrap_or(*profile.last().unwrap_or(&2));
        let drawn = (random.next() * 4.0) as usize;
        let mut placed = None;
        for turn in 0..4 {
            for m in (2..=n).rev() {
                placed = arrive(
                    &mut occupied,
                    &cells,
                    m,
                    ['l', 't', 'r', 'b'][(drawn + turn) % 4],
                    &mut random,
                    room,
                );
                if placed.is_some() {
                    break;
                }
            }
            if placed.is_some() {
                break;
            }
        }
        if let Some(c) = placed {
            put(&mut occupied, &mut cells, &mut sizes, c)
        }
    }
    let mut spare = freed.iter();
    for rank in 1..olds.len() {
        if olds[rank].is_some() {
            continue;
        }
        let from = spare
            .next()
            .copied()
            .or_else(|| opening.get(rank + 1).copied())
            .map(cell_of)
            .unwrap_or(cells[0]);
        let largest = sizes
            .iter()
            .copied()
            .max()
            .unwrap_or(*profile.last().unwrap_or(&2));
        for n in (2..=largest).rev() {
            if let Some(c) = nearest(&mut occupied, &cells, from, n, rank as i32, room) {
                put(&mut occupied, &mut cells, &mut sizes, c);
                break;
            }
        }
    }
    let missing = olds.iter().enumerate().any(|(rank, old)| {
        (old.is_some() || rank == 0) && !cells.iter().any(|c| c.index == rank as i32)
    });
    if missing || hole(&occupied, &cells).is_some() || !loose(&cells).is_empty() {
        return reflow(olds, &profile, opening, &mut random, room);
    }
    slots(&cells)
}
#[cfg(test)]
mod replacement_tests {
    use super::*;
    #[test]
    fn replacing_a_clicked_cover_keeps_all_24_cards_without_overlap() {
        let opening = create_with_count(42, 24);
        let old: Vec<_> = std::iter::once(None)
            .chain(opening.iter().skip(1).take(23).copied().map(Some))
            .collect();
        let next = replace(&old, &opening, 42, 1, None, &opening[24..]);
        assert_eq!(next.len(), 25);
        for (i, a) in next.iter().enumerate() {
            for b in &next[..i] {
                assert!(
                    a.x + a.side <= b.x
                        || b.x + b.side <= a.x
                        || a.y + a.side <= b.y
                        || b.y + b.side <= a.y
                );
            }
        }
    }
    #[test]
    fn replacement_keeps_unaffected_song_positions_and_stays_joined() {
        let opening = create(42);
        let old: Vec<_> = std::iter::once(None)
            .chain(opening.iter().skip(1).take(7).copied().map(Some))
            .collect();
        let next = replace(&old, &opening, 42, 1, None, &opening[8..]);
        assert_eq!(next.len(), 9);
        let mut occupied = HashMap::new();
        let cells: Vec<_> = next.iter().map(|s| cell_of(*s)).collect();
        for c in &cells {
            occupy(&mut occupied, *c)
        }
        assert!(loose(&cells).is_empty());
        assert!(hole(&occupied, &cells).is_none());
        assert!(
            next.iter()
                .skip(1)
                .filter(|s| s.index > 0
                    && old[s.index as usize]
                        .is_some_and(|o| o.x == s.x && o.y == s.y && o.side == s.side))
                .count()
                >= 3
        );
    }
}
