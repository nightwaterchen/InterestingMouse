use super::PointerFrame;
use super::{models::smooth, CursorKind};
use crate::platform::Canvas;
use std::sync::OnceLock;
mod designed;
pub const ARROW: [(f32, f32); 7] = [
    (0.0, 0.0),
    (1.0, 31.0),
    (8.2, 24.2),
    (14.6, 38.4),
    (21.4, 35.3),
    (15.0, 21.4),
    (26.1, 21.1),
];
#[derive(Clone)]
pub(super) struct Snapshot {
    pub points: Vec<(f32, f32)>,
    shadow: (f32, f32),
    loading: f64,
    hand: f64,
    separator: f64,
    link: f64,
}
pub(super) struct GrabSource {
    snapshot: Snapshot,
    shift: usize,
    reversed: bool,
}
pub fn native_arrow(angle: f64, scale: f64, palette: [u32; 3]) -> Result<PointerFrame, String> {
    let snapshot = snapshot(CursorKind::Normal, 0., angle, 0., 0., 0., 1.).unwrap();
    render_snapshot(&snapshot, false, 0., 0., scale, palette)
}
pub fn native_vector(
    kind: CursorKind,
    progress: f64,
    angle: f64,
    axis: f64,
    loading: f64,
    closure: f64,
    link_scale: f64,
    scale: f64,
    palette: [u32; 3],
) -> Result<Option<PointerFrame>, String> {
    if matches!(
        kind,
        CursorKind::Cross
            | CursorKind::Help
            | CursorKind::No
            | CursorKind::UpArrow
            | CursorKind::Handwriting
            | CursorKind::LocationSelect
            | CursorKind::PersonSelect
            | CursorKind::Magnifier
    ) {
        return designed::render(kind, progress, angle, link_scale, scale, palette).map(Some);
    }
    let Some(snapshot) = snapshot(kind, progress, angle, axis, loading, closure, link_scale) else {
        return Ok(None);
    };
    render_snapshot(&snapshot, kind.is_grab(), progress, closure, scale, palette).map(Some)
}
pub(super) fn snapshot(
    kind: CursorKind,
    progress: f64,
    angle: f64,
    axis: f64,
    loading: f64,
    closure: f64,
    link_scale: f64,
) -> Option<Snapshot> {
    if kind != CursorKind::Normal
        && !matches!(
            kind,
            CursorKind::Text | CursorKind::Busy | CursorKind::BackgroundBusy
        )
        && !kind.is_axis()
        && !kind.is_link()
        && !kind.is_grab()
    {
        return None;
    }
    let rotation = angle - (-36.85_f64).atan2(-18.0);
    let arrow = subdivide(&rotate(&ARROW, rotation), 12);
    if kind == CursorKind::Normal || progress <= 0.0001 {
        return Some(Snapshot {
            points: arrow,
            shadow: rotate(&[(1.2, 1.8)], rotation)[0],
            loading: 0.,
            hand: 0.,
            separator: 0.,
            link: link_scale,
        });
    }
    let collapse = if kind.is_link() || kind.is_grab() {
        smooth(progress)
    } else {
        smooth(phase(progress, 0., 0.32))
    };
    let mut source = arrow;
    let target = if kind == CursorKind::Text {
        subdivide(&text_points(progress), 7)
    } else if kind.is_axis() {
        subdivide(
            &axis_points(
                progress,
                axis,
                matches!(kind, CursorKind::SplitWe | CursorKind::SplitNs),
            ),
            if matches!(kind, CursorKind::SplitWe | CursorKind::SplitNs) {
                4
            } else {
                7
            },
        )
    } else if kind.is_loading() {
        loading_points(progress, loading, 84)
    } else if kind.is_link() {
        resample(&link_points(link_scale), 84)
    } else {
        source = resample(&source, 119);
        align(&source, &super::grab_geometry::points(closure, false))
    };
    let mut points: Vec<_> = source
        .iter()
        .zip(&target)
        .map(|(&(x, y), &(xx, yy))| {
            (
                (x as f64 + (xx - x) as f64 * collapse) as f32,
                (y as f64 + (yy - y) as f64 * collapse) as f32,
            )
        })
        .collect();
    if kind.is_grab() {
        untangle(&mut points);
        stabilize(&source, &target, &mut points, collapse);
    }
    Some(Snapshot {
        points,
        shadow: rotate(&[(1.2, 1.8)], rotation * (1. - collapse))[0],
        loading: if kind.is_loading() {
            smooth(phase(progress, 0.02, 0.24))
        } else {
            0.
        },
        hand: if kind.is_grab() { smooth(progress) } else { 0. },
        separator: if kind.is_link() {
            smooth(phase(progress, 0.72, 1.))
        } else {
            0.
        },
        link: link_scale,
    })
}
pub(super) fn capture_grab(snapshot: &Snapshot, closure: f64) -> Option<GrabSource> {
    if intersection_count(&snapshot.points, usize::MAX) != 0 {
        return None;
    }
    let source = resample(&snapshot.points, 119);
    let target = resample(&super::grab_geometry::points(closure, false), 119);
    let (shift, reversed) = alignment(&source, &target, true);
    Some(GrabSource {
        snapshot: snapshot.clone(),
        shift,
        reversed,
    })
}
pub(super) fn direct_grab(source: &GrabSource, amount: f64, closure: f64) -> Snapshot {
    let t = amount.clamp(0., 1.);
    let points = if t <= 0.0001 {
        source.snapshot.points.clone()
    } else {
        let from = resample(&source.snapshot.points, 119);
        let target = resample(&super::grab_geometry::points(closure, false), 119);
        let target = apply_alignment(&target, source.shift, source.reversed);
        let mut p: Vec<_> = from
            .iter()
            .zip(&target)
            .map(|(&(x, y), &(xx, yy))| {
                (
                    (x as f64 + (xx - x) as f64 * t) as f32,
                    (y as f64 + (yy - y) as f64 * t) as f32,
                )
            })
            .collect();
        untangle(&mut p);
        stabilize(&from, &target, &mut p, t);
        p
    };
    Snapshot {
        points,
        shadow: (
            lerp(source.snapshot.shadow.0 as f64, 1.2, t) as f32,
            lerp(source.snapshot.shadow.1 as f64, 1.8, t) as f32,
        ),
        loading: lerp(source.snapshot.loading, 0., t),
        hand: lerp(source.snapshot.hand, 1., smooth(t)),
        separator: source.snapshot.separator * (1. - smooth(phase(t, 0., 0.3))),
        link: source.snapshot.link,
    }
}
pub(super) fn render_snapshot(
    snapshot: &Snapshot,
    grab: bool,
    progress: f64,
    closure: f64,
    scale: f64,
    palette: [u32; 3],
) -> Result<PointerFrame, String> {
    let hot = (45.69405 * scale + 3.).ceil() as i32;
    let side = (hot * 2 + 1) as u32;
    let mut canvas = Canvas::new(side, side)?;
    canvas.set_pen_unit(0);
    canvas.set_compositing_quality(2);
    canvas.with_transform(hot as f32, hot as f32, scale as f32, scale as f32, |c| {
        let body = &snapshot.points;
        let alpha = (255. * (1. - snapshot.loading)).round_ties_even() as u32;
        let shadow = (52. * (1. - snapshot.loading)).round_ties_even() as u32;
        if shadow > 0 {
            let shade: Vec<_> = body
                .iter()
                .map(|&(x, y)| (x + snapshot.shadow.0, y + snapshot.shadow.1))
                .collect();
            c.polygon_winding(&shade, shadow << 24, None)
        }
        let mut rgb = 0;
        for shift in [0, 8, 16] {
            let a = (palette[0] >> shift) & 255;
            let b = (palette[2] >> shift) & 255;
            rgb |= ((a as f64 + (b as f64 - a as f64) * snapshot.loading).round_ties_even() as u32)
                << shift;
        }
        c.polygon_winding(body, 0xff000000 | rgb, None);
        let width = 2.6 + (1.95 - 2.6) * snapshot.hand;
        if alpha > 0 {
            c.polygon_winding(body, alpha << 24 | palette[1], Some(width as f32));
            if snapshot.separator > 0.0001 {
                for (x, a, b) in [
                    (8.953, 7.48, 10.415),
                    (11.630, 8.15, 10.875),
                    (14.306, 8.82, 11.185),
                ] {
                    let xx = (x - 7.615) * 2. * snapshot.link;
                    let yy = (a - 0.630) * 2. * snapshot.link;
                    let y2 = (b - 0.630) * 2. * snapshot.link;
                    c.line(
                        xx as f32,
                        yy as f32,
                        xx as f32,
                        y2 as f32,
                        ((alpha as f64 * snapshot.separator).round_ties_even() as u32) << 24
                            | palette[1],
                        1.45,
                    );
                }
            }
            if grab {
                let thumb = smooth(phase(closure, 0.66, 0.82));
                let visibility =
                    smooth(phase(progress, 0.55, 1.)) * smooth(phase(thumb, 0.08, 0.70));
                let crease = super::grab_geometry::points(closure, true);
                if visibility > 0. && crease.len() == 4 {
                    c.path(
                        &[
                            0.,
                            crease[0].0,
                            crease[0].1,
                            2.,
                            crease[1].0,
                            crease[1].1,
                            crease[2].0,
                            crease[2].1,
                            crease[3].0,
                            crease[3].1,
                        ],
                        0.,
                        0.,
                        1.,
                        ((alpha as f64 * visibility).round_ties_even() as u32) << 24 | palette[1],
                        Some((2.6 + (1.95 - 2.6) * smooth(progress)) as f32 * 0.70),
                    );
                }
            }
        }
    });
    Ok(PointerFrame {
        width: side,
        height: side,
        pixels: canvas.into_pixels(),
        hotspot_x: hot,
        hotspot_y: hot,
    })
}
fn phase(p: f64, start: f64, end: f64) -> f64 {
    ((p - start) / (end - start).max(0.0001)).clamp(0.0, 1.0)
}
fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}
fn rotate(points: &[(f32, f32)], angle: f64) -> Vec<(f32, f32)> {
    let (s, c) = angle.sin_cos();
    points
        .iter()
        .map(|&(x, y)| {
            (
                (x as f64 * c - y as f64 * s) as f32,
                (x as f64 * s + y as f64 * c) as f32,
            )
        })
        .collect()
}
fn subdivide(points: &[(f32, f32)], count: usize) -> Vec<(f32, f32)> {
    (0..points.len())
        .flat_map(|i| {
            let a = points[i];
            let b = points[(i + 1) % points.len()];
            (0..count).map(move |n| {
                let t = n as f32 / count as f32;
                (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
            })
        })
        .collect()
}
fn resample(points: &[(f32, f32)], count: usize) -> Vec<(f32, f32)> {
    let lengths: Vec<_> = (0..points.len())
        .map(|i| {
            let a = points[i];
            let b = points[(i + 1) % points.len()];
            (b.0 - a.0).hypot(b.1 - a.1)
        })
        .collect();
    let perimeter = lengths.iter().sum::<f32>();
    if perimeter <= 0.0001 {
        return vec![points[0]; count];
    }
    let (mut edge, mut start) = (0, 0.0);
    (0..count)
        .map(|i| {
            let distance = perimeter * i as f32 / count as f32;
            while edge < lengths.len() - 1 && distance > start + lengths[edge] {
                start += lengths[edge];
                edge += 1
            }
            let a = points[edge];
            let b = points[(edge + 1) % points.len()];
            let t = if lengths[edge] <= 0.0001 {
                0.0
            } else {
                (distance - start) / lengths[edge]
            };
            (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
        })
        .collect()
}
fn text_points(p: f64) -> Vec<(f32, f32)> {
    let stem = smooth(phase(p, 0.25, 0.68));
    let cap = smooth(phase(p, 0.50, 0.82));
    let wave = (std::f64::consts::PI * phase(p, 0.82, 1.0)).sin();
    let overshoot = 1.0 + 0.03 * wave * wave;
    let height = lerp(4.0, 36.0, stem) * overshoot;
    let width = lerp(2.4, 3.8, stem);
    let cap_width = lerp(width, 22.0, cap) * overshoot;
    let thickness = lerp(1.8, 3.8, cap).min(height / 2.0);
    let (h, s, c) = (height / 2.0, width / 2.0, cap_width / 2.0);
    [
        (-c, -h),
        (c, -h),
        (c, -h + thickness),
        (s, -h + thickness),
        (s, h - thickness),
        (c, h - thickness),
        (c, h),
        (-c, h),
        (-c, h - thickness),
        (-s, h - thickness),
        (-s, -h + thickness),
        (-c, -h + thickness),
    ]
    .map(|(x, y)| (x as f32, y as f32))
    .to_vec()
}
fn axis_points(p: f64, axis: f64, split: bool) -> Vec<(f32, f32)> {
    let shaft = smooth(phase(p, 0.25, 0.68));
    let detail = smooth(phase(p, 0.50, 0.82));
    let wave = (std::f64::consts::PI * phase(p, 0.82, 1.0)).sin();
    let over = 1.0 + 0.03 * wave * wave;
    let h = lerp(4.0, 36.0, shaft) * over / 2.0;
    let s = lerp(2.4, 4.6, shaft) / 2.0;
    let head = lerp(0.0, 9.5, detail).min((h - s).max(0.0));
    let w = lerp(s, 7.2, detail) * over;
    let (l, r) = (-h + head, h - head);
    let points = if split {
        let dh = lerp(s, 8.2, detail) * over;
        let dw = lerp(s, 2.0, detail);
        let lm = lerp(l, -dw, 0.5);
        vec![
            (-h, 0.0),
            (l, -w),
            (l, -s),
            (lm, -s),
            (-dw, -s),
            (-dw, -dh),
            (0.0, -dh),
            (dw, -dh),
            (dw, -s),
            (r, -s),
            (r, -w),
            (h, 0.0),
            (r, w),
            (r, s),
            (dw, s),
            (dw, dh),
            (0.0, dh),
            (-dw, dh),
            (-dw, s),
            (l, s),
            (l, w),
        ]
    } else {
        vec![
            (-h, 0.0),
            (l, -w),
            (l, -s),
            (0.0, -s),
            (r, -s),
            (r, -w),
            (h, 0.0),
            (r, w),
            (r, s),
            (0.0, s),
            (l, s),
            (l, w),
        ]
    };
    rotate(
        &points
            .into_iter()
            .map(|(x, y)| (x as f32, y as f32))
            .collect::<Vec<_>>(),
        axis,
    )
}
fn loading_points(p: f64, rotation: f64, count: usize) -> Vec<(f32, f32)> {
    let formation = smooth(phase(p, 0.16, 0.88));
    let radius = lerp(2.4, 15.8, formation);
    let width = lerp(1.2, 2.2, formation);
    let sweep = lerp(
        12.0,
        lerp(20.0, 136.0, 0.5 + 0.5 * rotation.cos()),
        formation,
    );
    let end = -16.0 + rotation.to_degrees() * 2.0;
    let start = end - sweep;
    let caps = (count / 8).max(2);
    let arc = (count - caps * 2) / 2;
    let circle = |r: f64, d: f64| {
        let (s, c) = d.to_radians().sin_cos();
        ((r * c) as f32, (r * s) as f32)
    };
    let cap = |degrees: f64, cap_degrees: f64| {
        let (s, c) = degrees.to_radians().sin_cos();
        let (cs, cc) = cap_degrees.to_radians().sin_cos();
        (
            (radius * c + width * (cc * c - cs * s)) as f32,
            (radius * s + width * (cc * s + cs * c)) as f32,
        )
    };
    let mut out = vec![];
    for i in 0..arc {
        out.push(circle(
            radius + width,
            start + sweep * i as f64 / (arc - 1) as f64,
        ))
    }
    for i in 0..caps {
        out.push(cap(end, 180.0 * (i + 1) as f64 / (caps + 1) as f64))
    }
    for i in 0..arc {
        out.push(circle(
            (radius - width).max(0.8),
            end - sweep * i as f64 / (arc - 1) as f64,
        ))
    }
    for i in 0..caps {
        out.push(cap(
            start,
            180.0 + 180.0 * (i + 1) as f64 / (caps + 1) as f64,
        ))
    }
    out
}
fn link_points(scale: f64) -> Vec<(f32, f32)> {
    static DATA: OnceLock<Vec<(f32, f32)>> = OnceLock::new();
    DATA.get_or_init(|| {
        let v: serde_json::Value =
            serde_json::from_str(include_str!("../../assets/pointer/geometry.json")).unwrap();
        v["link"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| (p[0].as_f64().unwrap() as f32, p[1].as_f64().unwrap() as f32))
            .collect()
    })
    .iter()
    .map(|&(x, y)| {
        (
            x * scale.clamp(0.90, 1.06) as f32,
            y * scale.clamp(0.90, 1.06) as f32,
        )
    })
    .collect()
}
fn area(p: &[(f32, f32)]) -> f32 {
    p.iter()
        .enumerate()
        .map(|(i, &(x, y))| {
            let b = p[(i + 1) % p.len()];
            x * b.1 - b.0 * y
        })
        .sum::<f32>()
        / 2.0
}
fn apply_alignment(target: &[(f32, f32)], shift: usize, reversed: bool) -> Vec<(f32, f32)> {
    let n = target.len();
    (0..n)
        .map(|i| {
            target[if reversed {
                (shift + n - i) % n
            } else {
                (shift + i) % n
            }]
        })
        .collect()
}
fn alignment(source: &[(f32, f32)], target: &[(f32, f32)], minimize: bool) -> (usize, bool) {
    let n = target.len();
    let reversed = area(source).signum() != area(target).signum();
    let mut costs: Vec<_> = (0..n)
        .map(|shift| {
            let mut cost = 0.;
            for i in 0..n {
                let j = if reversed {
                    (shift + n - i) % n
                } else {
                    (shift + i) % n
                };
                let a = source[i];
                let b = target[j];
                cost += ((a.0 - b.0) * (a.0 - b.0) + (a.1 - b.1) * (a.1 - b.1)) as f64;
            }
            (shift, cost)
        })
        .collect();
    costs.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
    if !minimize {
        return (costs[0].0, reversed);
    }
    let mut best = costs[0].0;
    let mut best_count = usize::MAX;
    for (shift, _) in costs {
        let target = apply_alignment(target, shift, reversed);
        let mut count = 0;
        for t in [0.25f32, 0.5, 0.75] {
            let p: Vec<_> = source
                .iter()
                .zip(&target)
                .map(|(&(x, y), &(xx, yy))| (x + (xx - x) * t, y + (yy - y) * t))
                .collect();
            count += intersection_count(&p, best_count.saturating_sub(count));
            if count >= best_count {
                break;
            }
        }
        if count < best_count {
            best_count = count;
            best = shift;
            if count == 0 {
                break;
            }
        }
    }
    (best, reversed)
}
fn align(source: &[(f32, f32)], target: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let (shift, reversed) = alignment(source, target, false);
    apply_alignment(target, shift, reversed)
}
fn intersection_count(p: &[(f32, f32)], limit: usize) -> usize {
    let n = p.len();
    let mut count = 0;
    for i in 0..n {
        let a = p[i];
        let b = p[(i + 1) % n];
        if (a.0 - b.0).powi(2) + (a.1 - b.1).powi(2) <= 0.000001 {
            continue;
        }
        for j in i + 2..n {
            if i == 0 && j + 1 == n {
                continue;
            }
            let c = p[j];
            let d = p[(j + 1) % n];
            if (c.0 - d.0).powi(2) + (c.1 - d.1).powi(2) <= 0.000001 {
                continue;
            }
            if intersects(a, b, c, d) {
                count += 1;
                if count >= limit {
                    return count;
                }
            }
        }
    }
    count
}
fn cross(a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> f32 {
    (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
}
fn intersects(a: (f32, f32), b: (f32, f32), c: (f32, f32), d: (f32, f32)) -> bool {
    cross(a, b, c) * cross(a, b, d) < -0.00001 && cross(c, d, a) * cross(c, d, b) < -0.00001
}
fn untangle(p: &mut [(f32, f32)]) {
    let n = p.len();
    for _ in 0..n * n {
        let mut found = None;
        'search: for i in 0..n {
            for j in i + 2..n {
                if i == 0 && j + 1 == n {
                    continue;
                }
                if intersects(p[i], p[(i + 1) % n], p[j], p[(j + 1) % n]) {
                    found = Some((i + 1, j));
                    break 'search;
                }
            }
        }
        if let Some((i, j)) = found {
            p[i..=j].reverse()
        } else {
            return;
        }
    }
}
fn bounds(p: &[(f32, f32)]) -> [f32; 4] {
    p.iter().fold(
        [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ],
        |b, &(x, y)| [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)],
    )
}
fn stabilize(a: &[(f32, f32)], b: &[(f32, f32)], p: &mut [(f32, f32)], t: f64) {
    if t <= 0.0001 || t >= 0.9999 {
        return;
    }
    let a = bounds(a);
    let b = bounds(b);
    let c = bounds(p);
    if c[2] - c[0] <= 0.0001 || c[3] - c[1] <= 0.0001 {
        return;
    }
    let tx = lerp(
        ((a[0] + a[2]) / 2.0) as f64,
        ((b[0] + b[2]) / 2.0) as f64,
        t,
    );
    let ty = lerp(
        ((a[1] + a[3]) / 2.0) as f64,
        ((b[1] + b[3]) / 2.0) as f64,
        t,
    );
    let sx = lerp((a[2] - a[0]) as f64, (b[2] - b[0]) as f64, t) / (c[2] - c[0]) as f64;
    let sy = lerp((a[3] - a[1]) as f64, (b[3] - b[1]) as f64, t) / (c[3] - c[1]) as f64;
    for v in p {
        v.0 = (tx + (v.0 - (c[0] + c[2]) / 2.0) as f64 * sx) as f32;
        v.1 = (ty + (v.1 - (c[1] + c[3]) / 2.0) as f64 * sy) as f32;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn direct_grab_contours_and_final_dpi_drawing_match_original() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/pointer");
        let cases: serde_json::Value = serde_json::from_str(include_str!(
            "../../assets/pointer/direct-grab-reference.json"
        ))
        .unwrap();
        for row in cases.as_array().unwrap() {
            let kind = CursorKind::from_index(row["kind"].as_u64().unwrap() as usize).unwrap();
            let initial = snapshot(
                kind,
                0.63,
                1.2,
                std::f64::consts::FRAC_PI_4,
                1.2,
                0.417,
                1.025,
            )
            .unwrap();
            let source = capture_grab(&initial, 0.731).expect("source-simple contour");
            let amount = row["amount"].as_f64().unwrap();
            let frame = direct_grab(&source, amount, 0.731);
            let points = row["points"].as_array().unwrap();
            assert_eq!(frame.points.len(), points.len());
            for (i, (&(x, y), expected)) in frame.points.iter().zip(points).enumerate() {
                let ex = expected[0].as_f64().unwrap();
                let ey = expected[1].as_f64().unwrap();
                assert!(
                    (x as f64 - ex).abs() < 0.002 && (y as f64 - ey).abs() < 0.002,
                    "{kind:?} amount{amount} point{i}: ({x},{y}) != ({ex},{ey})"
                );
            }
            let actual = render_snapshot(
                &frame,
                true,
                amount,
                0.731,
                row["scale"].as_f64().unwrap(),
                [0xffffff, 0, 0x336ab6],
            )
            .unwrap();
            let expected = Canvas::load(&root.join(row["file"].as_str().unwrap())).unwrap();
            expected.flush();
            assert_eq!(
                (actual.width, actual.height, actual.hotspot_x),
                (
                    expected.width,
                    expected.height,
                    row["hot"].as_i64().unwrap() as i32
                )
            );
            let error = actual
                .pixels
                .iter()
                .zip(&expected.pixels)
                .map(|(a, b)| a.abs_diff(*b) as u64)
                .sum::<u64>() as f64
                / actual.pixels.len() as f64;
            assert!(error < 1., "{}: {error}", row["file"]);
        }
    }
}
