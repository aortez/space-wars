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
    let has_kind = |kind: ObjectKind| {
        obs.objects
            .iter()
            .any(|row| row[0] > 0.5 && row[kind as usize] > 0.5)
    };
    assert!(
        has_kind(ObjectKind::ClockEntrance),
        "open entrance portal should be visible as ClockEntrance landmark"
    );
    assert!(
        !has_kind(ObjectKind::ClockExit),
        "locked exit portal must not appear before waypoints are claimed"
    );
    // Advance waypoint so exit portal opens and check ClockExit landmark appears.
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
    let obs2 = state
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
    assert!(
        obs2.objects
            .iter()
            .any(|row| row[0] > 0.5 && row[ObjectKind::ClockExit as usize] > 0.5),
        "open exit portal must appear as ClockExit landmark"
    );
    assert_eq!(
        obs.geometry, obs2.geometry,
        "enabling exit portal landmark must not alter polar geometry rays"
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

#[test]
fn digits_courses_align_with_face_handle_all_times_and_scripted_duck_clears_both_ways() {
    use crate::events::duck::episode::{DuckCase, DuckDriver, DuckEpisode, VISIT_TICKS};
    use crate::events::duck::planner::courses_2d::{generate_digits, validate_2d_bidirectional};
    use crate::{ClockReading, digits};

    let layout = Layout::new(800.0 / 480.0);
    let width = layout.bounds_max.x - layout.bounds_min.x;
    let r = 15.0 / 11.0;
    let caps = conservative_2d(width, r);

    // Tricky readings spanning all-1s (zero horizontal bars), sealed boxes (00:00, 18:08),
    // open switchbacks (12:34, 23:58), and sparse upper digits (07:17, 04:44).
    let readings = [
        (12, 34, true),
        (23, 58, true),
        (0, 0, true),
        (18, 8, true),
        (7, 17, true),
        (4, 44, true),
        (15, 29, true),
        (11, 11, false),
    ];

    for (h, m, expect_digit_wp) in readings {
        let reading = ClockReading::new(h, m, 0).unwrap();
        let display = digits::snapshot(reading, engine_common::ClockTimeFormat::TwentyFourHour);
        let course = generate_digits(
            layout,
            width,
            r,
            u64::from(h) * 60 + u64::from(m),
            Some(display),
            16,
        );
        let digit_surfaces: Vec<_> = course
            .surfaces
            .iter()
            .enumerate()
            .filter(|(_, s)| s.digit)
            .collect();
        let wp_on_digit = course
            .waypoints
            .iter()
            .any(|wp| course.surfaces[wp.surface].digit)
            || course.portals.is_some_and(|p| {
                course.surfaces[p.entrance.surface].digit || course.surfaces[p.exit.surface].digit
            });
        assert!(
            !course.fallback,
            "{h:02}:{m:02} should generate without fallback"
        );
        assert!(
            validate_2d_bidirectional(&course, width, r, caps),
            "{h:02}:{m:02} must pass bidirectional validation"
        );
        if expect_digit_wp {
            assert!(
                wp_on_digit,
                "{h:02}:{m:02} should place at least one waypoint or exit on a lit physical digit bar"
            );
        }
        // Verify exact collider alignment with `layout.slot_cell_center` for every lit bar.
        let half = crate::digit_surfaces::CELL_HALF * layout.pitch;
        for (slot, maybe_d) in display.digits.into_iter().enumerate() {
            let Some(d) = maybe_d else { continue };
            let mask = digits::digit_mask(d);
            for kind in digits::SegmentKind::ALL {
                if mask & (1 << kind as u8) == 0 {
                    continue;
                }
                let cells = digits::cells(kind);
                let c0 = layout.slot_cell_center(slot, cells[0]);
                let c1 = layout.slot_cell_center(slot, *cells.last().unwrap());
                let exp_start = c0.x.min(c1.x) - half + width * 0.5;
                let exp_end = c0.x.max(c1.x) + half + width * 0.5;
                let exp_bot = c0.y.min(c1.y) - half - layout.floor_y;
                let exp_top = c0.y.max(c1.y) + half - layout.floor_y;
                assert!(
                    digit_surfaces.iter().any(|(_, s)| {
                        (s.start - exp_start).abs() < 1e-3
                            && (s.end - exp_end).abs() < 1e-3
                            && (s.bottom.unwrap() - exp_bot).abs() < 1e-3
                            && (s.height - exp_top).abs() < 1e-3
                    }),
                    "{h:02}:{m:02} slot {slot} {kind:?} missing exact digit collider"
                );
            }
        }
    }

    // Also verify 12-hour format with blank leading slot (` 3:45`) and alternate aspect ratios.
    let twelve_hr = digits::snapshot(
        ClockReading::new(3, 45, 0).unwrap(),
        engine_common::ClockTimeFormat::TwelveHour,
    );
    assert!(twelve_hr.digits[0].is_none());
    for aspect in [4.0 / 3.0, 800.0 / 480.0, 16.0 / 9.0] {
        let l = Layout::new(aspect);
        let w = l.bounds_max.x - l.bounds_min.x;
        let c = conservative_2d(w, r);
        let course = generate_digits(l, w, r, 345, Some(twelve_hr), 16);
        assert!(
            !course.fallback && validate_2d_bidirectional(&course, w, r, c),
            "12-hour 3:45 on aspect {aspect:.2} should validate bidirectionally without fallback"
        );
    }

    // Verify rendered `LABEL_LAYER` wood slabs never paint over physical `digit` bars,
    // no wooden rung ever obscures the blinking colon dots, and scripted duck completes
    // real `DuckEpisode` visits on pruned physical Digits from BOTH directions.
    let half = crate::digit_surfaces::CELL_HALF * layout.pitch;
    let colon_dot_cx = layout.face_origin.x + 15.0 * layout.pitch + width * 0.5;
    let colon_dot_lo = colon_dot_cx - half;
    let colon_dot_hi = colon_dot_cx + half;
    let colon_dot_ys = [2.25_f32, 5.75_f32].map(|y| {
        let cy = layout.face_origin.y + (y + 0.5) * layout.pitch - layout.floor_y;
        (cy - half, cy + half)
    });

    // Sweep a coprime stride across the entire 24-hour clock (`00:00`..=`23:59`,
    // 206 readings plus tricky corner times like `01:12`, `18:48`, and `23:56`)
    // to confirm zero fallbacks, zero colon-dot occlusion, balanced climb/descend
    // base orientations, lean pruned wooden scaffolding, and lower/middle digit targeting.
    let mut climb_base = 0u32;
    let mut descend_base = 0u32;
    let mut total_wood = 0usize;
    let mut low_mid_digit_hits = 0u32;
    let mut sweep_minutes: Vec<u32> = (0..1440u32).step_by(7).collect();
    for extra in [72u32, 1128, 1436] {
        if !sweep_minutes.contains(&extra) {
            sweep_minutes.push(extra);
        }
    }
    let sweep_count = sweep_minutes.len();
    let top_bar_min_h = (layout.face_origin.y + 8.0 * layout.pitch) - layout.floor_y;
    for minute_of_day in sweep_minutes {
        let h = (minute_of_day / 60) as u8;
        let m = (minute_of_day % 60) as u8;
        let reading = ClockReading::new(h, m, 0).unwrap();
        let display = digits::snapshot(reading, engine_common::ClockTimeFormat::TwentyFourHour);
        let course = generate_digits(
            layout,
            width,
            r,
            u64::from(minute_of_day) * 17 + 3,
            Some(display),
            16,
        );
        assert!(
            !course.fallback,
            "{h:02}:{m:02} fell back during 24-hour sweep"
        );
        let portals = course.portals.expect("portals");
        if portals.entrance.surface == 0 {
            climb_base += 1;
        } else {
            descend_base += 1;
        }
        let wood_count = course
            .surfaces
            .iter()
            .skip(1)
            .filter(|s| !s.digit)
            .inspect(|s| {
                let s_bot = s.bottom.unwrap_or(0.0);
                let hits_dot = colon_dot_ys.iter().any(|&(ylo, yhi)| {
                    s.end > colon_dot_lo + 1e-3
                        && s.start < colon_dot_hi - 1e-3
                        && s.height > ylo + 1e-3
                        && s_bot < yhi - 1e-3
                });
                assert!(
                    !hits_dot,
                    "{h:02}:{m:02} wooden slab x=[{:.1}..{:.1}] y=[{:.1}..{:.1}] overlaps a colon dot",
                    s.start / r,
                    s.end / r,
                    s_bot / r,
                    s.height / r,
                );
            })
            .count();
        total_wood += wood_count;
        if course.waypoints.iter().any(|wp| {
            course.surfaces[wp.surface].digit && course.surfaces[wp.surface].height < top_bar_min_h
        }) {
            low_mid_digit_hits += 1;
        }
    }
    assert!(
        climb_base >= 70 && descend_base >= 70,
        "base climb/descend orientation should stay balanced (~50/50): climb={climb_base} descend={descend_base}"
    );
    assert!(
        total_wood / sweep_count <= 9,
        "pruned wooden scaffolding should stay lean (mean {:.2} slabs/reading)",
        total_wood as f32 / sweep_count as f32
    );
    assert!(
        low_mid_digit_hits >= 70,
        "routes should regularly target lower/middle lit digit bars (hits={low_mid_digit_hits}/{sweep_count})"
    );

    for (h, m) in [
        (12u32, 34u32),
        (23, 58),
        (23, 56),
        (18, 48),
        (4, 44),
        (11, 11),
    ] {
        for entrance_right in [false, true] {
            let case = DuckCase {
                seed: u64::from(h * 100 + m),
                pattern: ClockDuckCoursePattern::Digits,
                entrance_right,
                clock_second: h * 3600 + m * 60,
                width: 800,
                height: 480,
            };
            let mut ep = DuckEpisode::new(case, DuckDriver::Scripted).unwrap();
            if h == 12 && m == 34 && !entrance_right {
                // Advance past door fade-in so wooden scaffolding renders at full opacity.
                for _ in 0..40 {
                    ep.step(Default::default());
                }
                let frame = ep.render();
                let visit = ep.state.duck_visit.as_ref().unwrap();
                let course = visit.terrain.course.as_ref().unwrap();
                assert_eq!(visit.terrain.direction, 1.0);
                for surf in course.surfaces.iter().filter(|s| s.digit) {
                    let cx = (surf.start + surf.end) * 0.5 - visit.width * 0.5;
                    let cy = visit.layout.floor_y + (surf.bottom.unwrap() + surf.height) * 0.5;
                    let covered_by_wood = frame
                        .layers
                        .iter()
                        .filter(|layer| layer.z == crate::render::LABEL_LAYER)
                        .flat_map(|layer| &layer.primitives)
                        .any(|primitive| match primitive {
                            engine_common::RenderPrimitive::Polygon(poly) => {
                                let min_x = poly
                                    .points
                                    .iter()
                                    .map(|pt| pt.x)
                                    .fold(f32::INFINITY, f32::min);
                                let max_x = poly
                                    .points
                                    .iter()
                                    .map(|pt| pt.x)
                                    .fold(f32::NEG_INFINITY, f32::max);
                                let min_y = poly
                                    .points
                                    .iter()
                                    .map(|pt| pt.y)
                                    .fold(f32::INFINITY, f32::min);
                                let max_y = poly
                                    .points
                                    .iter()
                                    .map(|pt| pt.y)
                                    .fold(f32::NEG_INFINITY, f32::max);
                                cx >= min_x && cx <= max_x && cy >= min_y && cy <= max_y
                            }
                            _ => false,
                        });
                    assert!(
                        !covered_by_wood,
                        "wooden slab on LABEL_LAYER must not cover physical digit bar at ({cx:.1}, {cy:.1})"
                    );
                }
            }
            for _ in 0..VISIT_TICKS {
                let p = ep.step(Default::default());
                if p.outcome.is_some() {
                    break;
                }
            }
            assert_eq!(
                ep.progress().outcome,
                Some(ClockDuckOutcome::Exited),
                "scripted duck should exit Digits {h:02}:{m:02} entrance_right={entrance_right}: {:?}",
                ep.progress()
            );
        }
    }
}

#[test]
fn digits_courses_support_all_clock_fonts_with_exact_cell_cover_and_scripted_exits() {
    use crate::events::duck::episode::VISIT_TICKS;
    use crate::events::duck::planner::courses_2d::{generate_digits, validate_2d_bidirectional};
    use crate::{ClockAction, ClockConfig, ClockReading, ClockScenario, digits, fonts};
    use engine_common::{ClockEventKind, ClockEventProfile, ClockFont, ClockFontSettings};
    use std::time::Duration;

    let layout = Layout::new(800.0 / 480.0);
    let width = layout.bounds_max.x - layout.bounds_min.x;
    let r = 15.0 / 11.0;
    let caps = conservative_2d(width, r);
    let half = crate::digit_surfaces::CELL_HALF * layout.pitch;

    // 1. Exact cell-by-cell disjoint cover check for every font, digit 0..=9, and DASH (`--:--`).
    for font in ClockFont::ALL {
        let mut test_digits: Vec<Option<u8>> = (0..10u8).map(Some).collect();
        test_digits.push(Some(digits::DASH));
        for chunk in test_digits.chunks(4) {
            let mut slots = [None; digits::DIGIT_SLOT_COUNT];
            for (i, &d) in chunk.iter().enumerate() {
                slots[i] = d;
            }
            let display = digits::DisplaySnapshot {
                font,
                digits: slots,
                colon_lit: true,
                meridiem: None,
            };
            let course = generate_digits(layout, width, r, 42 + font as u64, Some(display), 16);
            assert!(
                !course.fallback && validate_2d_bidirectional(&course, width, r, caps),
                "{font:?} {slots:?} must generate bidirectionally without fallback"
            );
            let digit_slabs: Vec<Surface> = course
                .surfaces
                .iter()
                .copied()
                .filter(|s| s.digit)
                .collect();
            for (slot, maybe_d) in slots.into_iter().enumerate() {
                let expected = fonts::glyph(font, maybe_d);
                let mut covered = 0u64;
                for y in 0..9i8 {
                    for x in 0..6i8 {
                        let c = layout.slot_cell_center(slot, crate::GridCell { x, y });
                        let cx = c.x + width * 0.5;
                        let cy = c.y - layout.floor_y;
                        let hits = digit_slabs
                            .iter()
                            .filter(|s| {
                                cx >= s.start - 1e-3
                                    && cx <= s.end + 1e-3
                                    && cy >= s.bottom.unwrap() - 1e-3
                                    && cy <= s.height + 1e-3
                            })
                            .count();
                        assert!(
                            hits <= 1,
                            "{font:?} slot={slot} d={maybe_d:?} cell=({x},{y}) covered by {hits} overlapping digit slabs"
                        );
                        if hits == 1 {
                            covered |= 1u64 << (y * 6 + x);
                        }
                    }
                }
                assert_eq!(
                    covered, expected.0,
                    "{font:?} slot={slot} d={maybe_d:?} digit slab coverage must match fonts::glyph exactly"
                );
            }
        }
    }

    // 2. Tricky readings (including `--:--` unknown time) validate bidirectionally across all 4 fonts.
    let colon_dot_cx = layout.face_origin.x + 15.0 * layout.pitch + width * 0.5;
    let colon_dot_lo = colon_dot_cx - half;
    let colon_dot_hi = colon_dot_cx + half;
    let colon_dot_ys = [2.25_f32, 5.75_f32].map(|y| {
        let cy = layout.face_origin.y + (y + 0.5) * layout.pitch - layout.floor_y;
        (cy - half, cy + half)
    });
    for font in ClockFont::ALL {
        let mut displays: Vec<digits::DisplaySnapshot> = [
            (12, 34),
            (23, 58),
            (23, 56),
            (0, 0),
            (18, 48),
            (4, 44),
            (11, 11),
            (1, 12),
        ]
        .into_iter()
        .map(|(h, m)| {
            let mut d = digits::snapshot(
                ClockReading::new(h, m, 0).unwrap(),
                engine_common::ClockTimeFormat::TwentyFourHour,
            );
            d.font = font;
            d
        })
        .collect();
        displays.push(digits::DisplaySnapshot::unknown(font));

        for (i, display) in displays.into_iter().enumerate() {
            let course = generate_digits(layout, width, r, 100 + i as u64, Some(display), 16);
            assert!(
                !course.fallback && validate_2d_bidirectional(&course, width, r, caps),
                "{font:?} {:?} failed bidirectional validation (fallback={})",
                display.digits,
                course.fallback
            );
            assert!(
                course.surfaces.len() <= planner::MAX_SURFACES,
                "{font:?} {:?} exceeded MAX_SURFACES: {}",
                display.digits,
                course.surfaces.len()
            );
            for s in course.surfaces.iter().skip(1).filter(|s| !s.digit) {
                let s_bot = s.bottom.unwrap_or(0.0);
                let hits_dot = colon_dot_ys.iter().any(|&(ylo, yhi)| {
                    s.end > colon_dot_lo + 1e-3
                        && s.start < colon_dot_hi - 1e-3
                        && s.height > ylo + 1e-3
                        && s_bot < yhi - 1e-3
                });
                assert!(
                    !hits_dot,
                    "{font:?} {:?} wooden slab overlaps a colon dot",
                    display.digits
                );
            }
        }
    }

    // 3. Scripted duck completes real ClockScenario visits on Matrix, Sans, and Serif in both directions.
    for font in [ClockFont::Matrix, ClockFont::Sans, ClockFont::Serif] {
        for (h, m) in [(12u8, 34u8), (23, 56)] {
            for reverse in [false, true] {
                let mut state = ClockScenario::init(
                    ClockConfig {
                        fonts: ClockFontSettings {
                            selected: font,
                            ..Default::default()
                        },
                        aspect_ratio: 800.0 / 480.0,
                        event_profile: ClockEventProfile::Off,
                        duck_course_pattern: Some(ClockDuckCoursePattern::Digits),
                        ..Default::default()
                    },
                    u64::from(h) * 100 + u64::from(m) + font as u64,
                );
                ClockScenario::step(
                    &mut state,
                    &[
                        ClockAction::set_reading(ClockReading::new(h, m, 0).unwrap()),
                        ClockAction::preview_event(ClockEventKind::Duck),
                    ],
                    Duration::ZERO,
                );
                if reverse
                    && let Some(visit) = state.duck_visit.as_mut()
                    && let Some(course) = visit.terrain.course.as_mut()
                {
                    course.reverse_route();
                }
                let mut outcome = None;
                for _ in 0..VISIT_TICKS {
                    ClockScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
                    if let Some(visit) = state.duck_visit.as_ref()
                        && let Some(o) = visit.outcome
                    {
                        outcome = Some(o);
                        break;
                    }
                }
                assert_eq!(
                    outcome,
                    Some(ClockDuckOutcome::Exited),
                    "scripted duck should exit {font:?} {h:02}:{m:02} reverse={reverse}"
                );
            }
        }
    }
}

#[test]
fn digits_live_minute_rollover_and_font_rotation_sync_colliders_and_scripted_duck_exits() {
    use crate::events::duck::episode::VISIT_TICKS;
    use crate::{ClockAction, ClockConfig, ClockReading, ClockScenario, fonts};
    use engine_common::{
        ClockEventKind, ClockEventProfile, ClockFont, ClockFontSettings, ClockSettings,
    };
    use std::time::Duration;

    let dt = Duration::from_nanos(16_666_667);
    let verify_physics_matches_display = |state: &crate::ClockState, label: &str| {
        let visit = state.duck_visit.as_ref().expect("active duck visit");
        let course = visit.terrain.course.as_ref().expect("digits course");
        let world = state.arena.held(Owner::Visit).expect("visit world");
        let layout = visit.layout;
        let width = visit.width;
        let display = state.display();
        assert!(
            course.surfaces.len() <= planner::MAX_SURFACES,
            "{label}: surfaces {} > MAX_SURFACES",
            course.surfaces.len()
        );
        // Every course surface must have its exact assigned Rapier body present,
        // and no stale body from a removed surface may remain.
        let mut active_slots = [false; planner::MAX_SURFACES];
        for i in 0..course.surfaces.len() {
            let entity = visit.terrain.course_surface_entity(i);
            let slot = crate::arena::ids::canonical::course_surface_index(entity).unwrap();
            assert!(!active_slots[slot], "{label}: duplicate slot {slot}");
            active_slots[slot] = true;
            assert!(
                world
                    .motion(BodyId::new(entity, BodyRole::PRIMARY))
                    .is_some(),
                "{label}: missing Rapier body at assigned slot {slot} for surface {i}"
            );
        }
        for slot in 0..planner::MAX_SURFACES {
            let body = BodyId::new(
                crate::arena::ids::canonical::course_surface(slot),
                BodyRole::PRIMARY,
            );
            assert_eq!(
                world.motion(body).is_some(),
                active_slots[slot],
                "{label}: unexpected Rapier body presence at slot {slot}"
            );
        }
        // Physical digit slabs must exactly reconstruct `fonts::glyph` for every slot.
        let digit_slabs: Vec<Surface> = course
            .surfaces
            .iter()
            .copied()
            .filter(|s| s.digit)
            .collect();
        for (slot, maybe_d) in display.digits.into_iter().enumerate() {
            let expected = fonts::glyph(display.font, maybe_d);
            let mut covered = 0u64;
            for y in 0..9i8 {
                for x in 0..6i8 {
                    let c = layout.slot_cell_center(slot, crate::GridCell { x, y });
                    let cx = c.x + width * 0.5;
                    let cy = c.y - layout.floor_y;
                    if digit_slabs.iter().any(|s| {
                        cx >= s.start - 1e-3
                            && cx <= s.end + 1e-3
                            && cy >= s.bottom.unwrap() - 1e-3
                            && cy <= s.height + 1e-3
                    }) {
                        covered |= 1u64 << (y * 6 + x);
                    }
                }
            }
            assert_eq!(
                covered, expected.0,
                "{label}: slot {slot} physical colliders must match {:?} {:?}",
                display.font, maybe_d
            );
        }
    };

    // 1. Ordinary second ticks are zero-work no-ops; live minute rollovers (both
    //    unchanged-host 18:47 -> 18:48 and bar-vanishing 12:59 -> 13:00, 23:58 -> 00:00,
    //    18:48 -> 11:11, plus unknown `--:--`) sync Rapier colliders and let the scripted
    //    duck finish cleanly.
    let transitions: &[(&str, (u8, u8), Option<(u8, u8)>)] = &[
        ("18:47->18:48", (18, 47), Some((18, 48))),
        ("12:59->13:00", (12, 59), Some((13, 0))),
        ("23:58->00:00", (23, 58), Some((0, 0))),
        ("18:48->11:11", (18, 48), Some((11, 11))),
        ("12:34->--:--", (12, 34), None),
    ];
    for &(label, (h0, m0), next) in transitions {
        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio: 800.0 / 480.0,
                event_profile: ClockEventProfile::Off,
                duck_course_pattern: Some(ClockDuckCoursePattern::Digits),
                ..Default::default()
            },
            u64::from(h0) * 60 + u64::from(m0) + 7,
        );
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_reading(ClockReading::new(h0, m0, 58).unwrap()),
                ClockAction::preview_event(ClockEventKind::Duck),
            ],
            Duration::ZERO,
        );
        for _ in 0..80 {
            ClockScenario::step(&mut state, &[], dt);
        }
        let rev_before = state.duck_visit.as_ref().unwrap().terrain.course_revision;
        // Same minute (second 58 -> 59): must NOT rebuild colliders.
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(
                ClockReading::new(h0, m0, 59).unwrap(),
            )],
            dt,
        );
        assert_eq!(
            state.duck_visit.as_ref().unwrap().terrain.course_revision,
            rev_before,
            "{label}: same-minute second tick must not rebuild course"
        );
        // Trigger live minute rollover (or unknown `--:--`).
        let action = match next {
            Some((h1, m1)) => ClockAction::set_reading(ClockReading::new(h1, m1, 0).unwrap()),
            None => ClockAction::set_time_unknown(),
        };
        ClockScenario::step(&mut state, &[action], dt);
        assert_eq!(
            state.duck_visit.as_ref().unwrap().terrain.course_revision,
            rev_before + 1,
            "{label}: minute/unknown transition must increment course_revision"
        );
        verify_physics_matches_display(&state, label);

        let mut outcome = None;
        let mut last_state = None;
        for _ in 0..VISIT_TICKS {
            ClockScenario::step(&mut state, &[], dt);
            if let Some(visit) = state.duck_visit.as_ref() {
                if let Some(w) = state.arena.held(Owner::Visit)
                    && let Some(p) = visit.position(w)
                {
                    last_state = Some((
                        visit.tick,
                        (
                            p.x / visit.radius,
                            (p.y - visit.layout.floor_y) / visit.radius,
                        ),
                        visit.supported_surface(w),
                        visit.controller.behavior,
                        visit.controller.navigator.reason,
                    ));
                }
                if let Some(o) = visit.outcome {
                    outcome = Some(o);
                    break;
                }
            }
        }
        assert_eq!(
            outcome,
            Some(ClockDuckOutcome::Exited),
            "{label}: scripted duck should finish cleanly after live minute transition (last={last_state:?}, wp={:?})",
            state.duck_visit.as_ref().map(|v| v.active_waypoint()),
        );
    }

    // 2. Live font switches mid-visit (`Classic -> Serif -> Matrix`) sync colliders
    //    immediately and let the scripted duck complete the visit.
    {
        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio: 800.0 / 480.0,
                event_profile: ClockEventProfile::Off,
                duck_course_pattern: Some(ClockDuckCoursePattern::Digits),
                ..Default::default()
            },
            42,
        );
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_reading(ClockReading::new(23, 56, 0).unwrap()),
                ClockAction::preview_event(ClockEventKind::Duck),
            ],
            Duration::ZERO,
        );
        for _ in 0..90 {
            ClockScenario::step(&mut state, &[], dt);
        }
        for (font, label) in [
            (ClockFont::Serif, "to-serif"),
            (ClockFont::Matrix, "to-matrix"),
        ] {
            let rev = state.duck_visit.as_ref().unwrap().terrain.course_revision;
            let settings = ClockSettings {
                event_profile: ClockEventProfile::Off,
                fonts: ClockFontSettings {
                    selected: font,
                    rotate: false,
                    ..Default::default()
                },
                ..Default::default()
            };
            ClockScenario::step(&mut state, &[ClockAction::configure(settings)], dt);
            assert_eq!(state.active_font(), font);
            assert_eq!(
                state.duck_visit.as_ref().unwrap().terrain.course_revision,
                rev + 1,
                "{label}: live font change must synchronize physical colliders"
            );
            verify_physics_matches_display(&state, label);
            for _ in 0..60 {
                ClockScenario::step(&mut state, &[], dt);
            }
        }
        let mut outcome = None;
        for _ in 0..VISIT_TICKS {
            ClockScenario::step(&mut state, &[], dt);
            if let Some(visit) = state.duck_visit.as_ref()
                && let Some(o) = visit.outcome
            {
                outcome = Some(o);
                break;
            }
        }
        assert_eq!(
            outcome,
            Some(ClockDuckOutcome::Exited),
            "scripted duck should exit cleanly across Classic -> Serif -> Matrix mid-visit font switches"
        );
    }

    // 3. Penetration rescue: when `18:47 -> 18:48` materializes slot 3's Middle bar
    //    directly on top of the duck, the duck is cleanly nudged outside the new bar.
    {
        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio: 800.0 / 480.0,
                event_profile: ClockEventProfile::Off,
                duck_course_pattern: Some(ClockDuckCoursePattern::Digits),
                ..Default::default()
            },
            1847,
        );
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_reading(ClockReading::new(18, 47, 59).unwrap()),
                ClockAction::preview_event(ClockEventKind::Duck),
            ],
            Duration::ZERO,
        );
        for _ in 0..60 {
            ClockScenario::step(&mut state, &[], dt);
        }
        let layout = state.duck_visit.as_ref().unwrap().layout;
        let mid_bar_center = layout.slot_cell_center(3, crate::GridCell { x: 2, y: 4 });
        {
            let world = state.arena.held_mut(Owner::Visit).unwrap();
            assert!(world.set_pose(DUCK_BODY, mid_bar_center, 0.0, true));
        }
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(
                ClockReading::new(18, 48, 0).unwrap(),
            )],
            Duration::ZERO,
        );
        verify_physics_matches_display(&state, "unembed-18:48");
        let visit = state.duck_visit.as_ref().unwrap();
        let world = state.arena.held(Owner::Visit).unwrap();
        let pos = visit.position(world).unwrap();
        let ly = pos.y - layout.floor_y;
        let r = visit.radius;
        for s in visit
            .terrain
            .course
            .as_ref()
            .unwrap()
            .surfaces
            .iter()
            .filter(|s| s.digit)
        {
            let cx = pos.x.clamp(s.start, s.end);
            let cy = ly.clamp(s.bottom.unwrap(), s.height);
            let dist = ((pos.x - cx).powi(2) + (ly - cy).powi(2)).sqrt();
            assert!(
                dist >= r * 0.95,
                "duck must be un-embedded from newly lit digit bar (dist={dist:.3}, r={r:.3})"
            );
        }
    }
}

#[test]
fn digits_sync_review_regressions_preserve_pose_clearance_inputs_routes_and_shared_events() {
    use crate::events::duck::episode::VISIT_TICKS;
    use crate::{ClockAction, ClockConfig, ClockReading, ClockScenario};
    use engine_common::{ClockEventKind, ClockEventProfile, ClockFont, ClockFontSettings};
    use std::time::Duration;

    let dt = Duration::from_nanos(16_666_667);

    // B1: Clear airborne duck above a thin vertical digit bar (`11:11 -> 11:12`,
    //     Classic, seed 42, world `(-38, 17)`) must NOT be teleported.
    {
        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio: 800.0 / 480.0,
                event_profile: ClockEventProfile::Off,
                duck_course_pattern: Some(ClockDuckCoursePattern::Digits),
                ..Default::default()
            },
            42,
        );
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_reading(ClockReading::new(11, 11, 59).unwrap()),
                ClockAction::preview_event(ClockEventKind::Duck),
            ],
            Duration::ZERO,
        );
        for _ in 0..60 {
            ClockScenario::step(&mut state, &[], dt);
        }
        for target in [
            Vec2::new(-38.0, 17.0),
            Vec2::new(-41.4, 7.0),
            Vec2::new(-38.0, 0.0),
            Vec2::new(-38.0, -1.045_015),
        ] {
            {
                let world = state.arena.held_mut(Owner::Visit).unwrap();
                assert!(world.set_pose(DUCK_BODY, target, 0.0, true));
                world.set_velocity(DUCK_BODY, Vec2::ZERO, 0.0, true);
            }
            ClockScenario::step(
                &mut state,
                &[ClockAction::set_reading(
                    ClockReading::new(11, 12, 0).unwrap(),
                )],
                Duration::ZERO,
            );
            let after = state
                .arena
                .held(Owner::Visit)
                .unwrap()
                .motion(DUCK_BODY)
                .unwrap()
                .position;
            assert!(
                (after - target).length() < 1e-3,
                "B1: clear airborne duck must not be teleported on 11:11->11:12 (before={target:?}, after={after:?})"
            );
            ClockScenario::step(
                &mut state,
                &[ClockAction::set_reading(
                    ClockReading::new(11, 11, 59).unwrap(),
                )],
                Duration::ZERO,
            );
        }
    }
    // B1 (surviving ledge hang): rolling `11:12 -> 11:22` while hanging on a
    //     surviving digit bar must preserve the hang without teleporting or
    //     dropping to Disrupted on the next tick.
    {
        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio: 800.0 / 480.0,
                event_profile: ClockEventProfile::Off,
                duck_course_pattern: Some(ClockDuckCoursePattern::Digits),
                ..Default::default()
            },
            42,
        );
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_reading(ClockReading::new(11, 12, 59).unwrap()),
                ClockAction::toggle_player_duck(1),
            ],
            Duration::ZERO,
        );
        for _ in 0..60 {
            ClockScenario::step(&mut state, &[], dt);
        }
        let (session_id, player) = state.player_duck_session().expect("player duck active");
        // Find slot 3's (`2`) surviving Top bar (`11:12 -> 11:22` keeps slot 3 = `2`).
        let hang_target = {
            let v = state.duck_visit.as_ref().unwrap();
            let c = v.terrain.course.as_ref().unwrap();
            let s = c
                .surfaces
                .iter()
                .filter(|s| s.digit && s.start > v.width * 0.65 && s.inside(v.radius).is_some())
                .max_by(|a, b| a.height.total_cmp(&b.height))
                .expect("slot 3 top bar");
            v.physics_position(Vec2::new(
                s.start - v.radius * 1.12,
                v.layout.floor_y + s.height - v.radius * 0.85,
            ))
        };
        {
            let world = state.arena.held_mut(Owner::Visit).unwrap();
            assert!(world.set_pose(DUCK_BODY, hang_target, 0.0, true));
            world.set_velocity(DUCK_BODY, Vec2::ZERO, 0.0, true);
        }
        let hold_jump = ClockAction::player_duck_input(crate::ClockDuckInput {
            session_id,
            player,
            move_milli: 0,
            jump: true,
            run: false,
            dive: false,
        });
        for _ in 0..8 {
            ClockScenario::step(&mut state, std::slice::from_ref(&hold_jump), dt);
            if state.duck_visit.as_ref().unwrap().ledge_facing().is_some() {
                break;
            }
        }
        assert!(
            state.duck_visit.as_ref().unwrap().ledge_facing().is_some(),
            "B1 setup: duck should catch surviving slot-3 ledge before rollover"
        );
        let pos_before = state
            .arena
            .held(Owner::Visit)
            .unwrap()
            .motion(DUCK_BODY)
            .unwrap()
            .position;
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(
                ClockReading::new(11, 22, 0).unwrap(),
            )],
            Duration::ZERO,
        );
        let pos_after = state
            .arena
            .held(Owner::Visit)
            .unwrap()
            .motion(DUCK_BODY)
            .unwrap()
            .position;
        assert!(
            (pos_after - pos_before).length() < 1e-3,
            "B1: surviving ledge hang must not be relocated on 11:12->11:22"
        );
        ClockScenario::step(&mut state, std::slice::from_ref(&hold_jump), dt);
        assert!(
            state.duck_visit.as_ref().unwrap().ledge_facing().is_some(),
            "B1: surviving ledge hang must stay attached on the tick after rollover (state={:?})",
            state.duck_visit.as_ref().unwrap().ledge_state()
        );
    }
    // B1/B6 (recycled body slot on Matrix `11:19 -> 11:20`): hanging from a
    //     vanished middle bar whose slot is immediately recycled must drop the
    //     stale hang BEFORE sealed-digit escape so the duck lifts onto `0`'s roof.
    {
        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio: 800.0 / 480.0,
                event_profile: ClockEventProfile::Off,
                duck_course_pattern: Some(ClockDuckCoursePattern::Digits),
                fonts: ClockFontSettings {
                    selected: ClockFont::Matrix,
                    rotate: false,
                    ..Default::default()
                },
                ..Default::default()
            },
            42,
        );
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_reading(ClockReading::new(11, 19, 59).unwrap()),
                ClockAction::toggle_player_duck(1),
            ],
            Duration::ZERO,
        );
        for _ in 0..60 {
            ClockScenario::step(&mut state, &[], dt);
        }
        let (session_id, player) = state.player_duck_session().expect("player duck active");
        let (hang_target, expected_body, roof_height) = {
            let v = state.duck_visit.as_ref().unwrap();
            let c = v.terrain.course.as_ref().unwrap();
            let mid_cell = v.layout.slot_cell_center(3, crate::GridCell { x: 3, y: 4 });
            let mid_x = mid_cell.x + v.width * 0.5;
            let mid_y = mid_cell.y - v.layout.floor_y;
            let (mid_idx, mid) = c
                .surfaces
                .iter()
                .enumerate()
                .filter(|(_, s)| {
                    s.digit && s.start > v.width * 0.65 && s.inside(v.radius).is_some()
                })
                .min_by(|(_, a), (_, b)| {
                    let da = (mid_x - mid_x.clamp(a.start, a.end)).powi(2)
                        + (mid_y - mid_y.clamp(a.bottom.unwrap_or(0.0), a.height)).powi(2);
                    let db = (mid_x - mid_x.clamp(b.start, b.end)).powi(2)
                        + (mid_y - mid_y.clamp(b.bottom.unwrap_or(0.0), b.height)).powi(2);
                    da.total_cmp(&db)
                })
                .expect("Matrix 9 middle bar");
            let top = c
                .surfaces
                .iter()
                .filter(|s| s.digit && s.start > v.width * 0.65)
                .map(|s| s.height)
                .fold(0.0_f32, f32::max);
            (
                v.physics_position(Vec2::new(
                    mid.start - v.radius * 1.12,
                    v.layout.floor_y + mid.height - v.radius * 0.85,
                )),
                v.terrain.course_surface_entity(mid_idx).value(),
                top,
            )
        };
        {
            let world = state.arena.held_mut(Owner::Visit).unwrap();
            assert!(world.set_pose(DUCK_BODY, hang_target, 0.0, true));
            world.set_velocity(DUCK_BODY, Vec2::ZERO, 0.0, true);
        }
        let hold_jump = ClockAction::player_duck_input(crate::ClockDuckInput {
            session_id,
            player,
            move_milli: 0,
            jump: true,
            run: false,
            dive: false,
        });
        for _ in 0..8 {
            ClockScenario::step(&mut state, std::slice::from_ref(&hold_jump), dt);
            if state.duck_visit.as_ref().unwrap().ledge_facing().is_some() {
                break;
            }
        }
        assert_eq!(
            state
                .duck_visit
                .as_ref()
                .unwrap()
                .ledge_state()
                .support_body,
            Some(expected_body),
            "recycled-slot setup: duck must attach specifically to Matrix 9 middle bar"
        );
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(
                ClockReading::new(11, 20, 0).unwrap(),
            )],
            Duration::ZERO,
        );
        let visit = state.duck_visit.as_ref().unwrap();
        assert!(
            visit.ledge_facing().is_none(),
            "recycled body slot must release vanished Matrix 9 middle-bar hang immediately"
        );
        let world = state.arena.held(Owner::Visit).unwrap();
        let pos = visit.position(world).unwrap();
        let local_y = pos.y - visit.layout.floor_y;
        assert!(
            local_y >= roof_height + visit.radius * 0.95,
            "duck trapped by Matrix 9->0 rollover must be rescued onto 0's roof (local_y={local_y:.2}, roof={roof_height:.2})"
        );
        for s in visit
            .terrain
            .course
            .as_ref()
            .unwrap()
            .surfaces
            .iter()
            .skip(1)
        {
            let bot = s.bottom.unwrap_or(-100.0);
            let cx = pos.x.clamp(s.start, s.end);
            let cy = local_y.clamp(bot, s.height);
            let dist = ((pos.x - cx).powi(2) + (local_y - cy).powi(2)).sqrt();
            assert!(
                dist >= visit.radius * 0.95,
                "rescued roof pose must stay clear of all slabs (dist={dist:.3})"
            );
        }
    }

    // B2: Newly added wooden scaffolding (`12:59 -> 13:00`, Classic, seed 0,
    //     world `(-3.686, 16.645)`) must also trigger clear-pose un-embedding.
    {
        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio: 800.0 / 480.0,
                event_profile: ClockEventProfile::Off,
                duck_course_pattern: Some(ClockDuckCoursePattern::Digits),
                ..Default::default()
            },
            0,
        );
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_reading(ClockReading::new(12, 59, 59).unwrap()),
                ClockAction::preview_event(ClockEventKind::Duck),
            ],
            Duration::ZERO,
        );
        for _ in 0..60 {
            ClockScenario::step(&mut state, &[], dt);
        }
        {
            let world = state.arena.held_mut(Owner::Visit).unwrap();
            assert!(world.set_pose(DUCK_BODY, Vec2::new(-3.686, 16.645), 0.0, true));
            world.set_velocity(DUCK_BODY, Vec2::ZERO, 0.0, true);
        }
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(
                ClockReading::new(13, 0, 0).unwrap(),
            )],
            Duration::ZERO,
        );
        let visit = state.duck_visit.as_ref().unwrap();
        let world = state.arena.held(Owner::Visit).unwrap();
        let pos = visit.position(world).unwrap();
        let ly = pos.y - visit.layout.floor_y;
        let r = visit.radius;
        for s in visit
            .terrain
            .course
            .as_ref()
            .unwrap()
            .surfaces
            .iter()
            .skip(1)
        {
            let bot = s.bottom.unwrap_or(-100.0);
            let cx = pos.x.clamp(s.start, s.end);
            let cy = ly.clamp(bot, s.height);
            let dist = ((pos.x - cx).powi(2) + (ly - cy).powi(2)).sqrt();
            assert!(
                dist >= r * 0.95,
                "B2: duck must be clear of ALL slabs including new wood (dist={dist:.3}, r={r:.3}, digit={})",
                s.digit
            );
        }
    }

    // B3: Rollover during Opening (`--:-- -> 18:48`, Classic, seed 2) must keep
    //     the entrance floor-connected so the scripted duck exits cleanly.
    {
        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio: 800.0 / 480.0,
                event_profile: ClockEventProfile::Off,
                duck_course_pattern: Some(ClockDuckCoursePattern::Digits),
                ..Default::default()
            },
            2,
        );
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_time_unknown(),
                ClockAction::preview_event(ClockEventKind::Duck),
            ],
            Duration::ZERO,
        );
        // Step inside Opening (before duck spawns), then roll to 18:48.
        for _ in 0..5 {
            ClockScenario::step(&mut state, &[], dt);
        }
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(
                ClockReading::new(18, 48, 0).unwrap(),
            )],
            dt,
        );
        let mut outcome = None;
        for _ in 0..VISIT_TICKS {
            ClockScenario::step(&mut state, &[], dt);
            if let Some(v) = state.duck_visit.as_ref()
                && let Some(o) = v.outcome
            {
                outcome = Some(o);
                break;
            }
        }
        assert_eq!(
            outcome,
            Some(ClockDuckOutcome::Exited),
            "B3: scripted duck must not spawn trapped after Opening --:--->18:48 rollover"
        );
    }

    // B4: Shared events (Snow, Aquarium, Coins, Rain) keep physical & rendered
    //     courses synchronized, including across Coins Reforming and Snow leave/rejoin.
    for event_kind in [
        ClockEventKind::Snow,
        ClockEventKind::Aquarium,
        ClockEventKind::Coins,
    ] {
        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio: 800.0 / 480.0,
                event_profile: ClockEventProfile::Off,
                duck_course_pattern: Some(ClockDuckCoursePattern::Digits),
                ..Default::default()
            },
            42,
        );
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_reading(ClockReading::new(18, 47, 59).unwrap()),
                ClockAction::toggle_player_duck(1),
            ],
            Duration::ZERO,
        );
        for _ in 0..60 {
            ClockScenario::step(&mut state, &[], dt);
        }
        ClockScenario::step(&mut state, &[ClockAction::preview_event(event_kind)], dt);
        for _ in 0..10 {
            ClockScenario::step(&mut state, &[], dt);
        }
        let rev0 = state.duck_visit.as_ref().unwrap().terrain.course_revision;
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(
                ClockReading::new(18, 48, 0).unwrap(),
            )],
            dt,
        );
        if event_kind == ClockEventKind::Coins {
            // Coins holds old segments while Minting/Cascading/Gathering, then
            // applies the new reading on Reforming (before Coins finishes).
            for _ in 0..(crate::events::explosion::COINS_TICKS + 10) {
                if state.event_phase() == Some(crate::EventPhase::Reforming)
                    || state.active_event.is_none()
                {
                    break;
                }
                ClockScenario::step(&mut state, &[], dt);
            }
        }
        let rev1 = state.duck_visit.as_ref().unwrap().terrain.course_revision;
        assert_eq!(
            rev1,
            rev0 + 1,
            "B4: {event_kind:?} must synchronize physical Digits course on 18:47->18:48"
        );
    }
    // B4 (Rain): Rain's cached CourseGeometry stays identical to duck's terrain course.
    {
        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio: 800.0 / 480.0,
                event_profile: ClockEventProfile::Off,
                duck_course_pattern: Some(ClockDuckCoursePattern::Digits),
                ..Default::default()
            },
            0,
        );
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_reading(ClockReading::new(12, 59, 59).unwrap()),
                ClockAction::preview_event(ClockEventKind::Duck),
            ],
            Duration::ZERO,
        );
        for _ in 0..60 {
            ClockScenario::step(&mut state, &[], dt);
        }
        ClockScenario::step(
            &mut state,
            &[ClockAction::preview_event(ClockEventKind::Rain)],
            dt,
        );
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(
                ClockReading::new(13, 0, 0).unwrap(),
            )],
            dt,
        );
        let duck_len = state
            .duck_visit
            .as_ref()
            .unwrap()
            .terrain
            .course
            .as_ref()
            .unwrap()
            .surfaces
            .len();
        let rain_len = match &state.active_event {
            Some(crate::events::ActiveEvent::Rain(rain)) => {
                rain.course().expect("rain course").course.surfaces.len()
            }
            _ => panic!("expected active Rain"),
        };
        assert_eq!(
            duck_len, rain_len,
            "B4: Rain rendered CourseGeometry must match updated duck physics course"
        );
    }
    // B4 (Rain dismiss + rollover + rejoin): dismissing during Rain, rolling
    //     18:47 -> 18:48 while absent, then rejoining must install 18:48 glyphs.
    {
        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio: 800.0 / 480.0,
                event_profile: ClockEventProfile::Off,
                duck_course_pattern: Some(ClockDuckCoursePattern::Digits),
                ..Default::default()
            },
            42,
        );
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_reading(ClockReading::new(18, 47, 50).unwrap()),
                ClockAction::toggle_player_duck(1),
            ],
            Duration::ZERO,
        );
        for _ in 0..60 {
            ClockScenario::step(&mut state, &[], dt);
        }
        ClockScenario::step(
            &mut state,
            &[ClockAction::preview_event(ClockEventKind::Rain)],
            dt,
        );
        ClockScenario::step(&mut state, &[ClockAction::toggle_player_duck(1)], dt);
        for _ in 0..90 {
            ClockScenario::step(&mut state, &[], dt);
        }
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(
                ClockReading::new(18, 48, 0).unwrap(),
            )],
            dt,
        );
        ClockScenario::step(&mut state, &[ClockAction::toggle_player_duck(1)], dt);
        for _ in 0..60 {
            ClockScenario::step(&mut state, &[], dt);
        }
        let visit = state.duck_visit.as_ref().expect("rejoined duck in Rain");
        let course = visit.terrain.course.as_ref().unwrap();
        let display = state.display();
        assert_eq!(display.digits, [Some(1), Some(8), Some(4), Some(8)]);
        let expected_slot3 = crate::fonts::glyph(display.font, Some(8));
        let mut covered = 0u64;
        for y in 0..9i8 {
            for x in 0..6i8 {
                let c = visit.layout.slot_cell_center(3, crate::GridCell { x, y });
                let cx = c.x + visit.width * 0.5;
                let cy = c.y - visit.layout.floor_y;
                if course.surfaces.iter().any(|s| {
                    s.digit
                        && cx >= s.start - 1e-3
                        && cx <= s.end + 1e-3
                        && cy >= s.bottom.unwrap() - 1e-3
                        && cy <= s.height + 1e-3
                }) {
                    covered |= 1u64 << (y * 6 + x);
                }
            }
        }
        assert_eq!(
            covered, expected_slot3.0,
            "B4: Rain rejoin after 18:47->18:48 rollover must adopt 18:48 physical glyphs"
        );
    }
    // Rain rollover DURING the 30 dismissal ticks: once the resetting visit
    // finishes, Rain's retained CourseGeometry must immediately advance to 18:48.
    {
        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio: 800.0 / 480.0,
                event_profile: ClockEventProfile::Off,
                duck_course_pattern: Some(ClockDuckCoursePattern::Digits),
                ..Default::default()
            },
            42,
        );
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_reading(ClockReading::new(18, 47, 50).unwrap()),
                ClockAction::toggle_player_duck(1),
            ],
            Duration::ZERO,
        );
        for _ in 0..60 {
            ClockScenario::step(&mut state, &[], dt);
        }
        ClockScenario::step(
            &mut state,
            &[ClockAction::preview_event(ClockEventKind::Rain)],
            dt,
        );
        // Start dismissing player, then roll 18:47 -> 18:48 INSIDE the 30-tick dismissal window.
        ClockScenario::step(&mut state, &[ClockAction::toggle_player_duck(1)], dt);
        for _ in 0..5 {
            ClockScenario::step(&mut state, &[], dt);
        }
        assert!(state.duck_visit.is_some());
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(
                ClockReading::new(18, 48, 0).unwrap(),
            )],
            dt,
        );
        for _ in 0..60 {
            ClockScenario::step(&mut state, &[], dt);
            if state.duck_visit.is_none() {
                break;
            }
        }
        assert!(state.duck_visit.is_none());
        let rain_face = match &state.active_event {
            Some(crate::events::ActiveEvent::Rain(rain)) => rain.course().unwrap().digits_face,
            _ => panic!("expected active Rain"),
        };
        assert_eq!(
            rain_face,
            Some((ClockFont::Classic, [Some(1), Some(8), Some(4), Some(8)])),
            "Rain retained CourseGeometry must sync to 18:48 once dismissal finishes"
        );
    }
    // Rain Draining phase (ticks >= 1200): BOTH an active player AND a
    // dismissed player must keep physical digit colliders synchronized on
    // `18:47 -> 18:48` during Draining.
    for dismiss_before_drain in [false, true] {
        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio: 800.0 / 480.0,
                event_profile: ClockEventProfile::Off,
                duck_course_pattern: Some(ClockDuckCoursePattern::Digits),
                ..Default::default()
            },
            42,
        );
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_reading(ClockReading::new(18, 47, 50).unwrap()),
                ClockAction::toggle_player_duck(1),
            ],
            Duration::ZERO,
        );
        for _ in 0..60 {
            ClockScenario::step(&mut state, &[], dt);
        }
        ClockScenario::step(
            &mut state,
            &[ClockAction::preview_event(ClockEventKind::Rain)],
            dt,
        );
        // Advance Rain right up to the Draining boundary (tick 1200).
        for _ in 0..1202 {
            ClockScenario::step(&mut state, &[], dt);
        }
        assert_eq!(
            state.event_phase(),
            Some(crate::EventPhase::Draining),
            "Rain should be in Draining phase by tick 1202"
        );
        if dismiss_before_drain {
            ClockScenario::step(&mut state, &[ClockAction::toggle_player_duck(1)], dt);
            for _ in 0..5 {
                ClockScenario::step(&mut state, &[], dt);
            }
            ClockScenario::step(
                &mut state,
                &[ClockAction::set_reading(
                    ClockReading::new(18, 48, 0).unwrap(),
                )],
                dt,
            );
            for _ in 0..60 {
                ClockScenario::step(&mut state, &[], dt);
                if state.duck_visit.is_none() {
                    break;
                }
            }
            let rain_face = match &state.active_event {
                Some(crate::events::ActiveEvent::Rain(rain)) => rain.course().unwrap().digits_face,
                _ => panic!("expected active Rain in Draining"),
            };
            assert_eq!(
                rain_face,
                Some((ClockFont::Classic, [Some(1), Some(8), Some(4), Some(8)])),
                "Rain Draining dismissal must sync retained CourseGeometry to 18:48"
            );
        } else {
            ClockScenario::step(
                &mut state,
                &[ClockAction::set_reading(
                    ClockReading::new(18, 48, 0).unwrap(),
                )],
                dt,
            );
            let visit = state
                .duck_visit
                .as_ref()
                .expect("active duck during Rain Draining");
            let course = visit.terrain.course.as_ref().unwrap();
            let expected_slot3 = crate::fonts::glyph(ClockFont::Classic, Some(8));
            let mut covered = 0u64;
            for y in 0..9i8 {
                for x in 0..6i8 {
                    let c = visit.layout.slot_cell_center(3, crate::GridCell { x, y });
                    let cx = c.x + visit.width * 0.5;
                    let cy = c.y - visit.layout.floor_y;
                    if course.surfaces.iter().any(|s| {
                        s.digit
                            && cx >= s.start - 1e-3
                            && cx <= s.end + 1e-3
                            && cy >= s.bottom.unwrap() - 1e-3
                            && cy <= s.height + 1e-3
                    }) {
                        covered |= 1u64 << (y * 6 + x);
                    }
                }
            }
            assert_eq!(
                covered, expected_slot3.0,
                "active player during Rain Draining must get 18:48 physical digit colliders"
            );
        }
    }
    // B4 (Snow dismiss + rejoin): dismissing and rejoining during Snow must
    //     keep digits_face on the shared terrain and sync subsequent rollovers.
    {
        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio: 800.0 / 480.0,
                event_profile: ClockEventProfile::Off,
                duck_course_pattern: Some(ClockDuckCoursePattern::Digits),
                ..Default::default()
            },
            42,
        );
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_reading(ClockReading::new(18, 47, 50).unwrap()),
                ClockAction::toggle_player_duck(1),
            ],
            Duration::ZERO,
        );
        for _ in 0..60 {
            ClockScenario::step(&mut state, &[], dt);
        }
        ClockScenario::step(
            &mut state,
            &[ClockAction::preview_event(ClockEventKind::Snow)],
            dt,
        );
        for _ in 0..10 {
            ClockScenario::step(&mut state, &[], dt);
        }
        // Dismiss player duck while Snow holds the arena (terrain moves to arena.vacant).
        ClockScenario::step(&mut state, &[ClockAction::toggle_player_duck(1)], dt);
        for _ in 0..120 {
            ClockScenario::step(&mut state, &[], dt);
            if state.duck_visit.is_none() {
                break;
            }
        }
        assert!(
            state.duck_visit.is_none() && state.arena.vacant.is_some(),
            "B4: dismissed duck should leave terrain in arena.vacant during Snow"
        );
        // Rollover while vacant: vacant terrain must sync immediately.
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(
                ClockReading::new(18, 48, 0).unwrap(),
            )],
            dt,
        );
        assert_eq!(
            state.arena.vacant.as_ref().unwrap().course_revision,
            1,
            "B4: vacant terrain during Snow must sync 18:47->18:48"
        );
        // Rejoin during Snow and roll again: rejoined duck keeps digits_face.
        ClockScenario::step(&mut state, &[ClockAction::toggle_player_duck(1)], dt);
        assert!(state.duck_visit.is_some());
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(
                ClockReading::new(18, 49, 0).unwrap(),
            )],
            dt,
        );
        assert_eq!(
            state.duck_visit.as_ref().unwrap().terrain.course_revision,
            2,
            "B4: rejoined duck during Snow must keep syncing Digits rollovers"
        );
    }

    // B5: Serif 16:03 (seeds 0, 1, 3) and Matrix 13:54 (seed 102) must pass BOTH
    //     `conservative_2d` graph validation AND live scripted duck completion.
    let layout = Layout::new(800.0 / 480.0);
    let width = layout.bounds_max.x - layout.bounds_min.x;
    let radius = 15.0 / 11.0;
    let nom_caps = planner::courses_2d::conservative_2d(width, radius);
    let b5_cases: &[(ClockFont, u8, u8, u64)] = &[
        (ClockFont::Serif, 16, 3, 0),
        (ClockFont::Serif, 16, 3, 1),
        (ClockFont::Serif, 16, 3, 3),
        (ClockFont::Matrix, 13, 54, 102),
    ];
    for &(font, h, m, seed) in b5_cases {
        let reading = ClockReading::new(h, m, 0).unwrap();
        let display = crate::digits::DisplaySnapshot {
            font,
            digits: [Some(h / 10), Some(h % 10), Some(m / 10), Some(m % 10)],
            colon_lit: true,
            meridiem: None,
        };
        let course =
            planner::courses_2d::generate_digits(layout, width, radius, seed, Some(display), 16);
        assert!(
            planner::courses_2d::validate_2d_bidirectional(&course, width, radius, nom_caps),
            "B5: {font:?} {h:02}:{m:02} seed={seed} must validate under nominal conservative_2d"
        );
        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio: 800.0 / 480.0,
                event_profile: ClockEventProfile::Off,
                duck_course_pattern: Some(ClockDuckCoursePattern::Digits),
                fonts: ClockFontSettings {
                    selected: font,
                    rotate: false,
                    ..Default::default()
                },
                ..Default::default()
            },
            seed,
        );
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_reading(reading),
                ClockAction::preview_event(ClockEventKind::Duck),
            ],
            Duration::ZERO,
        );
        let mut outcome = None;
        for _ in 0..VISIT_TICKS {
            ClockScenario::step(&mut state, &[], dt);
            if let Some(v) = state.duck_visit.as_ref()
                && let Some(o) = v.outcome
            {
                outcome = Some(o);
                break;
            }
        }
        assert_eq!(
            outcome,
            Some(ClockDuckOutcome::Exited),
            "B5: live scripted duck must exit {font:?} {h:02}:{m:02} seed={seed}"
        );
    }

    // B6: Same-tick minute rollover + player jump input on unchanged floor must
    //     preserve floor support contact and execute the jump.
    {
        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio: 800.0 / 480.0,
                event_profile: ClockEventProfile::Off,
                duck_course_pattern: Some(ClockDuckCoursePattern::Digits),
                ..Default::default()
            },
            42,
        );
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_reading(ClockReading::new(11, 11, 59).unwrap()),
                ClockAction::preview_event(ClockEventKind::Duck),
            ],
            Duration::ZERO,
        );
        for _ in 0..60 {
            ClockScenario::step(&mut state, &[], dt);
        }
        // Take player control and settle grounded on the floor at x = -40.
        ClockScenario::step(&mut state, &[ClockAction::toggle_player_duck(1)], dt);
        let (session_id, player) = state.player_duck_session().expect("player duck active");
        {
            let visit = state.duck_visit.as_ref().unwrap();
            let floor_y = visit.layout.floor_y + visit.radius;
            let world = state.arena.held_mut(Owner::Visit).unwrap();
            assert!(world.set_pose(DUCK_BODY, Vec2::new(-40.0, floor_y), 0.0, true));
            world.set_velocity(DUCK_BODY, Vec2::ZERO, 0.0, true);
        }
        for _ in 0..6 {
            ClockScenario::step(&mut state, &[], dt);
        }
        let jumps_before = state.duck_visit.as_ref().unwrap().jumps;
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_reading(ClockReading::new(11, 12, 0).unwrap()),
                ClockAction::player_duck_input(crate::ClockDuckInput {
                    session_id,
                    player,
                    move_milli: 0,
                    jump: true,
                    run: false,
                    dive: false,
                }),
            ],
            dt,
        );
        let jumps_after = state.duck_visit.as_ref().unwrap().jumps;
        assert_eq!(
            jumps_after,
            jumps_before + 1,
            "B6: same-tick minute rollover must not drop valid jump input on unchanged floor"
        );
    }
    // B6 (shrinking surface list): grounded on an unchanged elevated plank
    //     whose compact surface index shrinks on `18:09 -> 18:10` must still
    //     preserve its physical body slot and execute a same-tick jump.
    {
        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio: 800.0 / 480.0,
                event_profile: ClockEventProfile::Off,
                duck_course_pattern: Some(ClockDuckCoursePattern::Digits),
                ..Default::default()
            },
            42,
        );
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_reading(ClockReading::new(18, 9, 59).unwrap()),
                ClockAction::toggle_player_duck(1),
            ],
            Duration::ZERO,
        );
        for _ in 0..60 {
            ClockScenario::step(&mut state, &[], dt);
        }
        let (session_id, player) = state.player_duck_session().expect("player duck active");
        let perch = {
            let visit = state.duck_visit.as_ref().unwrap();
            let course = visit.terrain.course.as_ref().unwrap();
            // Pick the highest-indexed wooden plank (the exact case that shifts
            // downward when 18:09 -> 18:10 shrinks the surface list).
            let plank = course
                .surfaces
                .iter()
                .rev()
                .find(|s| !s.digit && s.bottom.is_some() && s.inside(visit.radius).is_some())
                .expect("elevated wooden plank on 18:09");
            visit.physics_position(Vec2::new(
                0.5 * (plank.start + plank.end),
                visit.layout.floor_y + plank.height + visit.radius,
            ))
        };
        {
            let world = state.arena.held_mut(Owner::Visit).unwrap();
            assert!(world.set_pose(DUCK_BODY, perch, 0.0, true));
            world.set_velocity(DUCK_BODY, Vec2::ZERO, 0.0, true);
        }
        for _ in 0..8 {
            ClockScenario::step(&mut state, &[], dt);
        }
        let jumps_before = state.duck_visit.as_ref().unwrap().jumps;
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_reading(ClockReading::new(18, 10, 0).unwrap()),
                ClockAction::player_duck_input(crate::ClockDuckInput {
                    session_id,
                    player,
                    move_milli: 0,
                    jump: true,
                    run: false,
                    dive: false,
                }),
            ],
            dt,
        );
        assert_eq!(
            state.duck_visit.as_ref().unwrap().jumps,
            jumps_before + 1,
            "B6: shrinking surface list must keep unchanged plank's physical body slot and jump contact"
        );
    }

    // N1: Classic seed 4, `11:09 -> 11:10` keeps final waypoint separated from exit.
    {
        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio: 800.0 / 480.0,
                event_profile: ClockEventProfile::Off,
                duck_course_pattern: Some(ClockDuckCoursePattern::Digits),
                ..Default::default()
            },
            4,
        );
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_reading(ClockReading::new(11, 9, 59).unwrap()),
                ClockAction::preview_event(ClockEventKind::Duck),
            ],
            Duration::ZERO,
        );
        for _ in 0..60 {
            ClockScenario::step(&mut state, &[], dt);
        }
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(
                ClockReading::new(11, 10, 0).unwrap(),
            )],
            dt,
        );
        let visit = state.duck_visit.as_ref().unwrap();
        let course = visit.terrain.course.as_ref().unwrap();
        let exit = course.portals.unwrap().exit;
        let exit_y = course.surfaces[exit.surface].height;
        for wp in course.waypoints.iter().skip(visit.active_waypoint()) {
            let wp_y = course.surfaces[wp.surface].height;
            let sep = ((wp.x - exit.x).powi(2) + (wp_y - exit_y).powi(2)).sqrt();
            assert!(
                sep >= visit.radius * 3.4,
                "N1: rehomed waypoint too close to exit (sep={sep:.3}m, min={:.3}m)",
                visit.radius * 3.4
            );
        }
    }

    // N2: Portrait 480x800 (`aspect = 0.60`), seed 42, `12:34 -> 12:35` must
    //     never produce overlapping ground columns (`bottom.is_none()`).
    {
        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio: 480.0 / 800.0,
                event_profile: ClockEventProfile::Off,
                duck_course_pattern: Some(ClockDuckCoursePattern::Digits),
                ..Default::default()
            },
            42,
        );
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_reading(ClockReading::new(12, 34, 59).unwrap()),
                ClockAction::preview_event(ClockEventKind::Duck),
            ],
            Duration::ZERO,
        );
        for _ in 0..60 {
            ClockScenario::step(&mut state, &[], dt);
        }
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(
                ClockReading::new(12, 35, 0).unwrap(),
            )],
            dt,
        );
        let course = state
            .duck_visit
            .as_ref()
            .unwrap()
            .terrain
            .course
            .as_ref()
            .unwrap();
        let ground_cols: Vec<Surface> = course
            .surfaces
            .iter()
            .copied()
            .filter(|s| s.bottom.is_none())
            .collect();
        for i in 0..ground_cols.len() {
            for j in (i + 1)..ground_cols.len() {
                let a = ground_cols[i];
                let b = ground_cols[j];
                let overlap = a.end.min(b.end) - a.start.max(b.start);
                assert!(
                    overlap <= 1e-3,
                    "N2: portrait rollover created overlapping ground columns: {a:?} vs {b:?}"
                );
            }
        }
    }
    // N2 (authored physical-digit fallback): Serif 800x480 seed 42 `16:48 -> 16:49`
    //     and `16:17 -> 16:18` must synchronize the new digit glyphs rather than
    //     cloning the previous minute's geometry.
    for ((h0, m0), (h1, m1)) in [((16, 48), (16, 49)), ((16, 17), (16, 18))] {
        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio: 800.0 / 480.0,
                event_profile: ClockEventProfile::Off,
                duck_course_pattern: Some(ClockDuckCoursePattern::Digits),
                fonts: ClockFontSettings {
                    selected: ClockFont::Serif,
                    rotate: false,
                    ..Default::default()
                },
                ..Default::default()
            },
            42,
        );
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_reading(ClockReading::new(h0, m0, 59).unwrap()),
                ClockAction::preview_event(ClockEventKind::Duck),
            ],
            Duration::ZERO,
        );
        for _ in 0..60 {
            ClockScenario::step(&mut state, &[], dt);
        }
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(
                ClockReading::new(h1, m1, 0).unwrap(),
            )],
            dt,
        );
        let visit = state.duck_visit.as_ref().unwrap();
        let course = visit.terrain.course.as_ref().unwrap();
        let expected_slot3 = crate::fonts::glyph(ClockFont::Serif, Some(m1 % 10));
        let mut covered = 0u64;
        for y in 0..9i8 {
            for x in 0..6i8 {
                let c = visit.layout.slot_cell_center(3, crate::GridCell { x, y });
                let cx = c.x + visit.width * 0.5;
                let cy = c.y - visit.layout.floor_y;
                if course.surfaces.iter().any(|s| {
                    s.digit
                        && cx >= s.start - 1e-3
                        && cx <= s.end + 1e-3
                        && cy >= s.bottom.unwrap() - 1e-3
                        && cy <= s.height + 1e-3
                }) {
                    covered |= 1u64 << (y * 6 + x);
                }
            }
        }
        assert_eq!(
            covered, expected_slot3.0,
            "N2: Serif {h0:02}:{m0:02}->{h1:02}:{m1:02} must sync new physical digit glyphs"
        );
    }
}
