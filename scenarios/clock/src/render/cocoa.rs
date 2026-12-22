//! Fireside Cocoa rendering: warm radial firelight glow, stone hearth ring,
//! crossed logs, layered flickering flames, rising embers, copper kettle,
//! steaming mugs of hot cocoa, roasting marshmallow twig, and the duck & crow
//! in winter scarves.

use super::*;
use crate::events::cocoa::{CROW_PITCH, CocoaVisit, DUCK_RADIUS};

const DUCK_SCARF: RenderColor = RenderColor::rgb(0.86, 0.17, 0.19);
const CROW_SCARF: RenderColor = RenderColor::rgb(0.18, 0.72, 0.36);

pub(super) fn render(frame: &mut RenderFrame, visit: &CocoaVisit) {
    let floor_y = visit.floor_y();
    let hx = visit.hearth_x;
    let t = visit.tick as f32 / 60.0;

    // 1. Soft flickering amber firelight wash clipped cleanly above floor_y on
    //    GLOW_LAYER so warmth bathes the wall, birds and lower digits without
    //    painting rings beneath the wooden floor.
    let glow = visit.fire_intensity.max(visit.ember_glow * 0.42);
    if glow > 0.01 {
        let flicker = 0.94 + 0.06 * libm::sinf(t * 7.3) + 0.03 * libm::cosf(t * 13.7);
        let center_y = floor_y + 2.4;
        for (radius, base_alpha, color) in [
            (22.0, 0.024, RenderColor::rgb(1.0, 0.42, 0.09)),
            (17.5, 0.030, RenderColor::rgb(1.0, 0.46, 0.10)),
            (13.5, 0.040, RenderColor::rgb(1.0, 0.52, 0.12)),
            (10.0, 0.052, RenderColor::rgb(1.0, 0.60, 0.16)),
            (7.2, 0.070, RenderColor::rgb(1.0, 0.68, 0.22)),
            (4.8, 0.095, RenderColor::rgb(1.0, 0.78, 0.30)),
            (2.9, 0.130, RenderColor::rgb(1.0, 0.90, 0.52)),
        ] {
            let r = radius * (0.96 + 0.04 * flicker);
            let pts: Vec<_> = (0..24)
                .map(|k| {
                    let a = k as f32 * std::f32::consts::TAU / 24.0;
                    RenderPoint::new(
                        hx + libm::cosf(a) * r,
                        (center_y + libm::sinf(a) * r).max(floor_y),
                    )
                })
                .collect();
            frame.push_primitive(
                GLOW_LAYER,
                RenderPrimitive::Polygon(RenderPolygon::filled(
                    pts,
                    RenderColor {
                        a: (base_alpha * glow * flicker).min(0.45),
                        ..color
                    },
                )),
            );
        }
    }

    // 2. Hearthstones, crossed logs, flames, embers, kettle & steaming cocoa mugs.
    if visit.hearth_placed {
        render_hearth(
            frame,
            hx,
            floor_y,
            visit.fire_intensity,
            visit.ember_glow,
            visit.smoke_level,
            t,
        );
    }
    if visit.mugs_placed {
        render_kettle_and_mugs(frame, visit, t);
    }

    // 3. Duck carrying firewood/tray on arrival/departure.
    if visit.carrying_tray {
        render_carried_tray(frame, visit);
    }

    // 4. Roasting marshmallow twig during the toast vignette.
    if visit.toast_reach > 0.02 {
        render_marshmallow_twig(frame, visit);
    }

    // 5. Real Clock Duck and Crow silhouettes wearing winter scarves!
    if visit.duck.present {
        super::duck::silhouette_on_layer(
            frame,
            &super::duck::Pose {
                position: visit.duck.position,
                radius: DUCK_RADIUS,
                facing: visit.duck.facing,
                stride: visit.duck.stride,
                hanging: false,
                lean: visit.duck.lean,
                hop: visit.duck.hop,
                scarf: Some(DUCK_SCARF),
            },
            CREATURE_LAYER,
            &|p| p,
        );
    }
    if visit.crow.present {
        super::crow::silhouette(
            frame,
            &super::crow::Pose {
                position: visit.crow.position,
                pitch: CROW_PITCH,
                facing_right: visit.crow.facing > 0.0,
                pecking: visit.crow.pecking,
                wing: visit.crow.wing,
                lean: visit.crow.lean,
                hop: visit.crow.hop,
                scarf: Some(CROW_SCARF),
            },
        );
    }
}

fn render_hearth(
    frame: &mut RenderFrame,
    hx: f32,
    floor_y: f32,
    fire: f32,
    ember: f32,
    smoke: f32,
    t: f32,
) {
    // Ash / dark coal base pad.
    let ash = RenderColor::rgb(
        0.16 + 0.10 * (1.0 - ember),
        0.14 + 0.08 * (1.0 - ember),
        0.15 + 0.07 * (1.0 - ember),
    );
    frame.push_primitive(
        ARENA_LAYER,
        RenderPrimitive::Polygon(RenderPolygon::filled(
            vec![
                RenderPoint::new(hx - 2.9, floor_y),
                RenderPoint::new(hx + 2.9, floor_y),
                RenderPoint::new(hx + 2.4, floor_y + 0.65),
                RenderPoint::new(hx - 2.4, floor_y + 0.65),
            ],
            ash,
        )),
    );

    // Crossed firewood logs.
    let bark_dark = RenderColor::rgb(0.32, 0.18, 0.09);
    let bark_warm = RenderColor::rgb(0.45, 0.25, 0.12);
    draw_rotated_box(
        frame,
        ARENA_LAYER,
        Vec2::new(hx - 0.35, floor_y + 0.95),
        Vec2::new(2.35, 0.42),
        0.24,
        bark_dark,
    );
    draw_rotated_box(
        frame,
        ARENA_LAYER,
        Vec2::new(hx + 0.35, floor_y + 0.95),
        Vec2::new(2.35, 0.42),
        -0.24,
        bark_warm,
    );
    draw_rotated_box(
        frame,
        ARENA_LAYER,
        Vec2::new(hx, floor_y + 0.68),
        Vec2::new(2.15, 0.36),
        0.03,
        bark_dark,
    );

    // Glowing coal bed & undersides of the logs.
    if ember > 0.02 {
        let pulse = 0.85 + 0.15 * libm::sinf(t * 4.5);
        for (ox, oy, r) in [
            (-1.2, 0.55, 0.52),
            (-0.4, 0.72, 0.62),
            (0.45, 0.68, 0.58),
            (1.15, 0.52, 0.48),
        ] {
            frame.push_primitive(
                ARENA_LAYER,
                RenderPrimitive::Circle(RenderCircle::filled(
                    RenderPoint::new(hx + ox, floor_y + oy),
                    r,
                    RenderColor::rgba(1.0, 0.34 + 0.20 * fire, 0.06, 0.85 * ember * pulse),
                )),
            );
        }
    }

    // Layered flickering flames!
    if fire > 0.02 {
        let sway_a = 0.55 * libm::sinf(t * 6.8) + 0.25 * libm::cosf(t * 11.4);
        let sway_b = -0.45 * libm::sinf(t * 8.1 + 1.2) + 0.22 * libm::sinf(t * 13.1);
        let h_scale = fire * (0.92 + 0.10 * libm::sinf(t * 9.5));

        // Left & right side flame licks (deep warm orange).
        flame_tongue(
            frame,
            hx - 1.05,
            floor_y + 0.9,
            1.15 * fire,
            2.9 * h_scale,
            sway_b * 0.8 - 0.25,
            RenderColor::rgba(0.96, 0.34, 0.07, 0.92),
        );
        flame_tongue(
            frame,
            hx + 1.05,
            floor_y + 0.9,
            1.15 * fire,
            2.7 * h_scale,
            sway_a * 0.8 + 0.25,
            RenderColor::rgba(0.96, 0.36, 0.08, 0.92),
        );
        // Center main outer orange flame.
        flame_tongue(
            frame,
            hx,
            floor_y + 0.85,
            1.75 * fire,
            4.6 * h_scale,
            sway_a,
            RenderColor::rgba(0.99, 0.46, 0.09, 0.96),
        );
        // Warm golden middle flame.
        flame_tongue(
            frame,
            hx + sway_a * 0.12,
            floor_y + 0.95,
            1.18 * fire,
            3.2 * h_scale,
            sway_b * 0.7,
            RenderColor::rgba(1.0, 0.74, 0.16, 0.98),
        );
        // Creamy hot core flame.
        flame_tongue(
            frame,
            hx + sway_b * 0.08,
            floor_y + 1.0,
            0.66 * fire,
            1.85 * h_scale,
            sway_a * 0.35,
            RenderColor::rgba(1.0, 0.96, 0.72, 0.98),
        );

        // Rising glowing ember sparks drifting gently up in the warm draft.
        for i in 0..8 {
            let cycle = ((t * (0.42 + (i % 3) as f32 * 0.09) + i as f32 * 0.37) % 1.0).max(0.0);
            let ex = hx + libm::sinf(i as f32 * 2.1 + t * 2.3) * (1.2 + cycle * 2.4);
            let ey = floor_y + 1.8 + cycle * (11.5 + (i % 3) as f32 * 2.0);
            let fade = libm::powf(1.0 - cycle, 1.4) * fire;
            let r = (0.16 + 0.06 * ((i + 1) % 2) as f32) * (0.6 + 0.4 * (1.0 - cycle));
            frame.push_primitive(
                CREATURE_LAYER,
                RenderPrimitive::Circle(RenderCircle::filled(
                    RenderPoint::new(ex, ey),
                    r,
                    RenderColor::rgba(1.0, 0.68 + 0.25 * (1.0 - cycle), 0.22, fade * 0.9),
                )),
            );
        }
    }

    // Lazy cooling smoke wisps during kindling and embers.
    if smoke > 0.02 {
        for i in 0..5 {
            let cycle = (t * 0.28 + i as f32 * 0.21) % 1.0;
            let sx = hx + libm::sinf(cycle * 4.5 + i as f32 * 1.3) * (0.8 + cycle * 1.4);
            let sy = floor_y + 1.4 + cycle * 9.0;
            let alpha = (1.0 - cycle) * cycle * 2.2 * smoke * 0.35;
            frame.push_primitive(
                CREATURE_LAYER,
                RenderPrimitive::Circle(RenderCircle::filled(
                    RenderPoint::new(sx, sy),
                    0.45 + cycle * 0.85,
                    RenderColor::rgba(0.76, 0.78, 0.84, alpha.min(0.35)),
                )),
            );
        }
    }

    // Front ring of rounded hearth river stones with warm firelit upper rim.
    let stones = [
        (
            -2.85_f32,
            0.56_f32,
            0.78_f32,
            0.56_f32,
            RenderColor::rgb(0.35, 0.34, 0.36),
        ),
        (-1.65, 0.52, 0.82, 0.52, RenderColor::rgb(0.43, 0.40, 0.39)),
        (-0.42, 0.54, 0.84, 0.54, RenderColor::rgb(0.33, 0.32, 0.35)),
        (0.82, 0.52, 0.80, 0.52, RenderColor::rgb(0.45, 0.41, 0.39)),
        (2.05, 0.55, 0.82, 0.55, RenderColor::rgb(0.37, 0.35, 0.37)),
        (3.02, 0.50, 0.70, 0.50, RenderColor::rgb(0.41, 0.38, 0.37)),
    ];
    for (ox, oy, rx, ry, color) in stones {
        let warm = (fire * 0.35 + ember * 0.15).min(0.4);
        let stone = RenderColor::rgb(
            (color.r + warm * 0.42).min(1.0),
            (color.g + warm * 0.16).min(1.0),
            color.b,
        );
        let pts: Vec<_> = (0..8)
            .map(|k| {
                let a = k as f32 * std::f32::consts::TAU / 8.0;
                RenderPoint::new(
                    hx + ox + libm::cosf(a) * rx,
                    (floor_y + oy + libm::sinf(a) * ry).max(floor_y),
                )
            })
            .collect();
        frame.push_primitive(
            CREATURE_LAYER,
            RenderPrimitive::Polygon(RenderPolygon::filled(pts, stone)),
        );
    }
}

fn flame_tongue(
    frame: &mut RenderFrame,
    cx: f32,
    base_y: f32,
    half_w: f32,
    height: f32,
    tip_sway: f32,
    color: RenderColor,
) {
    let pts = vec![
        RenderPoint::new(cx - half_w * 0.65, base_y),
        RenderPoint::new(cx - half_w, base_y + height * 0.28),
        RenderPoint::new(cx - half_w * 0.58 + tip_sway * 0.45, base_y + height * 0.66),
        RenderPoint::new(cx + tip_sway, base_y + height),
        RenderPoint::new(cx + half_w * 0.58 + tip_sway * 0.45, base_y + height * 0.66),
        RenderPoint::new(cx + half_w, base_y + height * 0.28),
        RenderPoint::new(cx + half_w * 0.65, base_y),
    ];
    frame.push_primitive(
        CREATURE_LAYER,
        RenderPrimitive::Polygon(RenderPolygon::filled(pts, color)),
    );
}

fn render_kettle_and_mugs(frame: &mut RenderFrame, visit: &CocoaVisit, t: f32) {
    let floor_y = visit.floor_y();
    let hx = visit.hearth_x;

    // Burnished copper kettle resting cleanly on the outer edge of the stone ring.
    let kx = hx + visit.duck_side * 3.35;
    let ky = floor_y + 1.05;
    let copper = RenderColor::rgb(0.80, 0.42, 0.18);
    let copper_hi = RenderColor::rgb(0.96, 0.68, 0.40);
    let dark_metal = RenderColor::rgb(0.24, 0.18, 0.15);
    // Kettle arched handle.
    for k in 0..7 {
        let a = std::f32::consts::PI * (k as f32 / 6.0);
        frame.push_primitive(
            ARENA_LAYER,
            RenderPrimitive::Circle(RenderCircle::filled(
                RenderPoint::new(kx + libm::cosf(a) * 0.85, ky + 0.65 + libm::sinf(a) * 0.78),
                0.13,
                dark_metal,
            )),
        );
    }
    // Spout pointing inward.
    let sp = -visit.duck_side;
    frame.push_primitive(
        ARENA_LAYER,
        RenderPrimitive::Polygon(RenderPolygon::filled(
            vec![
                RenderPoint::new(kx + sp * 0.65, ky - 0.10),
                RenderPoint::new(kx + sp * 1.48, ky + 0.58),
                RenderPoint::new(kx + sp * 1.32, ky + 0.76),
                RenderPoint::new(kx + sp * 0.55, ky + 0.30),
            ],
            copper,
        )),
    );
    // Kettle body & metallic gleam & lid knob.
    frame.push_primitive(
        ARENA_LAYER,
        RenderPrimitive::Circle(RenderCircle::filled(RenderPoint::new(kx, ky), 0.92, copper)),
    );
    frame.push_primitive(
        ARENA_LAYER,
        RenderPrimitive::Circle(RenderCircle::filled(
            RenderPoint::new(kx - sp * 0.25, ky + 0.24),
            0.34,
            copper_hi,
        )),
    );
    frame.push_primitive(
        ARENA_LAYER,
        RenderPrimitive::Circle(RenderCircle::filled(
            RenderPoint::new(kx, ky + 0.96),
            0.20,
            copper_hi,
        )),
    );
    if visit.fire_intensity > 0.35 {
        render_steam(
            frame,
            kx + sp * 1.45,
            ky + 0.85,
            t,
            0.75 * visit.fire_intensity,
        );
    }

    // Duck's cozy holly-red cocoa mug right in front of Duck's seat.
    let duck_mug_x = visit.duck_seat_x() - visit.duck_side * 2.15;
    let duck_mug_y = floor_y + visit.duck_mug_lift * 1.15;
    render_mug(
        frame,
        duck_mug_x,
        duck_mug_y,
        visit.duck_side,
        RenderColor::rgb(0.85, 0.18, 0.20),
        t,
    );

    // Crow's cozy pine-green cocoa mug right in front of Crow's seat.
    let crow_mug_x = visit.crow_seat_x() + visit.duck_side * 2.15;
    let crow_mug_y = floor_y + visit.crow_mug_lift * 1.25;
    render_mug(
        frame,
        crow_mug_x,
        crow_mug_y,
        -visit.duck_side,
        RenderColor::rgb(0.16, 0.58, 0.30),
        t + 1.7,
    );
}

fn render_mug(
    frame: &mut RenderFrame,
    x: f32,
    y: f32,
    handle_side: f32,
    mug_color: RenderColor,
    t: f32,
) {
    let w = 0.62;
    let h = 1.26;
    // Handle ring on bird's side.
    frame.push_primitive(
        CREATURE_LAYER,
        RenderPrimitive::Circle(RenderCircle::filled(
            RenderPoint::new(x + handle_side * (w + 0.24), y + h * 0.52),
            0.34,
            mug_color,
        )),
    );
    frame.push_primitive(
        CREATURE_LAYER,
        RenderPrimitive::Circle(RenderCircle::filled(
            RenderPoint::new(x + handle_side * (w + 0.24), y + h * 0.52),
            0.16,
            BACKGROUND_COLOR,
        )),
    );
    // Ceramic mug body.
    frame.push_primitive(
        CREATURE_LAYER,
        rectangle(
            RenderPoint::new(x - w, y),
            RenderPoint::new(x + w, y + h),
            mug_color,
            None,
        ),
    );
    // Cream ceramic stripe.
    frame.push_primitive(
        CREATURE_LAYER,
        rectangle(
            RenderPoint::new(x - w, y + h * 0.44),
            RenderPoint::new(x + w, y + h * 0.60),
            RenderColor::rgb(0.98, 0.94, 0.82),
            None,
        ),
    );
    // Rich dark cocoa rim & fluffy marshmallow/whipped-cream foam dots!
    frame.push_primitive(
        CREATURE_LAYER,
        rectangle(
            RenderPoint::new(x - w * 0.88, y + h - 0.10),
            RenderPoint::new(x + w * 0.88, y + h + 0.14),
            RenderColor::rgb(0.32, 0.16, 0.08),
            None,
        ),
    );
    for (mx, r) in [(-0.26, 0.18), (0.05, 0.22), (0.30, 0.16)] {
        frame.push_primitive(
            CREATURE_LAYER,
            RenderPrimitive::Circle(RenderCircle::filled(
                RenderPoint::new(x + mx, y + h + 0.16),
                r,
                RenderColor::rgb(0.99, 0.97, 0.94),
            )),
        );
    }
    // Gentle rising steam wisps!
    render_steam(frame, x, y + h + 0.45, t, 0.85);
}

fn render_steam(frame: &mut RenderFrame, x: f32, base_y: f32, t: f32, intensity: f32) {
    for i in 0..3 {
        let cycle = (t * 0.55 + i as f32 * 0.33) % 1.0;
        let sx = x + libm::sinf(cycle * 5.2 + i as f32 * 2.0) * (0.28 + cycle * 0.35);
        let sy = base_y + cycle * 2.8;
        let alpha = libm::sinf(cycle * std::f32::consts::PI) * 0.42 * intensity;
        frame.push_primitive(
            CREATURE_LAYER,
            RenderPrimitive::Circle(RenderCircle::filled(
                RenderPoint::new(sx, sy),
                0.20 + cycle * 0.22,
                RenderColor::rgba(0.95, 0.96, 1.0, alpha),
            )),
        );
    }
}

fn render_carried_tray(frame: &mut RenderFrame, visit: &CocoaVisit) {
    let dir = visit.duck.facing;
    let base = visit.duck.position + Vec2::new(dir * (DUCK_RADIUS * 1.95), -DUCK_RADIUS * 0.25);
    // Wooden tray + stacked kindling logs + little copper kettle silhouette.
    frame.push_primitive(
        ARENA_LAYER,
        rectangle(
            RenderPoint::new(base.x - 1.35, base.y - 0.18),
            RenderPoint::new(base.x + 1.35, base.y + 0.18),
            RenderColor::rgb(0.48, 0.30, 0.15),
            None,
        ),
    );
    for (ox, oy) in [(-0.45, 0.42), (0.35, 0.42), (-0.05, 0.82)] {
        frame.push_primitive(
            ARENA_LAYER,
            RenderPrimitive::Circle(RenderCircle::filled(
                RenderPoint::new(base.x + ox, base.y + oy),
                0.34,
                RenderColor::rgb(0.36, 0.21, 0.10),
            )),
        );
    }
}

fn render_marshmallow_twig(frame: &mut RenderFrame, visit: &CocoaVisit) {
    let dir = -visit.duck_side;
    let hand = visit.duck.position + Vec2::new(dir * (DUCK_RADIUS * 1.35), DUCK_RADIUS * 0.25);
    let target = Vec2::new(
        visit.hearth_x + visit.duck_side * 1.55,
        visit.floor_y() + 2.75,
    );
    let tip = hand + (target - hand) * visit.toast_reach;
    let along = (tip - hand).normalized();
    let perp = Vec2::new(-along.y, along.x) * 0.09;
    frame.push_primitive(
        CREATURE_LAYER,
        RenderPrimitive::Polygon(RenderPolygon::filled(
            vec![
                RenderPoint::new(hand.x + perp.x, hand.y + perp.y),
                RenderPoint::new(hand.x - perp.x, hand.y - perp.y),
                RenderPoint::new(tip.x - perp.x * 0.7, tip.y - perp.y * 0.7),
                RenderPoint::new(tip.x + perp.x * 0.7, tip.y + perp.y * 0.7),
            ],
            RenderColor::rgb(0.46, 0.28, 0.14),
        )),
    );
    // Marshmallow gently toasts from snow-white to warm golden caramel!
    let b = visit.toast_brown;
    let mallow = RenderColor::rgb(
        0.99 * (1.0 - b) + 0.86 * b,
        0.97 * (1.0 - b) + 0.62 * b,
        0.94 * (1.0 - b) + 0.30 * b,
    );
    frame.push_primitive(
        CREATURE_LAYER,
        RenderPrimitive::Circle(RenderCircle::filled(
            RenderPoint::new(tip.x, tip.y),
            0.34,
            mallow,
        )),
    );
}

fn draw_rotated_box(
    frame: &mut RenderFrame,
    layer: i32,
    center: Vec2,
    half: Vec2,
    angle: f32,
    color: RenderColor,
) {
    let corners = [
        Vec2::new(-half.x, -half.y),
        Vec2::new(half.x, -half.y),
        Vec2::new(half.x, half.y),
        Vec2::new(-half.x, half.y),
    ]
    .map(|p| {
        let r = center + p.rotate_radians(angle);
        RenderPoint::new(r.x, r.y)
    })
    .to_vec();
    frame.push_primitive(
        layer,
        RenderPrimitive::Polygon(RenderPolygon::filled(corners, color)),
    );
}
