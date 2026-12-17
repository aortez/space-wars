//! Deterministic land, pool, and low-bank fixtures using the production actor.
use super::*;
use engine_water::{Boundary, PoolSpec};
use planner::Surface;

fn flat_player(aspect: f32, direction: f32) -> TestDuck {
    let mut duck = TestDuck::new_player(Layout::new(aspect), 42, None, 1, 1);
    duck.face(direction);
    duck.terrain.course.as_mut().unwrap().surfaces = vec![Surface::column(0.0, duck.width, 0.0)];
    duck.spawn_motion = Some((
        duck.physics_position(Vec2::new(
            duck.width * 0.25,
            duck.layout.floor_y + duck.radius * 1.05,
        )),
        Vec2::ZERO,
    ));
    for _ in 0..90 {
        duck.step();
    }
    assert!(duck.grounded());
    assert!(!duck.feet_moving(), "a resting duck keeps its feet still");
    duck
}

fn pool(duck: &TestDuck, depth: f32) -> WaterWorld {
    let half = duck.width * 0.5;
    let columns = 64;
    let mut water = WaterWorld::new(
        crate::floor::responsive::water_config(duck.layout),
        vec![PoolSpec {
            left: f64::from(-half),
            column_width: f64::from(duck.width) / columns as f64,
            bed: vec![f64::from(duck.layout.floor_y); columns],
            boundaries: [Boundary::Closed; 2],
        }],
    )
    .unwrap();
    for column in 0..columns {
        water
            .add_to_pool(
                0,
                f64::from(-half) + (column as f64 + 0.5) * f64::from(duck.width) / columns as f64,
                f64::from(depth * duck.width) / columns as f64,
            )
            .unwrap();
    }
    water
}

fn floating() -> (TestDuck, WaterWorld) {
    let mut duck = flat_player(4.0 / 3.0, 1.0);
    let water = pool(&duck, duck.radius * 4.0);
    for _ in 0..480 {
        duck.step_with_water(Some(&water));
    }
    assert!(!duck.grounded());
    assert!(!duck.feet_moving(), "floating alone is not paddling");
    assert!((0.42..0.48).contains(&duck.water_report.submerged_fraction));
    (duck, water)
}

#[test]
fn run_is_faster_but_does_not_raise_jump_height_on_any_target_layout() {
    for aspect in [4.0 / 3.0, 5.0 / 3.0, 0.6] {
        for direction in [-1.0, 1.0] {
            let mut jumps = Vec::new();
            let mut speeds = Vec::new();
            for run in [false, true] {
                let mut duck = flat_player(aspect, direction);
                duck.set_player_input((direction * 1000.0) as i16, false, run, false);
                for _ in 0..duck.movement.ticks(30) {
                    duck.step();
                }
                let speed = duck
                    .arena
                    .world()
                    .unwrap()
                    .motion(DUCK_BODY)
                    .unwrap()
                    .linear_velocity
                    .x
                    * direction;
                // Half a second of a full push at the duck's full pace
                // brings it within a twentieth of its gait's speed.
                let expected = duck.movement.run_speed * if run { 1.5 } else { 1.0 };
                assert!(
                    speed > expected * 0.95 && speed < expected,
                    "{speed} vs {expected}"
                );
                speeds.push(speed);
                assert!(duck.feet_moving(), "both walking and running animate");
                let start = duck.position().unwrap();
                let mut peak = start.y;
                duck.set_player_input((direction * 1000.0) as i16, true, run, false);
                let mut landed = false;
                for tick in 0..duck.movement.ticks(120) {
                    duck.step();
                    peak = peak.max(duck.position().unwrap().y);
                    if !duck.grounded() {
                        assert!(!duck.feet_moving(), "no walking in midair");
                    }
                    if tick > 3 && duck.grounded() {
                        landed = true;
                        break;
                    }
                }
                assert!(landed);
                assert_eq!(duck.jumps, 1);
                jumps.push((duck.position().unwrap().x - start.x, peak - start.y));
                duck.set_player_input(0, true, run, false);
                for _ in 0..duck.movement.ticks(60) {
                    duck.step();
                }
                assert_eq!(
                    duck.jumps, 1,
                    "holding Jump must not auto-hop after landing"
                );
                assert!(!duck.feet_moving(), "stopping returns to resting feet");
            }
            assert!((speeds[1] / speeds[0] - 1.5).abs() < 0.001, "{speeds:?}");
            assert!(jumps[1].0 > jumps[0].0 * 1.45, "{jumps:?}");
            assert!((jumps[1].1 - jumps[0].1).abs() < 0.01, "{jumps:?}");
        }
    }
}

#[test]
fn holding_or_mashing_swim_is_cadence_limited_and_never_becomes_air_jumps() {
    for mash in [false, true] {
        let (mut duck, water) = floating();
        let ledger = water.stats();
        let mut last_stroke = None;
        let mut strokes = 0;
        let mut peak = f32::NEG_INFINITY;
        for tick in 0..600 {
            duck.set_player_input(0, !mash || tick % 2 == 0, false, false);
            duck.step_with_water(Some(&water));
            let current = duck.player_diagnostics().unwrap();
            if duck.player.as_ref().unwrap().jump_held
                && duck.water_report.submerged_fraction >= player_control::SWIM_MIN_IMMERSION
            {
                assert!(duck.feet_moving(), "swim animates between vertical kicks");
            }
            if current.swim_strokes != strokes {
                if let Some(previous) = last_stroke {
                    let cooldown = duck.movement.ticks(player_control::SWIM_COOLDOWN_TICKS);
                    assert!(duck.tick - previous >= u64::from(cooldown));
                }
                last_stroke = Some(duck.tick);
                strokes = current.swim_strokes;
            }
            peak = peak.max(duck.position().unwrap().y);
            assert_eq!(duck.jumps, 0);
        }
        assert!((4..=34).contains(&strokes), "strokes={strokes}");
        let surface = duck.layout.floor_y + duck.radius * 4.0;
        assert!(
            peak > surface + duck.radius * 0.6,
            "a visible bob above the surface"
        );
        assert!(
            peak < surface + duck.radius * 3.5,
            "no repeated-flight jetpack"
        );
        assert_eq!(water.stats(), ledger);

        // Enter the wet hold, consume its edge, then remove water mid-stroke.
        duck.set_player_input(0, true, false, false);
        duck.step_with_water(Some(&water));
        let strokes = duck.player.as_ref().unwrap().swim_strokes;
        for _ in 0..180 {
            duck.step();
        }
        assert!(duck.grounded());
        assert_eq!(
            duck.jumps, 0,
            "no buffered jump when held swim reaches shore"
        );
        assert_eq!(duck.player.as_ref().unwrap().swim_strokes, strokes);
        duck.set_player_input(0, false, false, false);
        duck.step();
        duck.set_player_input(0, true, false, false);
        duck.step();
        assert_eq!(duck.jumps, 1, "a fresh ground press still jumps");
    }
}

#[test]
fn held_dive_submerges_then_resurfaces_and_only_recharges_at_the_surface() {
    for aspect in [4.0 / 3.0, 5.0 / 3.0, 0.6] {
        let mut duck = flat_player(aspect, 1.0);
        let water = pool(&duck, duck.radius * 40.0);
        // The dive's windows, in ticks at the duck's full pace.
        let paced = |ticks| duck.movement.ticks(ticks);
        let full = paced(player_control::DIVE_TICKS);
        let (settle, dive, held, spent) = (paced(600), paced(120), paced(90), paced(600));
        let (rest, early, back) = (paced(240), paced(90), paced(360));
        for _ in 0..settle {
            duck.step_with_water(Some(&water));
        }
        let float_y = duck.position().unwrap().y;
        let ledger = water.stats();
        duck.set_player_input(0, false, false, true);
        let mut immersed_ticks = 0;
        for _ in 0..dive {
            duck.step_with_water(Some(&water));
            immersed_ticks += u32::from(duck.water_report.submerged_fraction > 0.99);
        }
        assert!(immersed_ticks > held, "a real sustained dive");
        assert!(duck.position().unwrap().y < float_y - duck.radius * 5.0);
        let left = duck.player.as_ref().unwrap().dive_ticks_left;
        duck.set_player_input(0, false, false, false);
        duck.step_with_water(Some(&water));
        assert_eq!(
            duck.player.as_ref().unwrap().dive_ticks_left,
            left,
            "no underwater refill"
        );
        duck.set_player_input(0, false, false, true);
        for _ in 0..spent {
            duck.step_with_water(Some(&water));
        }
        let exhausted = duck.player_diagnostics().unwrap();
        assert_eq!(exhausted.dive_ticks_left, 0);
        assert!(exhausted.dive_recharging);
        assert!(
            (420..=480).contains(&exhausted.submerged_milli),
            "{exhausted:?}"
        );
        assert!(!duck.feet_moving(), "exhausted Down cannot keep paddling");
        duck.set_player_input(0, false, false, false);
        for _ in 0..dive {
            duck.step_with_water(Some(&water));
        }
        assert_eq!(duck.player.as_ref().unwrap().dive_ticks_left, full);
        assert!(!duck.player.as_ref().unwrap().dive_recharging);
        duck.set_player_input(0, true, false, true);
        duck.step_with_water(Some(&water));
        assert_eq!(
            duck.player.as_ref().unwrap().swim_strokes,
            1,
            "Jump overrides Down"
        );
        assert_eq!(duck.player.as_ref().unwrap().dive_ticks_left, full);
        assert_eq!(water.stats(), ledger);
        duck.set_player_input(0, false, false, false);
        for _ in 0..rest {
            duck.step_with_water(Some(&water));
        }
        duck.set_player_input(0, false, false, true);
        for _ in 0..early {
            duck.step_with_water(Some(&water));
        }
        assert!(duck.water_report.submerged_fraction > 0.99);
        duck.set_player_input(0, false, false, false);
        for _ in 0..back {
            duck.step_with_water(Some(&water));
        }
        assert!(
            (420..=480).contains(&duck.player_diagnostics().unwrap().submerged_milli),
            "early release resurfaces too"
        );
        assert_eq!(duck.player.as_ref().unwrap().dive_ticks_left, full);
    }
}

#[test]
fn shallow_water_uses_ground_jumps_and_down_does_not_push_through_the_floor() {
    let mut duck = flat_player(4.0 / 3.0, 1.0);
    let water = pool(&duck, duck.radius * 0.8);
    let y = duck.position().unwrap().y;
    duck.set_player_input(0, false, false, true);
    for _ in 0..120 {
        duck.step_with_water(Some(&water));
    }
    assert!(duck.grounded());
    assert!((duck.position().unwrap().y - y).abs() < duck.radius * 0.03);
    duck.set_player_input(0, true, false, true);
    duck.step_with_water(Some(&water));
    assert_eq!(duck.jumps, 1);
    assert_eq!(duck.player.as_ref().unwrap().swim_strokes, 0);
}

#[test]
fn swim_can_clear_a_low_bank_that_paddling_alone_cannot() {
    for direction in [-1.0, 1.0] {
        for swim in [false, true] {
            let mut duck = TestDuck::new_player(Layout::new(4.0 / 3.0), 42, None, 1, 1);
            duck.face(direction);
            let bank = duck.width * 0.6;
            duck.terrain.course.as_mut().unwrap().surfaces = vec![
                Surface::column(0.0, bank, 0.0),
                Surface::column(bank, duck.width, duck.radius * 3.0),
            ];
            duck.spawn_motion = Some((
                duck.physics_position(Vec2::new(
                    bank - duck.radius * 6.0,
                    duck.layout.floor_y + duck.radius * 2.6,
                )),
                Vec2::ZERO,
            ));
            let geometry = arena::CourseGeometry::from_terrain(&duck.terrain);
            let mut water = WaterWorld::new(
                crate::floor::responsive::water_config(duck.layout),
                geometry.water_pools(),
            )
            .unwrap();
            let wet_pool = usize::from(direction < 0.0);
            let columns = water.pools()[wet_pool]
                .columns()
                .map(|c| (c.left + c.width * 0.5, c.width))
                .collect::<Vec<_>>();
            for (x, width) in columns {
                water
                    .add_to_pool(wet_pool, x, width * f64::from(duck.radius * 2.5))
                    .unwrap();
            }
            for _ in 0..120 {
                duck.step_with_water(Some(&water));
            }
            let mut ashore = false;
            for tick in 0..360 {
                // A held swim catches the bank's edge and hangs from it, as a
                // held jump catches a ledge. Pressing again climbs out.
                let press = swim && tick % 30 < 15;
                duck.set_player_input((direction * 1000.0) as i16, press, false, false);
                duck.step_with_water(Some(&water));
                if duck.grounded() && duck.position().unwrap().x > bank + duck.radius * 2.0 {
                    ashore = true;
                    break;
                }
            }
            assert_eq!(
                ashore,
                swim,
                "direction={direction} swim={swim}: {:?}",
                duck.player_diagnostics()
            );
        }
    }
}

#[test]
fn run_boosts_paddling_without_removing_a_real_opposing_current() {
    let mut speeds = Vec::new();
    for run in [false, true] {
        let (mut duck, mut water) = floating();
        let y = duck
            .arena
            .world()
            .unwrap()
            .motion(DUCK_BODY)
            .unwrap()
            .position
            .y;
        // A left-high surface makes a right-going current through the real
        // water solver. The player paddles left against it; no synthetic flow.
        let start = Vec2::new(-duck.radius * 3.0, y);
        duck.arena
            .world_mut()
            .unwrap()
            .set_pose(DUCK_BODY, start, 0.0, true);
        let left = water.pools()[0]
            .columns()
            .take(32)
            .map(|c| (c.left + c.width * 0.5, c.width))
            .collect::<Vec<_>>();
        for (x, width) in left {
            water
                .add_to_pool(0, x, width * f64::from(duck.radius * 0.5))
                .unwrap();
        }
        let ledger = water.stats().pooled;
        duck.set_player_input(-1000, false, run, false);
        for _ in 0..90 {
            water.step(f64::from(DT)).unwrap();
            duck.step_with_water(Some(&water));
        }
        assert!((water.stats().pooled - ledger).abs() < 1e-6);
        assert!(!duck.grounded());
        assert!(duck.feet_moving(), "paddling against a current animates");
        speeds.push(
            duck.arena
                .world()
                .unwrap()
                .motion(DUCK_BODY)
                .unwrap()
                .linear_velocity
                .x,
        );
        // Releasing the stick stops propulsion, not buoyancy/current coupling.
        duck.set_player_input(0, false, run, false);
        let before = duck
            .arena
            .world()
            .unwrap()
            .motion(DUCK_BODY)
            .unwrap()
            .linear_velocity
            .x;
        duck.step_with_water(Some(&water));
        assert!(!duck.feet_moving(), "releasing the stick stops paddling");
        let after = duck
            .arena
            .world()
            .unwrap()
            .motion(DUCK_BODY)
            .unwrap()
            .linear_velocity
            .x;
        assert!(
            after.abs() > before.abs() * 0.7,
            "neutral must not reset drift"
        );
    }
    assert!(
        speeds[0] < -1.0 && speeds[1] < speeds[0] * 1.25,
        "{speeds:?}"
    );
}

#[test]
fn a_players_push_works_against_drag_and_the_floors_friction() {
    for direction in [-1.0, 1.0] {
        // The duck's speed along its push, in run speeds.
        let speed = |duck: &TestDuck| {
            let motion = duck.arena.world().unwrap().motion(DUCK_BODY).unwrap();
            motion.linear_velocity.x * direction / duck.movement.run_speed
        };
        let push = |milli: f32, run: bool| {
            let mut duck = flat_player(4.0 / 3.0, direction);
            duck.set_player_input((direction * milli) as i16, false, run, false);
            for _ in 0..duck.movement.ticks(60) {
                duck.step();
            }
            duck
        };

        // A push weaker than the friction leaves the duck where it stands,
        // facing the way it faced.
        let rest = flat_player(4.0 / 3.0, direction).position().unwrap().x;
        for weak in [80.0, -80.0] {
            let duck = push(weak, false);
            assert_eq!(duck.position().unwrap().x, rest);
            assert!(!duck.feet_moving());
            assert!(duck.facing() > 0.0, "{weak}");
        }
        // A push that moves the duck turns it, and in the air any push does.
        assert!(push(-110.0, false).facing() < 0.0);
        let mut duck = flat_player(4.0 / 3.0, direction);
        duck.set_player_input(0, true, false, false);
        for _ in 0..duck.movement.ticks(6) {
            duck.step();
        }
        duck.set_player_input((direction * -80.0) as i16, true, false, false);
        duck.step();
        assert!(!duck.grounded() && duck.facing() < 0.0);

        // A stronger push settles below its share of the gait's speed, and a
        // full one at the gait's speed.
        let part = speed(&push(600.0, false));
        assert!((part - 0.56).abs() < 0.01, "{part}");
        let walk = speed(&push(1000.0, false));
        assert!((walk - 1.0).abs() < 0.01, "{walk}");
        let mut duck = push(1000.0, true);
        assert!((speed(&duck) - 1.5).abs() < 0.01, "{}", speed(&duck));

        // With no push the duck stops within half a second at its full pace,
        // and stays.
        duck.set_player_input(0, false, false, false);
        for _ in 0..duck.movement.ticks(30) {
            duck.step();
        }
        let stop = duck.position().unwrap().x;
        for _ in 0..duck.movement.ticks(30) {
            duck.step();
        }
        assert_eq!(duck.position().unwrap().x, stop);
        assert!(!duck.feet_moving());
    }
}

#[test]
fn held_down_and_run_add_no_vertical_motion_in_dry_air() {
    let mut jump_only = flat_player(4.0 / 3.0, 1.0);
    let mut held = flat_player(4.0 / 3.0, 1.0);
    for duck in [&mut jump_only, &mut held] {
        duck.set_player_input(0, true, false, false);
        duck.step();
    }
    jump_only.set_player_input(0, true, false, false);
    held.set_player_input(0, true, true, true);
    for _ in 0..120 {
        jump_only.step();
        held.step();
        assert_eq!(held.position(), jump_only.position());
        assert_eq!(held.jumps, 1);
    }
    assert_eq!(held.player.as_ref().unwrap().swim_strokes, 0);
}

#[test]
fn releasing_jump_early_cuts_jump_height_monotonically_at_every_pace() {
    for aspect in [4.0 / 3.0, 5.0 / 3.0, 0.6] {
        for direction in [-1.0, 1.0] {
            let measure_peak = |hold_ticks: u32, repulse_after_cut: bool| {
                let mut duck = flat_player(aspect, direction);
                let start_y = duck.position().unwrap().y;
                let mut peak = start_y;
                let max_ticks = duck.movement.ticks(120);
                for tick in 0..max_ticks {
                    let hold = if repulse_after_cut && tick == hold_ticks + 2 {
                        true
                    } else {
                        tick < hold_ticks
                    };
                    duck.set_player_input(0, hold, false, false);
                    duck.step();
                    peak = peak.max(duck.position().unwrap().y);
                    if tick > 2 && duck.grounded() {
                        break;
                    }
                }
                assert_eq!(duck.jumps, 1);
                (peak - start_y, duck.movement.jump_height)
            };

            let (tap, full_spec) = measure_peak(1, false);
            let (tap_repulse, _) = measure_peak(1, true);
            let (short_hold, _) = measure_peak(5, false);
            let (mid_hold, _) = measure_peak(12, false);
            let (full_hold, _) = measure_peak(120, false);

            assert!(
                tap < short_hold && short_hold < mid_hold && mid_hold < full_hold,
                "aspect={aspect} dir={direction}: tap={tap} short={short_hold} mid={mid_hold} full={full_hold}"
            );
            assert!(
                tap > full_hold * 0.20 && tap < full_hold * 0.45,
                "1-tick tap should give a distinct short hop: tap={tap} full={full_hold}"
            );
            assert!(
                (full_hold - full_spec).abs() < full_spec * 0.08,
                "held jump should preserve full jump height: full={full_hold} spec={full_spec}"
            );
            assert!(
                (tap_repulse - tap).abs() < 1e-4,
                "re-pressing and releasing in midair must not double-cut: tap={tap} repulse={tap_repulse}"
            );
        }
    }
}

#[test]
fn a_held_profile_jump_must_release_and_press_again_after_landing() {
    use engine_common::brain_controls::{BodyProfile, CreatureControls};
    let mut duck = flat_player(5.0 / 3.0, 1.);
    let apply = |duck: &mut TestDuck, jump: f32| {
        let decision = CreatureControls::decode(&[0., jump, 0., 0.], &BodyProfile::duck());
        assert!(!decision.invalid);
        duck.set_controls(decision.controls);
        duck.step();
    };
    for _ in 0..150 {
        apply(&mut duck, 1.);
    }
    assert!(duck.grounded());
    assert_eq!(duck.jumps, 1);
    apply(&mut duck, 0.);
    apply(&mut duck, 1.);
    assert_eq!(duck.jumps, 2);
}

#[test]
fn unified_duck_energy_governs_walk_break_even_sprint_drain_and_jump_fatigue() {
    let mut duck = flat_player(5.0 / 3.0, 1.0);
    assert_eq!(duck.energy_fraction(), 1.0);
    assert_eq!(duck.energy_meter(), None);

    // 1. Short hop saves energy compared to a full-height jump.
    let measure_jump = |duck: &mut TestDuck, hold_ticks: u32| {
        let start_y = duck.position().unwrap().y;
        let mut peak = start_y;
        let max_ticks = duck.movement.ticks(140);
        for tick in 0..max_ticks {
            duck.set_player_input(0, tick < hold_ticks, false, false);
            duck.step();
            peak = peak.max(duck.position().unwrap().y);
            if tick > 4 && duck.grounded() {
                break;
            }
        }
        // Release for one tick so the next jump has a fresh edge.
        duck.set_player_input(0, false, false, false);
        duck.step();
        peak - start_y
    };

    let mut short_duck = flat_player(5.0 / 3.0, 1.0);
    let _ = measure_jump(&mut short_duck, 4);
    let energy_after_short = short_duck.energy_fraction();

    let fresh_rise = measure_jump(&mut duck, 90);
    let energy_after_full = duck.energy_fraction();
    assert!(
        energy_after_short > energy_after_full + 0.05,
        "short hop ({energy_after_short:.3}) should preserve more energy than full jump ({energy_after_full:.3})"
    );
    assert!(duck.energy_meter().is_some());

    // 2. Chaining consecutive jumps drains energy and nerfs exhausted jumps smoothly.
    let mut rises = vec![fresh_rise];
    for _ in 0..6 {
        rises.push(measure_jump(&mut duck, 90));
    }
    let fatigued_rise = *rises.last().unwrap();
    assert!(
        fatigued_rise < fresh_rise * 0.60 && fatigued_rise > fresh_rise * 0.30,
        "exhausted jump ({fatigued_rise:.2} m) should be winded vs fresh ({fresh_rise:.2} m): {rises:?}"
    );

    // 3. Full-speed walking is break-even; standing refills to full in <= 2 s paced.
    let depleted = duck.energy_fraction();
    duck.set_player_input(1000, false, false, false);
    for _ in 0..duck.movement.ticks(45) {
        duck.step();
    }
    assert!(
        (duck.energy_fraction() - depleted).abs() < 0.02,
        "walking at full pace should be break-even: before={depleted:.3} after={:.3}",
        duck.energy_fraction()
    );
    duck.set_player_input(0, false, false, false);
    for _ in 0..duck.movement.ticks(150) {
        duck.step();
    }
    assert_eq!(duck.energy_fraction(), 1.0, "standing refills to full");

    // 4. Sustained sprinting drains energy and degrades smoothly to walk speed at 0.
    let mut sprinter = flat_player(5.0 / 3.0, 1.0);
    sprinter.set_player_input(1000, false, true, false);
    let speed = |d: &TestDuck| {
        d.arena
            .world()
            .unwrap()
            .motion(DUCK_BODY)
            .unwrap()
            .linear_velocity
            .x
            / d.movement.run_speed
    };
    for _ in 0..sprinter.movement.ticks(60) {
        sprinter.step();
    }
    let sprint_speed = speed(&sprinter);
    assert!(
        sprint_speed > 1.4,
        "fresh sprint should reach ~1.5x walk speed, got {sprint_speed:.2}"
    );
    assert!(sprinter.energy_fraction() < 0.80);

    // Drain sprint energy to zero by oscillating left/right inside the room.
    for leg in 0..10 {
        let dir = if leg % 2 == 0 { -1000 } else { 1000 };
        sprinter.set_player_input(dir, false, true, false);
        for _ in 0..sprinter.movement.ticks(40) {
            sprinter.step();
        }
    }
    assert_eq!(sprinter.energy_fraction(), 0.0);
    let exhausted_speed = speed(&sprinter).abs();
    assert!(
        exhausted_speed < 1.08,
        "exhausted sprint should degrade back to walk speed (~1.0x), got {exhausted_speed:.2}"
    );
}

#[test]
fn player_duck_never_stays_wedged_in_narrow_gaps_without_allowing_wall_jumps() {
    use engine_common::ClockDuckCoursePattern;
    let layout = Layout::new(800.0 / 480.0);

    // 1. None of seeds 0..120 on HyperPixel Platforms (both entrances) leave a
    //    walking player duck stuck off-ground in a gap.
    for seed in 0..120_u64 {
        for direction in [-1.0_f32, 1.0] {
            let mut duck =
                TestDuck::new_player(layout, seed, Some(ClockDuckCoursePattern::Platforms), 1, 1);
            duck.face(direction);
            duck.set_player_input((direction * 1000.0) as i16, false, false, false);
            let mut off_ground = 0_u32;
            for tick in 0..400 {
                duck.step();
                if duck.outcome.is_some() {
                    break;
                }
                if duck.position().is_some() {
                    if duck.grounded() {
                        off_ground = 0;
                    } else {
                        off_ground += 1;
                    }
                    assert!(
                        off_ground < 90,
                        "duck wedged off-ground at seed={seed} dir={direction} tick={tick}"
                    );
                }
            }
        }
    }

    // 2. On seeds whose first gap is narrower than the duck (where neither
    //    contact reaches normal.y > 0.7), the duck stays grounded by wedge
    //    support and can jump cleanly out straight up, forward, or back.
    for (seed, direction) in [(30, 1.0_f32), (30, -1.0), (107, 1.0), (114, -1.0)] {
        for escape_move in [-1000_i16, 0, 1000] {
            let mut duck =
                TestDuck::new_player(layout, seed, Some(ClockDuckCoursePattern::Platforms), 1, 1);
            duck.face(direction);
            duck.set_player_input((direction * 1000.0) as i16, false, false, false);
            let mut wedged = None;
            let mut still_ticks = 0_u32;
            for tick in 0..400 {
                duck.step();
                if let Some(pos) = duck.position()
                    && tick > 150
                    && pos.y < duck.layout.floor_y + duck.radius * 0.9
                {
                    let world = duck.arena.world().unwrap();
                    let motion = world.motion(DUCK_BODY).unwrap();
                    let has_flat_ground = world
                        .surface_contacts(DUCK_COLLIDER)
                        .any(|c| c.normal.y > 0.7 && c.separation <= duck.radius * 0.05);
                    if !has_flat_ground && motion.linear_velocity.length() < duck.radius * 0.1 {
                        still_ticks += 1;
                        if still_ticks >= 10 {
                            wedged = Some((tick, pos));
                            break;
                        }
                    } else {
                        still_ticks = 0;
                    }
                }
            }
            let (wedged_tick, wedged_pos) = wedged
                .unwrap_or_else(|| panic!("expected wedge contact on seed={seed} dir={direction}"));
            assert!(
                duck.grounded(),
                "wedged duck at seed={seed} dir={direction} tick={wedged_tick} must be grounded (contacts={:?} vel={:?} pos={wedged_pos:?})",
                duck.arena
                    .world()
                    .unwrap()
                    .surface_contacts(DUCK_COLLIDER)
                    .map(|c| (c.normal, c.separation))
                    .collect::<Vec<_>>(),
                duck.arena
                    .world()
                    .unwrap()
                    .motion(DUCK_BODY)
                    .unwrap()
                    .linear_velocity,
            );
            let jumps_before = duck.jumps;
            duck.set_player_input(
                ((direction * escape_move as f32) as i16).clamp(-1000, 1000),
                true,
                false,
                false,
            );
            let mut peak_y = wedged_pos.y;
            let mut grabbed_ledge = false;
            for _ in 0..90 {
                duck.step();
                grabbed_ledge |= duck.ledge_attached();
                if let Some(pos) = duck.position() {
                    peak_y = peak_y.max(pos.y);
                }
            }
            assert!(
                duck.jumps > jumps_before
                    && (peak_y > duck.layout.floor_y + duck.radius * 2.5
                        || (grabbed_ledge && peak_y > duck.layout.floor_y + duck.radius * 1.5)),
                "failed to jump out of wedge (seed={seed} dir={direction} move={escape_move} wedged_y={} peak_y={peak_y} ledge={grabbed_ledge})",
                wedged_pos.y,
            );
        }
    }

    // 3. Tight 1.96*radius (98%-diameter, matching #918's 15.7/16 ratio) wedge
    //    allows jumping out, while a pure vertical chimney never grants ground
    //    or wall-jumps.
    let mut tight = TestDuck::new_player(layout, 1, None, 1, 1);
    let r = tight.radius;
    tight.face(1.0);
    tight.terrain.course.as_mut().unwrap().surfaces = vec![
        Surface::column(0.0, tight.width * 0.4, 0.0),
        Surface::column(tight.width * 0.4 + r * 1.96, tight.width, r * 3.0),
    ];
    tight.spawn_motion = Some((
        tight.physics_position(Vec2::new(
            tight.width * 0.4 + r * 0.98,
            tight.layout.floor_y + r * 0.6,
        )),
        Vec2::ZERO,
    ));
    for _ in 0..120 {
        tight.step();
    }
    assert!(
        tight.grounded(),
        "98%-diameter wedge must still provide ground support (pos={:?} outcome={:?} contacts={:?})",
        tight.position(),
        tight.outcome,
        tight.arena.world().map(|w| w
            .surface_contacts(DUCK_COLLIDER)
            .map(|c| (c.normal, c.separation))
            .collect::<Vec<_>>()),
    );
    let jumps_before = tight.jumps;
    tight.set_player_input(0, true, false, false);
    let mut peak_y = tight.position().unwrap().y;
    for _ in 0..60 {
        tight.step();
        peak_y = peak_y.max(tight.position().unwrap().y);
    }
    assert!(tight.jumps > jumps_before && peak_y > tight.layout.floor_y + r * 2.5);

    let mut chimney = TestDuck::new_player(layout, 1, None, 1, 1);
    let r = chimney.radius;
    chimney.face(1.0);
    chimney.terrain.course.as_mut().unwrap().surfaces = vec![
        Surface::column(0.0, chimney.width * 0.4, r * 10.0),
        Surface::column(chimney.width * 0.4 + r * 2.005, chimney.width, r * 10.0),
    ];
    chimney.spawn_motion = Some((
        chimney.physics_position(Vec2::new(
            chimney.width * 0.4 + r * 1.0025,
            chimney.layout.floor_y + r * 6.0,
        )),
        Vec2::ZERO,
    ));
    chimney.set_player_input(1000, true, false, false);
    for _ in 0..180 {
        chimney.step();
        if chimney.outcome.is_some() {
            break;
        }
        if chimney.position().is_some() {
            assert!(
                !chimney.grounded(),
                "vertical walls without upward support must not allow wall-jumping"
            );
        }
    }
    assert_eq!(
        chimney.jumps, 0,
        "must not wall-jump inside a vertical chimney"
    );
}
