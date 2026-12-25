use super::*;
use crate::{
    navigation::{ArrivalCriteria, NavigationGoal},
    spaceling::{grip::MAX_FORCE, jetpack::Carry},
    tree::LooseWood,
};

#[test]
fn carrying_a_half_log_uses_the_same_grip_in_both_gravity_frames() {
    for (angle, side, speed) in [(0., 1., 0.), (1.2, -1., 1.8)] {
        let up = Vec2::Y.rotate_radians(angle);
        let out = right(up) * side;
        let velocity = out * speed;
        let (mut world, mut pilot) = floor_fixture(angle, velocity);
        let height = pilot.spec().half_height();
        assert!(world.set_pose(pilot.body(), up * height, angle, true));
        assert!(world.set_velocity(pilot.body(), velocity, 0., true));
        let wood = LooseWood {
            body: BodyId::new(PhysicsId::new(3), BodyRole::PRIMARY),
            half: Vec2::new(0.25, 0.25),
            rounded: false,
        };
        let center = up * 0.25 + out * 0.75;
        assert!(wood.insert(
            &mut world,
            BodySpec {
                position: center,
                angle,
                linear_velocity: velocity,
                ..Default::default()
            }
        ));
        let mass = world.body_mass(wood.body).unwrap();
        let gravity = -up * crate::SURFACE_GRAVITY;
        assert!(Carry::can_lift(mass, gravity.length()));
        assert!(!Carry::can_lift(2. * mass, gravity.length()));
        let face = ColliderId::new(wood.body.entity, ColliderRole::PRIMARY, 0);
        let mut goal = NavigationGoal {
            id: 1,
            position: up * height - out * 3.8,
            velocity,
            arrival: Some(ArrivalCriteria {
                max_speed: Some(0.65),
                require_grounded: true,
                require_balanced: true,
                ..ArrivalCriteria::within(0.18)
            }),
            deadline_ticks: None,
        };
        let mut flight = Carry::default();
        let mut lifted = false;
        let mut burned = false;
        let mut landed = false;
        for i in 0..420 {
            let suit = pilot.snapshot(&world).unwrap();
            let mut control = SpacelingControl::default();
            if i == 60 {
                assert!(pilot.equip_jetpack(0.15));
                assert!(pilot.try_grip(&mut world, face, side));
            } else if i > 60 {
                let grip = pilot.grip(&world).expect("same grip through touchdown");
                assert_eq!((grip.collider, grip.side), (face, side));
                assert!(grip.force <= MAX_FORCE + 1e-4);
                let pack = pilot.jetpack().unwrap();
                burned |= pack.active;
                let load = world.motion(wood.body).unwrap();
                lifted |= !suit.grounded() && load.position.dot(up) > 1.25;
                if lifted && goal.qualifies(suit.navigation_sample(side)) {
                    assert_eq!(suit.support.unwrap().collider.entity, FLOOR);
                    assert_eq!(suit.jumps, 1);
                    assert!(burned && (0.1..0.5).contains(&suit.energy));
                    assert!(pilot.release_grip(&mut world));
                    assert_eq!(world.motion(wood.body), Some(load));
                    landed = true;
                    break;
                }
                control = flight.control(&suit, pack, goal, DT);
                if i < 160 {
                    assert!(suit.grounded() && !flight.launched());
                }
            }
            world.apply_velocity_delta(wood.body, gravity * DT, true);
            tick(&mut world, &mut pilot, control, gravity);
            goal.position += velocity * DT;
        }
        assert!(landed, "angle {angle}, {:?}", pilot.snapshot(&world));
    }
}

#[test]
fn a_loaded_ascent_clears_a_moving_ledge_in_the_local_gravity_frame() {
    let angle = 1.2;
    let up = Vec2::Y.rotate_radians(angle);
    let right = right(up);
    let gravity = -up * crate::SURFACE_GRAVITY;
    let velocity = right * 1.8;
    let (mut world, mut pilot) = floor_fixture(angle, velocity);
    let height = pilot.spec().half_height();
    assert!(world.set_pose(pilot.body(), up * height, angle, true));
    assert!(world.set_velocity(pilot.body(), velocity, 0., true));
    let wood = LooseWood {
        body: BodyId::new(PhysicsId::new(3), BodyRole::PRIMARY),
        half: Vec2::new(0.125, 0.25),
        rounded: false,
    };
    let shelf = PhysicsId::new(4);
    let moving = |position, kind| BodySpec {
        kind,
        position,
        angle,
        linear_velocity: velocity,
        ..BodySpec::default()
    };
    assert!(wood.insert(
        &mut world,
        moving(up * 0.25 + right * 0.75, BodyKind::Dynamic)
    ));
    let top = up * 18. - right * 5.;
    assert!(world.insert_body(
        BodyId::new(shelf, BodyRole::PRIMARY),
        moving(top - up * 1.6, BodyKind::KinematicVelocity),
        &[ColliderSpec::cuboid(
            ColliderId::new(shelf, ColliderRole::PRIMARY, 0),
            1.6,
            1.6
        )],
    ));
    let mut goal = NavigationGoal {
        id: 1,
        position: top + up * height,
        velocity,
        arrival: Some(ArrivalCriteria {
            max_speed: Some(0.65),
            require_grounded: true,
            require_balanced: true,
            ..ArrivalCriteria::within(0.18)
        }),
        deadline_ticks: None,
    };
    let face = ColliderId::new(wood.body.entity, ColliderRole::PRIMARY, 0);
    let mut flight = Carry::over_ledge(2.7);
    for i in 0..720 {
        let mut control = SpacelingControl::default();
        if i == 60 {
            assert!(pilot.equip_jetpack(0.75));
            assert!(pilot.try_grip(&mut world, face, 1.));
        } else if i > 60 {
            let suit = pilot.snapshot(&world).unwrap();
            assert_eq!(
                pilot.grip(&world).expect("held through touchdown").collider,
                face
            );
            if goal.qualifies(suit.navigation_sample(1.)) {
                assert_eq!(suit.support.unwrap().collider.entity, shelf);
                assert_eq!(suit.jumps, 1);
                assert!(suit.energy > 0.1);
                return;
            }
            let launched = flight.launched();
            control = flight.control(&suit, pilot.jetpack().unwrap(), goal, DT);
            if !launched && flight.launched() {
                assert!(suit.energy >= 0.99);
            }
        }
        world.apply_velocity_delta(wood.body, gravity * DT, true);
        tick(&mut world, &mut pilot, control, gravity);
        goal.position += velocity * DT;
    }
    panic!("missed ledge: {:?}", pilot.snapshot(&world));
}

#[test]
fn jetpack_charge_is_finite_consumed_by_lift_and_recharged_only_after_landing() {
    let (mut world, mut actor) = floor_fixture(0.0, Vec2::ZERO);
    settle(&mut world, &mut actor);
    assert!(actor.equip_jetpack(0.30));
    assert!(!actor.equip_jetpack(f32::NAN));
    let start = actor.snapshot(&world).unwrap().motion.position.y;
    let mut peak = start;
    let held = SpacelingControl {
        jump_held: true,
        ..Default::default()
    };
    for _ in 0..180 {
        tick(&mut world, &mut actor, held, GRAVITY);
        peak = peak.max(actor.snapshot(&world).unwrap().motion.position.y);
        let energy = actor.energy();
        assert!((0.0..=1.0).contains(&energy));
        assert_eq!(actor.jetpack().unwrap().charge, energy);
    }
    let pack = actor.jetpack().unwrap();
    assert!(peak > start + 3.0);
    assert_eq!(pack.charge, 0.0);
    // Takeoff spends JUMP_TAKEOFF_ENERGY from the shared pool before jetpack lift
    // burns the remaining reserve.
    let expected_burn = (0.30 - JUMP_TAKEOFF_ENERGY) * crate::spaceling::jetpack::BURN_SECONDS;
    assert!(
        (pack.burn_seconds - expected_burn).abs() < 0.02,
        "burn={} expected={}",
        pack.burn_seconds,
        expected_burn
    );
    for _ in 0..600 {
        tick(&mut world, &mut actor, held, GRAVITY);
    }
    assert!(actor.snapshot(&world).unwrap().grounded());
    assert_eq!(actor.snapshot(&world).unwrap().jumps, 1);
    assert_eq!(
        actor.jetpack().unwrap().charge,
        0.0,
        "holding does not refill and relaunch"
    );
    for _ in 0..300 {
        tick(&mut world, &mut actor, SpacelingControl::default(), GRAVITY);
    }
    assert_eq!(actor.jetpack().unwrap().charge, 1.0);
}

#[test]
fn short_hops_save_energy_and_walking_restores_it_after_repeated_jumps() {
    let (mut world, mut actor) = floor_fixture(0.0, Vec2::ZERO);
    settle(&mut world, &mut actor);
    let ground_y = actor.snapshot(&world).unwrap().motion.position.y;

    let run_jump = |world: &mut PhysicsWorld, actor: &mut SpacelingAssembly, hold_ticks: usize| {
        let mut peak = actor.snapshot(world).unwrap().motion.position.y;
        for i in 0..90 {
            let control = SpacelingControl {
                jump_held: i < hold_ticks,
                walk: 0.0,
            };
            tick(world, actor, control, GRAVITY);
            let snap = actor.snapshot(world).unwrap();
            peak = peak.max(snap.motion.position.y);
            if i > 4 && snap.grounded() {
                break;
            }
        }
        // Release Jump for one grounded tick so the next call has a fresh rising edge.
        tick(world, actor, SpacelingControl::default(), GRAVITY);
        peak - ground_y
    };

    // Short hop uses strictly less energy than a full jump.
    let mut short_world = world.clone();
    let mut short_actor = actor.clone();
    let _ = run_jump(&mut short_world, &mut short_actor, 2);
    let energy_after_short = short_actor.energy();
    let first_full_rise = run_jump(&mut world, &mut actor, 45);
    let energy_after_full = actor.energy();
    assert!(
        energy_after_short > energy_after_full + 0.04,
        "short hop ({energy_after_short:.3}) should spend less energy than full jump ({energy_after_full:.3})"
    );

    // Chaining consecutive jumps without resting drains energy and nerfs later jumps.
    let mut rises = vec![first_full_rise];
    for _ in 0..6 {
        rises.push(run_jump(&mut world, &mut actor, 45));
    }
    let last_rise = *rises.last().unwrap();
    assert!(
        last_rise < first_full_rise * 0.60 && last_rise > first_full_rise * 0.30,
        "exhausted jump ({last_rise:.2} m) should be noticeably nerfed vs fresh ({first_full_rise:.2} m): {rises:?}"
    );

    // Even at full speed a pilot recovers enough for another full
    // takeoff in just over a second.
    let depleted = actor.energy();
    let walk = SpacelingControl {
        walk: 1.0,
        jump_held: false,
    };
    for _ in 0..60 {
        tick(&mut world, &mut actor, walk, GRAVITY);
    }
    assert!(
        (actor.energy() - depleted - 0.15).abs() < 1e-4,
        "full walk should recover 0.15 in a second, before={depleted:.3} after={:.3}",
        actor.energy()
    );
    for _ in 0..300 {
        tick(&mut world, &mut actor, SpacelingControl::default(), GRAVITY);
    }
    assert_eq!(actor.energy(), 1.0, "standing refills to full energy");
}

#[test]
fn walking_recharges_the_pack_relative_to_the_ground() {
    // The moving floor carries a resting pilot at full walk speed.
    // Walking against it brings world speed back to zero.
    for (walk, rate) in [(0., 0.25), (0.5, 0.20), (-1., 0.15)] {
        let angle = 1.2;
        let up = Vec2::Y.rotate_radians(angle);
        let velocity = right(up) * SpacelingSpec::default().walk_speed;
        let (mut world, mut pilot) = floor_fixture(angle, velocity);
        assert!(world.set_pose(pilot.body(), up * pilot.spec().half_height(), angle, true));
        assert!(world.set_velocity(pilot.body(), velocity, 0., true));
        let gravity = -up * crate::SURFACE_GRAVITY;
        for _ in 0..60 {
            tick(&mut world, &mut pilot, SpacelingControl::default(), gravity);
        }
        assert!(pilot.equip_jetpack(0.));
        let control = SpacelingControl {
            walk,
            jump_held: false,
        };
        for _ in 0..60 {
            tick(&mut world, &mut pilot, control, gravity);
        }
        let pack = pilot.jetpack().unwrap();
        assert!(
            (pack.charge - rate).abs() < 1e-4,
            "walk {walk}, charge {}",
            pack.charge
        );
        assert_eq!(pilot.energy(), pack.charge);
        assert!(!pack.active);
        if walk == -1. {
            // Releasing the stick while still moving does not immediately
            // restore the standing rate.
            assert!(pilot.snapshot(&world).unwrap().relative_speed.abs() > 4.9);
            tick(&mut world, &mut pilot, SpacelingControl::default(), gravity);
            assert!((pilot.energy() - pack.charge - rate * DT).abs() < 1e-5);
        }
    }
}

#[test]
fn a_tapped_jump_keeps_its_height_and_jetpack_clone_replays() {
    let (mut normal_world, mut normal) = floor_fixture(0.0, Vec2::ZERO);
    settle(&mut normal_world, &mut normal);
    let mut world = normal_world.clone();
    let mut actor = normal.clone();
    assert!(actor.equip_jetpack(1.0));
    for i in 0..150 {
        let control = SpacelingControl {
            jump_held: i == 0,
            ..Default::default()
        };
        tick(&mut normal_world, &mut normal, control, GRAVITY);
        tick(&mut world, &mut actor, control, GRAVITY);
        assert_eq!(actor.snapshot(&world), normal.snapshot(&normal_world));
    }
    let mut copy_world = world.clone();
    let mut copy = actor.clone();
    for i in 0..240 {
        let control = SpacelingControl {
            jump_held: i < 90,
            walk: if i < 120 { -0.4 } else { 0.4 },
        };
        tick(&mut world, &mut actor, control, GRAVITY);
        tick(&mut copy_world, &mut copy, control, GRAVITY);
        assert_eq!(actor.snapshot(&world), copy.snapshot(&copy_world));
        assert_eq!(actor.jetpack(), copy.jetpack());
    }
}

#[test]
fn microgravity_eva_applies_newtonian_rcs_without_phantom_drag_or_speed_caps() {
    let mut world = PhysicsWorld::new(PhysicsWorldConfig::default());
    let spec = SpacelingSpec::default();
    let mut actor = SpacelingAssembly::insert(
        &mut world,
        PhysicsId::new(9),
        Vec2::new(0.0, 148.0),
        0.0,
        spec,
    )
    .unwrap();
    assert!(actor.equip_jetpack(1.0));
    let initial_vel = Vec2::new(21.0, 12.0);
    assert!(world.set_velocity(actor.body(), initial_vel, 0.0, true));

    // Weak orbital gravity (~2.96 m/s², below MICROGRAVITY_EVA_MAX_G).
    let orbital_gravity = Vec2::new(0.0, -3.0);

    // Coasting with zero control keeps tangential velocity strictly unchanged
    // (no braking back toward stale launch-pad reference velocity).
    for _ in 0..30 {
        tick(
            &mut world,
            &mut actor,
            SpacelingControl::default(),
            orbital_gravity,
        );
    }
    let coast_vel = world.motion(actor.body()).unwrap().linear_velocity;
    assert!(
        (coast_vel.x - initial_vel.x).abs() < 1e-4,
        "tangential velocity must not damp in microgravity: {coast_vel:?}"
    );
    assert!(
        (coast_vel.y - (initial_vel.y + orbital_gravity.y * 30.0 * DT)).abs() < 1e-3,
        "radial velocity should follow pure gravity: {coast_vel:?}"
    );
    assert_eq!(actor.energy(), 1.0);
    assert!(!actor.jetpack().unwrap().active);

    // Firing radial + tangential EVA RCS adds real Newtonian Δv beyond
    // surface RISE_SPEED / AIR_SPEED caps and drains suit energy proportionally.
    let burn_ticks = 30;
    let eva_cmd = SpacelingControl {
        walk: 1.0,
        jump_held: true,
    };
    for _ in 0..burn_ticks {
        tick(&mut world, &mut actor, eva_cmd, orbital_gravity);
        assert!(actor.jetpack().unwrap().active);
    }
    let after_vel = world.motion(actor.body()).unwrap().linear_velocity;
    let burn_t = burn_ticks as f32 * DT;
    let expected_dv_x = crate::spaceling::jetpack::AIR_ACCELERATION * burn_t;
    let expected_dv_y = (crate::spaceling::jetpack::THRUST + orbital_gravity.y) * burn_t;
    assert!(
        (after_vel.x - (coast_vel.x + expected_dv_x)).abs() < 0.05,
        "after_vel.x={} expected={}",
        after_vel.x,
        coast_vel.x + expected_dv_x
    );
    assert!(
        (after_vel.y - (coast_vel.y + expected_dv_y)).abs() < 0.05,
        "after_vel.y={} expected={}",
        after_vel.y,
        coast_vel.y + expected_dv_y
    );
    let expected_dv_mag = Vec2::new(
        crate::spaceling::jetpack::AIR_ACCELERATION,
        crate::spaceling::jetpack::THRUST,
    )
    .length()
        * burn_t;
    let expected_energy_used = expected_dv_mag
        / (crate::spaceling::jetpack::THRUST * crate::spaceling::jetpack::BURN_SECONDS);
    assert!(
        (1.0 - actor.energy() - expected_energy_used).abs() < 0.01,
        "energy_used={} expected={expected_energy_used}",
        1.0 - actor.energy()
    );

    // Once energy is depleted, microgravity RCS produces zero phantom steering.
    assert!(actor.set_energy(0.0));
    let depleted_vel = world.motion(actor.body()).unwrap().linear_velocity;
    for _ in 0..15 {
        tick(&mut world, &mut actor, eva_cmd, orbital_gravity);
        assert!(!actor.jetpack().unwrap().active);
    }
    let drift_vel = world.motion(actor.body()).unwrap().linear_velocity;
    assert!(
        (drift_vel.x - depleted_vel.x).abs() < 1e-4,
        "depleted suit must not air-swim in vacuum: {drift_vel:?} vs {depleted_vel:?}"
    );
}
