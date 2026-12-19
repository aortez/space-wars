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
fn unified_duck_energy_governs_walk_regen_sprint_drain_and_jump_fatigue() {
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

    // 3. Full-speed walking recovers gently (~+0.15/s paced); standing refills faster (+0.50/s).
    let depleted = duck.energy_fraction();
    duck.set_player_input(1000, false, false, false);
    for _ in 0..duck.movement.ticks(60) {
        duck.step();
    }
    let walk_gain = duck.energy_fraction() - depleted;
    assert!(
        (0.11..=0.20).contains(&walk_gain),
        "1 s of full walk should gently recover ~0.15 energy: before={depleted:.3} after={:.3} (gain={walk_gain:.3})",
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
    // Releasing Run while continuing to walk immediately resumes gentle recovery.
    sprinter.set_player_input(-1000, false, false, false);
    for _ in 0..sprinter.movement.ticks(60) {
        sprinter.step();
    }
    let released_energy = sprinter.energy_fraction();
    assert!(
        (0.11..=0.20).contains(&released_energy),
        "releasing Run into a full walk should recover ~0.15/s, got {released_energy:.3}"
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
                    let wall_slide_limit = if duck.duck.wall_sliding { 160 } else { 90 };
                    assert!(
                        off_ground < wall_slide_limit,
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
            let mut released_after_grab = false;
            let mut climbed = false;
            let escape_axis = ((direction * escape_move as f32) as i16).clamp(-1000, 1000);
            for _ in 0..180 {
                duck.step();
                if duck.ledge_attached() {
                    grabbed_ledge = true;
                    if !released_after_grab {
                        duck.set_player_input(escape_axis, false, false, false);
                        released_after_grab = true;
                    } else if !climbed
                        && duck.duck.ledge_state().phase
                            == engine_common::ClockDuckLedgePhase::Hanging
                    {
                        duck.set_player_input(escape_axis, true, false, false);
                        climbed = true;
                    }
                }
                if let Some(pos) = duck.position() {
                    peak_y = peak_y.max(pos.y);
                }
            }
            assert!(
                duck.jumps > jumps_before && peak_y > duck.layout.floor_y + duck.radius * 2.5,
                "failed to escape wedge (seed={seed} dir={direction} move={escape_move} jumps={}->{} floor={} r={} wedged_y={} peak_y={peak_y} ledge={grabbed_ledge})",
                jumps_before,
                duck.jumps,
                duck.layout.floor_y,
                duck.radius,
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

    // 4. Diameter-wide vertical chimney actually produces simultaneous opposing
    //    horizontal contacts and still rejects a fresh jump press.
    let mut chimney = TestDuck::new_player(layout, 1, None, 1, 1);
    let r = chimney.radius;
    chimney.face(1.0);
    chimney.terrain.course.as_mut().unwrap().surfaces = vec![
        Surface::column(0.0, chimney.width * 0.4, r * 12.0),
        Surface::column(chimney.width * 0.4 + r * 2.0, chimney.width, r * 12.0),
    ];
    chimney.spawn_motion = Some((
        chimney.physics_position(Vec2::new(
            chimney.width * 0.4 + r,
            chimney.layout.floor_y + r * 8.0,
        )),
        Vec2::ZERO,
    ));
    let mut opposing_frames = 0usize;
    let mut pressed_in_chimney = false;
    for _ in 0..180 {
        let mut has_right = false;
        let mut has_left = false;
        if let Some(world) = chimney.arena.world() {
            for c in world.surface_contacts(DUCK_COLLIDER) {
                has_right |= c.normal.x > 0.9 && c.normal.y.abs() < 0.05;
                has_left |= c.normal.x < -0.9 && c.normal.y.abs() < 0.05;
            }
        }
        if has_right && has_left {
            opposing_frames += 1;
            if !pressed_in_chimney {
                chimney.set_player_input(0, true, false, false);
                pressed_in_chimney = true;
            }
        } else if pressed_in_chimney {
            chimney.set_player_input(0, false, false, false);
        }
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
    assert!(
        opposing_frames > 0 && pressed_in_chimney,
        "chimney fixture must actually produce simultaneous opposing horizontal contacts"
    );
    assert_eq!(
        chimney.jumps, 0,
        "must not wall-jump inside a vertical chimney"
    );
}

#[test]
fn speculative_falling_and_departing_wedge_contacts_do_not_grant_midair_jumps() {
    use engine_rapier::world::{
        BodyId, BodyKind, BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec, PhysicsId,
    };

    // 1. Falling past a gap wider than the duck on Platforms seed 195575 must
    //    not become grounded or jump midair on speculative corner contacts.
    let layout = Layout::new(4.0 / 3.0);
    let mut falling = TestDuck::new_player(layout, 195575, None, 1, 1);
    falling.face(1.0);
    falling.set_player_input(999, false, false, false);
    for _ in 0..193 {
        falling.step();
    }
    falling.set_player_input(-1000, false, false, false);
    for _ in 0..2 {
        falling.step();
    }
    let vy_before = falling
        .arena
        .world()
        .and_then(|w| w.motion(DUCK_BODY))
        .map(|m| m.linear_velocity.y)
        .expect("duck active before fall");
    assert!(
        vy_before < -falling.radius,
        "expected duck to be falling rapidly past the platform lip, got vy={vy_before}"
    );
    assert!(
        !falling.grounded(),
        "rapidly falling duck with speculative lip contacts must not count as grounded"
    );
    // Neutral jump while falling past/against a pit wall must not trigger a
    // ground or wall jump; only deliberate Away + Jump on a physical vertical
    // wall contact executes a Transformice wall kick.
    let jumps_before = falling.jumps;
    falling.set_player_input(0, true, false, false);
    falling.step();
    assert_eq!(
        falling.jumps, jumps_before,
        "falling duck must not midair-jump with neutral input"
    );
    // Clear jump hold, then confirm a real physical wall contact allows Away + Jump
    // (wall jump) only when actually touching, whereas departing speculative
    // contacts below must reject even Away + Jump.
    falling.set_player_input(0, false, false, false);
    falling.step();
    let has_physical_right_wall = falling
        .arena
        .world()
        .unwrap()
        .surface_contacts(DUCK_COLLIDER)
        .any(|c| {
            c.normal.x < -0.7 && c.normal.y.abs() <= 0.4 && c.separation <= falling.radius * 0.015
        });
    if has_physical_right_wall {
        let before = falling.duck.wall_jumps;
        falling.set_player_input(-1000, true, false, false);
        falling.step();
        assert_eq!(
            falling.duck.wall_jumps,
            before + 1,
            "physical vertical wall contact with Away + Jump should execute a wall kick"
        );
    }

    // 2. Two departing objects with positive speculative separation must not
    //    count as wedge support.
    let mut departing = TestDuck::new_player(layout, 1, None, 1, 1);
    let r = departing.radius;
    departing.face(1.0);
    departing.terrain.course.as_mut().unwrap().surfaces = vec![];
    let center = departing.physics_position(Vec2::new(
        departing.width * 0.5,
        departing.layout.floor_y + r * 6.0,
    ));
    departing.spawn_motion = Some((center, Vec2::ZERO));
    for _ in 0..120 {
        departing.step();
        if departing.position().is_some() {
            break;
        }
    }
    let world = departing.arena.world_mut().expect("duck arena");
    let duck_pos = world.motion(DUCK_BODY).expect("duck spawned").position;
    world.set_velocity(DUCK_BODY, Vec2::ZERO, 0.0, true);
    let half = r * 0.5;
    let diag = Vec2::new(0.75, -0.66).normalized();
    let sep = r * 0.001;
    for (offset_id, sx) in [(0u64, -1.0f32), (1u64, 1.0f32)] {
        let entity = PhysicsId::new(crate::arena::ids::canonical::TEST_OBSTACLES.start + offset_id);
        let corner = duck_pos + Vec2::new(sx * diag.x, diag.y) * (r + sep);
        let pos = corner + Vec2::new(sx * half, -half);
        assert!(world.insert_body(
            BodyId::new(entity, BodyRole::PRIMARY),
            BodySpec {
                kind: BodyKind::KinematicVelocity,
                position: pos,
                linear_velocity: Vec2::new(sx * r * 3.0, -r * 1.5),
                ..Default::default()
            },
            &[ColliderSpec::cuboid(
                ColliderId::new(entity, ColliderRole::PRIMARY, 0),
                half,
                half,
            )],
        ));
    }
    departing.step();
    let world = departing.arena.world().expect("duck arena");
    let contacts: Vec<_> = world.surface_contacts(DUCK_COLLIDER).collect();
    assert!(
        contacts
            .iter()
            .any(|c| c.normal.x > 0.1 && c.separation > 0.0)
            && contacts
                .iter()
                .any(|c| c.normal.x < -0.1 && c.separation > 0.0),
        "departing fixture must produce opposing speculative contacts, got {contacts:?}"
    );
    assert!(
        !departing.grounded(),
        "departing speculative contacts must not count as wedge support"
    );
    let jumps_before = departing.jumps;
    departing.set_player_input(0, true, false, false);
    departing.step();
    assert_eq!(
        departing.jumps, jumps_before,
        "must not jump from departing speculative contacts"
    );

    // 3. A departing vertical wall with speculative positive separation (~1 mm,
    //    well within `0.015r`) must reject Away + Jump wall kicks, wall-slide
    //    braking, and wall-touch pose even while Rapier reports a live contact.
    for recession_speed in [2.0_f32, 10.0_f32] {
        let mut receding_wall = TestDuck::new_player(layout, 1, None, 1, 1);
        let r = receding_wall.radius;
        receding_wall.face(1.0);
        receding_wall.terrain.course.as_mut().unwrap().surfaces = vec![];
        let center = receding_wall.physics_position(Vec2::new(
            receding_wall.width * 0.5,
            receding_wall.layout.floor_y + r * 6.0,
        ));
        receding_wall.spawn_motion = Some((center, Vec2::ZERO));
        for _ in 0..OPENING_TICKS + 2 {
            receding_wall.step();
        }
        let world = receding_wall.arena.world_mut().expect("duck arena");
        let duck_pos = world.motion(DUCK_BODY).expect("duck spawned").position;
        world.set_velocity(DUCK_BODY, Vec2::new(0.0, -r * 11.0), 0.0, true);
        let entity = PhysicsId::new(crate::arena::ids::canonical::TEST_OBSTACLES.start + 10);
        let half_w = r * 0.5;
        let wall_body = BodyId::new(entity, BodyRole::PRIMARY);
        assert!(world.insert_body(
            wall_body,
            BodySpec {
                kind: BodyKind::KinematicVelocity,
                position: duck_pos + Vec2::new(r + half_w + 0.001, 0.0),
                linear_velocity: Vec2::ZERO,
                ..Default::default()
            },
            &[ColliderSpec::cuboid(
                ColliderId::new(entity, ColliderRole::PRIMARY, 0),
                half_w,
                r * 4.0,
            )],
        ));
        // Step physics once to create the clean +1 mm speculative contact, then
        // assign the wall's outward recession velocity before testing reactions.
        world.step(DT);
        world.set_velocity(wall_body, Vec2::new(recession_speed, 0.0), 0.0, true);
        let contacts: Vec<_> = world.surface_contacts(DUCK_COLLIDER).collect();
        assert!(
            contacts.iter().any(|c| {
                c.impulses_enabled
                    && c.normal.x < -0.7
                    && c.separation > 0.0
                    && c.separation < r * 0.015
            }),
            "fixture (recession={recession_speed}) must produce a live speculative vertical contact: {contacts:?}"
        );
        assert_eq!(
            receding_wall.duck.wall_touch_normal(world),
            0.0,
            "departing speculative wall (recession={recession_speed}) must not trigger wall-touch pose"
        );
        // Check wall-slide rejection while pushing into the receding wall.
        let jumps_before = receding_wall.jumps;
        receding_wall.set_player_input(1000, false, false, false);
        receding_wall.step();
        assert!(
            !receding_wall.duck.wall_sliding,
            "departing speculative wall (recession={recession_speed}) must not trigger wall-slide braking"
        );
        // Re-arm the ~1 mm receding speculative contact and test Away + Jump rejection.
        let world = receding_wall.arena.world_mut().expect("duck arena");
        let duck_pos = world.motion(DUCK_BODY).expect("duck spawned").position;
        world.set_velocity(DUCK_BODY, Vec2::ZERO, 0.0, true);
        world.set_pose(
            wall_body,
            duck_pos + Vec2::new(r + half_w + 0.001, 0.0),
            0.0,
            true,
        );
        world.set_velocity(wall_body, Vec2::ZERO, 0.0, true);
        world.step(DT);
        world.set_velocity(wall_body, Vec2::new(recession_speed, 0.0), 0.0, true);
        assert!(
            world.surface_contacts(DUCK_COLLIDER).any(|c| {
                c.impulses_enabled
                    && c.normal.x < -0.7
                    && c.separation > 0.0
                    && c.separation < r * 0.015
            }),
            "re-armed fixture must retain a live speculative vertical contact"
        );
        receding_wall.set_player_input(-1000, true, false, false);
        receding_wall.step();
        assert_eq!(
            receding_wall.jumps, jumps_before,
            "speculative receding vertical wall (recession={recession_speed}) must not permit a wall jump"
        );
    }

    // 4. Nonphysical colliders (solver_groups disabled, e.g. Snow CATCH/ORDINARY)
    //    still report narrow-phase contacts, so wall jumps, wall slides, wall-touch
    //    pose, and grounded support must ignore them.
    {
        let mut ghost = TestDuck::new_player(layout, 1, None, 1, 1);
        let r = ghost.radius;
        ghost.face(1.0);
        ghost.terrain.course.as_mut().unwrap().surfaces = vec![];
        let center =
            ghost.physics_position(Vec2::new(ghost.width * 0.5, ghost.layout.floor_y + r * 6.0));
        ghost.spawn_motion = Some((center, Vec2::ZERO));
        for _ in 0..OPENING_TICKS + 2 {
            ghost.step();
        }
        let world = ghost.arena.world_mut().expect("duck arena");
        let duck_pos = world.motion(DUCK_BODY).expect("duck spawned").position;
        world.set_velocity(DUCK_BODY, Vec2::new(0.0, -r * 11.0), 0.0, true);
        let wall_entity = PhysicsId::new(crate::arena::ids::canonical::TEST_OBSTACLES.start + 11);
        let mut wall_col = ColliderSpec::cuboid(
            ColliderId::new(wall_entity, ColliderRole::PRIMARY, 0),
            r * 0.5,
            r * 4.0,
        );
        wall_col.solver_groups = engine_rapier::world::CollisionGroups::NONE;
        assert!(world.insert_body(
            BodyId::new(wall_entity, BodyRole::PRIMARY),
            BodySpec {
                kind: BodyKind::Fixed,
                position: duck_pos + Vec2::new(r * 1.45, 0.0),
                ..Default::default()
            },
            &[wall_col],
        ));
        let floor_entity = PhysicsId::new(crate::arena::ids::canonical::TEST_OBSTACLES.start + 12);
        let mut floor_col = ColliderSpec::cuboid(
            ColliderId::new(floor_entity, ColliderRole::PRIMARY, 0),
            r * 4.0,
            r * 0.5,
        );
        floor_col.solver_groups = engine_rapier::world::CollisionGroups::NONE;
        assert!(world.insert_body(
            BodyId::new(floor_entity, BodyRole::PRIMARY),
            BodySpec {
                kind: BodyKind::Fixed,
                position: duck_pos + Vec2::new(0.0, -r * 1.45),
                ..Default::default()
            },
            &[floor_col],
        ));
        world.step(DT);
        let contacts: Vec<_> = world.surface_contacts(DUCK_COLLIDER).collect();
        assert!(
            contacts
                .iter()
                .any(|c| !c.impulses_enabled && c.normal.x < -0.7),
            "fixture must produce a nonphysical vertical contact: {contacts:?}"
        );
        assert!(
            contacts
                .iter()
                .any(|c| !c.impulses_enabled && c.normal.y > 0.7),
            "fixture must produce a nonphysical floor contact: {contacts:?}"
        );
        assert!(
            !ghost.duck.grounded(world),
            "nonphysical floor must not count as grounded support"
        );
        assert_eq!(
            ghost.duck.wall_touch_normal(world),
            0.0,
            "nonphysical wall must not trigger wall-touch pose"
        );
        let jumps_before = ghost.jumps;
        ghost.set_player_input(-1000, true, false, false);
        ghost.step();
        assert_eq!(
            ghost.jumps, jumps_before,
            "nonphysical wall must not permit a wall jump"
        );
        ghost.set_player_input(1000, false, false, false);
        ghost.step();
        assert!(
            !ghost.duck.wall_sliding,
            "nonphysical wall must not trigger wall-slide braking"
        );
    }
}

fn single_wall_arena(aspect: f32, direction: f32) -> (TestDuck, f32) {
    let mut duck = TestDuck::new_player(Layout::new(aspect), 7, None, 1, 1);
    let r = duck.radius;
    duck.face(direction);
    // Floor up to 0.55w, then a tall vertical wall (22r high) so Transformice
    // single-wall climbs can be measured cleanly without hitting a ledge lip.
    let wall_x = duck.width * 0.55;
    duck.terrain.course.as_mut().unwrap().surfaces = vec![
        Surface::column(0.0, wall_x, 0.0),
        Surface::column(wall_x, duck.width, r * 22.0),
    ];
    duck.spawn_motion = Some((
        duck.physics_position(Vec2::new(wall_x - r * 1.8, duck.layout.floor_y + r * 1.05)),
        Vec2::ZERO,
    ));
    for _ in 0..90 {
        duck.step();
    }
    assert!(duck.grounded());
    (duck, wall_x)
}

#[test]
fn strict_transformice_single_wall_climb_requires_away_input_and_caps_by_energy() {
    for aspect in [4.0 / 3.0, 5.0 / 3.0, 0.6] {
        for direction in [-1.0_f32, 1.0] {
            let (mut duck, _) = single_wall_arena(aspect, direction);
            let r = duck.radius;
            let floor_y = duck.layout.floor_y;
            let toward = (direction * 1000.0) as i16;
            let away = (-direction * 1000.0) as i16;
            let wall_normal_x = -direction;

            // 1. Jump toward the vertical wall and verify holding Toward + Jump
            //    or Neutral + Jump never wall-jumps.
            duck.set_player_input(toward, true, false, false);
            duck.step();
            assert_eq!(duck.jumps, 1);
            let mut touched_wall = false;
            for _ in 0..duck.movement.ticks(60) {
                duck.set_player_input(toward, false, false, false);
                duck.step();
                if let Some(world) = duck.arena.world()
                    && world.surface_contacts(DUCK_COLLIDER).any(|c| {
                        c.normal.x * wall_normal_x > 0.7
                            && c.normal.y.abs() <= 0.4
                            && c.separation <= r * 0.015
                    })
                {
                    touched_wall = true;
                    // Toward + Jump must be rejected.
                    duck.set_player_input(toward, true, false, false);
                    duck.step();
                    assert_eq!(
                        duck.duck.wall_jumps, 0,
                        "toward + jump must never wall-jump (aspect={aspect} dir={direction})"
                    );
                    duck.set_player_input(0, false, false, false);
                    duck.step();
                    // Neutral + Jump must also be rejected.
                    duck.set_player_input(0, true, false, false);
                    duck.step();
                    assert_eq!(
                        duck.duck.wall_jumps, 0,
                        "neutral + jump must never wall-jump (aspect={aspect} dir={direction})"
                    );
                    break;
                }
            }
            assert!(
                touched_wall,
                "duck should reach vertical wall face (aspect={aspect} dir={direction})"
            );

            // 2. Fresh start: climb the single wall using the Transformice cadence
            //    (touch -> Away + Jump -> curve back Toward -> repeat) until
            //    energy exhaustion prevents further kicks.
            let (mut climber, _) = single_wall_arena(aspect, direction);
            let mut peak_y = floor_y;
            let mut kick_heights = Vec::new();
            let mut rejected_exhausted = false;
            // Launch from the ground toward the wall.
            climber.set_player_input(toward, true, false, false);
            climber.step();
            let mut held_ticks = 0u32;
            let hold_budget = climber.movement.ticks(26);
            let mut just_kicked_ticks = 0u32;
            for _ in 0..climber.movement.ticks(320) {
                if let Some(pos) = climber.position() {
                    peak_y = peak_y.max(pos.y);
                }
                let touching_wall = climber.arena.world().is_some_and(|world| {
                    world.surface_contacts(DUCK_COLLIDER).any(|c| {
                        c.normal.x * wall_normal_x > 0.7
                            && c.normal.y.abs() <= 0.4
                            && c.separation <= r * 0.015
                    })
                });
                if !climber.grounded() && touching_wall && just_kicked_ticks == 0 {
                    // Release Jump for 1 tick if held, then fire Away + Jump!
                    if held_ticks > 0 {
                        climber.set_player_input(toward, false, false, false);
                        climber.step();
                        held_ticks = 0;
                    }
                    let y_at_kick = climber.position().unwrap().y;
                    let energy_before = climber.energy_fraction();
                    let before_wj = climber.duck.wall_jumps;
                    climber.set_player_input(away, true, false, false);
                    climber.step();
                    if climber.duck.wall_jumps > before_wj {
                        kick_heights.push(y_at_kick - floor_y);
                        held_ticks = 1;
                        just_kicked_ticks = climber.movement.ticks(8);
                        assert!(
                            climber.energy_fraction() < energy_before,
                            "wall jump must spend energy"
                        );
                    } else if energy_before < player_control::WALL_JUMP_MIN_ENERGY {
                        rejected_exhausted = true;
                        break;
                    }
                } else {
                    just_kicked_ticks = just_kicked_ticks.saturating_sub(1);
                    let keep_jump = held_ticks > 0 && held_ticks < hold_budget;
                    if keep_jump {
                        held_ticks += 1;
                    } else {
                        held_ticks = 0;
                    }
                    climber.set_player_input(toward, keep_jump, false, false);
                    climber.step();
                }
            }
            assert!(
                climber.duck.wall_jumps >= 3,
                "full tank should allow at least 3 Transformice single-wall kicks, got {} (aspect={aspect} dir={direction} heights={kick_heights:?})",
                climber.duck.wall_jumps
            );
            assert!(
                climber.duck.wall_jumps <= 4,
                "energy must strictly cap wall kicks (no infinite climb), got {}",
                climber.duck.wall_jumps
            );
            assert!(
                *kick_heights.last().unwrap() > *kick_heights.first().unwrap() + r * 3.0,
                "single-wall Transformice rhythm should climb materially higher on the same wall: {kick_heights:?}"
            );
            assert!(
                peak_y > floor_y + r * 11.0,
                "ground jump + 3 Transformice wall kicks should exceed 11r peak (got {:.2}r, aspect={aspect} dir={direction})",
                (peak_y - floor_y) / r
            );
            assert!(
                rejected_exhausted,
                "exhausted energy below WALL_JUMP_MIN_ENERGY must reject further wall kicks"
            );
        }
    }
}

#[test]
fn wall_jump_supports_short_wall_hops_and_wall_slide_damping() {
    let layout = Layout::new(4.0 / 3.0);

    // 1. Short wall-hop (early Jump release) rises less and spends less energy
    //    than a full held wall jump from the exact same wall contact.
    let mut peaks = [0.0_f32; 2];
    let mut spent = [0.0_f32; 2];
    for (idx, hold_ticks) in [1_u32, 30].into_iter().enumerate() {
        let (mut duck, _) = single_wall_arena(4.0 / 3.0, 1.0);
        let r = duck.radius;
        let floor_y = duck.layout.floor_y;
        // Start midair touching the right wall at rest.
        let wall_world_x = duck.physics_position(Vec2::new(duck.width * 0.55, 0.0)).x;
        let world = duck.arena.world_mut().unwrap();
        world.set_pose(
            DUCK_BODY,
            Vec2::new(wall_world_x - r * 0.995, floor_y + r * 6.0),
            0.0,
            true,
        );
        world.set_velocity(DUCK_BODY, Vec2::ZERO, 0.0, true);
        duck.set_player_input(1000, false, false, false);
        duck.step();
        let e0 = duck.energy_fraction();
        let y0 = duck.position().unwrap().y;
        let mut peak = y0;
        let hold = duck.movement.ticks(hold_ticks);
        for tick in 0..duck.movement.ticks(45) {
            duck.set_player_input(-1000, tick < hold, false, false);
            duck.step();
            peak = peak.max(duck.position().unwrap().y);
        }
        assert_eq!(duck.duck.wall_jumps, 1);
        peaks[idx] = peak - y0;
        spent[idx] = e0 - duck.energy_fraction();
    }
    assert!(
        peaks[0] < peaks[1] * 0.6,
        "early Jump release should produce a much shorter wall hop: short={:.2} full={:.2}",
        peaks[0],
        peaks[1]
    );
    assert!(
        spent[0] < spent[1] - 0.04,
        "short wall hop should spend less energy than full held wall kick: short={:.3} full={:.3}",
        spent[0],
        spent[1]
    );

    // 2. Wall-slide damping slows downward fall only while actively pushing
    //    into a vertical wall, and releases immediately when input stops.
    let (mut slider, _) = single_wall_arena(4.0 / 3.0, 1.0);
    let r = slider.radius;
    let floor_y = slider.layout.floor_y;
    let wall_world_x = slider
        .physics_position(Vec2::new(slider.width * 0.55, 0.0))
        .x;
    let init_fall_vy = -r * 16.0 * slider.movement.pace;
    {
        let world = slider.arena.world_mut().unwrap();
        world.set_pose(
            DUCK_BODY,
            Vec2::new(wall_world_x - r * 0.995, floor_y + r * 18.0),
            0.0,
            true,
        );
        world.set_velocity(DUCK_BODY, Vec2::new(0.0, init_fall_vy), 0.0, true);
    }
    slider.set_player_input(1000, false, false, false);
    for _ in 0..slider.movement.ticks(30) {
        slider.step();
    }
    let slide_vy = slider
        .arena
        .world()
        .unwrap()
        .motion(DUCK_BODY)
        .unwrap()
        .linear_velocity
        .y;
    let target_slide = -r * player_control::WALL_SLIDE_MAX_FALL_RADII * slider.movement.pace;
    assert!(
        slider.duck.wall_sliding,
        "holding into a vertical wall while falling should activate wall-slide"
    );
    assert!(
        (slide_vy - target_slide).abs() < r * 0.8 * slider.movement.pace,
        "wall-slide should settle near target {target_slide:.2}, got {slide_vy:.2}"
    );
    slider.set_player_input(0, false, false, false);
    for _ in 0..slider.movement.ticks(15) {
        slider.step();
    }
    let free_vy = slider
        .arena
        .world()
        .unwrap()
        .motion(DUCK_BODY)
        .unwrap()
        .linear_velocity
        .y;
    assert!(
        !slider.duck.wall_sliding && free_vy < slide_vy - r * 2.0 * slider.movement.pace,
        "releasing push into wall should stop wall-slide damping: slide_vy={slide_vy:.2} free_vy={free_vy:.2}"
    );

    // 3. Chimney rebound: alternating Left + Jump and Right + Jump climbs
    //    between two opposing walls.
    let mut chimney = TestDuck::new_player(layout, 1, None, 1, 1);
    let r = chimney.radius;
    let floor_y = chimney.layout.floor_y;
    chimney.face(1.0);
    let left_wall = chimney.width * 0.35;
    let right_wall = left_wall + r * 6.5;
    chimney.terrain.course.as_mut().unwrap().surfaces = vec![
        Surface::column(0.0, left_wall, r * 20.0),
        Surface::column(left_wall, right_wall, 0.0),
        Surface::column(right_wall, chimney.width, r * 20.0),
    ];
    chimney.spawn_motion = Some((
        chimney.physics_position(Vec2::new(right_wall - r * 1.5, floor_y + r * 1.05)),
        Vec2::ZERO,
    ));
    for _ in 0..90 {
        chimney.step();
    }
    chimney.set_player_input(1000, true, false, false);
    chimney.step();
    let mut steer = 1000_i16;
    let mut hold_left = chimney.movement.ticks(20);
    let mut peak_y = floor_y;
    for _ in 0..chimney.movement.ticks(220) {
        if let Some(pos) = chimney.position() {
            peak_y = peak_y.max(pos.y);
        }
        let wall_n = chimney.arena.world().and_then(|world| {
            world.surface_contacts(DUCK_COLLIDER).find_map(|c| {
                (c.normal.x.abs() > 0.7 && c.normal.y.abs() <= 0.4 && c.separation <= r * 0.015)
                    .then_some(c.normal.x.signum())
            })
        });
        if let Some(nx) = wall_n
            && !chimney.grounded()
            && (nx * f32::from(steer)) < 0.0
            && chimney.energy_fraction() >= player_control::WALL_JUMP_MIN_ENERGY
        {
            if hold_left > 0 {
                chimney.set_player_input(steer, false, false, false);
                chimney.step();
            }
            steer = (nx * 1000.0) as i16;
            chimney.set_player_input(steer, true, false, false);
            chimney.step();
            hold_left = chimney.movement.ticks(20);
        } else {
            let jump = hold_left > 0;
            hold_left = hold_left.saturating_sub(1);
            chimney.set_player_input(steer, jump, false, false);
            chimney.step();
        }
    }
    assert!(
        chimney.duck.wall_jumps >= 3 && peak_y > floor_y + r * 12.0,
        "alternating chimney kicks should climb high: wall_jumps={} peak={:.2}r",
        chimney.duck.wall_jumps,
        (peak_y - floor_y) / r
    );
}

#[test]
fn entrance_wall_stops_duck_flush_with_visible_wooden_frame() {
    for direction in [-1.0_f32, 1.0] {
        let mut duck = flat_player(4.0 / 3.0, direction);
        let back = (-direction * 1000.0) as i16;
        duck.set_player_input(back, false, false, false);
        for _ in 0..duck.movement.ticks(120) {
            duck.step();
        }
        let x = duck.position().unwrap().x;
        let expected = duck.layout.frame_width + duck.radius;
        assert!(
            (x - expected).abs() < duck.radius * 0.05,
            "duck should stop flush with visible frame_width ({expected:.3}), got x={x:.3} (dir={direction})"
        );
        let world = duck.arena.world().unwrap();
        assert_eq!(
            duck.duck.wall_touch_normal(world),
            1.0,
            "touching entrance wall should report outward course normal +1 (dir={direction})"
        );

        // Above the open exit doorway, the far wooden rail must also stay
        // physically solid and flush with `width - frame_width` so players can
        // touch and wall-jump off it instead of passing through the wood.
        let r = duck.radius;
        let forward = (direction * 1000.0) as i16;
        let far_surface_x = duck.width - duck.layout.frame_width;
        let lintel_y = duck.doorway_top(duck.width) + r * 3.0;
        let spawn_above = duck.physics_position(Vec2::new(far_surface_x - r * 1.4, lintel_y));
        {
            let world = duck.arena.world_mut().unwrap();
            world.set_pose(DUCK_BODY, spawn_above, 0.0, true);
            world.set_velocity(DUCK_BODY, Vec2::ZERO, 0.0, true);
        }
        assert!(duck.exit_visible(), "exit doorway should be open by now");
        duck.set_player_input(forward, false, false, false);
        for _ in 0..duck.movement.ticks(30) {
            duck.step();
        }
        let far_x = duck.position().unwrap().x;
        let expected_far = far_surface_x - r;
        assert!(
            far_x <= expected_far + r * 0.08,
            "duck above open exit door must stop flush with far wood rail ({expected_far:.3}), got x={far_x:.3} (dir={direction})"
        );
        let world = duck.arena.world().unwrap();
        assert_eq!(
            duck.duck.wall_touch_normal(world),
            -1.0,
            "touching wall above open exit door should report outward course normal -1 (dir={direction})"
        );
    }
}

#[test]
fn polar_observation_reports_wall_touch_sectors_and_ledge_grip() {
    use crate::{ClockConfig, ClockScenario};
    use engine_common::{ClockTimeFormat, Scenario};
    use engine_rapier::world::polar::policy::CreatureContext;

    let context = CreatureContext {
        goal: engine_rapier::navigation::NavigationGoal::target(0, Vec2::ZERO, Vec2::ZERO),
        remaining_seconds: 20.0,
        previous_move: 0.0,
        previous_jump: false,
        previous_run: false,
        previous_dive: false,
    };

    // 1. Duck resting on floor pressed into right vertical wall reports touch_e & touch_s.
    let (mut duck, _) = single_wall_arena(4.0 / 3.0, 1.0);
    duck.set_player_input(1000, false, false, false);
    for _ in 0..duck.movement.ticks(45) {
        duck.step();
    }
    let mut state = ClockScenario::init(
        ClockConfig {
            aspect_ratio: 4.0 / 3.0,
            time_format: ClockTimeFormat::TwentyFourHour,
            ..Default::default()
        },
        1,
    );
    state.arena = duck.arena;
    state.duck_visit = Some(Box::new(duck.duck));
    let sensor = state.duck_polar_sensor().unwrap();
    let obs = state.duck_polar_observation(&sensor, context).unwrap();
    assert!(
        obs.self_goal[31] > 0.95 && obs.self_goal[37] > 0.95,
        "expected touch_e (31) and touch_s (37) active against right wall + floor, got {:?}",
        &obs.self_goal[31..40]
    );
    assert_eq!(
        obs.self_goal[35], 0.0,
        "left side should not report touch_w"
    );
    assert_eq!(
        obs.self_goal[39], 0.0,
        "free duck should report ledge_grip=0"
    );

    // 2. Duck hanging on entrance flap reports signed ledge_grip matching wall side.
    for direction in [-1.0_f32, 1.0] {
        let mut hang = TestDuck::new_player(Layout::new(5.0 / 3.0), 42, None, 1, 1);
        hang.face(direction);
        for _ in 0..OPENING_TICKS {
            hang.step();
        }
        for _ in 0..65 {
            let steer = if hang.position().unwrap().x > hang.radius * 5.6 {
                (-direction * 300.0) as i16
            } else {
                0
            };
            let jump = if hang.jumps == 0 {
                hang.grounded()
            } else {
                true
            };
            hang.set_player_input(steer, jump, false, false);
            hang.step();
            if hang.ledge_state().phase == engine_common::ClockDuckLedgePhase::Hanging {
                break;
            }
        }
        assert_eq!(
            hang.ledge_state().phase,
            engine_common::ClockDuckLedgePhase::Hanging
        );
        let mut s = ClockScenario::init(
            ClockConfig {
                aspect_ratio: 5.0 / 3.0,
                time_format: ClockTimeFormat::TwentyFourHour,
                ..Default::default()
            },
            1,
        );
        s.arena = hang.arena;
        s.duck_visit = Some(Box::new(hang.duck));
        let sensor = s.duck_polar_sensor().unwrap();
        let obs = s.duck_polar_observation(&sensor, context).unwrap();
        // Entrance flap is on the left (-X) when direction=+1, right (+X) when direction=-1.
        assert_eq!(
            obs.self_goal[39], -direction,
            "ledge_grip should match flap side in screen/local X (dir={direction})"
        );
    }
}

#[test]
fn polar_observation_agrees_with_grounded_state_in_a_settled_wedge() {
    use crate::{ClockConfig, ClockScenario};
    use engine_common::{ClockTimeFormat, Scenario};
    use engine_rapier::world::polar::policy::CreatureContext;

    let mut state = ClockScenario::init(
        ClockConfig {
            aspect_ratio: 4.0 / 3.0,
            time_format: ClockTimeFormat::TwentyFourHour,
            ..Default::default()
        },
        1,
    );
    let layout = Layout::new(4.0 / 3.0);
    let mut duck = TestDuck::new_player(layout, 1, None, 1, 1);
    let r = duck.radius;
    duck.face(1.0);
    duck.terrain.course.as_mut().unwrap().surfaces = vec![
        Surface::column(0.0, duck.width * 0.4, 0.0),
        Surface::column(duck.width * 0.4 + r * 1.96, duck.width, r * 3.0),
    ];
    duck.spawn_motion = Some((
        duck.physics_position(Vec2::new(
            duck.width * 0.4 + r * 0.98,
            duck.layout.floor_y + r * 0.6,
        )),
        Vec2::ZERO,
    ));
    for _ in 0..120 {
        duck.step();
    }
    assert!(
        duck.grounded(),
        "duck should be settled and grounded in wedge"
    );
    state.arena = duck.arena;
    state.duck_visit = Some(Box::new(duck.duck));
    let sensor = state.duck_polar_sensor().expect("polar sensor");
    let context = CreatureContext {
        goal: engine_rapier::navigation::NavigationGoal::target(0, Vec2::ZERO, Vec2::ZERO),
        remaining_seconds: 20.0,
        previous_move: 0.0,
        previous_jump: false,
        previous_run: false,
        previous_dive: false,
    };
    let obs = state
        .duck_polar_observation(&sensor, context)
        .expect("polar observation");
    assert_eq!(
        obs.self_goal[18], 1.0,
        "polar observation grounded flag must match physical grounded state in a settled wedge"
    );
    // Also confirm jump eligibility matches the grounded observation.
    duck.arena = state.arena;
    duck.duck = *state.duck_visit.take().unwrap();
    let jumps_before = duck.jumps;
    duck.set_player_input(0, true, false, false);
    duck.step();
    assert_eq!(
        duck.jumps,
        jumps_before + 1,
        "a settled wedge whose polar observation reports grounded must permit a fresh jump"
    );
}
