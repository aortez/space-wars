//! Keep the vent in shot for ignition, then follow the actual casing.
use super::*;
use crate::launch::{Course, ROCK};
use engine_core::{
    canvas::{Canvas, Layer},
    workshop,
};
use engine_rapier::thruster::{EXHAUST_LENGTH, HALF, NOZZLE_RADIUS};

pub(super) fn landscape(state: &SpacelingLabState, pad: &Course, pilot: Vec2) -> RenderFrame {
    let world = &state.physics;
    let jet = world.motion(pad.jet.body()).unwrap();
    let rise = pad.height(world);
    let center = if pad.flight.is_some() {
        Vec2::new(jet.position.x, jet.position.y.max(0.9))
    } else {
        Vec2::new(
            (-0.7_f32).clamp(pilot.x - 2.4, pilot.x + 2.4),
            0.9_f32.max(pilot.y - 1.4),
        )
    };
    let height = 6.4 + rise.clamp(0., 12.) * 0.24;
    let mut f = RenderFrame::new(Camera2::new(point(center), height));
    let mut sky = Layer(&mut f, -22);
    sky.polygon(
        &[
            Vec2::new(-30., -8.),
            Vec2::new(30., -8.),
            Vec2::new(30., 40.),
            Vec2::new(-30., 40.),
        ],
        RenderColor::rgb(0.034, 0.075, 0.13),
    );
    for (l, r, b, t) in ROCK {
        sky.polygon(
            &[
                Vec2::new(l, b),
                Vec2::new(r, b),
                Vec2::new(r, t),
                Vec2::new(l, t),
            ],
            TERRAIN,
        );
    }
    for (l, r, _, t) in ROCK {
        line(&mut f, -19, Vec2::new(l, t), Vec2::new(r, t), OUTLINE, 1.);
    }
    // Height marks are fixed to the launch datum, even at apogee.
    let datum = jet.position.y - rise;
    for i in 0..=24 {
        let y = datum + i as f32;
        if (y - center.y).abs() > height * 0.34 {
            continue;
        }
        let at = Vec2::new(1.7, y);
        line(
            &mut f,
            -18,
            at,
            at + Vec2::X * if i % 2 == 0 { 0.38 } else { 0.2 },
            OUTLINE,
            1.5,
        );
        if i % 2 == 0 {
            text(&mut f, at + Vec2::X * 0.74, format!("{i} m"), OUTLINE, 13.);
        }
    }
    let mut layer = Layer(&mut f, -2);
    if pad.burning {
        let axis = Vec2::from_radians(jet.angle);
        let bell = jet.position - axis * HALF.x;
        let side = Vec2::new(-axis.y, axis.x) * NOZZLE_RADIUS;
        for (length, color) in [(1., SUIT), (0.67, YELLOW), (0.32, LIGHT)] {
            layer.polygon(
                &[
                    bell - side * length,
                    bell + side * length,
                    bell - axis * (EXHAUST_LENGTH * length),
                ],
                color,
            );
        }
    }
    workshop::engine(&mut layer, jet.position, jet.angle, HALF.x, pad.burning);
    let rig = pad.cradle;
    if let Some((at, angle)) = world.connection_pose(rig.clamp) {
        workshop::clamp(&mut layer, at, angle, jet.angle, HALF);
    }
    for id in [rig.guides[0].foot, rig.guides[1].foot, rig.restraint] {
        if let Some((at, angle)) = world.connection_pose(id) {
            let axis = Vec2::from_radians(angle);
            circle(&mut f, 3, at, 0.048, YELLOW);
            line(&mut f, 4, at - axis * 0.04, at + axis * 0.04, TERRAIN, 2.);
        }
    }
    if let Some(hand) = state.fastening.hand() {
        circle(&mut f, 6, hand, 0.055 * state.fastening.progress(), CYAN);
    }
    let phase = if pad.flight.is_some() {
        if pad.burning {
            "ASCENT"
        } else if jet.linear_velocity.y > 0.1 {
            "COAST"
        } else if jet.linear_velocity.y < -0.1 {
            "DESCENT"
        } else {
            "UNPOWERED"
        }
    } else if pad.burning {
        "STATIC TEST"
    } else if pad.demo {
        "FIRST FLIGHT   /   DEMO"
    } else {
        "FIRST FLIGHT   /   MANUAL"
    };
    text(
        &mut f,
        center + Vec2::Y * (height * 0.43),
        phase,
        LIGHT,
        20.,
    );
    text(
        &mut f,
        center + Vec2::Y * (height * 0.368),
        format!(
            "Height {rise:.2} m     Peak {:.2} m     Valve {:.2} s left",
            pad.apogee,
            pad.jet.remaining()
        ),
        CYAN,
        16.,
    );
    text(
        &mut f,
        center - Vec2::Y * (height * 0.41),
        hint(state, pad),
        YELLOW,
        16.,
    );
    f
}

fn hint(state: &SpacelingLabState, pad: &Course) -> String {
    let rig = pad.cradle;
    let w = &state.physics;
    if state.spaceling_snapshot().needs_get_up() {
        return "Space / A to stand when settled".into();
    }
    if [
        rig.guides[0].foot,
        rig.guides[1].foot,
        rig.clamp,
        rig.restraint,
    ]
    .into_iter()
    .any(|id| w.connection(id).is_some_and(|c| c.failure.is_some()))
    {
        return "Broken joint    R restarts".into();
    }
    if pad.flight.is_some() {
        return if pad.burning {
            "Release X / B to cut the burn"
        } else {
            "Free flight    R restarts"
        }
        .into();
    }
    let [table, stop] = rig.guides.map(|g| g.anchored(w));
    let tied = rig.restrained(w);
    let mounted = rig.mounted(w, &pad.jet);
    if state.fastening.hand().is_some() {
        let job = if !table || !stop {
            "Driving peg"
        } else if !mounted {
            "Clamping nose"
        } else if tied {
            "Pulling proof pin"
        } else {
            "Fitting proof pin"
        };
        return format!("{job}    {:.0}%", state.fastening.progress() * 100.);
    }
    if !stop {
        "Hold I / Y to peg the stop    J / RB for manual control"
    } else if !table {
        "Jump left past the table, face it and hold I / Y"
    } else if state.grip().is_some() {
        "Slide right to the stop    Down / S releases"
    } else if !mounted {
        let board = w.motion(rig.board.body).unwrap();
        let motor = w.motion(pad.jet.body()).unwrap();
        if (board.position.x - motor.position.x).abs() > 0.01 {
            "Down / S grips the board"
        } else {
            "Let the board settle    Hold I / Y to clamp"
        }
    } else if pad.jet.remaining() <= 0. {
        "Motor spent    R restarts"
    } else if !pad.jet.exhaust_clear(w) {
        "Valve closed    Clear the vent"
    } else if tied {
        if pad.cradle.proof_ready(&state.spaceling, w, &pad.jet) {
            "X / B for static proof    Save charge for flight"
        } else {
            "I / Y pulls the proof pin    Stand 2 m back to test"
        }
    } else if rig.ready(&state.spaceling, w, &pad.jet) {
        "Hold X / B to launch"
    } else {
        "Back away 2 m to launch    I / Y fits a proof pin"
    }
    .into()
}
