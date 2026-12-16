use super::*;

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
fn spaceling_energy_nerfs_exhausted_jumps_saves_on_short_hops_and_breaks_even_walking() {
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

    // Full-speed walking is break-even (neither drains nor refills); standing refills.
    let depleted = actor.energy();
    let walk = SpacelingControl {
        walk: 1.0,
        jump_held: false,
    };
    for _ in 0..60 {
        tick(&mut world, &mut actor, walk, GRAVITY);
    }
    assert!(
        (actor.energy() - depleted).abs() < 0.02,
        "full walk should be break-even: before={depleted:.3} after={:.3}",
        actor.energy()
    );
    for _ in 0..300 {
        tick(&mut world, &mut actor, SpacelingControl::default(), GRAVITY);
    }
    assert_eq!(actor.energy(), 1.0, "standing refills to full energy");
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
