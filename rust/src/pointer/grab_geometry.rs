//! Original 119-point authoring geometry, evaluated continuously in f32 like the source.
use std::sync::OnceLock;
type Point = (f32, f32);
const INDEX_X: f32 = -5.4;
const INDEX_HALF: f32 = 2.85;
const KNUCKLE: f32 = 1.08;
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
fn mix(a: Point, b: Point, t: f32) -> Point {
    (lerp(a.0, b.0, t), lerp(a.1, b.1, t))
}
fn smooth_phase(value: f32, start: f32, end: f32) -> f32 {
    let v = ((value - start) / (end - start).max(0.0001)).clamp(0.0, 1.0);
    v * v * (3.0 - 2.0 * v)
}
fn finger_curl(closure: f32, index: usize) -> f32 {
    let (start, end) = [
        (0.0, 0.18),
        (0.18, 0.34),
        (0.34, 0.50),
        (0.50, 0.66),
        (0.66, 0.82),
    ][index];
    smooth_phase(closure, start, end)
}
fn bezier(points: &mut Vec<Point>, start: Point, c1: Point, c2: Point, end: Point, count: usize) {
    for segment in 1..=count {
        let t = segment as f32 / count as f32;
        let inv = 1.0 - t;
        let ii = inv * inv;
        let tt = t * t;
        points.push((
            ii * inv * start.0 + 3.0 * ii * t * c1.0 + 3.0 * inv * tt * c2.0 + tt * t * end.0,
            ii * inv * start.1 + 3.0 * ii * t * c1.1 + 3.0 * inv * tt * c2.1 + tt * t * end.1,
        ));
    }
}
fn add_finger(
    points: &mut Vec<Point>,
    center: f32,
    half: f32,
    open_top: f32,
    closed_top: f32,
    open_inner: f32,
    progress: f32,
) {
    let curl = progress.clamp(0.0, 1.0);
    let top = lerp(open_top, closed_top, curl);
    let valley = closed_top + 4.2;
    let outer = lerp(-1.0, valley, curl);
    let inner = lerp(open_inner, valley, curl);
    let half = lerp(half, half * KNUCKLE, curl);
    let right = center + half;
    let left = center - half;
    let shoulder = lerp(2.8, 2.15, curl);
    let control = lerp(1.15, 0.88, curl);
    let tr = (right, top + shoulder);
    let tc = (center, top);
    let tl = (left, top + shoulder);
    points.push((right, outer));
    points.push(tr);
    bezier(
        points,
        tr,
        (right, top + control),
        (center + half * 0.72, top),
        tc,
        3,
    );
    bezier(
        points,
        tc,
        (center - half * 0.72, top),
        (left, top + control),
        tl,
        3,
    );
    points.push((left, inner));
}
fn thumb(closed: bool) -> Vec<Point> {
    let mut points = Vec::with_capacity(68);
    let start = if closed {
        (INDEX_X - INDEX_HALF * KNUCKLE, -2.5)
    } else {
        (INDEX_X - INDEX_HALF, 4.0)
    };
    points.push(start);
    if closed {
        bezier(
            &mut points,
            start,
            (-9.1, -2.0),
            (-10.2, -0.7),
            (-11.2, -0.2),
            4,
        );
        let p = *points.last().unwrap();
        bezier(&mut points, p, (-12.4, 0.4), (-19.8, -1.8), (-19.8, 1.2), 8);
        let p = *points.last().unwrap();
        bezier(&mut points, p, (-19.8, 1.9), (-19.8, 2.5), (-19.8, 3.2), 8);
    } else {
        bezier(
            &mut points,
            start,
            (-9.4, 2.4),
            (-10.7, 0.8),
            (-12.0, -0.2),
            4,
        );
        let p = *points.last().unwrap();
        bezier(
            &mut points,
            p,
            (-14.3, -1.97),
            (-20.2, -1.0),
            (-20.2, 1.0),
            8,
        );
        let p = *points.last().unwrap();
        bezier(&mut points, p, (-20.2, 1.6), (-20.2, 2.2), (-20.2, 2.8), 8);
    }
    let p = *points.last().unwrap();
    bezier(
        &mut points,
        p,
        if closed { (-19.8, 4.6) } else { (-20.2, 4.8) },
        if closed {
            (-18.495, 4.689)
        } else {
            (-18.995, 3.97)
        },
        (-18.0, 5.4),
        40,
    );
    points.extend([(-16.4, 7.7), (-14.0, 9.8), (-12.1, 11.8)]);
    let p = *points.last().unwrap();
    bezier(&mut points, p, (-10.7, 14.4), (-9.1, 17.3), (-7.4, 19.6), 4);
    points
}
static OPEN_THUMB: OnceLock<Vec<Point>> = OnceLock::new();
static CLOSED_THUMB: OnceLock<Vec<Point>> = OnceLock::new();
pub(super) fn points(closure: f64, crease: bool) -> Vec<Point> {
    let closure = (closure as f32).clamp(0.0, 1.0);
    let thumb_progress = finger_curl(closure, 4);
    let squeeze = smooth_phase(closure, 0.82, 1.0);
    let open = OPEN_THUMB.get_or_init(|| thumb(false));
    let closed = CLOSED_THUMB.get_or_init(|| thumb(true));
    if crease {
        let front = open[20];
        let start = mix(front, closed[8], thumb_progress);
        let c1 = (
            lerp(front.0, -15.7, thumb_progress),
            lerp(front.1, 1.5, thumb_progress),
        );
        let c2 = (
            lerp(front.0, -14.5, thumb_progress),
            lerp(front.1, 4.0, thumb_progress),
        );
        let end = (
            lerp(front.0, -14.0, thumb_progress),
            lerp(front.1, 5.6, thumb_progress),
        );
        return [start, c1, c2, end]
            .into_iter()
            .zip([
                (-8.20, -5.65),
                (-7.80, -5.20),
                (-7.20, -4.20),
                (-6.04, -3.06),
            ])
            .map(|(a, b)| mix(a, b, squeeze))
            .collect();
    }
    let base = (8.8, 19.6);
    let mut points = Vec::with_capacity(119);
    points.push(base);
    bezier(
        &mut points,
        base,
        (12.2, 19.1),
        (16.8, 6.8),
        (16.4, -1.0),
        6,
    );
    add_finger(
        &mut points,
        13.2,
        2.75,
        -10.2,
        -8.3,
        -0.8,
        finger_curl(closure, 0),
    );
    add_finger(
        &mut points,
        7.1,
        2.75,
        -17.6,
        -9.1,
        -1.8,
        finger_curl(closure, 1),
    );
    add_finger(
        &mut points,
        1.0,
        2.85,
        -20.8,
        -9.9,
        -2.2,
        finger_curl(closure, 2),
    );
    add_finger(
        &mut points,
        INDEX_X,
        INDEX_HALF,
        -17.5,
        -8.7,
        4.0,
        finger_curl(closure, 3),
    );
    let root = *points.last().unwrap();
    for (i, (a, b)) in open.iter().zip(closed.iter()).enumerate() {
        let mut p = mix(*a, *b, thumb_progress);
        if i <= 4 {
            let weight = 1.0 - i as f32 / 4.0;
            let join = mix(open[0], closed[0], thumb_progress);
            p.0 += (root.0 - join.0) * weight;
            p.1 += (root.1 - join.1) * weight;
        }
        points.push(p);
    }
    let p = *points.last().unwrap();
    bezier(&mut points, p, (-5.2, 22.4), (5.8, 22.4), base, 8);
    debug_assert_eq!(points.len(), CLOSED_FIST.len());
    if squeeze > 0.0 {
        for (p, target) in points.iter_mut().zip(CLOSED_FIST) {
            *p = mix(*p, target, squeeze)
        }
    }
    points
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn topology_stays_119_points_at_arbitrary_progress() {
        for c in [0.0, 0.139, 0.417, 0.731, 0.913, 1.0] {
            let p = points(c, false);
            assert_eq!(p.len(), 119);
            assert!(p.iter().all(|(x, y)| x.is_finite() && y.is_finite()));
            assert_eq!(points(c, true).len(), 4);
        }
        assert!(points(1.0, false)
            .iter()
            .zip(CLOSED_FIST)
            .all(|(a, b)| (a.0 - b.0).abs() < 0.00001 && (a.1 - b.1).abs() < 0.00001));
    }
    #[test]
    fn continuous_geometry_matches_original_at_non_percent_progress() {
        let rows: serde_json::Value =
            serde_json::from_str(include_str!("grab-reference.json")).unwrap();
        for row in rows.as_array().unwrap() {
            let c = row["closure"].as_f64().unwrap();
            for (key, crease) in [("outline", false), ("crease", true)] {
                let actual = points(c, crease);
                let expected = row[key].as_array().unwrap();
                assert_eq!(actual.len(), expected.len());
                for (i, (p, q)) in actual.iter().zip(expected).enumerate() {
                    let error = (p.0 - q[0].as_f64().unwrap() as f32)
                        .abs()
                        .max((p.1 - q[1].as_f64().unwrap() as f32).abs());
                    assert!(error < 0.00001, "{key} closure{c} point{i} error{error}");
                }
            }
        }
    }
}

const CLOSED_FIST: [Point; 119] = [
    (5.649, 12.371),
    (8.366, 10.488),
    (10.083, 7.604),
    (11.441, 4.362),
    (12.371, 0.691),
    (12.800, -3.480),
    (12.514, -7.794),
    (12.514, -7.794),
    (12.317, -8.509),
    (11.978, -9.082),
    (11.513, -9.528),
    (11.012, -9.940),
    (10.369, -10.208),
    (9.475, -10.226),
    (8.706, -10.083),
    (8.080, -9.797),
    (8.080, -9.797),
    (7.794, -10.481),
    (7.365, -11.023),
    (6.884, -11.513),
    (6.200, -11.799),
    (5.372, -11.942),
    (4.505, -11.838),
    (3.790, -11.583),
    (3.175, -11.227),
    (3.175, -11.227),
    (2.789, -11.979),
    (2.217, -12.546),
    (1.475, -12.943),
    (0.479, -13.086),
    (-0.517, -12.943),
    (-1.226, -12.514),
    (-1.931, -12.080),
    (-2.217, -11.227),
    (-2.217, -11.227),
    (-3.075, -11.674),
    (-3.969, -12.085),
    (-5.131, -11.942),
    (-6.150, -11.656),
    (-6.883, -11.084),
    (-7.473, -10.369),
    (-7.937, -9.528),
    (-8.223, -8.509),
    (-8.223, -8.509),
    (-8.366, -7.902),
    (-8.509, -7.294),
    (-8.653, -6.686),
    (-8.653, -5.935),
    (-8.757, -5.935),
    (-8.861, -5.935),
    (-8.939, -5.962),
    (-8.939, -6.066),
    (-9.031, -6.078),
    (-9.135, -6.078),
    (-9.239, -6.078),
    (-9.343, -6.078),
    (-10.157, -5.935),
    (-10.827, -5.649),
    (-11.370, -5.236),
    (-11.881, -4.791),
    (-12.265, -4.219),
    (-12.514, -3.511),
    (-12.800, -2.841),
    (-12.800, -1.885),
    (-12.800, -1.543),
    (-12.800, -1.201),
    (-12.800, -0.859),
    (-12.800, -0.517),
    (-12.800, -0.174),
    (-12.704, 0.072),
    (-12.657, 0.367),
    (-12.657, 0.709),
    (-12.657, 1.051),
    (-12.514, 1.250),
    (-12.424, 1.502),
    (-12.368, 1.788),
    (-12.228, 1.990),
    (-12.085, 2.189),
    (-11.942, 2.388),
    (-11.799, 2.587),
    (-11.658, 2.789),
    (-11.602, 3.075),
    (-11.403, 3.218),
    (-11.347, 3.504),
    (-11.227, 3.726),
    (-11.084, 3.925),
    (-10.941, 4.124),
    (-10.798, 4.323),
    (-10.655, 4.522),
    (-10.512, 4.721),
    (-10.382, 4.934),
    (-10.226, 5.119),
    (-10.127, 5.363),
    (-10.071, 5.649),
    (-9.940, 5.860),
    (-9.797, 6.059),
    (-9.654, 6.258),
    (-9.511, 6.457),
    (-9.368, 6.656),
    (-9.306, 6.936),
    (-9.225, 7.197),
    (-9.082, 7.396),
    (-8.939, 7.595),
    (-8.796, 7.794),
    (-8.366, 8.673),
    (-7.794, 9.408),
    (-7.365, 10.287),
    (-6.855, 11.084),
    (-6.119, 11.656),
    (-5.363, 12.208),
    (-4.362, 12.514),
    (-3.236, 12.800),
    (-1.966, 12.943),
    (-0.697, 13.086),
    (0.715, 13.086),
    (2.127, 13.086),
    (3.397, 12.943),
    (4.666, 12.800),
    (5.649, 12.371),
];
