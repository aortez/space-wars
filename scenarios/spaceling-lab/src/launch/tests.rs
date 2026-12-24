//! The pilot reaches the pad entirely through the Lab action stream.
use super::*;
use engine_rapier::world::BodyMotion;

type State = SpacelingLabState;
type Input = SpacelingLabAction;
const DT: Duration = Duration::from_nanos(16_666_667);

fn course(s: &State) -> &Course {
    let Ground::Launch(c) = &s.ground else {
        panic!("expected launch course")
    };
    c
}

fn motion(s: &State) -> BodyMotion {
    s.physics.motion(course(s).jet.body()).unwrap()
}

fn step(s: &mut State, a: Input) {
    SpacelingLabScenario::step(s, &[a.encode()], DT);
}

fn hold(s: &mut State, a: Input, n: usize) {
    for _ in 0..n {
        step(s, a);
    }
}

fn demo(s: &mut State, until: u64) {
    while s.tick < until {
        let action = demonstration(s.tick, s.spaceling_snapshot().motion.position.x);
        step(s, action);
    }
}

#[test]
fn staged_board_matches_a_real_floor_cut_in_the_workshop() {
    let mut workshop = State::new(Default::default(), Some(shelter::Layout::Spliced));
    hold(&mut workshop, Input::default(), 30);
    hold(
        &mut workshop,
        Input {
            fasten_held: true,
            ..Default::default()
        },
        60,
    );
    let Ground::Bank(bank) = &workshop.ground else {
        unreachable!()
    };
    let cut = bank.mill.as_ref().unwrap().planks[0];
    let pad = SpacelingLabScenario::vertical_launch(Default::default(), false);
    let plate = course(&pad).cradle.board;
    assert!(cut.half.distance_to(plate.half) < 1e-7);
    let properties = |w: &PhysicsWorld, body| {
        [
            w.body_mass(body).unwrap(),
            w.dynamic_body_inertia(body).unwrap(),
        ]
    };
    for (a, b) in properties(&workshop.physics, cut.body)
        .into_iter()
        .zip(properties(&pad.physics, plate.body))
    {
        assert!((a - b).abs() < 1e-7, "{a} {b}");
    }
}

fn mounted() -> State {
    let mut s = SpacelingLabScenario::vertical_launch(Default::default(), false);
    let rig = course(&s).cradle;
    assert_eq!(s.physics.gravity(), shelter::GRAVITY);
    assert_eq!(s.physics.joint_count(), 0);
    let board = rig.board.body;
    let start = s.physics.motion(board).unwrap();
    assert!((s.physics.body_mass(board).unwrap() - 0.01125).abs() < 1e-6);
    assert!((s.physics.body_mass(course(&s).jet.body()).unwrap() - 0.0375).abs() < 1e-6);
    demo(&mut s, 326);
    assert_eq!(s.grip().unwrap().collider.entity, board.entity);
    assert!(rig.guides.iter().all(|g| g.anchored(&s.physics)));
    demo(&mut s, 607);
    assert!(s.grip().is_none());
    assert!(
        s.physics
            .motion(board)
            .unwrap()
            .position
            .distance_to(start.position)
            > 0.35
    );
    assert!(rig.mounted(&s.physics, &course(&s).jet));
    assert_eq!(s.spaceling_snapshot().knockdowns, 0);
    assert_eq!(s.slips, 0);
    s
}

fn ready() -> State {
    let mut s = mounted();
    demo(&mut s, 717);
    assert!(
        course(&s)
            .cradle
            .ready(&s.spaceling, &s.physics, &course(&s).jet)
    );
    s
}

fn walk(s: &mut State, x: f32, n: usize, pace: f32) {
    for _ in 0..n {
        let dx = x - s.spaceling_snapshot().motion.position.x;
        step(
            s,
            Input {
                walk: (dx * 1.8).clamp(-pace, pace),
                ..Input::default()
            },
        );
    }
}

fn proof() -> State {
    let mut s = mounted();
    let idle = Input::default();
    let tool = Input {
        fasten_held: true,
        ..idle
    };
    let rig = course(&s).cradle;
    hold(&mut s, idle, 130);
    hold(&mut s, tool, 60);
    assert!(rig.restrained(&s.physics));
    walk(&mut s, -2.65, 100, 0.65);
    assert!(!rig.ready(&s.spaceling, &s.physics, &course(&s).jet));
    let start = motion(&s).position;
    for _ in 0..30 {
        step(
            &mut s,
            Input {
                shove_held: true,
                ..idle
            },
        );
        assert!(course(&s).burning && course(&s).flight.is_none());
        assert!(motion(&s).position.distance_to(start) < 0.01);
    }
    assert!((course(&s).jet.remaining() - 0.5).abs() < 1e-6);
    walk(&mut s, -0.66, 130, 0.55);
    hold(&mut s, idle, 130);
    hold(&mut s, tool, 60);
    assert!(s.physics.connection(rig.restraint).is_none());
    walk(&mut s, -2.65, 100, 0.65);
    hold(&mut s, idle, 10);
    s
}

fn check_clear(s: &State) {
    // Run two copies without the host. Clearing a second time has
    // no effect even if the mount comes off immediately after burnout.
    let mut w = s.physics.clone();
    let c = course(s);
    let jet = c.jet.body();
    assert!(w.remove_connection(c.cradle.clamp));
    let mut clear = w.clone();
    clear.clear_body_forces(jet);
    w.step(DT.as_secs_f32());
    clear.step(DT.as_secs_f32());
    assert_eq!(w.motion(jet), clear.motion(jet));
}

fn launch(mut s: State, burn: usize) -> f32 {
    let fire = Input {
        shove_held: true,
        ..Default::default()
    };
    for _ in 0..10 {
        if course(&s)
            .cradle
            .ready(&s.spaceling, &s.physics, &course(&s).jet)
        {
            break;
        }
        step(&mut s, Input::default());
    }
    let start = motion(&s);
    for tick in 1..=burn {
        step(&mut s, fire);
        assert!(course(&s).burning, "pulse {tick}");
        if tick == 1 || tick == burn {
            check_clear(&s);
        }
    }
    assert_eq!(course(&s).jet.remaining(), 0.);
    let up = motion(&s).linear_velocity.y;
    let expected = (thruster::THRUST / 0.04875 - engine_rapier::SURFACE_GRAVITY)
        * (burn as f32 / FIXED_HZ as f32);
    assert!((up - expected).abs() < 0.25, "burnout {up}");
    let gravity_step = engine_rapier::SURFACE_GRAVITY * DT.as_secs_f32();
    let mut falling = false;
    for _ in 0..180 {
        let before = motion(&s);
        step(&mut s, Input::default());
        let m = motion(&s);
        assert!(!course(&s).burning);
        assert!((m.linear_velocity.y - before.linear_velocity.y + gravity_step).abs() < 0.005);
        if !falling {
            assert!((m.angle - start.angle).abs() < 0.12);
            assert!((m.position.x - start.position.x).abs() < 0.6);
            if m.linear_velocity.y <= 0. {
                assert!(before.linear_velocity.y > 0.);
                falling = true;
            }
        }
        if falling && m.position.y < start.position.y + 1. {
            break;
        }
    }
    assert!(falling && motion(&s).linear_velocity.y < -9.);
    assert!(course(&s).cradle.mounted(&s.physics, &course(&s).jet));
    assert_eq!(s.shoves, 0);
    course(&s).apogee
}

#[test]
fn full_and_proved_motors_climb_coast_and_fall() {
    let full = launch(ready(), 60);
    let half = launch(proof(), 30);
    assert!((19.0..19.6).contains(&full), "{full}");
    assert!((4.6..5.).contains(&half), "{half}");
    assert!((full / half - 4.).abs() < 0.15);
}

#[test]
fn missing_pin_near_operator_or_blocked_vent_keeps_the_charge() {
    let fire = Input {
        shove_held: true,
        ..Default::default()
    };
    let mut s = mounted();
    hold(&mut s, fire, 5);
    assert_eq!(course(&s).jet.remaining(), thruster::BURN_SECONDS);
    let mut s = ready();
    let block = wood::Sample {
        half: Vec2::splat(0.12),
        ..wood::Sample::log(17, "Obstruction", 0.)
    };
    block.place(
        &mut s.physics,
        BodySpec {
            position: Vec2::new(0., -1.),
            ..Default::default()
        },
    );
    step(&mut s, fire);
    assert!(!course(&s).burning);
    assert_eq!(course(&s).jet.remaining(), thruster::BURN_SECONDS);
    let mut s = ready();
    let peg = course(&s).cradle.guides[1];
    assert!(s.physics.apply_impulse(peg.timber.body, Vec2::X * 8., true));
    step(&mut s, Input::default());
    assert!(s.physics.connection(peg.foot).unwrap().failure.is_some());
    hold(&mut s, fire, 5);
    assert_eq!(course(&s).jet.remaining(), thruster::BURN_SECONDS);
}

#[test]
fn an_offset_payload_pitches_the_airframe() {
    let mut s = ready();
    let board = course(&s).cradle.board.body;
    // A 2.4 kg block fixed to the top face near one end. Its mass shifts
    // the combined centre without applying an artificial torque.
    let mut load = ColliderSpec::cuboid(
        ColliderId::new(board.entity, ColliderRole::PRIMARY, 1),
        0.04,
        0.05,
    );
    load.local_position = Vec2::new(FLOORBOARD_HALF.x + 0.04, 0.17);
    load.density = engine_material::WOOD.density * 0.5;
    assert!(s.physics.insert_collider(board, &load));
    assert!(s.physics.refresh_mass_properties(board));
    assert!((s.physics.body_mass(board).unwrap() - 0.01365).abs() < 1e-6);
    let angle = motion(&s).angle;
    let fire = Input {
        shove_held: true,
        ..Default::default()
    };
    for _ in 0..30 {
        if !course(&s).jet.exhaust_clear(&s.physics) {
            break;
        }
        step(&mut s, fire);
    }
    let c = course(&s);
    assert!(c.burning && !c.jet.exhaust_clear(&s.physics));
    let left = c.jet.remaining();
    let tipped = motion(&s);
    assert!(tipped.angle - angle > 0.015 && tipped.angular_velocity > 0.15);
    step(&mut s, fire);
    assert!(!course(&s).burning && left > 0.7);
    hold(&mut s, fire, 10);
    assert_eq!(course(&s).jet.remaining(), left);
    assert!(motion(&s).angle - angle > 0.07);
    assert!(motion(&s).linear_velocity.y < 0.);
}

#[test]
fn the_demo_matches_manual_input_and_yields_to_the_hand() {
    let mut automatic = SpacelingLabScenario::vertical_launch(Default::default(), true);
    assert!(automatic.is_launch_trial() && course(&automatic).demo);
    let mut manual = SpacelingLabScenario::vertical_launch(Default::default(), false);
    while automatic.tick < 850 {
        demo(&mut manual, automatic.tick + 1);
        step(&mut automatic, Input::default());
        assert_eq!(motion(&manual), motion(&automatic));
    }
    assert!(course(&automatic).apogee > 19.);
    step(
        &mut automatic,
        Input {
            walk: -1.,
            ..Default::default()
        },
    );
    assert!(!course(&automatic).demo);
}
