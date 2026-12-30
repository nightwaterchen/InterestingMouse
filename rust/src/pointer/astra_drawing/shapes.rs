//! Remaining original Astra geometry; every orbit owns its real unwrapped clock.
use super::*;
fn transform(p: &Paint<'_>, dx: f64, dy: f64, sx: f64, sy: f64, degrees: f64) -> [f32; 6] {
    let (s, c) = degrees.to_radians().sin_cos();
    let (a, b, cc, d) = (
        (c * sx) as f32,
        (s * sx) as f32,
        (-s * sy) as f32,
        (c * sy) as f32,
    );
    [
        a,
        b,
        cc,
        d,
        p.hot + p.scale * dx as f32 - p.hot * (a + cc),
        p.hot + p.scale * dy as f32 - p.hot * (b + d),
    ]
}
pub(super) fn motion(p: &Paint<'_>, kind: CursorKind, presence: f64, well: V2) -> [f32; 6] {
    let identity = [1., 0., 0., 1., 0., 0.];
    if presence >= 0.999 {
        return identity;
    }
    let e = super::super::models::smooth(presence);
    let d = e - 1.;
    let overshoot = 1. + 2.1 * d * d * d + 1.1 * d * d;
    let (sx, sy);
    let (mut rotate, mut dx, mut dy) = (0., 0., 0.);
    if kind.is_grab() {
        sx = 0.04 + 0.96 * overshoot;
        sy = sx;
        dx = well.x * (1. - sx);
        dy = well.y * (1. - sy)
    } else if kind.is_axis() {
        sx = 0.12 + 0.88 * overshoot;
        sy = sx
    } else {
        match kind {
            CursorKind::Text => {
                sx = 1.3 - 0.3 * e;
                sy = 0.06 + 0.94 * e
            }
            CursorKind::Cross => {
                sx = 0.2 + 0.8 * overshoot;
                sy = sx;
                rotate = 32. * (1. - e)
            }
            CursorKind::Link | CursorKind::CustomLink => {
                sx = 1. + 0.38 * (1. - e);
                sy = sx;
                rotate = 26. * (1. - e)
            }
            CursorKind::UpArrow => {
                sx = 0.25 + 0.75 * overshoot;
                sy = sx
            }
            CursorKind::Handwriting => {
                sx = 0.82 + 0.18 * e;
                sy = sx;
                dx = 11. * (1. - e);
                dy = -11. * (1. - e)
            }
            _ => return identity,
        }
    }
    transform(p, dx, dy, sx, sy, rotate)
}
fn ellipse_path(x: f32, y: f32, w: f32, h: f32) -> Vec<f32> {
    let (cx, cy, rx, ry) = (x + w / 2.0, y + h / 2.0, w / 2.0, h / 2.0);
    let k = 0.5522848;
    vec![
        0.0,
        cx + rx,
        cy,
        2.0,
        cx + rx,
        cy + k * ry,
        cx + k * rx,
        cy + ry,
        cx,
        cy + ry,
        2.0,
        cx - k * rx,
        cy + ry,
        cx - rx,
        cy + k * ry,
        cx - rx,
        cy,
        2.0,
        cx - rx,
        cy - k * ry,
        cx - k * rx,
        cy - ry,
        cx,
        cy - ry,
        2.0,
        cx + k * rx,
        cy - ry,
        cx + rx,
        cy - k * ry,
        cx + rx,
        cy,
        3.0,
    ]
}
pub(super) fn draw(
    painter: &mut AstraPainter,
    p: &mut Paint<'_>,
    state: &AstraModel,
    input: &PointerInput,
    kind: CursorKind,
    axis: f64,
    presence: f64,
    settings: &Value,
) -> Result<bool, String> {
    let hot = p.hot;
    let scale = p.scale;
    let e = super::super::models::smooth(presence);
    let mut result = Ok(());
    match kind {
        CursorKind::Text => painter.fill(
            p,
            &rounded(
                &[
                    (-5., -15.),
                    (5., -15.),
                    (5., -12.),
                    (2., -12.),
                    (2., 12.),
                    (5., 12.),
                    (5., 15.),
                    (-5., 15.),
                    (-5., 12.),
                    (-2., 12.),
                    (-2., -12.),
                    (-5., -12.),
                ],
                0.7,
            ),
            input,
            settings,
            None,
        )?,
        CursorKind::Cross => {
            for (vertical, angle) in [(true, state.vertical_roll), (false, state.horizontal_roll)] {
                let matrix = transform(p, 0., 0., 1., 1., if vertical { 0. } else { 90. });
                p.canvas.with_matrix(matrix, |c| {
                    let mut p = Paint {
                        canvas: c,
                        hot,
                        scale,
                    };
                    let w = 0.55 + 2.25 * angle.cos().abs();
                    for y in [-22., 7.] {
                        if result.is_err() {
                            return;
                        }
                        result = painter.fill(
                            &mut p,
                            &rounded(
                                &[
                                    (-w as f32, y),
                                    (w as f32, y),
                                    (w as f32, y + 15.),
                                    (-w as f32, y + 15.),
                                ],
                                0.7,
                            ),
                            input,
                            settings,
                            None,
                        );
                        if w > 1.1 {
                            for t in [3, 6, 9, 12] {
                                p.polyline(
                                    &[
                                        (-w as f32 + 0.5, y + t as f32),
                                        (if t % 2 == 0 { 0.2 } else { -0.4 }, y + t as f32),
                                    ],
                                    0xaadce7f4,
                                    0.45,
                                    false,
                                );
                            }
                        }
                    }
                });
                result?;
                result = Ok(());
            }
            painter.fill(p, &ellipse_path(-2., -2., 4., 4.), input, settings, None)?;
        }
        k if k.is_axis() => {
            for degrees in [axis.to_degrees(), axis.to_degrees() + 180.] {
                let matrix = transform(p, 0., 0., 1., 1., degrees);
                p.canvas.with_matrix(matrix, |c| {
                    result = painter.fill(
                        &mut Paint {
                            canvas: c,
                            hot,
                            scale,
                        },
                        &rounded(&[(20., 0.), (9., -6.), (9., 6.)], 1.4),
                        input,
                        settings,
                        None,
                    );
                });
                result?;
                result = Ok(());
            }
        }
        CursorKind::UpArrow => painter.fill(
            p,
            &rounded(
                &[
                    (0., 0.),
                    (-8., 12.),
                    (-3., 12.),
                    (-3., 25.),
                    (3., 25.),
                    (3., 12.),
                    (8., 12.),
                ],
                1.,
            ),
            input,
            settings,
            None,
        )?,
        CursorKind::Handwriting => {
            painter.fill(
                p,
                &rounded(
                    &[(0., 0.), (3., -8.), (23., -28.), (28., -23.), (8., -3.)],
                    0.7,
                ),
                input,
                settings,
                None,
            )?;
            p.star(0., 0., 0.8, COLORS[2], 1., 1., 0.);
        }
        CursorKind::LocationSelect | CursorKind::PersonSelect => {
            painter.fill(
                p,
                &rounded(&[(0., 0.), (26., 18.), (14., 21.), (8., 33.)], 1.7),
                input,
                settings,
                None,
            )?;
            let matrix = transform(
                p,
                33.,
                40.,
                1.,
                1.,
                if kind == CursorKind::LocationSelect {
                    -38. + 46. * (1. - e)
                } else {
                    14. + 150. * (1. - e)
                },
            );
            p.canvas.with_matrix(matrix, |c| {
                let mut p = Paint {
                    canvas: c,
                    hot,
                    scale,
                };
                result = if kind == CursorKind::LocationSelect {
                    satellite(painter, &mut p, state, input, settings, e)
                } else {
                    astronaut(painter, &mut p, state, input, settings, e)
                };
            });
            result?;
        }
        CursorKind::Magnifier => magnifier(p, presence),
        CursorKind::No => black_hole(painter, p, state.time, presence)?,
        CursorKind::Help => question(painter, p, state.time, presence)?,
        _ => return Ok(false),
    }
    Ok(true)
}
fn satellite(
    painter: &mut AstraPainter,
    p: &mut Paint<'_>,
    state: &AstraModel,
    input: &PointerInput,
    settings: &Value,
    e: f64,
) -> Result<(), String> {
    let phase = state.time * TAU / 9.;
    let span = 0.32 + 0.68 * phase.cos().abs();
    painter.fill(
        p,
        &rounded(&[(-3.1, -4.4), (3.1, -4.4), (3.1, 4.4), (-3.1, 4.4)], 1.3),
        input,
        settings,
        None,
    )?;
    for side in [-1., 1.] {
        let inner = side * 3.4;
        let outer = side * (3.4 + 8.6 * span);
        painter.fill(
            p,
            &rounded(
                &[
                    (inner as f32, -2.5),
                    (outer as f32, -2.5),
                    (outer as f32, 2.5),
                    (inner as f32, 2.5),
                ],
                0.8,
            ),
            input,
            settings,
            None,
        )?;
        p.polyline(
            &[(inner as f32, 0.), (outer as f32, 0.)],
            0x96d2e0f0,
            0.5,
            false,
        );
    }
    painter.fill(
        p,
        &rounded(&[(-2.2, 4.2), (2.2, 4.2), (1.1, 7.4), (-1.1, 7.4)], 0.9),
        input,
        settings,
        None,
    )?;
    let blink = 0.35 + 0.65 * (phase * 2.).sin().max(0.).powi(6);
    p.star(
        0.,
        -4.6,
        0.75 + 0.35 * blink,
        COLORS[1],
        (0.45 + 0.55 * blink) * e,
        1.6,
        0.7,
    );
    Ok(())
}
fn astronaut(
    painter: &mut AstraPainter,
    p: &mut Paint<'_>,
    state: &AstraModel,
    input: &PointerInput,
    settings: &Value,
    e: f64,
) -> Result<(), String> {
    let facing = (state.time * TAU / 7.5).cos();
    let span = facing.abs().max(0.16);
    let grow = (0.35 + 0.65 * e) * 1.25;
    let matrix = transform(p, 0., 0., grow, grow, 0.);
    let hot = p.hot;
    let scale = p.scale;
    let mut result = Ok(());
    p.canvas.with_matrix(matrix, |c| {
        let mut p = Paint {
            canvas: c,
            hot,
            scale,
        };
        let draw = |painter: &mut AstraPainter, p: &mut Paint<'_>, v: &[(f32, f32)], r| {
            painter.fill(p, &rounded(v, r), input, settings, None)
        };
        result = (|| {
            for side in [-1., 1.] {
                let x = side * 2.1 * span;
                draw(
                    painter,
                    &mut p,
                    &[
                        ((x - 1.5 * span) as f32, 2.6),
                        ((x + 1.5 * span) as f32, 2.6),
                        ((x + 1.2 * span) as f32, 8.2),
                        ((x - 1.2 * span) as f32, 8.2),
                    ],
                    1.,
                )?;
            }
            for side in [-1., 1.] {
                let reach = side * (3.6 + 1.4 * span);
                draw(
                    painter,
                    &mut p,
                    &[
                        ((side * 2.2 * span) as f32, -2.4),
                        (reach as f32, -0.2),
                        (reach as f32, 2.4),
                        ((side * 2.0 * span) as f32, 1.4),
                    ],
                    1.,
                )?;
            }
            draw(
                painter,
                &mut p,
                &[
                    ((-3.5 * span) as f32, -2.8),
                    ((3.5 * span) as f32, -2.8),
                    ((2.8 * span) as f32, 3.4),
                    ((-2.8 * span) as f32, 3.4),
                ],
                1.4,
            )?;
            painter.fill(
                &mut p,
                &ellipse_path(-4.3, -8.9, 8.6, 8.6),
                input,
                settings,
                None,
            )?;
            if facing > 0. {
                p.canvas.radial_ellipse(
                    hot + (-3. * facing - 0.3) as f32 * scale,
                    hot - 7.8 * scale,
                    (6. * facing + 0.6) as f32 * scale,
                    5.4 * scale,
                    argb(0xc6e0ff, 150. * e / 255.),
                    argb(0x78a0d2, 28. * e / 255.),
                    0.,
                );
            }
            p.star(0., -4.6, 0.55, COLORS[0], 0.5 * e, 1.4, 0.6);
            Ok(())
        })();
    });
    result
}
fn magnifier(p: &mut Paint<'_>, presence: f64) {
    let e = super::super::models::smooth(presence);
    if e <= 0.002 {
        return;
    }
    let radius = (76.0 / p.scale as f64).min(19.0) * (0.45 + 0.55 * e);
    p.canvas.radial_profile(
        p.hot,
        p.hot,
        (radius * 1.12) as f32 * p.scale,
        &[
            0x0005090f,
            argb(0x05090f, 0.34 * e),
            argb(0x05090f, 0.30 * e),
            0x0005090f,
            0x0005090f,
        ],
        &[0., 0.1, 0.136, 0.357, 1.],
    );
    for (r, w, color, alpha) in [
        (radius + 0.4, 0.8, COLORS[2], 0.6),
        (radius - 0.6, 0.8, COLORS[1], 0.42),
        (radius - 0.1, 0.55, 0xf2f5f7, 0.9),
    ] {
        p.canvas.ellipse(
            p.hot - r as f32 * p.scale,
            p.hot - r as f32 * p.scale,
            (r * 2.) as f32 * p.scale,
            (r * 2.) as f32 * p.scale,
            argb(color, alpha * e),
            Some(w * p.scale),
        );
    }
    let arc = radius * 0.78;
    p.canvas.arc(
        p.hot - arc as f32 * p.scale,
        p.hot - arc as f32 * p.scale,
        (arc * 2.) as f32 * p.scale,
        (arc * 2.) as f32 * p.scale,
        203.4,
        43.2,
        argb(0xffffff, 158. * e / 255.),
        1.4 * p.scale,
    );
    let a = std::f64::consts::PI * 1.25;
    p.radial(
        arc * a.cos(),
        arc * a.sin(),
        2.6,
        0xffffff,
        128. * e / 255.,
        0.,
    );
}
fn question(
    painter: &mut AstraPainter,
    p: &mut Paint<'_>,
    time: f64,
    presence: f64,
) -> Result<(), String> {
    if painter.question_frames.is_none() {
        let bytes = std::fs::read(painter.root.join("pointer/astra-question-frames.bgra"))
            .map_err(|e| e.to_string())?;
        if bytes.len() != 32 * 96 * 96 * 4 {
            return Err("Invalid original question-galaxy frame cache".into());
        }
        painter.question_frames = Some(bytes);
    }
    let key = ((time / 6.0 * 32.0).rem_euclid(32.0) * 64.0) as usize; // quantisation is the source's 1/64 sub-frame clock
    if painter
        .question_tile
        .as_ref()
        .is_none_or(|(k, _)| *k != key)
    {
        let mut c = Canvas::new(96, 96)?;
        let index = key / 64;
        let mix = key % 64;
        let frames = painter.question_frames.as_ref().unwrap();
        let n = 96 * 96 * 4;
        for (i, v) in c.pixels.iter_mut().enumerate() {
            *v = ((frames[index * n + i] as usize * (64 - mix)
                + frames[((index + 1) % 32) * n + i] as usize * mix)
                / 64) as u8;
        }
        painter.question_tile = Some((key, c));
    }
    let frame = &painter.question_tile.as_ref().unwrap().1;
    let e = super::super::models::smooth(presence);
    let arc = 155. * (1. - e);
    let ring = 1. + 0.55 * (1. - e);
    let copies = if arc > 5. { 11 } else { 1 };
    let hot = p.hot;
    let scale = p.scale;
    for i in 0..copies {
        let (rotation, size, opacity) = if copies > 1 {
            let taper =
                0.55 + 0.45 * (std::f64::consts::PI * (i as f64 / (copies - 1) as f64 - 0.5)).cos();
            (
                -arc / 2. + arc * i as f64 / (copies - 1) as f64,
                ring,
                taper / copies as f64 * 2.1,
            )
        } else {
            (0., 1., 1.)
        };
        let m = transform(p, 0., 0., size, size, rotation);
        p.canvas.with_matrix(m, |c| {
            c.draw_image(
                frame,
                (
                    hot - 25. * scale,
                    hot - 26. * scale,
                    50. * scale,
                    52. * scale,
                ),
                None,
                opacity as f32,
                7,
                true,
            )
        });
    }
    Ok(())
}
fn black_hole(
    painter: &mut AstraPainter,
    p: &mut Paint<'_>,
    time: f64,
    presence: f64,
) -> Result<(), String> {
    let e = super::super::models::smooth(presence);
    let open = ((e - 0.3) / 0.7).clamp(0., 1.);
    let hot = p.hot;
    let scale = p.scale;
    if open > 0.001 {
        if painter.black_hole.is_none() {
            painter.black_hole = Some(Canvas::load(
                &painter.root.join("pointer/astra-black-hole-256.png"),
            )?);
        }
        let image = painter.black_hole.as_ref().unwrap();
        let half = 27. * (0.45 + 0.55 * open);
        let a = transform(p, 0., 0., 1., 1., 37.);
        let b = transform(p, 0., 0., 1., 0.14 + 0.86 * open, 0.);
        let c = transform(p, 0., 0., 1., 1., -37.);
        p.canvas.with_matrix(a, |canvas| {
            canvas.with_matrix(b, |canvas| {
                canvas.with_matrix(c, |canvas| {
                    canvas.draw_image_tinted(
                        image,
                        (
                            hot - half as f32 * scale,
                            hot - half as f32 * scale,
                            (half * 2.) as f32 * scale,
                            (half * 2.) as f32 * scale,
                        ),
                        None,
                        open as f32,
                        7,
                        true,
                        1. + 0.06 * (time * 0.9).sin() as f32,
                    )
                })
            })
        });
    }
    let m = transform(p, 0., 0., 1., 1., 37.);
    p.canvas.with_matrix(m, |canvas| {
        let mut p = Paint { canvas, hot, scale };
        let spread = 1. + 0.3 * (1. - e);
        let flat = 0.1 + 0.9 * e;
        let advance = 7.5 * (1. - e).powi(2);
        let brightness = 0.3 + 0.7 * e;
        for (period, count, major, minor, lift, seed, length, width, bright) in [
            (12., 8, 27.5, 3.3, 9.5, 2, 0.30, 0.9, 0.45),
            (8., 16, 23., 2.8, 8.5, 0, 0.24, 1.5, 1.),
            (4.6, 11, 15., 2.2, 0., 1, 0.32, 1.2, 0.9),
        ] {
            streaks(
                &mut p,
                time,
                period,
                count,
                major * spread,
                minor * spread * flat,
                lift * flat,
                seed,
                length,
                width,
                bright * brightness,
                advance,
            );
        }
        let pulse = 0.7 + 0.3 * (time * 2.3).sin();
        let flare = 1. + 5. * e * (1. - e);
        let r = 9.4 * (0.55 + 0.45 * e);
        p.canvas.ellipse(
            hot - r as f32 * scale,
            hot + (-4.5 * e - r * flat) as f32 * scale,
            (r * 2.) as f32 * scale,
            (r * 2. * flat) as f32 * scale,
            argb(0xffe2be, 60. * pulse * flare * (0.2 + 0.8 * e) / 255.),
            Some(scale),
        );
    });
    Ok(())
}
fn streaks(
    p: &mut Paint<'_>,
    time: f64,
    period: f64,
    count: i32,
    major: f64,
    minor: f64,
    lift: f64,
    seed: i32,
    length: f64,
    width: f64,
    brightness: f64,
    advance: f64,
) {
    let build = |head: f64, span: f64| {
        let mut visible = 0.;
        let points: Vec<_> = (0..=5)
            .map(|j| {
                let a = head - span * j as f64 / 5.;
                let s = a.sin();
                let x = major * a.cos();
                let mut y = minor * s;
                if s < 0. {
                    if lift > 0. {
                        y -= lift * (-x * x / 200.).exp();
                    } else {
                        let distance = (x * x + (y + 4.5).powi(2)).sqrt() - 9.5;
                        visible += (distance / 3.).clamp(0., 1.);
                    }
                } else {
                    visible += 1.
                }
                (x as f32, y as f32)
            })
            .collect();
        (points, visible / 6.)
    };
    for i in 0..count {
        let head =
            time * TAU / period + i as f64 * TAU / count as f64 + seed as f64 * 1.3 + advance;
        let hot = (i + seed) % 5 == 0;
        let (points, visible) = build(head, length);
        if visible >= 0.02 {
            let far = head.sin() < 0.;
            let beaming = (1. + points[0].0 as f64 / major) / 2.;
            let flicker = 1. + 0.12 * (time * 3.1 + i as f64 * 2.4 + seed as f64).sin();
            let alpha = ((0.5 + 0.5 * beaming)
                * flicker
                * if far { 0.7 } else { 1. }
                * brightness
                * visible)
                .clamp(0., 1.);
            let t = (beaming * if hot { 1.15 } else { 1. }).clamp(0., 1.);
            let color = 0xff0000 | ((170. + 85. * t) as u32) << 8 | (105. + 130. * t) as u32;
            p.polyline(
                &points,
                argb(color, alpha * if hot { 235. } else { 200. } / 255.),
                (if hot { width * 1.35 } else { width } * if far { 0.8 } else { 1. }) as f32,
                true,
            );
            if hot {
                p.star(
                    points[0].0 as f64,
                    points[0].1 as f64,
                    0.75,
                    color,
                    alpha * 0.85,
                    1.,
                    0.,
                );
            }
        }
        let lane_head = head + std::f64::consts::PI / count as f64;
        let (lane, visible) = build(lane_head, length * 0.9);
        if visible < 0.02 {
            continue;
        }
        let alpha = 0.3 * brightness * visible * if lane_head.sin() < 0. { 0.6 } else { 1. };
        p.polyline(&lane, argb(0x3c1400, alpha), (width * 1.15) as f32, true);
    }
}
