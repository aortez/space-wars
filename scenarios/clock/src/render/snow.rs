//! Sparkling in flight, soft-edged and blue in the shade once piled.
//! Every mark travels with its own parcel, including on a falling branch.
//! Deep winter storms add a sculpted snowbank reaching halfway up the digits
//! and a physical self-assembling snowman on its crest.
use super::*;
use crate::events::snow::{DRIFT_COLUMNS, Drift, HALF, Snow, Snowman, Support};

pub(super) fn render(frame: &mut RenderFrame, snow: &Snow, layout: Layout) {
    if let Some(drift) = &snow.drift {
        render_drift(frame, drift, snow.tick);
    }
    if let Some(snowman) = &snow.snowman {
        render_snowman(frame, snowman, snow.drift.as_ref(), snow.tick);
    }
    let white = RenderColor::rgb(0.97, 1., 1.);
    let shade = RenderColor::rgb(0.74, 0.88, 1.0);
    for f in &snow.flakes {
        let point = |x: f32, y: f32| {
            let p = f.position + Vec2::new(x, y).rotate_radians(f.angle);
            RenderPoint::new(p.x, p.y)
        };
        let mut draw = |points, color| {
            frame.push_primitive(
                SHOT_LAYER,
                RenderPrimitive::Polygon(RenderPolygon::filled(points, color)),
            );
        };
        if f.support == Support::Air && f.drifting {
            // Six tips and a bright core in a single silhouette.
            let points = (0..12)
                .map(|i| {
                    let angle = i as f32 * std::f32::consts::FRAC_PI_6;
                    let size = 0.74 + 0.08 * (f.variant % 4) as f32;
                    let r = size * if i % 2 == 0 { HALF.x } else { HALF.y * 0.65 };
                    point(angle.cos() * r, angle.sin() * r)
                })
                .collect();
            draw(points, white);
            // A few grains on the edge of the same loose clump, within
            // one body width. They pack into its cap when it lands.
            let d = if f.variant % 2 == 0 { 1. } else { -1. };
            for (x, y, r) in [(d * 0.91, 0.47, 0.15), (-d * 0.75, -0.62, 0.10)] {
                frame.push_primitive(
                    SHOT_LAYER,
                    RenderPrimitive::Circle(RenderCircle::filled(point(x, y), r, shade)),
                );
            }
        } else {
            let x = HALF.x;
            let y = HALF.y;
            let crown = 0.06 * (f.variant % 3) as f32;
            // A continuous powdery lip across adjacent clumps, with a
            // shallow shadow under the exposed bottom edge.
            let cap = |depth: f32| {
                [
                    (-x - 0.08, -depth * 0.3),
                    (-x * 0.65, -depth),
                    (x * 0.57, -depth),
                    (x + 0.08, -depth * 0.45),
                    (x + 0.10, y * 0.32),
                    (x * 0.9, y * 0.8),
                    (x * 0.5, y + crown),
                    (-x * 0.16, y + 0.11),
                    (-x * 0.66, y + 0.08 - crown),
                    (-x - 0.12, y * 0.43),
                ]
                .map(|(x, y)| point(x, y))
                .to_vec()
            };
            draw(cap(y + 0.03), shade);
            draw(cap(0.23), white);
        }
    }
    meltdown::render_water(frame, &snow.water, layout.room_unit(), SHOT_LAYER, 1.0);
}

/// Sculpted wind-drifted snowbank rising up from the floor with translucent
/// ice-blue body strata so lit digits softly glow behind the buried lower half.
fn render_drift(frame: &mut RenderFrame, drift: &Drift, tick: u64) {
    if drift.max_height() < 0.2 {
        return;
    }
    let samples = DRIFT_COLUMNS * 2;
    let span = drift.right - drift.left;
    let mut ridge: Vec<Vec2> = Vec::with_capacity(samples + 1);
    for i in 0..=samples {
        let u = i as f32 / samples as f32;
        let x = drift.left + u * span;
        let y = drift.surface_y(x);
        ridge.push(Vec2::new(x, y));
    }

    // Main snowbank body (slightly translucent so warm-white digits glow softly behind it).
    let mut body = Vec::with_capacity(ridge.len() + 2);
    body.push(RenderPoint::new(drift.left, drift.floor_y));
    for p in &ridge {
        body.push(RenderPoint::new(p.x, p.y));
    }
    body.push(RenderPoint::new(drift.right, drift.floor_y));
    frame.push_primitive(
        SHOT_LAYER,
        RenderPrimitive::Polygon(RenderPolygon::filled(
            body,
            RenderColor::rgba(0.75, 0.87, 0.99, 0.86),
        )),
    );

    // Secondary sculpted mid-drift wave for organic windblown depth.
    let mut mid = Vec::with_capacity(ridge.len() + 2);
    mid.push(RenderPoint::new(drift.left, drift.floor_y));
    for (i, p) in ridge.iter().enumerate() {
        let u = i as f32 / samples as f32;
        let h = (p.y - drift.floor_y).max(0.0);
        let wave = 0.62 + 0.10 * (u * std::f32::consts::TAU * 1.8 + 0.9).sin();
        mid.push(RenderPoint::new(p.x, drift.floor_y + h * wave));
    }
    mid.push(RenderPoint::new(drift.right, drift.floor_y));
    frame.push_primitive(
        SHOT_LAYER,
        RenderPrimitive::Polygon(RenderPolygon::filled(
            mid,
            RenderColor::rgba(0.84, 0.93, 1.0, 0.55),
        )),
    );

    // Crisp sunlit powdery top crust ribbon along the ridge.
    let mut crust = Vec::with_capacity(ridge.len() * 2);
    for p in &ridge {
        crust.push(RenderPoint::new(p.x, p.y + 0.25));
    }
    for (i, p) in ridge.iter().enumerate().rev() {
        let u = i as f32 / samples as f32;
        let h = (p.y - drift.floor_y).max(0.0);
        let thickness = (2.1 + 0.7 * (u * std::f32::consts::TAU * 3.1).cos()).min(h * 0.55);
        crust.push(RenderPoint::new(p.x, (p.y - thickness).max(drift.floor_y)));
    }
    frame.push_primitive(
        SHOT_LAYER,
        RenderPrimitive::Polygon(RenderPolygon::filled(
            crust,
            RenderColor::rgba(0.96, 0.99, 1.0, 0.95),
        )),
    );

    // Subtle icy snow glints across the bank face.
    let t = tick as f32 / 60.0;
    for i in 0..10 {
        let u = (i as f32 + 0.5) / 10.0;
        let x = drift.left + (0.07 + 0.86 * u) * span;
        let h = (drift.surface_y(x) - drift.floor_y).max(0.0);
        if h < 4.5 {
            continue;
        }
        let y_frac = 0.35 + 0.45 * ((i * 7) % 5) as f32 / 4.0;
        let y = drift.floor_y + h * y_frac;
        let shimmer = 0.5 + 0.5 * (t * 1.4 + i as f32 * 1.9).sin();
        let alpha = (0.18 + 0.42 * shimmer) * (h / 12.0).min(1.0);
        let s = 0.32 + 0.16 * shimmer;
        frame.push_primitive(
            SHOT_LAYER,
            RenderPrimitive::Polygon(RenderPolygon::filled(
                vec![
                    RenderPoint::new(x, y + s),
                    RenderPoint::new(x + s * 0.7, y),
                    RenderPoint::new(x, y - s),
                    RenderPoint::new(x - s * 0.7, y),
                ],
                RenderColor::rgba(1.0, 1.0, 1.0, alpha),
            )),
        );
    }
}

/// Self-assembling physical 3-ball snowman with scarf, coal buttons, twig arms,
/// carrot nose and holly top hat.
fn render_snowman(frame: &mut RenderFrame, snowman: &Snowman, drift: Option<&Drift>, tick: u64) {
    let f = snowman.facing;
    let melt = snowman.melt_scale;
    if melt <= 0.08 {
        return;
    }

    // Swirling snow puffs while assembling the three snowballs.
    if tick >= snowman.assemble_start && tick < snowman.assemble_start + 210 {
        let elapsed = (tick - snowman.assemble_start) as f32 / 60.0;
        let anchor_y = drift.map_or(0.0, |d| d.surface_y(snowman.anchor_x)) + 2.5 + elapsed * 2.2;
        let fade = (1.0 - (elapsed / 3.5).clamp(0.0, 1.0)).max(0.0);
        for i in 0..6 {
            let phase = elapsed * 4.5 + i as f32 * (std::f32::consts::TAU / 6.0);
            let orbit = (1.8 + 2.8 * fade) * (0.7 + 0.3 * (phase * 1.5).sin());
            let px = snowman.anchor_x + phase.cos() * orbit;
            let py = anchor_y + phase.sin() * (orbit * 0.45);
            frame.push_primitive(
                SHOT_LAYER,
                RenderPrimitive::Circle(RenderCircle::filled(
                    RenderPoint::new(px, py),
                    0.42 + 0.18 * fade,
                    RenderColor::rgba(0.95, 0.99, 1.0, 0.65 * fade),
                )),
            );
        }
    }

    // Soft base shadow resting on the snowbank.
    if let Some(base) = snowman.balls[0] {
        let r = base.base_radius * base.scale;
        let shadow_y = base.position.y - r * 0.88;
        let mut pts = Vec::with_capacity(12);
        for i in 0..12 {
            let a = i as f32 * std::f32::consts::TAU / 12.0;
            pts.push(RenderPoint::new(
                base.position.x + a.cos() * r * 1.15,
                shadow_y + a.sin() * r * 0.28,
            ));
        }
        frame.push_primitive(
            SHOT_LAYER,
            RenderPrimitive::Polygon(RenderPolygon::filled(
                pts,
                RenderColor::rgba(0.54, 0.70, 0.88, 0.55 * melt),
            )),
        );
    }

    let acc = snowman.accessories;
    let arm_t = ((acc - 0.25) / 0.35).clamp(0.0, 1.0);
    // Back twig arm behind torso.
    if arm_t > 0.01
        && let Some(torso) = snowman.balls[1]
    {
        draw_twig_arm(
            frame,
            torso.position,
            torso.angle,
            torso.base_radius * torso.scale,
            -f,
            arm_t,
            melt,
        );
    }

    // Draw the three snowballs bottom-to-top with soft ice-blue shading.
    let snow_shadow = RenderColor::rgba(0.73, 0.86, 0.98, 0.98);
    let snow_body = RenderColor::rgba(0.96, 0.99, 1.0, 0.99);
    let snow_hi = RenderColor::rgba(1.0, 1.0, 1.0, 0.78);
    for ball in snowman.balls.iter().flatten() {
        let r = ball.base_radius * ball.scale;
        if r < 0.15 {
            continue;
        }
        frame.push_primitive(
            SHOT_LAYER,
            RenderPrimitive::Circle(RenderCircle::filled(
                RenderPoint::new(ball.position.x - 0.10 * r * f, ball.position.y - 0.08 * r),
                r * 1.02,
                snow_shadow,
            )),
        );
        frame.push_primitive(
            SHOT_LAYER,
            RenderPrimitive::Circle(RenderCircle::filled(
                RenderPoint::new(ball.position.x, ball.position.y),
                r,
                snow_body,
            )),
        );
        frame.push_primitive(
            SHOT_LAYER,
            RenderPrimitive::Circle(RenderCircle::filled(
                RenderPoint::new(ball.position.x + 0.26 * r * f, ball.position.y + 0.28 * r),
                r * 0.38,
                snow_hi,
            )),
        );
    }

    // Front twig arm & coal buttons on torso.
    if let Some(torso) = snowman.balls[1] {
        let r = torso.base_radius * torso.scale;
        if arm_t > 0.01 {
            draw_twig_arm(frame, torso.position, torso.angle, r, f, arm_t, melt);
        }
        let btn_t = ((acc - 0.15) / 0.30).clamp(0.0, 1.0);
        if btn_t > 0.01 {
            let coal = RenderColor::rgba(0.11, 0.13, 0.17, btn_t * melt);
            for offset_y in [0.46_f32, 0.02, -0.42] {
                let p = torso.position
                    + Vec2::new(0.24 * r * f, offset_y * r).rotate_radians(torso.angle * 0.5);
                frame.push_primitive(
                    SHOT_LAYER,
                    RenderPrimitive::Circle(RenderCircle::filled(
                        RenderPoint::new(p.x, p.y),
                        0.155 * r * btn_t,
                        coal,
                    )),
                );
            }
        }
    }

    // Festive red-and-gold striped scarf around the neck.
    let scarf_t = (acc / 0.35).clamp(0.0, 1.0);
    if scarf_t > 0.01
        && let (Some(torso), Some(head)) = (snowman.balls[1], snowman.balls[2])
    {
        let r_h = head.base_radius * head.scale;
        let neck = Vec2::new(
            (torso.position.x + head.position.x) * 0.5,
            head.position.y - r_h * 0.82,
        );
        let red = RenderColor::rgba(0.84, 0.15, 0.18, scarf_t * melt);
        let gold = RenderColor::rgba(0.98, 0.78, 0.24, scarf_t * melt);
        let half_w = r_h * 0.98 * scarf_t;
        let half_h = r_h * 0.28;
        // Neck wrap band.
        frame.push_primitive(
            SHOT_LAYER,
            RenderPrimitive::Polygon(RenderPolygon::filled(
                vec![
                    RenderPoint::new(neck.x - half_w, neck.y - half_h),
                    RenderPoint::new(neck.x + half_w, neck.y - half_h),
                    RenderPoint::new(neck.x + half_w * 0.92, neck.y + half_h),
                    RenderPoint::new(neck.x - half_w * 0.92, neck.y + half_h),
                ],
                red,
            )),
        );
        // Fluttering scarf tail.
        let sway = 0.18 * (tick as f32 / 24.0).sin();
        let tail_root = Vec2::new(neck.x + f * half_w * 0.45, neck.y - half_h * 0.5);
        let tail_tip = tail_root + Vec2::new(f * (r_h * 0.55 + sway), -r_h * 1.25 * scarf_t);
        let perp = Vec2::new(0.24 * r_h, 0.0);
        frame.push_primitive(
            SHOT_LAYER,
            RenderPrimitive::Polygon(RenderPolygon::filled(
                vec![
                    RenderPoint::new(tail_root.x - perp.x, tail_root.y),
                    RenderPoint::new(tail_root.x + perp.x, tail_root.y),
                    RenderPoint::new(tail_tip.x + perp.x * 1.15, tail_tip.y),
                    RenderPoint::new(tail_tip.x - perp.x * 1.15, tail_tip.y),
                ],
                red,
            )),
        );
        // Gold stripe across wrap and tail.
        frame.push_primitive(
            SHOT_LAYER,
            RenderPrimitive::Polygon(RenderPolygon::filled(
                vec![
                    RenderPoint::new(neck.x - half_w * 0.88, neck.y - half_h * 0.25),
                    RenderPoint::new(neck.x + half_w * 0.88, neck.y - half_h * 0.25),
                    RenderPoint::new(neck.x + half_w * 0.86, neck.y + half_h * 0.25),
                    RenderPoint::new(neck.x - half_w * 0.86, neck.y + half_h * 0.25),
                ],
                gold,
            )),
        );
        let stripe_mid = tail_root + (tail_tip - tail_root) * 0.62;
        frame.push_primitive(
            SHOT_LAYER,
            RenderPrimitive::Polygon(RenderPolygon::filled(
                vec![
                    RenderPoint::new(stripe_mid.x - perp.x * 1.05, stripe_mid.y + 0.14 * r_h),
                    RenderPoint::new(stripe_mid.x + perp.x * 1.05, stripe_mid.y + 0.14 * r_h),
                    RenderPoint::new(stripe_mid.x + perp.x * 1.08, stripe_mid.y - 0.12 * r_h),
                    RenderPoint::new(stripe_mid.x - perp.x * 1.08, stripe_mid.y - 0.12 * r_h),
                ],
                gold,
            )),
        );
    }

    // Face & jaunty holly top hat on head.
    if let Some(head) = snowman.balls[2] {
        let r = head.base_radius * head.scale;
        let rot = head.angle * 0.45;
        let local = |x: f32, y: f32| {
            let p = head.position + Vec2::new(x * f, y).rotate_radians(rot);
            RenderPoint::new(p.x, p.y)
        };
        let face_t = ((acc - 0.45) / 0.35).clamp(0.0, 1.0);
        if face_t > 0.01 {
            let coal = RenderColor::rgba(0.09, 0.11, 0.15, face_t * melt);
            // Coal eyes with small catch-lights.
            for (ex, ey) in [(0.08 * r, 0.32 * r), (0.50 * r, 0.30 * r)] {
                frame.push_primitive(
                    SHOT_LAYER,
                    RenderPrimitive::Circle(RenderCircle::filled(
                        local(ex, ey),
                        0.14 * r * face_t,
                        coal,
                    )),
                );
                frame.push_primitive(
                    SHOT_LAYER,
                    RenderPrimitive::Circle(RenderCircle::filled(
                        local(ex + 0.04 * r, ey + 0.04 * r),
                        0.045 * r * face_t,
                        RenderColor::rgba(1.0, 1.0, 1.0, 0.85 * face_t * melt),
                    )),
                );
            }
            // Curved 5-pebble smile.
            for (sx, sy) in [
                (-0.08 * r, -0.22 * r),
                (0.08 * r, -0.34 * r),
                (0.28 * r, -0.37 * r),
                (0.46 * r, -0.32 * r),
                (0.60 * r, -0.22 * r),
            ] {
                frame.push_primitive(
                    SHOT_LAYER,
                    RenderPrimitive::Circle(RenderCircle::filled(
                        local(sx, sy),
                        0.085 * r * face_t,
                        coal,
                    )),
                );
            }
            // Bright orange conical carrot nose pointing cheerfully inward.
            let nose_len = 1.18 * r * face_t;
            frame.push_primitive(
                SHOT_LAYER,
                RenderPrimitive::Polygon(RenderPolygon::filled(
                    vec![
                        local(0.26 * r, 0.14 * r),
                        local(0.26 * r + nose_len, -0.02 * r),
                        local(0.26 * r, -0.14 * r),
                    ],
                    RenderColor::rgba(0.97, 0.44, 0.09, face_t * melt),
                )),
            );
        }

        // Jaunty charcoal top hat with holly-red band & berry dropping onto head.
        let hat_t = ((acc - 0.65) / 0.35).clamp(0.0, 1.0);
        if hat_t > 0.01 {
            let drop = (1.0 - hat_t) * (1.0 - hat_t) * 3.8 * r;
            let tilt = rot + snowman.hat_tilt;
            let hat_base = head.position + Vec2::new(-0.06 * r * f, r * 0.86 + drop);
            let hp = |x: f32, y: f32| {
                let p = hat_base + Vec2::new(x * f, y).rotate_radians(tilt);
                RenderPoint::new(p.x, p.y)
            };
            let charcoal = RenderColor::rgba(0.13, 0.14, 0.19, hat_t * melt);
            let crown_hi = RenderColor::rgba(0.24, 0.26, 0.33, hat_t * melt);
            let ribbon = RenderColor::rgba(0.84, 0.15, 0.18, hat_t * melt);
            let holly_leaf = RenderColor::rgba(0.14, 0.62, 0.28, hat_t * melt);
            // Hat brim.
            frame.push_primitive(
                SHOT_LAYER,
                RenderPrimitive::Polygon(RenderPolygon::filled(
                    vec![
                        hp(-1.28 * r, -0.10 * r),
                        hp(1.28 * r, -0.10 * r),
                        hp(1.22 * r, 0.18 * r),
                        hp(-1.22 * r, 0.18 * r),
                    ],
                    charcoal,
                )),
            );
            // Tapered crown.
            frame.push_primitive(
                SHOT_LAYER,
                RenderPrimitive::Polygon(RenderPolygon::filled(
                    vec![
                        hp(-0.78 * r, 0.16 * r),
                        hp(0.78 * r, 0.16 * r),
                        hp(0.90 * r, 1.48 * r),
                        hp(-0.90 * r, 1.48 * r),
                    ],
                    charcoal,
                )),
            );
            // Subtle crown highlight edge.
            frame.push_primitive(
                SHOT_LAYER,
                RenderPrimitive::Polygon(RenderPolygon::filled(
                    vec![
                        hp(0.32 * r, 0.45 * r),
                        hp(0.60 * r, 0.45 * r),
                        hp(0.68 * r, 1.38 * r),
                        hp(0.40 * r, 1.38 * r),
                    ],
                    crown_hi,
                )),
            );
            // Holly-red ribbon band.
            frame.push_primitive(
                SHOT_LAYER,
                RenderPrimitive::Polygon(RenderPolygon::filled(
                    vec![
                        hp(-0.80 * r, 0.18 * r),
                        hp(0.80 * r, 0.18 * r),
                        hp(0.83 * r, 0.46 * r),
                        hp(-0.83 * r, 0.46 * r),
                    ],
                    ribbon,
                )),
            );
            // Tiny emerald holly leaf + red berries tucked into the hatband.
            frame.push_primitive(
                SHOT_LAYER,
                RenderPrimitive::Polygon(RenderPolygon::filled(
                    vec![
                        hp(0.42 * r, 0.34 * r),
                        hp(0.92 * r, 0.64 * r),
                        hp(0.84 * r, 0.36 * r),
                        hp(0.54 * r, 0.24 * r),
                    ],
                    holly_leaf,
                )),
            );
            for (bx, by) in [(0.48 * r, 0.34 * r), (0.60 * r, 0.42 * r)] {
                frame.push_primitive(
                    SHOT_LAYER,
                    RenderPrimitive::Circle(RenderCircle::filled(
                        hp(bx, by),
                        0.12 * r,
                        RenderColor::rgba(0.95, 0.18, 0.20, hat_t * melt),
                    )),
                );
            }
        }
    }
}

fn draw_twig_arm(
    frame: &mut RenderFrame,
    torso: Vec2,
    angle: f32,
    radius: f32,
    side: f32,
    grow: f32,
    melt: f32,
) {
    let wood = RenderColor::rgba(0.44, 0.27, 0.14, grow * melt);
    let shoulder =
        torso + Vec2::new(side * radius * 0.78, radius * 0.16).rotate_radians(angle * 0.4);
    let dir = Vec2::new(side * 0.90, 0.44)
        .normalized()
        .rotate_radians(angle * 0.4);
    let len = radius * 1.45 * grow;
    let tip = shoulder + dir * len;
    let perp = Vec2::new(-dir.y, dir.x);
    frame.push_primitive(
        SHOT_LAYER,
        RenderPrimitive::Polygon(RenderPolygon::filled(
            vec![
                RenderPoint::new(shoulder.x + perp.x * 0.16, shoulder.y + perp.y * 0.16),
                RenderPoint::new(shoulder.x - perp.x * 0.16, shoulder.y - perp.y * 0.16),
                RenderPoint::new(tip.x - perp.x * 0.09, tip.y - perp.y * 0.09),
                RenderPoint::new(tip.x + perp.x * 0.09, tip.y + perp.y * 0.09),
            ],
            wood,
        )),
    );
    // Two little forked twig fingers near the tip.
    let fork = shoulder + dir * (len * 0.72);
    for spread in [0.55_f32, -0.48] {
        let fdir = dir.rotate_radians(spread * side);
        let ftip = fork + fdir * (radius * 0.48 * grow);
        let fperp = Vec2::new(-fdir.y, fdir.x) * 0.075;
        frame.push_primitive(
            SHOT_LAYER,
            RenderPrimitive::Polygon(RenderPolygon::filled(
                vec![
                    RenderPoint::new(fork.x + fperp.x, fork.y + fperp.y),
                    RenderPoint::new(fork.x - fperp.x, fork.y - fperp.y),
                    RenderPoint::new(ftip.x - fperp.x * 0.7, ftip.y - fperp.y * 0.7),
                    RenderPoint::new(ftip.x + fperp.x * 0.7, ftip.y + fperp.y * 0.7),
                ],
                wood,
            )),
        );
    }
}
