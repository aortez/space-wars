use engine_common::{
    Camera2, Fill, RenderCircle, RenderColor, RenderFrame, RenderLine, RenderPoint, RenderPolygon,
    RenderPrimitive, RenderText, Stroke, TextAnchor,
};
use engine_core::Vec2;
use engine_rapier::{
    spaceling::{
        SpacelingBalance,
        fetch::FetchStep,
        grip::{GripSnapshot, MAX_FORCE},
    },
    world::ColliderId,
};

use crate::{BUMPS, FIXED_HZ, Ground, SpacelingLabState};

mod bank;
mod launch;

const TERRAIN: RenderColor = RenderColor::rgb(0.09, 0.16, 0.23);
const OUTLINE: RenderColor = RenderColor::rgb(0.28, 0.51, 0.6);
const SUIT: RenderColor = RenderColor::rgb(1.0, 0.58, 0.23);
const LIGHT: RenderColor = RenderColor::rgb(0.86, 0.93, 0.97);
const CYAN: RenderColor = RenderColor::rgb(0.25, 0.93, 0.8);
const RED: RenderColor = RenderColor::rgb(1.0, 0.3, 0.3);
const YELLOW: RenderColor = RenderColor::rgb(1.0, 0.85, 0.3);
/// World height in view, m: the spaceling is 0.9 m tall.
const VIEW_HEIGHT: f32 = 8.0;
/// The suit is drawn on a frame twice the spaceling's size.
const SUIT_SCALE: f32 = 0.5;

pub(super) fn frame(state: &SpacelingLabState) -> RenderFrame {
    let spaceling = state.spaceling_snapshot();
    let center = spaceling.motion.position;
    let mut frame = match &state.ground {
        Ground::Planet(_) => planet(state, center, spaceling.up),
        Ground::Launch(course) => launch::landscape(state, course, center),
        Ground::Bank(trial) => bank::landscape(state, trial, center),
    };
    let held = state.grip();
    // A candidate grip is for the player. During construction the
    // builder's hand and the installed pins already mark the work.
    let target = if held.is_none()
        && !(state.builder.is_some() && state.is_construction_trial())
        && state.fastening.hand().is_none()
    {
        state.target()
    } else {
        None
    };
    let selected = held
        .map(|grip| grip.collider)
        .or_else(|| target.map(|(id, _)| id));
    let label = draw_wood(&mut frame, state, selected);
    if let Ground::Bank(trial) = &state.ground
        && let Some(mill) = &trial.mill
    {
        use engine_core::{canvas::Layer, workshop};
        use engine_rapier::thruster::HALF;
        let jet = state.physics.motion(mill.jet.body()).unwrap();
        let mut layer = Layer(&mut frame, -2);
        workshop::engine(&mut layer, jet.position, jet.angle, HALF.x, false);
        if let Some((root, angle)) = state.physics.connection_pose(mill.stand.clamp) {
            workshop::clamp(&mut layer, root, angle, jet.angle, HALF);
        }
        if state.fastening.sawing()
            && let Some(entry) = state.fastening.hand()
        {
            workshop::saw(
                &mut layer,
                entry,
                Vec2::X * state.facing,
                state.fastening.progress(),
            );
        }
    }
    if let Ground::Bank(trial) = &state.ground {
        let pins = trial
            .loft
            .into_iter()
            .flat_map(|l| [l.roof.foot, l.deck.foot]);
        for id in state
            .site()
            .into_iter()
            .flat_map(|site| site.pins())
            .chain(pins)
            .chain(
                trial
                    .mill
                    .as_ref()
                    .filter(|m| m.stand.anchored(&state.physics))
                    .map(|m| m.stand.foot),
            )
        {
            if let Some((at, angle)) = state.physics.connection_pose(id)
                && state
                    .physics
                    .connection(id)
                    .is_some_and(|joint| joint.failure.is_none())
            {
                let axis = Vec2::new(0.043, 0.).rotate_radians(angle);
                circle(&mut frame, 3, at, 0.065, TERRAIN);
                circle(&mut frame, 4, at, 0.052, YELLOW);
                line(&mut frame, 5, at - axis, at + axis, TERRAIN, 1.);
            }
        }
    }
    if let Some((_, position)) = target {
        frame.push_primitive(
            5,
            RenderPrimitive::Circle(RenderCircle {
                center: point(position),
                radius: 0.075,
                fill: None,
                stroke: Some(Stroke::new(YELLOW, 1.5)),
            }),
        );
    }
    if let Some(goal) = state.brain_goal {
        frame.push_primitive(
            5,
            RenderPrimitive::Circle(RenderCircle {
                center: point(goal),
                radius: 0.35,
                fill: None,
                stroke: Some(Stroke::new(YELLOW, 2.0)),
            }),
        );
        circle(&mut frame, 5, goal, 0.09, CYAN);
    }

    let local =
        |x, y| center + (Vec2::new(x, y) * SUIT_SCALE).rotate_radians(spaceling.motion.angle);
    let suit = match spaceling.balance {
        SpacelingBalance::Balanced => SUIT,
        SpacelingBalance::KnockedDown => RED,
        SpacelingBalance::Recovering => YELLOW,
    };
    let stride = if spaceling.balance != SpacelingBalance::Balanced {
        0.2
    } else if spaceling.grounded() {
        libm::sinf(state.gait_phase)
            * (spaceling.relative_speed.abs() / state.spaceling_spec.walk_speed).min(1.0)
    } else {
        0.45
    };
    if let Some(pack) = state.spaceling.jetpack() {
        let back = -state.facing;
        let nozzle = local(back * 0.31, -0.19);
        limb(&mut frame, local(back * 0.31, 0.29), nozzle, OUTLINE, 0.095);
        if pack.active {
            let plume = local(
                back * 0.31,
                -1.02 - 0.09 * libm::sinf(state.tick as f32 * 2.3),
            );
            line(&mut frame, 0, nozzle, plume, CYAN, 4.);
            line(&mut frame, 1, nozzle, nozzle.midpoint(plume), LIGHT, 2.);
        }
    }
    let work = state.fastening.hand();
    for side in [-1.0, 1.0] {
        let swing = stride * side;
        let hip = local(side * 0.1, -0.15);
        let knee = local(side * 0.12 + swing * 0.18, -0.48);
        let foot = local(side * 0.12 + swing * 0.3, -0.82 + swing.abs() * 0.1);
        limb(&mut frame, hip, knee, suit, 0.13 * SUIT_SCALE);
        limb(&mut frame, knee, foot, LIGHT, 0.12 * SUIT_SCALE);
        limb(
            &mut frame,
            foot,
            foot + local(state.facing * 0.12, 0.0) - center,
            LIGHT,
            0.13 * SUIT_SCALE,
        );
        let shoulder = local(side * 0.22, 0.32);
        if let Some(hand) = held
            .filter(|grip| grip.side == side)
            .map(|g| g.point)
            .or_else(|| work.filter(|_| state.facing == side))
        {
            let elbow = shoulder.midpoint(hand) + local(0.0, -0.14) - center;
            limb(&mut frame, shoulder, elbow, suit, 0.07);
            limb(&mut frame, elbow, hand, LIGHT, 0.06);
            circle(&mut frame, 5, hand, 0.065, YELLOW);
        } else {
            limb(
                &mut frame,
                shoulder,
                local(side * 0.36 - swing * 0.12, -0.1),
                suit,
                0.12 * SUIT_SCALE,
            );
        }
    }
    frame.push_primitive(
        2,
        RenderPrimitive::Polygon(RenderPolygon {
            points: [(-0.23, -0.2), (0.23, -0.2), (0.26, 0.4), (-0.26, 0.4)]
                .map(|(x, y)| point(local(x, y)))
                .to_vec(),
            fill: Some(Fill::new(suit)),
            stroke: Some(Stroke::new(LIGHT, 1.2)),
        }),
    );
    circle(&mut frame, 3, local(0.0, 0.63), 0.25 * SUIT_SCALE, LIGHT);
    circle(
        &mut frame,
        4,
        local(state.facing * 0.1, 0.65),
        0.14 * SUIT_SCALE,
        TERRAIN,
    );

    if matches!(state.ground, Ground::Planet(_))
        && let Some(support) = spaceling.support
    {
        circle(&mut frame, 5, support.position, 0.045, CYAN);
        line(
            &mut frame,
            5,
            support.position,
            support.position + support.normal * 0.4,
            CYAN,
            1.5,
        );
    }
    if matches!(state.ground, Ground::Planet(_)) && state.gravity.length_squared() > 0.001 {
        let start = local(-state.facing * 1.3, 0.6);
        let end = start + state.gravity.normalized() * 0.55;
        line(&mut frame, 5, start, end, SUIT, 1.5);
        circle(&mut frame, 5, end, 0.035, SUIT);
    }
    if let Some(shove) = state
        .last_shove
        .filter(|shove| state.tick.saturating_sub(shove.tick) < u64::from(FIXED_HZ) / 2)
    {
        circle(&mut frame, 5, shove.point, 0.06, RED);
        line(
            &mut frame,
            5,
            shove.point,
            shove.point + shove.velocity_delta * 0.125,
            RED,
            3.0,
        );
    }

    if state.is_launch_trial() {
        return frame;
    }
    let prompt = if spaceling.needs_get_up() {
        "A / Space to get up when settled".to_owned()
    } else if let Ground::Bank(trial) = &state.ground {
        bank::hint(state, trial, center, held, &label)
    } else if let Some(grip) = held {
        format!(
            "{label}    {}    {:.2} / {MAX_FORCE:.1} kN    Down / S to release",
            grip.motion.label(),
            grip.force
        )
    } else if let Some(loss) = state.grip_loss() {
        loss.label().to_owned()
    } else if target.is_some() {
        format!("{label}    Down / S to grip")
    } else {
        "Face wood or a slope and tap Down / S to grip".to_owned()
    };
    if let Ground::Bank(trial) = &state.ground {
        bank::controls(&mut frame, prompt, trial.layout, state.builder.is_some());
        return frame;
    }
    let rotation = frame.camera.rotation;
    let hud = |x: f32, y: f32| center + Vec2::new(x, y).rotate_radians(rotation);
    text(&mut frame, hud(0.0, 3.50), "SPACELING LAB", LIGHT, 20.0);
    text(
        &mut frame,
        hud(0.0, 3.18),
        "D-pad / A,D / arrows: walk    A / Space: jump or get up",
        LIGHT,
        14.0,
    );
    text(
        &mut frame,
        hud(0.0, 2.94),
        "B / X  shove    K / West  shelter    W / Up  counterweight    U / LB  scavenge",
        LIGHT,
        14.0,
    );
    text(
        &mut frame,
        hud(0.0, 2.46),
        format!("{prompt}    Slips {}", state.slips),
        YELLOW,
        16.0,
    );

    let balance = match spaceling.balance {
        SpacelingBalance::Balanced => "BALANCED",
        SpacelingBalance::KnockedDown => "KNOCKED DOWN",
        SpacelingBalance::Recovering => "RECOVERING",
    };
    text(
        &mut frame,
        hud(0.0, -2.80),
        format!(
            "{balance}    recovery {:.0}%    knockdowns {}    recoveries {}    shoves {}",
            spaceling.recovery_progress * 100.0,
            spaceling.knockdowns,
            spaceling.recoveries,
            state.shoves,
        ),
        suit,
        16.0,
    );
    let status = if spaceling.grounded() {
        "GROUNDED"
    } else {
        "AIRBORNE"
    };
    let support = spaceling.support.map_or_else(
        || "none".into(),
        |contact| {
            format!(
                "{}:{}",
                contact.collider.entity.value(),
                contact.collider.part
            )
        },
    );
    text(
        &mut frame,
        hud(0.0, -3.10),
        format!(
            "{status}    support {support}    contacts {}    relative speed {:+.2}",
            spaceling.contacts, spaceling.relative_speed,
        ),
        CYAN,
        16.0,
    );
    let air = if spaceling.grounded() {
        state.last_airtime_ticks
    } else {
        state.airborne_ticks
    };
    text(
        &mut frame,
        hud(0.0, -3.40),
        format!(
            "gravity {:.1}    jumps {}    landings {}    air {:.2}s    planet {:.3} rad/s",
            state.gravity.length(),
            spaceling.jumps,
            state.landings,
            air as f32 / FIXED_HZ as f32,
            state.config.planet_angular_velocity,
        ),
        LIGHT,
        14.0,
    );
    frame
}

fn planet(state: &SpacelingLabState, center: Vec2, up: Vec2) -> RenderFrame {
    let rotation = Camera2::rotation_for_up(up.x, up.y);
    let mut frame = RenderFrame::new(Camera2::with_rotation(point(center), VIEW_HEIGHT, rotation));
    frame.push_primitive(
        -20,
        RenderPrimitive::Circle(RenderCircle {
            center: point(state.planet.center),
            radius: state.planet.radius,
            fill: Some(Fill::new(TERRAIN)),
            stroke: Some(Stroke::new(OUTLINE, 1.5)),
        }),
    );
    for bump in BUMPS {
        let angle = state.planet.angle + bump.surface_angle;
        let origin = state.planet.center
            + Vec2::from_radians(angle) * bump.radial_center_distance(state.planet.radius);
        let points = bump
            .local_vertices()
            .map(|p| point(origin + p.rotate_radians(angle - std::f32::consts::FRAC_PI_2)))
            .to_vec();
        frame.push_primitive(
            -19,
            RenderPrimitive::Polygon(RenderPolygon {
                points,
                fill: Some(Fill::new(RenderColor::rgb(0.37, 0.28, 0.19))),
                stroke: Some(Stroke::new(SUIT, 1.2)),
            }),
        );
    }
    // Planet-local marks make support rotation visible without terrain textures.
    for index in 0..40 {
        let angle = state.planet.angle + index as f32 * std::f32::consts::TAU / 40.0;
        let normal = Vec2::from_radians(angle);
        line(
            &mut frame,
            -18,
            state.planet.center + normal * (state.planet.radius - 0.35),
            state.planet.center + normal * (state.planet.radius - 0.075),
            OUTLINE,
            1.0,
        );
    }

    frame
}

fn draw_wood(
    frame: &mut RenderFrame,
    state: &SpacelingLabState,
    selected: Option<ColliderId>,
) -> String {
    let mut label = String::new();
    if selected.is_some_and(|id| id.entity == crate::PLANET_ID) {
        label.push_str("Slope");
    }
    for sample in state.wood() {
        let motion = state.physics.motion(sample.body).unwrap();
        let highlight = selected.is_some_and(|id| id.entity == sample.body.entity);
        if highlight {
            let (name, mass) = if let Some(site) = state.site()
                && site.roof.ends.is_some()
                && site.roof.pieces().any(|piece| piece.body == sample.body)
                && site.roof.intact(&state.physics)
            {
                let mass = site
                    .roof
                    .pieces()
                    .map(|p| state.physics.body_mass(p.body).unwrap())
                    .sum();
                ("Roof beam", mass)
            } else if state.physics.contains_joint(crate::shelter::HINGE) {
                let mass = state
                    .wood()
                    .iter()
                    .map(|s| state.physics.body_mass(s.body).unwrap())
                    .sum();
                (sample.name, mass)
            } else {
                (sample.name, state.physics.body_mass(sample.body).unwrap())
            };
            let precision = if state.is_construction_trial() { 2 } else { 1 };
            label = format!("{name}  {:.precision$} kg", mass * 1000.);
        }
        // The cutter leaves the grain on local Y. The renderer expects
        // local X, including when the pilot turns a plank on end.
        let (angle, half) = if sample.half.y > sample.half.x && !sample.rounded {
            (
                motion.angle + std::f32::consts::FRAC_PI_2,
                Vec2::new(sample.half.y, sample.half.x),
            )
        } else {
            (motion.angle, sample.half)
        };
        engine_common::draw_loose_wood(
            frame,
            point(motion.position),
            angle,
            point(half),
            sample.rounded,
            if highlight {
                Stroke::new(YELLOW, 2.0)
            } else {
                Stroke::new(SUIT, 1.0)
            },
        );
        if let Some(job) = state.bank_builder().and_then(|b| b.fetch()) {
            let id = sample.body.entity.value();
            let rejected = job.sightings().any(|s| s.object == id && s.rejected);
            let active = job.target() == Some(id) && job.step() != FetchStep::Ready;
            if rejected || active {
                let top = state.physics.body_solid_bounds(sample.body).unwrap().1.y;
                let at = Vec2::new(motion.position.x, top + 0.25);
                for side in [-1., 1.] {
                    let d = Vec2::new(0.10 * side, 0.10);
                    if rejected {
                        line(frame, 5, at + d, at - d, RED, 3.);
                    } else {
                        line(frame, 5, at + d, at - Vec2::Y * 0.03, CYAN, 3.);
                    }
                }
            }
        }
    }
    label
}

fn point(value: Vec2) -> RenderPoint {
    RenderPoint::new(value.x, value.y)
}

// Stroke widths are screen pixels. Use filled geometry for limb thickness in
// world units so the silhouette survives both zoom and either renderer.
fn limb(frame: &mut RenderFrame, start: Vec2, end: Vec2, color: RenderColor, width: f32) {
    let direction = (end - start).normalized();
    let offset = Vec2::new(-direction.y, direction.x) * (width * 0.5);
    frame.push_primitive(
        1,
        RenderPrimitive::Polygon(RenderPolygon::filled(
            [start + offset, end + offset, end - offset, start - offset]
                .map(point)
                .to_vec(),
            color,
        )),
    );
    circle(frame, 1, start, width * 0.5, color);
    circle(frame, 1, end, width * 0.5, color);
}

fn circle(frame: &mut RenderFrame, layer: i32, center: Vec2, radius: f32, color: RenderColor) {
    frame.push_primitive(
        layer,
        RenderPrimitive::Circle(RenderCircle::filled(point(center), radius, color)),
    );
}

fn line(
    frame: &mut RenderFrame,
    layer: i32,
    start: Vec2,
    end: Vec2,
    color: RenderColor,
    width: f32,
) {
    frame.push_primitive(
        layer,
        RenderPrimitive::Line(RenderLine::new(
            point(start),
            point(end),
            Stroke::new(color, width),
        )),
    );
}

fn text(
    frame: &mut RenderFrame,
    position: Vec2,
    value: impl Into<String>,
    color: RenderColor,
    size: f32,
) {
    let mut text = RenderText::new(point(position), value);
    text.anchor = TextAnchor::Center;
    text.color = color;
    text.size = size;
    frame.push_primitive(10, RenderPrimitive::Text(text));
}
