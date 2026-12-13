//! Keep the drip line and gauges in a fixed view during the experiment.
//! Follow the suit if it leaves that view, for example after a test shove.
use super::*;
use crate::shelter::{CEILING, CYCLE, GAUGES, HEIGHT, SHOWER, Trial, WALL, WIDTH};

const REST_Y: f32 = 1.3;
const SKY: RenderColor = RenderColor::rgb(0.041, 0.084, 0.15);
const ROCK: RenderColor = RenderColor::rgb(0.13, 0.22, 0.28);
const RAIN: RenderColor = RenderColor::rgb(0.39, 0.77, 1.0);

fn polygon<const N: usize>(
    frame: &mut RenderFrame,
    layer: i32,
    points: [(f32, f32); N],
    color: RenderColor,
) {
    frame.push_primitive(
        layer,
        RenderPrimitive::Polygon(RenderPolygon::filled(
            points.map(|(x, y)| RenderPoint::new(x, y)).to_vec(),
            color,
        )),
    );
}

pub(super) fn hint(
    state: &SpacelingLabState,
    trial: &Trial,
    pilot: Vec2,
    force: Option<f32>,
    label: &str,
) -> String {
    // The cue describes the current span. Only water reaching the gauges
    // and the suit tells the player whether it works.
    let span = state
        .wood()
        .iter()
        .filter_map(|piece| state.physics.body_solid_bounds(piece.body))
        .filter(|(min, _)| min.x <= 0. && min.y >= 2. * state.spaceling_spec.half_height())
        .map(|(_, max)| max.x)
        .fold(0.0_f32, f32::max);
    if let Some(builder) = state.builder {
        return format!("{}    {span:.2} m over edge", builder.hint(state.tick));
    }
    if let Some(force) = force {
        format!("{span:.2} m over edge    {force:.2} kN    S / Down to release")
    } else if !trial.clear(&state.physics) {
        "Bank blocked    Move the wood or tap K twice to retry".into()
    } else if pilot.y > HEIGHT {
        if span >= 2. * state.spaceling_spec.radius {
            "Jump right past the bough, then walk left underneath".into()
        } else if !label.is_empty() {
            format!("{label}    S / Down to grip, then push right for half a second")
        } else {
            "Face the bough to grip it or jump past it to test the bare bank".into()
        }
    } else if (0.0..WIDTH).contains(&pilot.x) {
        "At the bank    Watch the suit and compare the two gauges".into()
    } else {
        "Walk to the bank and compare the two gauges".into()
    }
}

pub(super) fn landscape(state: &SpacelingLabState, trial: &Trial, pilot: Vec2) -> RenderFrame {
    let center = Vec2::new(pilot.x.signum() * (pilot.x.abs() - 3.6).max(0.), REST_Y);
    let focus = Vec2::new(center.x, REST_Y.max(pilot.y - 2.4));
    let mut frame = RenderFrame::new(Camera2::new(point(focus), VIEW_HEIGHT));
    let f = &mut frame;
    polygon(
        f,
        -22,
        [(-16., -3.), (16., -3.), (16., CEILING), (-16., CEILING)],
        SKY,
    );
    // Distant ridges behind the rain.
    polygon(
        f,
        -21,
        [
            (-16., 0.),
            (-16., 2.8),
            (-6.8, 2.3),
            (-4.3, 3.5),
            (-1., 1.3),
            (1.9, 2.3),
            (2.5, 2.1),
            (5.2, 3.25),
            (9., 1.2),
            (16., 2.3),
            (16., 0.),
        ],
        RenderColor::rgb(0.075, 0.14, 0.22),
    );
    polygon(
        f,
        -20,
        [
            (-16., 0.),
            (-16., 2.),
            (-5.2, 2.35),
            (-3., 1.6),
            (0.6, 1.2),
            (3.7, 1.7),
            (6.1, 2.5),
            (16., 1.),
            (16., 0.),
        ],
        RenderColor::rgb(0.06, 0.115, 0.18),
    );

    polygon(
        f,
        -19,
        [(-16., -3.), (16., -3.), (16., 0.), (-16., 0.)],
        TERRAIN,
    );
    polygon(
        f,
        -19,
        [(-WALL, 0.), (0., 0.), (0., HEIGHT), (-WALL, HEIGHT)],
        ROCK,
    );
    polygon(
        f,
        -18,
        [
            (-WALL, 0.),
            (-WALL, 0.65),
            (-4., 0.82),
            (-3.1, 0.5),
            (-1.3, 0.66),
            (0., 0.42),
            (0., 0.),
        ],
        TERRAIN,
    );
    for x in [-WALL, WALL] {
        polygon(
            f,
            -18,
            [(x, 0.), (x, CEILING), (x * 2., CEILING), (x * 2., 0.)],
            ROCK,
        );
    }
    if focus.y + VIEW_HEIGHT * 0.5 >= CEILING {
        polygon(
            f,
            -18,
            [(-16., CEILING), (16., CEILING), (16., 16.), (-16., 16.)],
            ROCK,
        );
    }
    for (a, b) in [
        ((-WALL, HEIGHT), (0., HEIGHT)),
        ((0., HEIGHT), (0., 0.)),
        ((0., 0.), (WALL, 0.)),
    ] {
        line(
            f,
            -16,
            Vec2::new(a.0, a.1),
            Vec2::new(b.0, b.1),
            OUTLINE,
            2.,
        );
    }
    for drop in trial.water.parcels() {
        let head = drop.position;
        if head.y < 0. {
            continue;
        }
        if drop.velocity.length_squared() > 1. {
            line(f, -10, head - drop.velocity * 0.015, head, RAIN, 1.4);
        } else {
            circle(f, -10, head, 0.016, RAIN);
        }
    }

    let catches = trial.catches();
    for (i, (name, color)) in [("BANK", CYAN), ("OPEN", RAIN)].into_iter().enumerate() {
        let at = Vec2::new(GAUGES[i] + WIDTH / 2., 0.);
        let end = Vec2::new(WIDTH / 2., 0.);
        line(f, -8, at - end, at + end, color, 4.);
        line(f, -8, at, at - Vec2::Y * 0.23, color, 1.);
        text(f, at - Vec2::Y * 0.46, name, color, 14.);
        text(
            f,
            at - Vec2::Y * 0.76,
            format!("{} drops", catches[i]),
            LIGHT,
            17.,
        );
    }
    let clear = trial.clear(&state.physics);
    let place = if clear {
        "Room to stand"
    } else {
        "Bank blocked"
    };
    let phase = state.tick.saturating_sub(1) % CYCLE;
    let (weather, remaining) = if phase < SHOWER {
        ("Rain ends", SHOWER - phase)
    } else {
        ("Next shower", CYCLE - phase)
    };
    let seconds = |ticks: u64| ticks as f32 / FIXED_HZ as f32;
    let status = center - Vec2::Y * 2.78;
    text(
        f,
        status - Vec2::new(2.6, 0.),
        format!("{weather} in {:.1} s", seconds(remaining)),
        LIGHT,
        16.,
    );
    text(f, status, place, if clear { CYAN } else { RED }, 16.);
    text(
        f,
        status + Vec2::new(2.6, 0.),
        format!("Suit contact {:.2} s", seconds(trial.contact_ticks)),
        if trial.contact_ticks > 0 {
            YELLOW
        } else {
            LIGHT
        },
        16.,
    );
    frame
}

pub(super) fn controls(frame: &mut RenderFrame, prompt: String, building: bool) {
    let center = Vec2::new(frame.camera.center.x, frame.camera.center.y);
    let (title, toggle) = if building {
        ("SHELTER BUILDER", "J / RB  manual")
    } else {
        ("RAIN SHELTER", "J / RB  build")
    };
    text(frame, center + Vec2::Y * 3.53, title, LIGHT, 21.);
    text(frame, center + Vec2::Y * 3.13, prompt, YELLOW, 16.);
    for (x, control) in [
        (-3.6, "A / D  walk"),
        (-1.9, "Space  jump"),
        (-0.1, "S / Down  grip"),
        (1.8, toggle),
        (3.7, "K / West  planet"),
    ] {
        text(
            frame,
            Vec2::new(center.x + x, REST_Y - 3.32),
            control,
            RenderColor::rgb(0.60, 0.78, 0.86),
            15.,
        );
    }
}
