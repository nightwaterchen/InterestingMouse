//! Literal 0.99.28 DesignedShapes timelines and StandardShapes authoring paths.
use super::*;
type Path = Vec<f32>;
const RADIUS: f64 = 45.69405;
fn color(rgb: u32, opacity: f64) -> u32 {
    ((255. * opacity.clamp(0., 1.)).round_ties_even() as u32) << 24 | rgb & 0xffffff
}
fn back(t: f64) -> f64 {
    let d = t.clamp(0., 1.) - 1.;
    1. + 2.15 * d * d * d + 1.15 * d * d
}
fn polygon(v: &[(f32, f32)]) -> Path {
    let mut p = vec![];
    for (i, &(x, y)) in v.iter().enumerate() {
        p.extend([if i == 0 { 0. } else { 1. }, x, y]);
    }
    p.push(3.);
    p
}
fn arc(p: &mut Path, cx: f64, cy: f64, r: f64, start: f64, sweep: f64) {
    let n = (sweep.abs() / 90.).ceil() as usize;
    for i in 0..n {
        let a = (start + sweep * i as f64 / n as f64).to_radians();
        let b = (start + sweep * (i + 1) as f64 / n as f64).to_radians();
        let k = 4. / 3. * ((b - a) / 4.).tan();
        let (s, c) = a.sin_cos();
        let (t, d) = b.sin_cos();
        if i == 0 {
            p.extend([
                if p.is_empty() { 0. } else { 1. },
                (cx + r * c) as f32,
                (cy + r * s) as f32,
            ]);
        }
        p.extend([
            2.,
            (cx + r * (c - k * s)) as f32,
            (cy + r * (s + k * c)) as f32,
            (cx + r * (d + k * t)) as f32,
            (cy + r * (t - k * d)) as f32,
            (cx + r * d) as f32,
            (cy + r * t) as f32,
        ]);
    }
}
fn circle(p: &mut Path, cx: f64, cy: f64, r: f64) {
    let mut q = vec![];
    arc(&mut q, cx, cy, r, 0., 360.);
    q.push(3.);
    p.extend(q);
}
struct Paint<'a> {
    c: &'a mut Canvas,
    hot: f32,
    scale: f32,
    palette: [u32; 3],
}
impl Paint<'_> {
    fn path(&mut self, p: &[f32], rgb: u32, alpha: f64, width: Option<f32>) {
        if alpha > 0.0001 {
            self.c
                .path(p, self.hot, self.hot, self.scale, color(rgb, alpha), width)
        }
    }
    fn fill(&mut self, p: &[f32], alpha: f64, offset: (f32, f32)) {
        if alpha <= 0.0001 {
            return;
        }
        self.c.path(
            p,
            self.hot + offset.0 * self.scale,
            self.hot + offset.1 * self.scale,
            self.scale,
            color(0, 52. / 255. * alpha),
            None,
        );
        self.path(p, self.palette[0], alpha, None);
        self.path(p, self.palette[1], alpha, Some(2.6));
    }
    fn ellipse(
        &mut self,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        rgb: u32,
        alpha: f64,
        width: Option<f32>,
    ) {
        if alpha > 0.0001 {
            self.c.ellipse(
                self.hot + x as f32 * self.scale,
                self.hot + y as f32 * self.scale,
                w as f32 * self.scale,
                h as f32 * self.scale,
                color(rgb, alpha),
                width.map(|w| w * self.scale),
            );
        }
    }
    fn line(&mut self, a: (f64, f64), b: (f64, f64), rgb: u32, alpha: f64, width: f32) {
        if alpha > 0.0001 {
            self.c.line(
                self.hot + a.0 as f32 * self.scale,
                self.hot + a.1 as f32 * self.scale,
                self.hot + b.0 as f32 * self.scale,
                self.hot + b.1 as f32 * self.scale,
                color(rgb, alpha),
                width * self.scale,
            )
        }
    }
    fn arrow(&mut self, angle: f64, size: f64, extra: f64, alpha: f64) {
        if size <= 0.0001 || alpha <= 0.0001 {
            return;
        }
        let rotation = angle - (-36.85_f64).atan2(-18.0) + extra.to_radians();
        let points = rotate(&ARROW, rotation);
        let points: Vec<_> = points
            .iter()
            .map(|&(x, y)| (x * size as f32, y * size as f32))
            .collect();
        let shadow = rotate(&[(1.2, 1.8)], rotation)[0];
        self.fill(&polygon(&points), alpha, shadow)
    }
    fn matrix(&self, dx: f64, dy: f64, sx: f64, sy: f64) -> [f32; 6] {
        [
            sx as f32,
            0.,
            0.,
            sy as f32,
            self.hot * (1. - sx as f32) + dx as f32 * self.scale,
            self.hot * (1. - sy as f32) + dy as f32 * self.scale,
        ]
    }
    fn separators(&mut self, grow: f64, opacity: f64) {
        for (x, a, b) in [
            (8.953, 7.48, 10.415),
            (11.630, 8.15, 10.875),
            (14.306, 8.82, 11.185),
        ] {
            self.line(
                ((x - 7.615) * 2. * grow, (a - 0.630) * 2. * grow),
                ((x - 7.615) * 2. * grow, (b - 0.630) * 2. * grow),
                self.palette[1],
                opacity,
                1.45,
            )
        }
    }
    fn hand(&mut self, progress: f64, press: f64, opacity: f64) {
        let grow = back(phase(progress, 0.08, 0.72)) * press;
        if grow <= 0.0001 || opacity <= 0.0001 {
            return;
        }
        let points: Vec<_> = link_points(1.)
            .iter()
            .map(|&(x, y)| (x * grow as f32, y * grow as f32))
            .collect();
        self.fill(&polygon(&points), opacity, (1.2, 1.8));
        let separator = opacity * smooth(phase(progress, 0.72, 1.));
        self.separators(grow, separator);
    }
}
fn curve(v: &mut Vec<(f32, f32)>, a: (f32, f32), b: (f32, f32), end: (f32, f32), n: usize) {
    let start = *v.last().unwrap();
    for i in 1..=n {
        let t = i as f32 / n as f32;
        let u = 1. - t;
        v.push((
            u * u * u * start.0 + 3. * u * u * t * a.0 + 3. * u * t * t * b.0 + t * t * t * end.0,
            u * u * u * start.1 + 3. * u * u * t * a.1 + 3. * u * t * t * b.1 + t * t * t * end.1,
        ));
    }
}
fn hand_point(x: f32, y: f32) -> (f32, f32) {
    ((x - 7.615) * 2., (y - 0.630) * 2.)
}
fn pen_path() -> Path {
    let mut v = vec![(1., 1.)];
    curve(&mut v, (1.383, 5.433), (4.605, 8.246), (4.605, 8.246), 5);
    v.push((17.166, 20.808));
    curve(
        &mut v,
        (17.422, 21.064),
        (17.838, 21.064),
        (18.094, 20.808),
        4,
    );
    v.extend([(19.451, 19.451), (20.808, 18.094)]);
    curve(
        &mut v,
        (21.064, 17.838),
        (21.064, 17.423),
        (20.808, 17.166),
        4,
    );
    v.push((8.246, 4.605));
    curve(&mut v, (8.246, 4.605), (5.433, 1.383), (1., 1.), 5);
    polygon(
        &v.iter()
            .map(|&(x, y)| ((x - 1.) * 2., (y - 1.) * 2.))
            .collect::<Vec<_>>(),
    )
}
fn pin_path() -> Path {
    let mut v = vec![(26.739, 21.909)];
    for (a, b, c) in [
        ((26.739, 24.382), (22.261, 31.103), (22.261, 31.103)),
        ((22.261, 31.103), (17.784, 24.382), (17.784, 21.909)),
        ((17.784, 19.436), (19.789, 17.432), (22.261, 17.432)),
        ((24.733, 17.432), (26.739, 19.436), (26.739, 21.909)),
    ] {
        curve(&mut v, a, b, c, 6)
    }
    polygon(&v.iter().map(|&(x, y)| hand_point(x, y)).collect::<Vec<_>>())
}
fn shoulders() -> Path {
    let mut v = vec![(27.237, 30.185)];
    for (a, b, c) in [
        ((27.237, 27.162), (24.786, 24.711), (21.763, 24.711)),
        ((18.740, 24.711), (16.289, 27.162), (16.289, 30.185)),
        ((16.289, 30.185), (17.263, 31.185), (21.763, 31.185)),
        ((26.263, 31.185), (27.237, 30.185), (27.237, 30.185)),
    ] {
        curve(&mut v, a, b, c, 6)
    }
    polygon(&v.iter().map(|&(x, y)| hand_point(x, y)).collect::<Vec<_>>())
}
fn axis_point(along: f64, side: f64) -> (f64, f64) {
    let d = 0.5f64.sqrt();
    ((along - side) * d, (along + side) * d)
}
fn magnifier(open: f64, handle: f64) -> (Path, Option<(Path, (f64, f64), (f64, f64))>) {
    let outer = 15. * open;
    let inner = 10.2 * open;
    let mut p = vec![];
    let mut grip = None;
    if handle <= 0.002 {
        circle(&mut p, 0., 0., outer)
    } else {
        let girth = (0.35 + 0.65 * handle).min(1.);
        let neck = (2.7 * girth).min(outer * 0.9);
        let width = 4.5 * girth;
        let gap = (neck / outer).asin();
        let along =
            |distance: f64, previous: f64| (previous + 0.05).max(outer + (distance - 15.) * handle);
        let start = along(19.4, outer * gap.cos());
        let shoulder = along(20.8, start);
        let cap = along(29., shoulder);
        let centre = axis_point(cap, 0.);
        let out = [axis_point(start, -neck), axis_point(shoulder, -width)];
        let back = [axis_point(shoulder, width), axis_point(start, neck)];
        arc(
            &mut p,
            0.,
            0.,
            outer,
            45. + gap.to_degrees(),
            360. - 2. * gap.to_degrees(),
        );
        let mut g = vec![];
        for target in [&mut p, &mut g] {
            for (i, &(x, y)) in out.iter().enumerate() {
                target.extend([
                    if i == 0 && target.is_empty() { 0. } else { 1. },
                    x as f32,
                    y as f32,
                ]);
            }
            arc(target, centre.0, centre.1, width, -45., 180.);
            for &(x, y) in &back {
                target.extend([1., x as f32, y as f32]);
            }
            target.push(3.);
        }
        grip = Some((g, out[0], back[1]));
    }
    circle(&mut p, 0., 0., inner);
    (p, grip)
}
pub(super) fn render(
    kind: CursorKind,
    progress: f64,
    angle: f64,
    press: f64,
    scale: f64,
    palette: [u32; 3],
) -> Result<PointerFrame, String> {
    if progress <= 0.0001 {
        return native_arrow(angle, scale, palette);
    }
    let reach = match kind {
        CursorKind::Handwriting => 60.,
        CursorKind::LocationSelect | CursorKind::PersonSelect => 78.,
        CursorKind::Magnifier => 44.,
        _ => RADIUS,
    };
    let hot = (reach * scale + 3.).ceil() as i32;
    let side = (hot * 2 + 1) as u32;
    let mut c = Canvas::new(side, side)?;
    c.set_compositing_quality(2);
    c.set_pen_unit(0);
    c.with_transform(hot as f32, hot as f32, scale as f32, scale as f32, |c| {
        let mut p = Paint {
            c,
            hot: 0.,
            scale: 1.,
            palette,
        };
        let q = progress.clamp(0., 1.);
        match kind {
            CursorKind::Cross => {
                let collapse = smooth(phase(q, 0., 0.38));
                p.arrow(
                    angle,
                    lerp(1., 0.16, collapse),
                    12. * collapse,
                    1. - smooth(phase(q, 0.1, 0.4)),
                );
                let grow = smooth(phase(q, 0.1, 0.62));
                let r = lerp(1.2, 9., back(phase(q, 0.12, 0.84))).max(1.) as f32;
                let v = [
                    (-1., -1.),
                    (-1., -r),
                    (1., -r),
                    (1., -1.),
                    (r, -1.),
                    (r, 1.),
                    (1., 1.),
                    (1., r),
                    (-1., r),
                    (-1., 1.),
                    (-r, 1.),
                    (-r, -1.),
                ];
                p.fill(
                    &polygon(&v.map(|(x, y)| (x * 2., y * 2.))),
                    grow,
                    (1.2, 1.8),
                );
            }
            CursorKind::Help => {
                p.arrow(angle, 1., 0., 1.);
                let opacity = smooth(phase(q, 0.08, 0.58));
                let size = lerp(0.72, 1., smooth(phase(q, 0.08, 0.62)));
                let r = 17. * 0.78 * size;
                p.ellipse(
                    24. - r + 2.,
                    -9. - r + 3.,
                    r * 2.,
                    r * 2.,
                    0,
                    0.16 * opacity,
                    None,
                );
                p.ellipse(24. - r, -9. - r, r * 2., r * 2., palette[0], opacity, None);
                p.ellipse(
                    24. - r,
                    -9. - r,
                    r * 2.,
                    r * 2.,
                    palette[1],
                    opacity,
                    Some(4.),
                );
                let opacity = smooth(phase(q, 0.4, 0.84));
                let s = 0.78 * size;
                let xy = |x: f64, y: f64| ((24. + x * s) as f32, (-9. + y * s) as f32);
                let a = xy(-6., -4.5);
                let b = xy(-5.5, -9.9);
                let d = xy(5.5, -11.2);
                let e = xy(6.6, -4.8);
                let f = xy(7.4, -0.2);
                let g = xy(0.4, 0.6);
                let h = xy(0.4, 4.8);
                p.path(
                    &[
                        0., a.0, a.1, 2., b.0, b.1, d.0, d.1, e.0, e.1, 2., f.0, f.1, g.0, g.1,
                        h.0, h.1,
                    ],
                    palette[2],
                    opacity,
                    Some(3.9),
                );
                let r = 2.2 * s;
                p.ellipse(
                    24. + 0.4 * s - r,
                    -9. + 10.5 * s - r,
                    2. * r,
                    2. * r,
                    palette[2],
                    opacity,
                    None,
                );
            }
            CursorKind::No => {
                p.arrow(angle, 1., 0., 1. - smooth(phase(q, 0., 0.44)));
                let opacity = smooth(phase(q, 0.08, 0.62));
                let size = lerp(0.97, 1., smooth(phase(q, 0.08, 0.72)));
                let r = 19. * size;
                for (rgb, width) in [(palette[1], 7.), (palette[0], 4.6), (palette[2], 3.2)] {
                    p.ellipse(-r, -r, 2. * r, 2. * r, rgb, opacity, Some(width));
                    let s = 13.4 * size;
                    p.line((-s, -s), (s, s), rgb, opacity, width);
                }
            }
            CursorKind::UpArrow => {
                let fold = smooth(phase(q, 0., 0.42));
                p.arrow(
                    angle,
                    lerp(1., 0.16, fold),
                    -42. * fold,
                    1. - smooth(phase(q, 0.1, 0.43)),
                );
                let opacity = smooth(phase(q, 0.1, 0.58));
                let unfold = back(phase(q, 0.12, 0.8));
                if unfold > 0.0001 {
                    let v = [
                        (0., 0.),
                        (-17., 18.),
                        (-8.5, 18.),
                        (-8.5, 34.),
                        (8.5, 34.),
                        (8.5, 18.),
                        (17., 18.),
                    ];
                    p.fill(
                        &polygon(&v.map(|(x, y)| ((x * unfold) as f32, (y * unfold) as f32))),
                        opacity,
                        (1.2, 1.8),
                    );
                    let spine = smooth(phase(q, 0.42, 0.86));
                    p.line(
                        (0., 28. * unfold),
                        (0., lerp(28., 9.5, spine) * unfold),
                        palette[2],
                        spine,
                        3.2,
                    );
                }
            }
            CursorKind::Handwriting => {
                let collapse = smooth(phase(q, 0., 0.36));
                p.arrow(
                    angle,
                    lerp(1., 0.18, collapse),
                    -20. * collapse,
                    1. - smooth(phase(q, 0.08, 0.38)),
                );
                let land = smooth(phase(q, 0.1, 0.76));
                let lift = 11. * (1. - back(phase(q, 0.1, 0.86))) + (press - 1.) * 26.;
                let matrix = p.matrix(lift, lift, 1., 1.);
                let hot = p.hot;
                let scale = p.scale;
                p.c.with_matrix(matrix, |c| {
                    let mut p = Paint {
                        c,
                        hot,
                        scale,
                        palette,
                    };
                    p.fill(&pen_path(), land, (1.2, 1.8));
                    let band = smooth(phase(q, 0.46, 0.90));
                    p.line(
                        ((14.545 - 1.) * 2., (18.186 - 1.) * 2.),
                        ((18.192 - 1.) * 2., (14.539 - 1.) * 2.),
                        palette[1],
                        band * land,
                        2.,
                    );
                });
            }
            CursorKind::LocationSelect | CursorKind::PersonSelect => {
                p.arrow(
                    angle,
                    lerp(1., 0.22, smooth(phase(q, 0., 0.34))),
                    0.,
                    1. - smooth(phase(q, 0.06, 0.36)),
                );
                p.hand(q, press, smooth(phase(q, 0.06, 0.52)));
                let hot = p.hot;
                let scale = p.scale;
                if kind == CursorKind::LocationSelect {
                    let opacity = smooth(phase(q, 0.4, 0.7));
                    let fall = back(phase(q, 0.4, 0.94));
                    let matrix = p.matrix(0., -26. * (1. - fall), 1., 1.);
                    p.c.with_matrix(matrix, |c| {
                        let mut p = Paint {
                            c,
                            hot,
                            scale,
                            palette,
                        };
                        p.fill(&pin_path(), opacity, (1.2, 1.8));
                        let (x, y) = hand_point(22.283, 21.903);
                        let r = 4.04;
                        p.ellipse(
                            x as f64 - r,
                            y as f64 - r,
                            r * 2.,
                            r * 2.,
                            palette[1],
                            opacity,
                            None,
                        );
                    });
                } else {
                    let opacity = smooth(phase(q, 0.38, 0.68));
                    let (x, y) = hand_point(21.763, 20.948);
                    let r = 7.526 * back(phase(q, 0.38, 0.88));
                    if r > 0. {
                        p.ellipse(
                            x as f64 - r,
                            y as f64 - r,
                            2. * r,
                            2. * r,
                            palette[0],
                            opacity,
                            None,
                        );
                        p.ellipse(
                            x as f64 - r,
                            y as f64 - r,
                            2. * r,
                            2. * r,
                            palette[1],
                            opacity,
                            Some(2.6),
                        );
                    }
                    let rise = smooth(phase(q, 0.52, 0.96));
                    if rise > 0.0001 {
                        let matrix =
                            p.matrix(0., y as f64 * (1. - rise.max(0.02)), 1., rise.max(0.02));
                        p.c.with_matrix(matrix, |c| {
                            Paint {
                                c,
                                hot,
                                scale,
                                palette,
                            }
                            .fill(&shoulders(), opacity, (1.2, 1.8))
                        });
                    }
                }
            }
            CursorKind::Magnifier => {
                let collapse = smooth(phase(q, 0., 0.36));
                p.arrow(
                    angle,
                    lerp(1., 0.16, collapse),
                    16. * collapse,
                    1. - smooth(phase(q, 0.08, 0.4)),
                );
                let opacity = smooth(phase(q, 0.1, 0.58));
                if opacity > 0.0001 {
                    let open = back(phase(q, 0.1, 0.78)).max(0.02) * press;
                    let handle = smooth(phase(q, 0.44, 0.92));
                    let (path, grip) = magnifier(open, handle);
                    p.c.path(
                        &path,
                        p.hot + 1.2 * p.scale,
                        p.hot + 1.8 * p.scale,
                        p.scale,
                        color(0, 52. / 255. * opacity),
                        None,
                    );
                    p.path(&path, palette[0], opacity, None);
                    if let Some((grip, a, b)) = grip {
                        p.path(&grip, palette[2], opacity, None);
                        p.line(a, b, palette[1], opacity, 2.);
                    }
                    p.path(&path, palette[1], opacity, Some(2.6));
                }
            }
            _ => unreachable!("Not a designed standard cursor"),
        }
    });
    Ok(PointerFrame {
        width: side,
        height: side,
        pixels: c.into_pixels(),
        hotspot_x: hot,
        hotspot_y: hot,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn authored_shapes_match_source_at_arbitrary_dpi_heading_and_timeline() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/pointer");
        let cases: serde_json::Value = serde_json::from_str(include_str!(
            "../../../assets/pointer/designed-native-reference.json"
        ))
        .unwrap();
        let mut failures = vec![];
        for case in cases.as_array().unwrap() {
            let kind = CursorKind::from_index(case["kind"].as_u64().unwrap() as usize).unwrap();
            let frame = render(
                kind,
                case["progress"].as_f64().unwrap(),
                case["angle"].as_f64().unwrap(),
                case["press"].as_f64().unwrap(),
                case["scale"].as_f64().unwrap(),
                [0xffffff, 0, 0x336ab6],
            )
            .unwrap();
            let source = Canvas::load(&root.join(case["file"].as_str().unwrap())).unwrap();
            source.flush();
            assert_eq!(
                (frame.width, frame.height, frame.hotspot_x),
                (
                    source.width,
                    source.height,
                    case["hot"].as_i64().unwrap() as i32
                )
            );
            let error = frame
                .pixels
                .iter()
                .zip(&source.pixels)
                .map(|(a, b)| a.abs_diff(*b) as u64)
                .sum::<u64>() as f64
                / frame.pixels.len() as f64;
            if error >= 1. {
                failures.push(format!(
                    "{} kind={kind:?} p={} scale={} error={error:.4}",
                    case["file"], case["progress"], case["scale"]
                ));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }
}
