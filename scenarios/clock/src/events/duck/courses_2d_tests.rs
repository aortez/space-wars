//! Unit and real-Rapier physics tests for 2D courses, magic door portals,
//! the shared reachability graph, and scripted duck 2D navigation.
use super::*;
use crate::events::duck::planner::{
    Course, Portal, Portals, Surface, Waypoint,
    courses_2d::conservative_2d,
    graph::{Graph, MoveKind},
};
use engine_common::{ClockDuckCoursePattern, ClockDuckOutcome, Scenario};
use engine_rapier::world::polar::policy::ObjectKind;

#[test]
fn all_five_2d_tiers_generate_valid_reachable_courses_without_excessive_fallback() {
    let layout = Layout::new(800.0 / 480.0);
    let width = layout.bounds_max.x - layout.bounds_min.x;
    let radius = 15.0 / 11.0;
    let caps = conservative_2d(width, radius);
    for pattern in ClockDuckCoursePattern::CURRICULUM_2D {
        let mut fallbacks = 0u32;
        for seed in 0..32u64 {
            let course = Course::varied(width, radius, seed, Some(pattern));
            assert_eq!(course.pattern, pattern);
            assert!(
                course.portals.is_some(),
                "{pattern:?} seed={seed} must have magic portals"
            );
            assert!(
                !course.waypoints.is_empty(),
                "{pattern:?} seed={seed} must have waypoints"
            );
            assert!(
                course.valid_routes(radius, caps),
                "{pattern:?} seed={seed} failed valid_routes (fallback={})",
                course.fallback
            );
            if course.fallback {
                fallbacks += 1;
            }
        }
        assert!(
            fallbacks <= 6,
            "{pattern:?} fell back too often: {fallbacks}/32"
        );
    }
}

#[test]
fn geodesic_distance_strictly_decreases_when_detouring_away_from_overhang_goal() {
    let layout = Layout::new(800.0 / 480.0);
    let width = layout.bounds_max.x - layout.bounds_min.x;
    let r = 15.0 / 11.0;
    let t = r * 1.4;
    // Floor [0, width], floating overhang directly above x=55r, step on the LEFT at x=20r.
    // Goal sits on top of overhang at x=55r. Standing under overhang at x=55r, walking LEFT
    // (away from goal.x!) toward the step at x=20r must strictly REDUCE geodesic distance!
    let course = Course {
        surfaces: vec![
            Surface::column(0.0, width, 0.0),
            Surface::slab(14.0 * r, 26.0 * r, 2.6 * r - t, 2.6 * r),
            Surface::slab(32.0 * r, 78.0 * r, 5.8 * r - t, 5.8 * r),
        ],
        pattern: ClockDuckCoursePattern::Overhangs,
        attempts: 0,
        fallback: false,
        portals: Some(Portals {
            entrance: Portal {
                surface: 0,
                x: 55.0 * r,
            },
            exit: Portal {
                surface: 0,
                x: 88.0 * r,
            },
        }),
        waypoints: vec![Waypoint {
            surface: 2,
            x: 55.0 * r,
        }],
    };
    let caps = conservative_2d(width, r);
    let graph = Graph::build(&course, r, caps);
    let field = graph.route_to(&course, 2, 55.0 * r, r);
    let under_goal = field
        .query(&course, &graph, 0, 55.0 * r, r)
        .expect("reachable from under overhang");
    // Walking left (away from goal.x = 55r toward overhang left edge at 32r) reduces distance!
    let detour_left = field
        .query(&course, &graph, 0, 42.0 * r, r)
        .expect("reachable while detouring left");
    assert!(
        detour_left.distance < under_goal.distance - r * 5.0,
        "detouring away from goal.x must reduce geodesic distance: under={} detour={}",
        under_goal.distance,
        detour_left.distance
    );
    // Confirm the graph includes a Drop edge back from overhang to floor too.
    assert!(
        graph
            .edges
            .iter()
            .any(|e| e.from == 2 && e.to == 0 && e.kind == MoveKind::Drop),
        "overhang must have a Drop edge down to floor"
    );
}

#[test]
fn scripted_duck_completes_authored_2d_courses_from_both_sides() {
    let layout = Layout::new(800.0 / 480.0);
    for pattern in ClockDuckCoursePattern::CURRICULUM_2D {
        for direction in [1.0_f32, -1.0] {
            let mut duck = TestDuck::new_course(layout, 7, Some(pattern));
            duck.terrain.course = Some(Course::authored(duck.width, duck.radius, pattern));
            duck.face(direction);
            let mut last_snap = String::new();
            for tick in 0..DUCK_TICKS {
                duck.step();
                if tick % 400 == 0
                    || (duck.outcome.is_none() && tick > DUCK_TICKS - 60 && tick % 20 == 0)
                {
                    last_snap = format!(
                        "t={tick} phase={:?} beh={:?} sup={:?} pos={:?} dir={} wp={} plan={:?} rej={:?}",
                        duck.phase,
                        duck.controller.behavior,
                        duck.supported_surface(),
                        duck.position(),
                        duck.controller.direction,
                        duck.active_waypoint(),
                        duck.controller.navigator.plan.map(|p| (
                            p.source,
                            p.target,
                            p.takeoff.x,
                            p.landing.x,
                            p.drop,
                            p.climb,
                            p.walk
                        )),
                        duck.controller.navigator.reason
                    );
                }
                if duck.outcome.is_some() {
                    break;
                }
            }
            assert_eq!(
                duck.outcome,
                Some(ClockDuckOutcome::Exited),
                "authored {pattern:?} dir={direction} outcome={:?} wp={}/{} last={last_snap}",
                duck.outcome,
                duck.active_waypoint(),
                duck.terrain.course.as_ref().unwrap().waypoints.len(),
            );
        }
    }
}

#[test]
fn scripted_duck_completes_generated_2d_courses_across_tiers() {
    let layout = Layout::new(800.0 / 480.0);
    for pattern in ClockDuckCoursePattern::CURRICULUM_2D {
        let mut exited = 0u32;
        let total = 8u32;
        for seed in 0..total as u64 {
            let mut duck = TestDuck::new_course(layout, seed, Some(pattern));
            duck.face(if seed % 2 == 0 { 1.0 } else { -1.0 });
            for _ in 0..DUCK_TICKS {
                duck.step();
                if duck.outcome.is_some() {
                    break;
                }
            }
            if duck.outcome == Some(ClockDuckOutcome::Exited) {
                exited += 1;
            }
        }
        assert!(
            exited >= 7,
            "scripted duck should reliably clear {pattern:?}: only {exited}/{total} exited"
        );
    }
}

#[test]
fn underside_of_overhang_cannot_cheese_waypoint_or_exit_portal() {
    let layout = Layout::new(800.0 / 480.0);
    let mut duck = TestDuck::new_course(layout, 0, Some(ClockDuckCoursePattern::Overhangs));
    let r = duck.radius;
    let t = r * 1.4;
    // Place entrance directly underneath waypoint on floating overhang.
    duck.terrain.course = Some(Course {
        surfaces: vec![
            Surface::column(0.0, duck.width, 0.0),
            Surface::slab(30.0 * r, 70.0 * r, 5.5 * r - t, 5.5 * r),
        ],
        pattern: ClockDuckCoursePattern::Overhangs,
        attempts: 0,
        fallback: false,
        portals: Some(Portals {
            entrance: Portal {
                surface: 0,
                x: 50.0 * r,
            },
            exit: Portal {
                surface: 1,
                x: 50.0 * r,
            },
        }),
        waypoints: vec![Waypoint {
            surface: 1,
            x: 50.0 * r,
        }],
    });
    // Player-controlled duck jumping straight up underneath the overhang.
    duck.player = Some(PlayerControl::new(None, 1.0, u64::MAX, &duck.movement));
    for _ in 0..OPENING_TICKS {
        duck.step();
    }
    for tick in 0..120 {
        duck.set_player_input(0, tick % 20 == 0, false, false);
        duck.step();
    }
    assert_eq!(
        duck.active_waypoint(),
        0,
        "jumping under overhang must never claim waypoint sitting on top"
    );
    assert_eq!(duck.outcome, None);

    // Even once the exit portal unlocks directly overhead, jumping under the
    // overhang must not trigger an exit either.
    duck.active_waypoint = 1;
    for tick in 0..120 {
        duck.set_player_input(0, tick % 20 == 0, false, false);
        duck.step();
    }
    assert_eq!(
        duck.outcome, None,
        "jumping under overhang must never exit through unlocked portal sitting on top"
    );
}

#[test]
fn magic_portals_appear_as_landmarks_without_blocking_polar_rays() {
    let mut state = crate::ClockScenario::init(
        crate::ClockConfig {
            aspect_ratio: 800.0 / 480.0,
            event_profile: engine_common::ClockEventProfile::Off,
            duck_course_pattern: Some(ClockDuckCoursePattern::Steps),
            ..Default::default()
        },
        1,
    );
    crate::ClockScenario::step(
        &mut state,
        &[
            crate::ClockAction::set_reading(crate::ClockReading::new(12, 0, 0).unwrap()),
            crate::ClockAction::preview_event(engine_common::ClockEventKind::Duck),
        ],
        std::time::Duration::ZERO,
    );
    // Advance past opening so duck spawns inside the open entrance portal.
    for _ in 0..=OPENING_TICKS {
        crate::ClockScenario::step(&mut state, &[], std::time::Duration::from_nanos(16_666_667));
    }
    let sensor = state.duck_polar_sensor().unwrap();
    let goal = state
        .duck_visit
        .as_ref()
        .unwrap()
        .portal_goal_world()
        .unwrap();
    let obs = state
        .duck_polar_observation(
            &sensor,
            engine_rapier::world::polar::policy::CreatureContext {
                goal: engine_rapier::navigation::NavigationGoal::target(0, goal, Vec2::ZERO),
                remaining_seconds: 60.0,
                previous_move: 0.0,
                previous_jump: false,
                previous_run: false,
                previous_dive: false,
            },
        )
        .unwrap();
    let has_kind = |obs: &engine_rapier::world::polar::policy::CreatureObservation,
                    kind: ObjectKind| {
        obs.objects
            .iter()
            .any(|row| row[0] > 0.5 && row[kind as usize] > 0.5)
    };
    assert!(
        has_kind(&obs, ObjectKind::ClockEntrance),
        "open entrance portal should be visible as ClockEntrance landmark"
    );
    assert!(
        has_kind(&obs, ObjectKind::Planet),
        "active 2D waypoint beacon should be visible as Planet (Item) landmark"
    );
    let wp_row = obs
        .objects
        .iter()
        .find(|row| row[0] > 0.5 && row[ObjectKind::Planet as usize] > 0.5)
        .unwrap();
    let motion_start = 1 + ObjectKind::ClockExit as usize;
    let expected_goal_x = obs.self_goal[0] + obs.self_goal[8];
    let expected_goal_y = obs.self_goal[1] + obs.self_goal[9];
    assert!(
        (wp_row[motion_start] - expected_goal_x).abs() < 1e-4
            && (wp_row[motion_start + 1] - expected_goal_y).abs() < 1e-4,
        "active waypoint landmark position should match the goal target"
    );
    let expected_radius = 1.5 / (2.0 * engine_rapier::world::polar::policy::DISTANCE_SCALE);
    assert!(
        (wp_row[motion_start + 7] - expected_radius).abs() < 1e-4,
        "active waypoint landmark radius should encode 1.5 duck radii: got {} expected {}",
        wp_row[motion_start + 7],
        expected_radius
    );
    assert!(
        !has_kind(&obs, ObjectKind::ClockExit),
        "locked exit portal must not appear before waypoints are claimed"
    );
    // Advance waypoint so exit portal opens and check Planet disappears while ClockExit appears.
    let wp_count = state
        .duck_visit
        .as_ref()
        .unwrap()
        .terrain
        .course
        .as_ref()
        .unwrap()
        .waypoints
        .len();
    state.duck_visit.as_mut().unwrap().active_waypoint = wp_count;
    let exit_goal = state
        .duck_visit
        .as_ref()
        .unwrap()
        .portal_goal_world()
        .unwrap();
    let obs2 = state
        .duck_polar_observation(
            &sensor,
            engine_rapier::world::polar::policy::CreatureContext {
                goal: engine_rapier::navigation::NavigationGoal::target(0, exit_goal, Vec2::ZERO),
                remaining_seconds: 60.0,
                previous_move: 0.0,
                previous_jump: false,
                previous_run: false,
                previous_dive: false,
            },
        )
        .unwrap();
    assert!(
        !has_kind(&obs2, ObjectKind::Planet),
        "waypoint landmark must disappear once all waypoints are claimed"
    );
    assert!(
        has_kind(&obs2, ObjectKind::ClockExit),
        "open exit portal must appear as ClockExit landmark"
    );
    assert_eq!(
        obs.geometry, obs2.geometry,
        "enabling exit portal landmark must not alter polar geometry rays"
    );
}

#[test]
fn multi_waypoint_landmarks_advance_and_mirror_across_both_entrances() {
    use crate::duck_training::{DuckCase, DuckDriver, DuckEpisode};
    let motion_start = 1 + ObjectKind::ClockExit as usize;
    let mut initial_world_wp0 = [Vec2::ZERO; 2];

    for (side_idx, entrance_right) in [false, true].into_iter().enumerate() {
        let mut episode = DuckEpisode::new(
            DuckCase {
                pattern: ClockDuckCoursePattern::Overhangs,
                entrance_right,
                ..DuckCase::seeded(7)
            },
            DuckDriver::Scripted,
        )
        .unwrap();
        let sensor = episode.shared_sensor().unwrap();
        let mut seen_wp_goals: Vec<Vec2> = Vec::new();
        let mut saw_exit_handoff = false;

        for _ in 0..4000 {
            if episode.controls_active() {
                let obs = episode.observation(&sensor).unwrap();
                let planets: Vec<_> = obs
                    .objects
                    .iter()
                    .filter(|r| r[0] > 0.5 && r[ObjectKind::Planet as usize] > 0.5)
                    .collect();
                let exits: Vec<_> = obs
                    .objects
                    .iter()
                    .filter(|r| r[0] > 0.5 && r[ObjectKind::ClockExit as usize] > 0.5)
                    .collect();
                let expected_goal = Vec2::new(
                    obs.self_goal[0] + obs.self_goal[8],
                    obs.self_goal[1] + obs.self_goal[9],
                );
                let live_goal_world = episode.state.duck_live_goal().unwrap().position;
                let waypoints_claimed = episode.progress().crossings as usize;
                if waypoints_claimed < 2 {
                    assert_eq!(
                        planets.len(),
                        1,
                        "expected exactly 1 active Planet waypoint before exit (entrance_right={entrance_right}, leg={waypoints_claimed})"
                    );
                    assert!(
                        exits.is_empty(),
                        "locked exit must remain absent before all waypoints are claimed"
                    );
                    let row = planets[0];
                    assert!(
                        (row[motion_start] - expected_goal.x).abs() < 1e-4
                            && (row[motion_start + 1] - expected_goal.y).abs() < 1e-4,
                        "active Planet landmark must track current navigation goal on leg {waypoints_claimed}"
                    );
                    if seen_wp_goals.len() == waypoints_claimed {
                        seen_wp_goals.push(live_goal_world);
                        if waypoints_claimed == 0 {
                            initial_world_wp0[side_idx] = live_goal_world;
                        }
                    }
                } else {
                    assert!(
                        planets.is_empty(),
                        "Planet waypoint landmark must disappear after final waypoint is claimed"
                    );
                    assert_eq!(
                        exits.len(),
                        1,
                        "unlocked ClockExit landmark must appear once waypoints are claimed"
                    );
                    saw_exit_handoff = true;
                    break;
                }
            }
            if episode.step(Default::default()).outcome.is_some() {
                break;
            }
        }
        assert_eq!(
            seen_wp_goals.len(),
            2,
            "Overhangs scripted duck should progress through both distinct waypoints (entrance_right={entrance_right})"
        );
        assert!(
            (seen_wp_goals[0] - seen_wp_goals[1]).length() > 1.0,
            "second waypoint landmark must move to a distinct world position: {:?}",
            seen_wp_goals
        );
        assert!(
            saw_exit_handoff,
            "scripted duck should reach the unlocked ClockExit handoff (entrance_right={entrance_right})"
        );
    }

    // Left vs right entrance mirrors world X across x = 0 while preserving world Y.
    assert!(
        (initial_world_wp0[0].x + initial_world_wp0[1].x).abs() < 1e-3,
        "wp0 X must mirror across entrances: {:?}",
        initial_world_wp0
    );
    assert!(
        (initial_world_wp0[0].y - initial_world_wp0[1].y).abs() < 1e-3,
        "wp0 Y must remain identical across entrances: {:?}",
        initial_world_wp0
    );
}

#[test]
fn retained_soil_supports_all_2d_tiers_and_preserves_slab_geometry() {
    for pattern in ClockDuckCoursePattern::CURRICULUM_2D {
        let base_seed = if pattern == ClockDuckCoursePattern::Dense2d {
            14u64
        } else {
            1u64
        };
        // Adjust scenario seed so `ClockEventKind::Duck` generates the exact
        // `base_seed` course (Dense2d seed 14 has 13 surfaces > legacy 8 limit).
        let scenario_seed =
            base_seed.wrapping_sub((engine_common::ClockEventKind::Duck as u64) << 32);
        let mut state = crate::ClockScenario::init(
            crate::ClockConfig {
                aspect_ratio: 800.0 / 480.0,
                event_profile: engine_common::ClockEventProfile::Off,
                duck_course_pattern: Some(pattern),
                ..Default::default()
            },
            scenario_seed,
        );
        crate::ClockScenario::step(
            &mut state,
            &[crate::ClockAction::set_reading(
                crate::ClockReading::new(12, 0, 0).unwrap(),
            )],
            std::time::Duration::ZERO,
        );
        // Explicitly admit retained soil before starting the Duck visit so
        // `synchronize_soil` actually populates `soil_course` and `soil_supports`.
        state.admit_soil();
        assert!(
            state.soil().is_some(),
            "{pattern:?} test must establish retained soil"
        );
        crate::ClockScenario::step(
            &mut state,
            &[crate::ClockAction::preview_event(
                engine_common::ClockEventKind::Duck,
            )],
            std::time::Duration::ZERO,
        );
        for _ in 0..90 {
            crate::ClockScenario::step(
                &mut state,
                &[],
                std::time::Duration::from_nanos(16_666_667),
            );
        }
        let duck = state.duck_visit.as_ref().expect("active duck visit");
        let course = duck.terrain.course.as_ref().expect("2D course");
        let nav = duck
            .terrain
            .soil_course
            .as_ref()
            .expect("retained soil must populate soil_course");
        assert!(
            !duck.terrain.soil_supports.is_empty(),
            "{pattern:?} retained soil must attach soil supports"
        );
        for &(owner, _, _) in &duck.terrain.soil_supports {
            assert!(
                course.surfaces[owner].bottom.is_none(),
                "{pattern:?} soil supports must only attach to ground columns (owner={owner})"
            );
        }
        assert_eq!(
            nav.surfaces.len(),
            course.surfaces.len(),
            "{pattern:?} soil sync must preserve surface count and divider walls"
        );
        for (orig, synced) in course.surfaces.iter().zip(&nav.surfaces) {
            assert_eq!(
                synced.bottom, orig.bottom,
                "{pattern:?} soil sync must preserve floating slab bottoms"
            );
        }
        let portals = nav.portals.expect("2D portals");
        assert!(portals.entrance.surface < nav.surfaces.len());
        assert!(portals.exit.surface < nav.surfaces.len());
        for wp in &nav.waypoints {
            assert!(wp.surface < nav.surfaces.len());
        }
    }
}

#[test]
fn heavy_rain_during_2d_visit_keeps_water_volumes_non_overlapping() {
    let mut state = crate::ClockScenario::init(
        crate::ClockConfig {
            aspect_ratio: 800.0 / 480.0,
            event_profile: engine_common::ClockEventProfile::Off,
            duck_course_pattern: Some(ClockDuckCoursePattern::Steps),
            ..Default::default()
        },
        1,
    );
    let mut settings = state.settings();
    settings.rain_amount = engine_common::ClockRainAmount::Heavy;
    state.configure(settings);
    crate::ClockScenario::step(
        &mut state,
        &[
            crate::ClockAction::set_reading(crate::ClockReading::new(12, 0, 0).unwrap()),
            crate::ClockAction::preview_event(engine_common::ClockEventKind::Duck),
        ],
        std::time::Duration::ZERO,
    );
    for _ in 0..150 {
        crate::ClockScenario::step(&mut state, &[], std::time::Duration::from_nanos(16_666_667));
    }
    crate::ClockScenario::step(
        &mut state,
        &[crate::ClockAction::preview_event(
            engine_common::ClockEventKind::Rain,
        )],
        std::time::Duration::ZERO,
    );
    // Step well past the historical tick-610 overlap panic.
    for _ in 0..800 {
        crate::ClockScenario::step(&mut state, &[], std::time::Duration::from_nanos(16_666_667));
    }
}

#[test]
fn walking_on_starting_slab_never_earns_hop_credit_from_route_switch() {
    use crate::duck_training::{DuckCase, DuckControls, DuckDriver, DuckEpisode};
    // Match `events.rs` (`seed + (Duck << 32)`) so the generated course is
    // exact Overhangs course seed 9, whose shortest-distance route switches
    // from 2 hops to 1 hop while walking right on floor surface 0.
    let scenario_seed = 9u64.wrapping_sub((engine_common::ClockEventKind::Duck as u64) << 32);
    let case = DuckCase {
        pattern: ClockDuckCoursePattern::Overhangs,
        entrance_right: false,
        ..DuckCase::seeded(scenario_seed)
    };
    let mut episode = DuckEpisode::new(case, DuckDriver::External).unwrap();
    let mut saw_two_hop_route = false;
    let mut saw_one_hop_route = false;
    for _ in 0..300 {
        let progress = episode.step(DuckControls {
            move_milli: 1000,
            ..Default::default()
        });
        assert_eq!(
            progress.cleared, 0,
            "walking along one floor slab must not earn hop credit via route switching (progress={progress:?})"
        );
        assert_eq!(progress.crossing_cleared, 0);
        if let Some(duck) = episode.state.duck_visit.as_ref()
            && let Some(world) = episode.state.arena.held(Owner::Visit)
            && let Some(course) = duck.terrain.course.as_ref()
            && let Some(pos) = duck.position(world)
            && let Some(sup) = duck.supported_surface(world)
        {
            let caps = planner::courses_2d::conservative_2d(duck.width, duck.radius);
            let graph = planner::graph::Graph::build(course, duck.radius, caps);
            let wp = course.waypoints[0];
            let field = graph.route_to(course, wp.surface, wp.x, duck.radius);
            if let Some(step) = field.query(course, &graph, sup, pos.x, duck.radius) {
                if step.hops >= 2 {
                    saw_two_hop_route = true;
                } else if step.hops == 1 {
                    saw_one_hop_route = true;
                }
            }
        }
    }
    assert!(
        saw_two_hop_route && saw_one_hop_route,
        "regression must actually exercise a 2-hop -> 1-hop route switch on the floor (two={saw_two_hop_route}, one={saw_one_hop_route})"
    );
}

#[test]
fn scripted_2d_duck_uses_player_push_delta_and_closes_portals_on_reset() {
    let layout = Layout::new(800.0 / 480.0);
    let mut duck = TestDuck::new_course(layout, 1, Some(ClockDuckCoursePattern::Steps));
    let mut max_air_dv = 0.0_f32;
    let mut prev_vx = 0.0_f32;
    let mut prev_airborne = false;
    for _ in 0..DUCK_TICKS {
        duck.step();
        if let Some(world) = duck.arena.held(Owner::Visit)
            && let Some(motion) = world.motion(DUCK_BODY)
        {
            let airborne = !duck.grounded() && !duck.ledge_attached();
            if airborne && prev_airborne {
                let dv = (motion.linear_velocity.x - prev_vx).abs();
                max_air_dv = max_air_dv.max(dv);
            }
            prev_vx = motion.linear_velocity.x;
            prev_airborne = airborne;
        }
        if duck.outcome.is_some() {
            break;
        }
    }
    assert_eq!(duck.outcome, Some(ClockDuckOutcome::Exited));
    // Player `push_delta` max airborne delta from rest is ~0.216 m/s (vs 0.720 m/s
    // under legacy `velocity_delta`). Even full reversal from max sprint stays
    // bounded well below `2 * SPRINT * speed * AIR_PUSH * PUSH_RESPONSE * pace * DT`.
    let player_bound = duck.movement.run_speed
        * planner::SPRINT
        * 2.0
        * controller::PUSH_RESPONSE
        * duck.movement.pace
        * controller::AIR_PUSH
        * DT
        + 0.05;
    assert!(
        max_air_dv <= player_bound,
        "scripted 2D airborne delta ({max_air_dv:.4}) exceeded player push_delta bound ({player_bound:.4})"
    );
    // Advance through the full reset envelope and confirm portal animation closes cleanly.
    for _ in 0..=RESET_TICKS + 40 {
        duck.step();
    }
    let (ent_open, exit_open) = duck.door_openness();
    assert_eq!(
        ent_open, 0.0,
        "entrance portal must finish closing after reset"
    );
    assert_eq!(
        exit_open, 0.0,
        "exit portal must finish closing after reset"
    );
}

#[test]
fn scripted_2d_duck_clears_calibration_edge_case_seeds() {
    let cases = [
        (800.0 / 480.0, 13u64, ClockDuckCoursePattern::Steps, 1.0_f32),
        (800.0 / 480.0, 14u64, ClockDuckCoursePattern::Dense2d, 1.0),
        (800.0 / 480.0, 1u64, ClockDuckCoursePattern::Dense2d, 1.0),
        (800.0 / 480.0, 25u64, ClockDuckCoursePattern::Dense2d, 1.0),
        (800.0 / 480.0, 25u64, ClockDuckCoursePattern::Dense2d, -1.0),
        (800.0 / 480.0, 26u64, ClockDuckCoursePattern::Forks, 1.0),
        (
            1600.0 / 480.0,
            21u64,
            ClockDuckCoursePattern::Parkour2d,
            1.0,
        ),
        (4.0, 2u64, ClockDuckCoursePattern::Forks, 1.0),
        (4.0, 12u64, ClockDuckCoursePattern::Overhangs, 1.0),
    ];
    let mut verified_debug_arc = false;
    for (aspect, seed, pattern, direction) in cases {
        let layout = Layout::new(aspect);
        let mut duck = TestDuck::new_course(layout, seed, Some(pattern));
        duck.face(direction);
        let mut last = String::new();
        for _ in 0..DUCK_TICKS {
            duck.step();
            if !verified_debug_arc
                && let Some(plan) = duck.controller.navigator.plan
                && !plan.running
                && plan.climb
                && let Some(arc) = duck.debug_arc()
            {
                assert!(
                    (arc[24].x - plan.landing.x).abs() < 0.05,
                    "2D debug_arc end ({:.3}) must match push_delta climb landing ({:.3})",
                    arc[24].x,
                    plan.landing.x
                );
                verified_debug_arc = true;
            }
            if duck.tick % 120 == 0
                && let Some(pos) = duck.position()
            {
                last = format!(
                    "t={} pos=({:.1},{:.1}) sup={:?} wp={} beh={:?} plan={:?} caps={:?}",
                    duck.tick,
                    pos.x,
                    pos.y,
                    duck.supported_surface(),
                    duck.active_waypoint(),
                    duck.controller.behavior,
                    duck.controller
                        .navigator
                        .plan
                        .map(|p| (p.source, p.target, p.drop, p.edge, p.climb, p.walk)),
                    duck.controller.capabilities(),
                );
            }
            if duck.outcome.is_some() {
                break;
            }
        }
        assert_eq!(
            duck.outcome,
            Some(ClockDuckOutcome::Exited),
            "{pattern:?} seed={seed} dir={direction} aspect={aspect:.2} outcome={:?} wp={}/{} last={last}",
            duck.outcome,
            duck.active_waypoint(),
            duck.terrain.course.as_ref().unwrap().waypoints.len(),
        );
    }
    assert!(
        verified_debug_arc,
        "expected at least one standing 2D climb to verify push_delta debug_arc parity"
    );
}

#[test]
fn low_ceiling_pit_requires_short_hop_in_graph_and_scripted_duck_clears_both_ways() {
    let layout = Layout::new(800.0 / 480.0);
    let width = layout.bounds_max.x - layout.bounds_min.x;
    let r = 15.0 / 11.0;
    let t = r * 1.4;
    // Full-width low ceiling (`bottom = 4.1r`) directly above a `6.5r` floor pit.
    // A full `4.5r` jump clips the ceiling; only a `cut_time` short hop clears it.
    let pit_l = width * 0.5 - 3.25 * r;
    let pit_r = width * 0.5 + 3.25 * r;
    let course = Course {
        surfaces: vec![
            Surface::column(0.0, pit_l, 0.0),
            Surface::column(pit_r, width, 0.0),
            Surface::slab(0.0, width, 4.1 * r, 4.1 * r + t),
        ],
        pattern: ClockDuckCoursePattern::Forks,
        attempts: 0,
        fallback: false,
        portals: Some(Portals {
            entrance: Portal {
                surface: 0,
                x: width * 0.14,
            },
            exit: Portal {
                surface: 1,
                x: width * 0.86,
            },
        }),
        waypoints: vec![Waypoint {
            surface: 1,
            x: width * 0.72,
        }],
    };
    let caps = conservative_2d(width, r);
    let graph = Graph::build(&course, r, caps);
    let short_hop_edge = graph
        .edges
        .iter()
        .find(|e| e.from == 0 && e.to == 1 && e.plan.cut_time.is_some());
    assert!(
        short_hop_edge.is_some(),
        "graph must find a short-hop edge (`cut_time: Some`) under a 4.1r ceiling"
    );

    // Scripted duck must execute the short hop and exit cleanly from both sides.
    for direction in [1.0_f32, -1.0] {
        let mut duck = TestDuck::new_course(layout, 7, Some(ClockDuckCoursePattern::Forks));
        duck.terrain.course = Some(course.clone());
        duck.face(direction);
        for _ in 0..DUCK_TICKS {
            duck.step();
            if duck.outcome.is_some() {
                break;
            }
        }
        assert_eq!(
            duck.outcome,
            Some(ClockDuckOutcome::Exited),
            "scripted duck should clear low-ceiling pit via short hop (dir={direction})"
        );
    }
}
