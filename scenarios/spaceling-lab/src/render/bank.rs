//! Keep the drip line and gauges in a fixed view during the experiment.
//! Follow the suit if it leaves that view, for example after a test shove.
use super::*;
use crate::shelter::{
    CEILING, CYCLE, HEIGHT, Layout, LogSupport, NOTCH_FLOOR, NOTCH_LEFT, NOTCH_RIGHT, NOTCH_ROCKS,
    RISE, SHELF, SHOWER, TOE, TOE_HEIGHT, Trial, WALL, WIDTH,
};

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
    held: Option<GripSnapshot>,
    label: &str,
) -> String {
    if trial.layout == Layout::Loft {
        use engine_rapier::spaceling::shelter::loft::LoftStage::*;
        if trial.loft.is_none() {
            return "No clear pair of rails above the flood mark".into();
        }
        if let Some(crate::shelter::Builder::Loft(b)) = state.builder {
            let piece = if b.working_on_deck() { "deck" } else { "roof" };
            return match b.stage() {
                SecureStock | SaveStock => "Peg the waiting board to the bank".into(),
                CrossBank => "Clear the log and land beside the roof".into(),
                NeedSpare => "The roof needs another board".into(),
                Approach if b.fasten_held() => "Pull the temporary peg".into(),
                Approach | Grip | Carry | Settle if b.storing_deck() => {
                    "Rest the deck on the lower rail".into()
                }
                Recharge | WalkOff if b.storing_deck() => {
                    "Leave the deck loose and climb up to the roof".into()
                }
                ReachAround | PullFree => format!("Pull the {piece} clear"),
                ReachLog => "Reach the end of the log over the deck".into(),
                PushAside => "Push the log clear of the deck".into(),
                ChangeSides => "Move around the board for takeoff".into(),
                LiftBoots => format!("Hop clear of the {piece}"),
                StepAside => format!("Step clear of the {piece}"),
                Align | Slide => format!("Centre the {piece} on its rail"),
                Rejoin => format!("Fly back to the {piece}"),
                Approach | Grip => format!("Pick up the {piece} board"),
                BankFlight => format!("Land on the bank with the {piece}"),
                BankRecharge => format!("Hold the {piece} and recharge"),
                Carry | Settle => format!("Land the {piece} on its rail"),
                Fasten => format!(
                    "Fasten the {piece}    {:.0}%",
                    state.fastening.progress() * 100.
                ),
                Recharge => "Recharge before leaving the roof".into(),
                WalkOff => "Walk clear before descending".into(),
                Descend => "Fly back to the stock".into(),
                Enter | Return => "Step onto the deck".into(),
                Inside => "At home above the flood mark".into(),
                Divert => "Set down the load and recharge".into(),
                Evacuate | Outside => "Move clear of the rack".into(),
                Stopped => "Delivery interrupted    J / RB for manual control".into(),
            };
        }
        if let Some(grip) = held {
            return format!(
                "{label}    {:.2} / {MAX_FORCE:.1} kN    S / Down to release",
                grip.force
            );
        }
        if state.fastening.hand().is_some() {
            return format!(
                "Working on peg    {:.0}%",
                state.fastening.progress() * 100.
            );
        }
        return "Hold I / Y to fasten or unpin    Hold jump to fly    J / RB for the builder"
            .into();
    }
    if trial.layout.is_build() {
        use engine_rapier::spaceling::shelter::build::BuildStage::*;
        if let Some(crate::shelter::Builder::Mill(sawyer)) = state.builder {
            use engine_rapier::spaceling::shelter::mill::SawStage::*;
            let cue = match sawyer.stage() {
                Saw => {
                    return format!(
                        "Saw a roof plank    {:.0}%",
                        state.fastening.progress() * 100.
                    );
                }
                Unpin => "Pull the mill peg",
                Pull => return format!("Pull the plank off the sled    {label}"),
                Clear => "Leave room for the plank to settle",
                Return => "Fly back to the saw",
                Ready => "Roof planks ready",
                Stopped => "Saw interrupted    J / RB for manual control",
            };
            return cue.into();
        }
        let Some(builder) = state.construction() else {
            if let Some(grip) = held {
                return format!(
                    "{label}    {:.2} / {MAX_FORCE:.1} kN    S / Down to release",
                    grip.force
                );
            }
            if let Some(mill) = trial.mill.as_ref().filter(|mill| !mill.full()) {
                let cue = if mill.stand.anchored(&state.physics) {
                    "pull the peg at the bare end"
                } else {
                    "saw at nozzle or peg bare end"
                };
                return format!(
                    "Hold I / Y to {cue}    {:.0}%    J / RB to build",
                    state.fastening.progress() * 100.
                );
            }
            if state.fastening.hand().is_some() {
                return format!("Fitting pin    {:.0}%", state.fastening.progress() * 100.);
            }
            return "Hold I / Y to fasten    Hold jump to fly    J / RB to build".into();
        };
        let roof = builder.building_roof();
        let cue = match builder.stage() {
            CrossBase => "Fly over the planks to the base",
            Peg => "Pin the base to the ground",
            CrossFloor => "Jump past the floorboard",
            PushFloor => "Push the floorboard and leave a gap for runoff",
            PinFloor => "Pin the floorboard to the ground",
            CrossStock => "Jump past the loose planks",
            PushStock => "Slide the planks end to end",
            Mount => "Jump onto the middle plank",
            Splice => "Join the planks into a beam",
            Cross if roof => "Jump over the wall to fetch the roof",
            Cross => "Jump to the far side of the second block",
            Approach if state.spaceling_snapshot().energy < 0.999 => "Recharge for the lift",
            Approach | Grip if roof => "Take the end of the beam",
            Approach | Grip => "Grip the second block",
            Lift if roof => "Lift the beam clear of the wall",
            Lift => "Fly the block onto the base",
            Lower => "Lower the far end onto the wall",
            Land if roof => "Land beside the wall",
            Land => "Set the block down",
            Pull => "Pull back to lay the roof flat",
            GoAround => "Cross the wall to push from the other side",
            Align => "Push the block into line",
            Fit if roof => "Fasten the roof from inside",
            Fit => "Join the blocks",
            Leave => "Walk out to check the opening",
            Return => "Return under the roof",
            Brace => "Pin the inside foot of the wall",
            Reanchor => "Pin the standing wall to the ground",
            Inside => "Under cover    Compare the gauges",
            Evacuate => "Roof giving way    Get clear",
            SeekAir => "Swim clear    Wait for dry footing",
            Outside => "Outside    Check the damaged shelter",
            Stopped => "Build interrupted    J / RB for manual control",
        };
        return match held {
            Some(grip) => format!("{cue}    {label}    {:.2} / {MAX_FORCE:.1} kN", grip.force),
            None => cue.into(),
        };
    }
    // The cue describes the current span. Only water reaching the gauges
    // and the suit tells the player whether it works.
    let span = state
        .wood()
        .iter()
        .filter_map(|piece| state.physics.body_solid_bounds(piece.body))
        .filter(|(min, _)| min.x <= 0. && min.y >= 2. * state.spaceling_spec.half_height())
        .map(|(_, max)| max.x)
        .fold(0.0_f32, f32::max);
    if let Some(builder) = state.bank_builder() {
        if let Some(grip) = held
            && let Some(job) = builder.fetch()
            && matches!(job.step(), FetchStep::Grip | FetchStep::Haul)
        {
            if job.clearance().is_some() {
                return format!("Resuming the haul    {label}    {}", grip.motion.label());
            }
            return format!(
                "{label}    {}    {:.2} / {MAX_FORCE:.1} kN",
                grip.motion.label(),
                grip.force
            );
        }
        return format!("{}    {span:.2} m over edge", builder.hint(state.tick));
    }
    let force = held.map(|grip| grip.force);
    if trial.layout.weighted() {
        if !trial.clear(&state.physics) {
            return if state.is_scavenging_trial() {
                "Bank blocked    U / LB for the next search".into()
            } else {
                "Bank blocked    W / Up to try again".into()
            };
        }
        if pilot.y < HEIGHT {
            return "Stand at the bottom step and watch for leaks".into();
        }
        if let Some(force) = force {
            if state.is_scavenging_trial() && pilot.x < SHELF - 1. {
                return format!("{label}    {force:.2} kN    Walk to push or pull");
            }
            if span > trial.layout.wood()[0].half.x {
                return format!("{force:.2} kN    Stop and release, or back up to unload");
            }
            return format!("{force:.2} kN    Push right for half a second, stop, then release");
        }
        if span > trial.layout.wood()[0].half.x {
            return "Jump right to test it or pull the half log back".into();
        }
        if label.is_empty() {
            return "Walk up to the wood and face it to grip".into();
        }
        return format!("{label}    S / Down to grip    J / RB for the builder");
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
    let building = trial.layout.is_build();
    let rest: f32 = if state.is_scavenging_trial() && !building {
        -1.7
    } else {
        0.
    };
    let center = Vec2::new(rest.clamp(pilot.x - 3.6, pilot.x + 3.6), REST_Y);
    let (focus, height) = if trial.layout == Layout::Loft {
        // Keep the approach above the top rail and the two gauges in view.
        (Vec2::new(0.35, 2.8), 10.5)
    } else {
        (Vec2::new(center.x, REST_Y.max(pilot.y - 2.4)), VIEW_HEIGHT)
    };
    let mut frame = RenderFrame::new(Camera2::new(point(focus), height));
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
    let back = if trial.layout == Layout::BlockedPath {
        for (left, right, top) in NOTCH_ROCKS {
            polygon(
                f,
                -19,
                [(left, 0.), (right, 0.), (right, top), (left, top)],
                ROCK,
            );
        }
        let top = HEIGHT + RISE;
        let rim = [
            Vec2::new(-WALL, top),
            Vec2::new(NOTCH_LEFT, top),
            Vec2::new(NOTCH_LEFT, NOTCH_FLOOR),
            Vec2::new(NOTCH_RIGHT, NOTCH_FLOOR),
            Vec2::new(NOTCH_RIGHT, top),
        ];
        for edge in rim.windows(2) {
            line(f, -16, edge[0], edge[1], OUTLINE, 2.);
        }
        NOTCH_RIGHT
    } else {
        -WALL
    };
    if !building {
        polygon(
            f,
            -19,
            [(back, 0.), (0., 0.), (0., HEIGHT), (back, HEIGHT)],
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
    }
    for x in [-WALL, WALL] {
        polygon(
            f,
            -18,
            [(x, 0.), (x, CEILING), (x * 2., CEILING), (x * 2., 0.)],
            ROCK,
        );
    }
    if focus.y + height * 0.5 >= CEILING {
        polygon(
            f,
            -18,
            [(-16., CEILING), (16., CEILING), (16., 16.), (-16., 16.)],
            ROCK,
        );
    }
    let (left, lower) = if trial.layout.weighted() {
        for (x0, y0, x1, y1) in [
            (back, HEIGHT, SHELF, HEIGHT + RISE),
            (0., 0., TOE, TOE_HEIGHT),
        ] {
            polygon(f, -18, [(x0, y0), (x0, y1), (x1, y1), (x1, y0)], ROCK);
            let corner = Vec2::new(x1, y1);
            line(f, -16, Vec2::new(x0, y1), corner, OUTLINE, 2.);
            line(f, -16, corner, Vec2::new(x1, y0), OUTLINE, 2.);
        }
        // Mark the actual lip even when the branch covers it.
        polygon(
            f,
            -12,
            [(-0.09, HEIGHT - 0.14), (0., HEIGHT), (0.09, HEIGHT - 0.14)],
            YELLOW,
        );
        (SHELF, TOE_HEIGHT)
    } else {
        (-WALL, 0.)
    };
    let height = if building { 0. } else { HEIGHT };
    for (a, b) in [
        ((left, height), (0., height)),
        ((0., height), (0., lower)),
        ((trial.layout.foot(), 0.), (WALL, 0.)),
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
    if trial.layout == Layout::Loft {
        use crate::shelter::loft::{HALF, HIGH_WATER, RAILS, X};
        // The rails bolt to an open frame behind the playing plane.
        let brace = RenderColor::rgb(0.13, 0.24, 0.30);
        for sign in [-1., 1.] {
            let x = X + sign * (HALF.x - 0.1);
            line(
                f,
                -17,
                Vec2::new(x, 0.),
                Vec2::new(x, RAILS[2] - HALF.y),
                brace,
                5.,
            );
            for span in RAILS.windows(2) {
                line(
                    f,
                    -17,
                    Vec2::new(x, span[0] - HALF.y),
                    Vec2::new(2. * X - x, span[1] - HALF.y),
                    brace,
                    1.6,
                );
            }
        }
        // A mark from the previous flood, well above the bottom rail.
        for i in 0..13 {
            let x = X - 1.45 + i as f32 * 0.24;
            line(
                f,
                -12,
                Vec2::new(x, HIGH_WATER),
                Vec2::new(x + 0.15, HIGH_WATER),
                RAIN,
                2.,
            );
        }
        text(
            f,
            Vec2::new(X - 1.42, HIGH_WATER + 0.27),
            format!("High water   {HIGH_WATER:.2} m"),
            RAIN,
            14.,
        );
        for (i, y) in RAILS.into_iter().enumerate() {
            let color = if i == 0 { OUTLINE } else { CYAN };
            let left = X - HALF.x;
            let right = X + HALF.x;
            let low = y - 2. * HALF.y;
            polygon(
                f,
                -15,
                [(left, low), (right, low), (right, y), (left, y)],
                ROCK,
            );
            line(f, -13, Vec2::new(left, y), Vec2::new(right, y), color, 2.);
            for edge in [left + 0.1, right - 0.1] {
                circle(f, -12, Vec2::new(edge, low + 0.14), 0.043, OUTLINE);
            }
        }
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
    let location = if trial.layout == Layout::Loft {
        "BELOW"
    } else if building {
        "INSIDE"
    } else {
        "BANK"
    };
    for (i, (name, color)) in [(location, CYAN), ("OPEN", RAIN)].into_iter().enumerate() {
        let at = Vec2::new(trial.layout.gauges()[i] + WIDTH / 2., 0.);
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
    if trial.layout.weighted() && clear {
        let branch = state.physics.motion(trial.layout.wood()[0].body).unwrap();
        let offset = |x: f32| {
            format!(
                "{:.0} cm {}",
                x.abs() * 100.,
                if x <= 0. { "in" } else { "out" }
            )
        };
        let mut reading = format!("Branch center {} from lip", offset(branch.position.x));
        if state.grip().is_none() {
            match trial.log_support(&state.physics) {
                Some(LogSupport::Branch { combined_center }) => {
                    reading.push_str(&format!("    Combined center {}", offset(combined_center)));
                }
                Some(LogSupport::Braced) => reading.push_str("    Log braced against shelf"),
                None => {}
            }
        }
        text(f, focus + Vec2::Y * 3., reading, LIGHT, 15.);
    }
    let place = if let Some(loft) = trial.loft {
        let count = [loft.deck, loft.roof]
            .into_iter()
            .filter(|p| p.anchored(&state.physics))
            .count();
        format!(
            "{count}/2 pins    Charge {:.0}%",
            state.spaceling.energy() * 100.
        )
    } else if let Some(mill) = &trial.mill
        && !mill.full()
    {
        let mass = state.physics.body_mass(mill.stand.timber.body).unwrap();
        format!(
            "{}/3 planks    Wood left {:.1} kg",
            mill.planks.len(),
            mass * 1000.
        )
    } else if let Some(site) = trial.site() {
        let total = site.pins().count();
        let count = site
            .pins()
            .filter(|&id| {
                state
                    .physics
                    .connection(id)
                    .is_some_and(|joint| joint.failure.is_none())
            })
            .count();
        let charge = state.spaceling.jetpack().unwrap().charge;
        format!("{count}/{total} pins    Charge {:.0}%", charge * 100.)
    } else if clear {
        "Room to stand".into()
    } else {
        "Bank blocked".into()
    };
    let phase = state.tick.saturating_sub(1) % CYCLE;
    let (weather, remaining) = if phase < SHOWER {
        ("Rain ends", SHOWER - phase)
    } else {
        ("Next shower", CYCLE - phase)
    };
    let seconds = |ticks: u64| ticks as f32 / FIXED_HZ as f32;
    let status = Vec2::new(focus.x, REST_Y - 2.78);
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

pub(super) fn controls(frame: &mut RenderFrame, prompt: String, layout: Layout, building: bool) {
    let center = Vec2::new(frame.camera.center.x, frame.camera.center.y);
    let title = match (layout, building) {
        (Layout::Scavenge, _) => "MISSING COUNTERWEIGHT    1 / 7",
        (Layout::OutOfSight, _) => "MISSING COUNTERWEIGHT    2 / 7",
        (Layout::BlockedPath, _) => "MISSING COUNTERWEIGHT    3 / 7",
        (Layout::Construction, _) => "BUILD A SHELTER    4 / 7",
        (Layout::Raised, _) => "RAISED FLOOR    5 / 7",
        (Layout::Spliced, _) => "SPLICED ROOF    6 / 7",
        (Layout::Loft, _) => "HIGH GROUND    7 / 7",
        (Layout::Counterweight, true) => "COUNTERWEIGHT BUILDER",
        (Layout::Counterweight, false) => "COUNTERWEIGHT",
        (Layout::Bough, true) => "SHELTER BUILDER",
        (Layout::Bough, false) => "RAIN SHELTER",
    };
    let toggle = if building {
        "J / RB  manual"
    } else {
        "J / RB  build"
    };
    let last = match layout {
        Layout::Counterweight => "W / Up  retry",
        Layout::Bough => "W / Up  weights",
        Layout::Scavenge
        | Layout::OutOfSight
        | Layout::BlockedPath
        | Layout::Construction
        | Layout::Raised
        | Layout::Spliced
        | Layout::Loft => "U / LB  next",
    };
    // Leave room for the centers above the first visible raindrops.
    let top = if layout == Layout::Loft {
        4.75
    } else if layout.weighted() {
        3.75
    } else {
        3.53
    };
    text(frame, center + Vec2::Y * top, title, LIGHT, 21.);
    text(frame, center + Vec2::Y * (top - 0.4), prompt, YELLOW, 16.);
    for (x, control) in [
        (-4.65, "A / D  walk"),
        (
            -2.9,
            if layout.is_build() {
                "Space  fly"
            } else {
                "Space  jump"
            },
        ),
        (-1.05, "S / Down  grip"),
        (0.85, toggle),
        (2.8, last),
        (4.85, "K / West  planet"),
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
