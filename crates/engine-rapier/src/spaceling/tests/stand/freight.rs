//! A loose load. Pull up to different pickup points with a finite charge
//! in either direction, including on a rotating planet's moving bank.
use super::*;
use crate::spaceling::joinery::SledRun;

#[test]
fn check_the_height_of_the_load_before_dismantling_the_stand() {
    for (angle, speed) in [(0., 0.), (0.7, 2.)] {
        for side in [-1., 1.] {
            let (mut world, pilot, rig, jet) = tested(angle, speed, side);
            let up = Vec2::Y.rotate_radians(angle);
            let right = Vec2::X.rotate_radians(angle);
            let block = world.motion(rig.timber.body).unwrap().position;
            let foot = block - up * rig.timber.half.y;
            let gate = PhysicsId::new(9);
            for (height, fits) in [(0.45, false), (0.60, true)] {
                assert!(world.insert_body(
                    BodyId::new(gate, BodyRole::PRIMARY),
                    BodySpec {
                        kind: BodyKind::KinematicVelocity,
                        position: foot + right * (side * 0.35) + up * (height + 0.4),
                        angle,
                        linear_velocity: right * speed,
                        ..Default::default()
                    },
                    &[ColliderSpec::cuboid(
                        ColliderId::new(gate, ColliderRole::PRIMARY, 0),
                        0.05,
                        0.4,
                    )]
                ));
                assert_eq!(rig.sled_path_clear(&pilot, &world, &jet), fits);
                assert!(rig.secured(&world, &jet));
                assert!(world.remove_entity(gate));
            }
        }
    }
}

fn saw(
    angle: f32,
    speed: f32,
    side: f32,
    product: PlankCut,
) -> (
    PhysicsWorld,
    SpacelingAssembly,
    TestStand,
    Thruster,
    LooseWood,
) {
    let (mut world, mut pilot, mut rig, jet, _) = ready_to_launch(angle, speed, side);
    let forward = Vec2::X.rotate_radians(angle) * side;
    let original = rig.timber.body;
    let deck = BodyId::new(PhysicsId::new(8), BodyRole::PRIMARY);
    let walk = |world: &mut PhysicsWorld, pilot: &mut SpacelingAssembly, offset: f32| {
        let gap =
            world.motion(original).unwrap().position - world.motion(pilot.body()).unwrap().position;
        let walk = ((gap.dot(forward) - offset) * 1.4).clamp(-0.4, 0.4) * side;
        pilot.apply_control(
            world,
            SpacelingControl {
                walk,
                jump_held: false,
            },
            GRAVITY.rotate_radians(angle),
            DT,
        );
        world.step(DT);
    };
    assert!(
        rig.saw_plank(&pilot, &mut world, &jet, side, product, deck)
            .is_none()
    );
    for _ in 0..135 {
        walk(&mut world, &mut pilot, 0.8);
    }
    let before = world.motion(original).unwrap();
    let clamp = world.connection_pose(rig.clamp).unwrap();
    let moment = world.dynamic_body_inertia(original).unwrap();
    let mass = world.body_mass(original).unwrap();
    let motor = world.motion(jet.body());
    assert!(
        rig.saw_plank(&pilot, &mut world, &jet, -side, product, deck)
            .is_none()
    );
    assert!(
        rig.saw_plank(&pilot, &mut world, &jet, side, product, jet.body())
            .is_none()
    );
    assert_eq!(world.motion(original).unwrap(), before);
    let plank = rig
        .saw_plank(&pilot, &mut world, &jet, side, product, deck)
        .unwrap();
    assert_eq!(plank.body, original);
    assert_eq!(rig.timber.body, deck);
    assert_eq!(world.motion(jet.body()), motor);
    assert!(
        world
            .connection_pose(rig.clamp)
            .unwrap()
            .0
            .distance_to(clamp.0)
            < 1e-5
    );
    assert!(rig.clamped(&world, &jet));
    let mut total = 0.;
    let mut inertia = 0.;
    let mut center = Vec2::ZERO;
    let kg = match product {
        PlankCut::Tread => 30.,
        PlankCut::Floor => 11.25,
    };
    for (id, kg) in [(plank.body, kg), (deck, 75. - kg)] {
        let pose = world.motion(id).unwrap();
        let m = world.body_mass(id).unwrap();
        assert!((1000. * m - kg).abs() < 0.001);
        let r = pose.position - before.position;
        center += r * m;
        total += m;
        inertia += world.dynamic_body_inertia(id).unwrap() + m * r.length_squared();
        let v = before.linear_velocity + Vec2::new(-r.y, r.x) * before.angular_velocity;
        assert!(pose.linear_velocity.distance_to(v) < 1e-5);
        assert_eq!(pose.angular_velocity, before.angular_velocity);
    }
    assert!(center.length() < 1e-6);
    assert!((mass - total).abs() < 1e-6);
    assert!((moment - inertia).abs() < 1e-6);
    assert!(world.joints_on(plank.body).next().is_none());
    for _ in 0..135 {
        walk(&mut world, &mut pilot, 2.75);
    }
    (world, pilot, rig, jet, plank)
}

#[test]
fn a_floorboard_keeps_the_depth_of_the_block_on_either_bank() {
    use crate::spaceling::shelter::build::FLOORBOARD_HALF;

    for (angle, speed) in [(0., 0.), (0.7, 2.)] {
        for side in [-1., 1.] {
            let (world, pilot, rig, jet, board) = saw(angle, speed, side, PlankCut::Floor);
            let up = Vec2::Y.rotate_radians(angle);
            let size = crate::spaceling::joinery::TimberPeg {
                timber: board,
                support: rig.support,
                foot: rig.foot,
            }
            .size(&world, up)
            .unwrap();
            assert!((size.x - 2. * FLOORBOARD_HALF.y).abs() < 1e-6);
            assert!((size.y - 2. * FLOORBOARD_HALF.x).abs() < 1e-6);
            // The freight driver expects a full tread on a lower deck.
            assert!(rig.staged(&pilot, &world, &jet, board).is_none());
        }
    }
}

fn laden(
    angle: f32,
    speed: f32,
    side: f32,
) -> (
    PhysicsWorld,
    SpacelingAssembly,
    TestStand,
    Thruster,
    LooseWood,
    SledRun,
) {
    let (world, pilot, rig, jet, plank) = saw(angle, speed, side, PlankCut::Tread);
    let staged = rig.staged(&pilot, &world, &jet, plank).unwrap();
    assert!(staged.at_start(&world, &jet));
    assert!(!staged.parked(&world, &jet));
    let run = rig.launch(&pilot, &world, &jet, Some(plank)).unwrap();
    (world, pilot, rig, jet, plank, run)
}

#[test]
fn a_plank_still_sliding_on_the_deck_cannot_start_a_run() {
    let angle = 0.7;
    let (mut world, pilot, rig, jet, plank, run) = laden(angle, 2., -1.);
    let load = run.load_sample(&world).unwrap();
    // A nudge changes only the load's velocity relative to the moving bank.
    let velocity = load.velocity + Vec2::from_radians(angle) * 0.3;
    assert!(world.set_velocity(plank.body, velocity, load.spin, true));
    assert!(run.load_sample(&world).is_some());
    assert!(rig.staged(&pilot, &world, &jet, plank).is_none());
    assert!(rig.launch(&pilot, &world, &jet, Some(plank)).is_none());
}

#[test]
fn different_marks_need_different_burns_on_both_banks() {
    for (angle, speed) in [(0., 0.), (0.7, 2.)] {
        for side in [-1., 1.] {
            let mut previous = 0;
            // At one deck length the plank can arrive before the deck has
            // cleared the start. Both conditions must hold after coasting.
            for distance in [0.50, 0.61, 0.80, 0.96] {
                let (mut w, mut p, _, mut jet, plank, run) = laden(angle, speed, side);
                let forward = Vec2::X.rotate_radians(angle) * side;
                let current = run.load_sample(&w).unwrap();
                let mark = current.position + forward * distance;
                let drift = Vec2::X.rotate_radians(angle) * speed;
                let mut pulses = 0;
                let mut coast = false;
                let gravity = GRAVITY.rotate_radians(angle);
                for n in 0..90 {
                    let target = mark + drift * (n as f32 * DT);
                    if !coast && run.should_coast(&w, target, gravity, DT) == Some(false) {
                        assert_eq!(run.fire(&p, &mut w, &mut jet, DT), DT);
                        pulses += 1;
                    } else {
                        coast = true;
                    }
                    p.apply_control(&mut w, SpacelingControl::default(), gravity, DT);
                    w.step(DT);
                    w.clear_body_forces(jet.body());
                }
                let sample = run.load_sample(&w).unwrap();
                let gap = sample.position.distance_to(mark + drift * (90. * DT));
                assert!(
                    gap < 0.07,
                    "{angle} {side} {speed} {distance} {gap} {pulses}"
                );
                assert!(sample.velocity.distance_to(drift) < 0.05);
                assert!(run.parked(&w, &jet));
                assert!(!run.at_start(&w, &jet));
                assert!(pulses > previous && pulses < 30);
                previous = pulses;
                // Even an upright piece still touching the deck can
                // be sliding off when the deck itself has stopped.
                assert!(w.set_velocity(plank.body, drift + forward, 0., true));
                assert!(!run.parked(&w, &jet));
            }
        }
    }
}

#[test]
fn look_above_the_deck_and_stop_if_the_plank_is_lost() {
    let (mut w, p, rig, mut jet, plank, run) = laden(0., 0., 1.);
    let start = w.motion(plank.body).unwrap().position;
    assert!(run.should_coast(&w, start, GRAVITY, 0.).is_none());
    assert!(run.should_coast(&w, start, Vec2::ZERO, DT).is_none());
    assert!(
        run.should_coast(&w, start * f32::NAN, GRAVITY, DT)
            .is_none()
    );
    let high = PhysicsId::new(9);
    assert!(w.insert_body(
        BodyId::new(high, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            position: start + Vec2::X,
            ..Default::default()
        },
        &[ColliderSpec::ball(
            ColliderId::new(high, ColliderRole::PRIMARY, 0),
            0.05
        )]
    ));
    let before = jet.remaining();
    assert!(rig.launch(&p, &w, &jet, Some(plank)).is_none());
    let staged = rig.staged(&p, &w, &jet, plank).unwrap();
    assert_eq!(staged.fire(&p, &mut w, &mut jet, DT), 0.);
    assert_eq!(run.fire(&p, &mut w, &mut jet, DT), 0.);
    assert!(w.remove_entity(high));
    assert!(w.remove_entity(plank.body.entity));
    assert!(!staged.at_start(&w, &jet));
    assert!(rig.staged(&p, &w, &jet, plank).is_none());
    assert!(rig.clamped(&w, &jet));
    assert_eq!(run.fire(&p, &mut w, &mut jet, DT), 0.);
    assert!(run.load_sample(&w).is_none());
    assert!(!run.parked(&w, &jet));
    assert_eq!(jet.remaining(), before);
}

#[test]
fn peg_a_cutting_block_from_the_bare_end_without_losing_its_motor() {
    use crate::spaceling::shelter::{build::Fastening, mill::MillView};

    for (angle, speed, side) in [(0., 0., 1.), (0.7, 2., -1.), (-0.7, -2., 1.)] {
        let (mut world, mut pilot, rig, jet, board) = saw(angle, speed, side, PlankCut::Floor);
        world.remove_entity(board.body.entity);
        let up = Vec2::Y.rotate_radians(angle);
        let velocity = Vec2::X.rotate_radians(angle) * speed;
        let mill = MillView {
            stand: rig,
            jet: &jet,
            planks: &[],
        };
        let mut tool = Fastening::default();
        let mark = rig.mill_stance(&pilot, &world, &jet).unwrap();
        assert!(world.set_pose(
            pilot.body(),
            mark + up * pilot.spec().half_height(),
            angle,
            true
        ));
        assert!(world.set_velocity(pilot.body(), velocity, 0., true));
        let mut press = |world: &mut PhysicsWorld, face: f32, held: bool, ticks| {
            for _ in 0..ticks {
                assert!(!tool.work_mill(mill, &pilot, world, face, held, DT));
                pilot.apply_control(
                    world,
                    SpacelingControl::default(),
                    GRAVITY.rotate_radians(angle),
                    DT,
                );
                world.step(DT);
            }
            tool.progress()
        };
        press(&mut world, side, false, 12);
        assert_eq!(press(&mut world, side, true, 61), 0.);
        assert!(press(&mut world, -side, true, 45) > 0.7);
        assert_eq!(press(&mut world, -side, false, 1), 0.);
        press(&mut world, -side, true, 59);
        assert!(!rig.anchored(&world));
        press(&mut world, -side, true, 70);
        assert!(rig.secured(&world, &jet));
        press(&mut world, -side, false, 1);
        press(&mut world, -side, true, 59);
        assert!(rig.secured(&world, &jet));
        press(&mut world, -side, true, 70);
        assert!(!rig.anchored(&world));
        assert!(rig.clamped(&world, &jet));
        assert!(rig.mill_stance(&pilot, &world, &jet).is_some());
    }
}

#[test]
fn a_mill_press_follows_the_rigid_floor_across_a_change_of_reference_face() {
    use crate::spaceling::shelter::{build::Fastening, mill::MillView};
    let (mut world, mut pilot, rig, jet, board) = saw(0.7, 2., -1., PlankCut::Floor);
    world.remove_entity(board.body.entity);
    let floor = world.collider_body(rig.support).unwrap();
    let panel = ColliderId::new(FLOOR, ColliderRole::PRIMARY, 1);
    let mut extension = ColliderSpec::cuboid(panel, 1., 0.5);
    extension.local_position = Vec2::X * 11.;
    assert!(world.insert_collider(floor, &extension));
    let up = Vec2::Y.rotate_radians(0.7);
    let mark = rig.mill_stance(&pilot, &world, &jet).unwrap();
    assert!(world.set_pose(
        pilot.body(),
        mark + up * pilot.spec().half_height(),
        0.7,
        true
    ));
    assert!(world.set_velocity(
        pilot.body(),
        world.velocity_at_point(floor, mark).unwrap(),
        0.,
        true
    ));
    let mut tool = Fastening::default();
    let tick = |pilot: &mut SpacelingAssembly, world: &mut PhysicsWorld| {
        pilot.apply_control(
            world,
            SpacelingControl::default(),
            GRAVITY.rotate_radians(0.7),
            DT,
        );
        world.step(DT);
    };
    for _ in 0..12 {
        tick(&mut pilot, &mut world);
    }
    for withdraw in [false, true] {
        for i in 0..60 {
            let support = if i % 2 == 0 { rig.support } else { panel };
            let mill = MillView {
                stand: TestStand { support, ..rig },
                jet: &jet,
                planks: &[],
            };
            assert_eq!(rig.anchored(&world), withdraw);
            assert!(!tool.work_mill(mill, &pilot, &mut world, 1., true, DT));
            tick(&mut pilot, &mut world);
        }
        assert_ne!(rig.anchored(&world), withdraw);
        assert!(rig.clamped(&world, &jet));
        tool.interrupt(false);
    }
}
