//! Intentional coexistence and behavioral interactions between the Clock
//! spider, visiting/player/neural ducks, and scripted/flock/player crows.

use super::visit::{preview, run, visited};
use super::*;
use crate::arena::ids::canonical;
use engine_common::{ClockCrowPhase, ClockDuckCoursePattern, ClockSpiderMode, ClockSpiderPhase};
use engine_rapier::navigation::NavigationGoal;
use engine_rapier::world::polar::policy::{CreatureContext, ObjectKind};

fn spider_body_id() -> BodyId {
    BodyId::new(PhysicsId::new(canonical::SPIDER.start), BodyRole::new(40))
}

fn duck_body_id() -> BodyId {
    BodyId::new(PhysicsId::new(canonical::DUCK.start), BodyRole::PRIMARY)
}

#[test]
fn spider_and_duck_share_the_arena_in_both_orders_and_exit_cleanly() {
    for (duck_first, pattern) in [
        (true, ClockDuckCoursePattern::Steps),
        (false, ClockDuckCoursePattern::Steps),
        (true, ClockDuckCoursePattern::Platforms),
        (false, ClockDuckCoursePattern::Platforms),
    ] {
        let context = format!("duck_first={duck_first}, pattern={pattern:?}");
        let mut config = config(ASPECT, ClockFont::Classic, FixtureStart::None);
        config.events.spider = true;
        config.events.duck = true;
        config.duck_course_pattern = Some(pattern);
        let mut state = ClockScenario::init(config, 11);
        sync(&mut state, &[ClockAction::set_reading(reading(12, 39, 58))]);

        if duck_first {
            preview(&mut state, ClockEventKind::Duck);
            for _ in 0..90 {
                tick(&mut state, &[]);
            }
            assert!(state.duck_state().is_some(), "{context}");
            preview(&mut state, ClockEventKind::Spider);
        } else {
            preview(&mut state, ClockEventKind::Spider);
            for _ in 0..90 {
                tick(&mut state, &[]);
            }
            assert!(state.spider_state().is_some(), "{context}");
            preview(&mut state, ClockEventKind::Duck);
        }

        assert!(
            state.spider_state().is_some() && state.duck_state().is_some(),
            "{context}: both visitors must be active together"
        );
        // Advance one moving tick so a newly previewed duck claims Owner::Visit.
        tick(&mut state, &[]);
        assert!(
            state.arena.holds(Owner::Spider) && state.arena.holds(Owner::Visit),
            "{context}: both owners hold the shared arena"
        );

        let mut both_ticks = 0u64;
        let mut duck_entered_room = false;
        let layout = Layout::new(ASPECT);
        let inner_left = layout.bounds_min.x + layout.frame_width + 2.0;
        let inner_right = layout.bounds_max.x - layout.frame_width - 2.0;
        let visit = run(&mut state, |s| {
            if s.duck_state().is_some() {
                both_ticks += 1;
                if let Some(pos) = s
                    .arena
                    .world()
                    .and_then(|w| w.motion(duck_body_id()))
                    .map(|m| m.position)
                    && pos.x > inner_left
                    && pos.x < inner_right
                {
                    duck_entered_room = true;
                }
            }
        });
        assert!(
            both_ticks > 120,
            "{context}: expected sustained overlap, got {both_ticks} ticks"
        );
        assert!(
            duck_entered_room,
            "{context}: duck must enter past SPIDER_FRAME side rails cleanly"
        );
        assert_eq!(
            state.spider_accounting().departed,
            1,
            "{context}: spider must depart cleanly ({visit:?})"
        );
        assert_eq!(state.spider_accounting().failed_exits, 0, "{context}");

        // Let the duck finish cleanly after the spider has left.
        let mut extra = 0;
        while state.duck_state().is_some() && extra < 5000 {
            tick(&mut state, &[]);
            extra += 1;
        }
        assert!(
            state.duck_state().is_none(),
            "{context}: duck should complete and exit cleanly"
        );
        assert_eq!(state.body_count(), 0, "{context}: clean arena teardown");
    }
}

#[test]
fn spider_and_crow_flock_share_the_arena_without_blocking_perches() {
    for crow_first in [true, false] {
        let context = format!("crow_first={crow_first}");
        let mut state = visited(ASPECT, ClockFont::Classic, 19);
        state.config.events.crow = true;

        if crow_first {
            assert!(state.preview_crows(3), "{context}");
            for _ in 0..90 {
                tick(&mut state, &[]);
            }
            preview(&mut state, ClockEventKind::Spider);
        } else {
            preview(&mut state, ClockEventKind::Spider);
            for _ in 0..90 {
                tick(&mut state, &[]);
            }
            assert!(state.preview_crows(3), "{context}");
        }

        assert!(
            state.spider_state().is_some() && !state.crow_states().is_empty(),
            "{context}: both spider and crow flock active"
        );
        let mut overlap_ticks = 0u64;
        let mut crow_landed_beside_spider = false;
        let mut checked_perch_groups = false;
        let visit = run(&mut state, |s| {
            let crows = s.crow_states();
            if !crows.is_empty() {
                overlap_ticks += 1;
                if crows.iter().any(|c| c.phase == ClockCrowPhase::Perched) {
                    crow_landed_beside_spider = true;
                }
                if !checked_perch_groups && let Some(world) = s.arena.world() {
                    let perch_pos = world
                        .entity_ids()
                        .filter(|id| canonical::CROW_PERCHES.contains(&id.value()))
                        .find_map(|id| world.motion(BodyId::new(id, BodyRole::PRIMARY)))
                        .map(|m| m.position);
                    if let Some(pos) = perch_pos {
                        // A spider-filtered query centered on a CROW_PERCHES cell
                        // must hit only the spider's own digit proxy, never CROW_PERCHES.
                        let hits_perch = world
                            .colliders_within(
                                pos,
                                0.5,
                                engine_rapier::world::NearbyOptions {
                                    collision_groups: crate::arena::SPIDER_COLLISION,
                                    exclude_entity: None,
                                    max_visited: 32,
                                    max_found: 8,
                                },
                                |c| canonical::CROW_PERCHES.contains(&c.entity.value()),
                            )
                            .colliders;
                        assert!(
                            hits_perch.is_empty(),
                            "{context}: SPIDER_COLLISION must not collide with CROW_PERCHES"
                        );
                        checked_perch_groups = true;
                    }
                }
            }
        });
        assert!(
            overlap_ticks > 120,
            "{context}: expected sustained spider+crow overlap, got {overlap_ticks}"
        );
        assert!(
            crow_landed_beside_spider,
            "{context}: scripted crows must fly past SPIDER_SURFACES and perch cleanly"
        );
        assert!(
            checked_perch_groups,
            "{context}: expected active CROW_PERCHES while spider and crow overlapped"
        );
        assert_eq!(
            state.spider_accounting().departed,
            1,
            "{context}: spider departed cleanly ({visit:?})"
        );
        assert_eq!(state.spider_accounting().failed_exits, 0, "{context}");
    }
}

#[test]
fn spider_recovers_from_duck_course_and_evades_approaching_duck() {
    let mut state = visited(ASPECT, ClockFont::Classic, 23);
    state.config.events.duck = true;

    // Stage a flat-course duck so the arena's floor is owned by Owner::Visit
    // (`COURSE`, with `ARENA_FLOOR` absent) and clear across the center.
    assert!(state.trigger_staged_event(ClockEventKind::Duck, None, true, None));
    for _ in 0..80 {
        tick(&mut state, &[]);
    }
    assert!(state.arena.holds(Owner::Visit));
    assert!(state.duck_state().is_some());

    // Bring in a normal spider visit and let it climb onto a digit, then drop
    // it onto the duck's course so it enters Recovering naturally.
    preview(&mut state, ClockEventKind::Spider);
    let mut climbed = false;
    for _ in 0..1200 {
        tick(&mut state, &[]);
        if state
            .spider_state()
            .is_some_and(|s| s.phase == ClockSpiderPhase::Crawling)
        {
            climbed = true;
            break;
        }
    }
    assert!(climbed, "spider should reach Crawling on a digit");

    let layout = Layout::new(ASPECT);
    let r = SpiderFixture::radius(layout);
    let drop_x = layout.face_origin.x + layout.pitch * 3.0;
    if let Some(world) = state.arena.held_mut(Owner::Spider) {
        let drop_pos = Vec2::new(drop_x, layout.floor_y + r * 2.5);
        assert!(world.set_pose(spider_body_id(), drop_pos, 0.0, true));
        assert!(world.set_velocity(spider_body_id(), Vec2::new(0.0, -4.0), 0.0, true));
    }
    // Park the duck near the drop spot so floor evasion/zip-up engages.
    if let Some(world) = state.arena.held_mut(Owner::Visit) {
        let duck_pos = Vec2::new(drop_x - r * 3.2, layout.floor_y + 1.4);
        assert!(world.set_pose(duck_body_id(), duck_pos, 0.0, true));
        assert!(world.set_velocity(duck_body_id(), Vec2::ZERO, 0.0, true));
    }

    let mut held_floor = false;
    let mut climbed_to_digit = false;
    for _ in 0..600 {
        tick(&mut state, &[]);
        let Some(fixture) = state.spider_fixture_state() else {
            break;
        };
        if fixture.support == Some(Hold::Floor) {
            held_floor = true;
        }
        if held_floor && matches!(fixture.support, Some(Hold::Surface { .. })) {
            climbed_to_digit = true;
            break;
        }
    }
    assert!(
        held_floor,
        "spider must grip Duck's course surface as Hold::Floor when ARENA_FLOOR is absent"
    );
    assert!(
        climbed_to_digit,
        "spider must shoot silk off the duck's course and climb back onto a digit"
    );
}

#[test]
fn dangling_spider_recoils_up_silk_when_duck_or_crow_comes_close() {
    let mut state = visited(ASPECT, ClockFont::Classic, 7);
    preview(&mut state, ClockEventKind::Spider);

    // Advance until the spider is actively hanging/swinging on its silk line.
    let mut hanging_pos = None;
    for _ in 0..1800 {
        tick(&mut state, &[]);
        let Some(s) = state.spider_state() else {
            break;
        };
        if s.phase == ClockSpiderPhase::Swinging && s.mode == ClockSpiderMode::Hanging {
            hanging_pos = Some(Vec2::new(
                s.position_milli[0] as f32 / 1000.0,
                s.position_milli[1] as f32 / 1000.0,
            ));
            break;
        }
    }
    let pos = hanging_pos.expect("seed 7 spider should enter a hanging swing");
    let phase_tick_before = state.spider_state().unwrap().phase_tick;

    // Summon a player duck and position it near the dangling spider (within 3.5r).
    sync(&mut state, &[ClockAction::toggle_player_duck(1)]);
    for _ in 0..80 {
        tick(&mut state, &[]);
        if state
            .arena
            .world()
            .and_then(|w| w.motion(duck_body_id()))
            .is_some()
        {
            break;
        }
    }
    let still_swinging = state
        .spider_state()
        .is_some_and(|s| s.phase == ClockSpiderPhase::Swinging);
    assert!(
        still_swinging,
        "spider should still be mid-swing before duck approaches (phase_tick_before={phase_tick_before})"
    );
    let r = SpiderFixture::radius(Layout::new(ASPECT));
    if let Some(world) = state.arena.held_mut(Owner::Visit) {
        let near = pos + Vec2::new(r * 2.4, -r * 0.6);
        assert!(world.set_pose(duck_body_id(), near, 0.0, true));
        assert!(world.set_velocity(duck_body_id(), Vec2::ZERO, 0.0, true));
    }

    tick(&mut state, &[]);
    let after = state.spider_state().expect("spider still visiting");
    assert_eq!(
        after.phase,
        ClockSpiderPhase::Climbing,
        "dangling spider must immediately recoil upward onto its silk when approached"
    );
}

#[test]
fn perched_crow_eyes_nearby_spider_and_startles_when_it_creeps_close() {
    let mut state = visited(ASPECT, ClockFont::Classic, 17);
    state.config.events.crow = true;
    assert!(state.preview_crows(1));

    // Wait for the crow to land on a digit perch.
    let mut perched_feet = None;
    for _ in 0..600 {
        tick(&mut state, &[]);
        if let Some(c) = state.crow_state()
            && c.phase == ClockCrowPhase::Perched
        {
            perched_feet = Some(Vec2::new(
                c.position_milli[0] as f32 / 1000.0,
                c.position_milli[1] as f32 / 1000.0,
            ));
            break;
        }
    }
    let feet = perched_feet.expect("crow should perch on a digit");
    let layout = Layout::new(ASPECT);
    let pitch = layout.pitch;

    // Admit a spider at medium watching distance (within 4.0*pitch, outside 1.5*pitch)
    // on the side opposite the crow's current facing, and verify the crow turns to eye it.
    let initially_right = state.crow_state().unwrap().facing_right;
    let watch_side = if initially_right { -1.0 } else { 1.0 };
    let watch_pos = Vec2::new(
        (feet.x + watch_side * pitch * 2.6).clamp(
            layout.bounds_min.x + layout.frame_width + 3.0,
            layout.bounds_max.x - layout.frame_width - 3.0,
        ),
        (feet.y + pitch * 0.8).min(layout.canopy_y - 3.0),
    );
    assert_eq!(state.admit_spider(watch_pos), Ok(()));
    assert!(state.set_spider_intent(SpiderIntent::default()));
    tick(&mut state, &[]);
    let watching = state.crow_state().expect("crow still perched");
    assert_eq!(watching.phase, ClockCrowPhase::Perched);
    assert_eq!(
        watching.facing_right,
        watch_pos.x > feet.x,
        "perched crow should turn to eye a nearby spider"
    );
    let escapes_before = watching.escapes;

    // Move the spider right into the crow's personal space (< 1.5*pitch) and verify
    // the perched crow startles off its perch to another spot.
    let close_pos = feet + Vec2::new(pitch * 0.8, pitch * 0.6);
    if let Some(world) = state.arena.held_mut(Owner::Spider) {
        assert!(world.set_pose(spider_body_id(), close_pos, 0.0, true));
        assert!(world.set_velocity(spider_body_id(), Vec2::ZERO, 0.0, true));
    }
    tick(&mut state, &[]);
    let startled = state.crow_state().expect("crow still active after startle");
    assert!(
        startled.escapes > escapes_before,
        "crow must startle and increment escapes when spider creeps right beside it"
    );
    assert_ne!(
        startled.phase,
        ClockCrowPhase::Perched,
        "startled crow should lift off to flee to another perch"
    );
}

#[test]
fn duck_and_spider_bodies_collide_physically_while_duck_polar_ignores_spider_proxies() {
    let mut state = visited(ASPECT, ClockFont::Classic, 31);
    state.config.events.duck = true;

    // Stage a flat-stage duck and take human control so it stays stationary on the level floor.
    assert!(state.trigger_staged_event(ClockEventKind::Duck, None, true, None));
    for _ in 0..80 {
        tick(&mut state, &[]);
    }
    sync(&mut state, &[ClockAction::toggle_player_duck(1)]);
    assert!(state.player_duck_state().is_some());
    let layout = Layout::new(ASPECT);
    let r = SpiderFixture::radius(layout);

    // Move the duck left and admit the spider on the clear level floor ahead of it.
    let duck_y = layout.floor_y + 1.5;
    if let Some(world) = state.arena.held_mut(Owner::Visit) {
        let duck_pos = Vec2::new(-r * 6.0, duck_y);
        assert!(world.set_pose(duck_body_id(), duck_pos, 0.0, true));
        assert!(world.set_velocity(duck_body_id(), Vec2::ZERO, 0.0, true));
    }
    tick(&mut state, &[]);
    let spider_pos = Vec2::new(0.0, layout.floor_y + r * 1.15);
    assert_eq!(state.admit_spider(spider_pos), Ok(()));

    // Verify neural Duck polar observation filters out SPIDER_SURFACES/SPIDER_FRAME
    // while still detecting the live Spider dynamic body.
    if let Some(world) = state.arena.held_mut(Owner::Visit) {
        let duck_pos = Vec2::new(-r * 3.0, duck_y);
        assert!(world.set_pose(duck_body_id(), duck_pos, 0.0, true));
        assert!(world.set_velocity(duck_body_id(), Vec2::ZERO, 0.0, true));
    }
    let sensor = state.duck_polar_sensor().expect("duck sensor");
    let ctx = CreatureContext {
        goal: NavigationGoal::target(0, Vec2::new(20.0, duck_y), Vec2::ZERO),
        remaining_seconds: 30.0,
        previous_move: 0.0,
        previous_jump: false,
        previous_run: false,
        previous_dive: false,
    };
    let obs = state
        .duck_polar_observation(&sensor, ctx)
        .expect("duck polar observation");
    assert!(
        obs.object_sources
            .iter()
            .flatten()
            .all(
                |id| !canonical::SPIDER_SURFACES.contains(&id.entity.value())
                    && !canonical::SPIDER_FRAME.contains(&id.entity.value())
            ),
        "duck polar sensor must not surface SPIDER_SURFACES or SPIDER_FRAME as obstacles"
    );
    assert!(
        obs.object_sources
            .iter()
            .flatten()
            .any(|id| canonical::SPIDER.contains(&id.entity.value())),
        "duck polar sensor must still see the spider's dynamic body ({:?})",
        obs.object_sources
    );
    let spider_slot = obs
        .object_sources
        .iter()
        .position(|s| s.is_some_and(|id| canonical::SPIDER.contains(&id.entity.value())))
        .unwrap();
    assert!(
        obs.objects[spider_slot][ObjectKind::OtherSolid as usize] > 0.5,
        "spider body should classify as OtherSolid"
    );

    // Launch the duck horizontally into the spider body and confirm a real physical impact.
    if let Some(world) = state.arena.held_mut(Owner::Visit) {
        let duck_pos = Vec2::new(-r * 2.3, layout.floor_y + 1.4);
        assert!(world.set_pose(duck_body_id(), duck_pos, 0.0, true));
        assert!(world.set_velocity(duck_body_id(), Vec2::new(14.0, 0.0), 0.0, true));
        assert!(world.set_velocity(spider_body_id(), Vec2::ZERO, 0.0, true));
    }
    let mut spider_knocked = false;
    for _ in 0..20 {
        tick(&mut state, &[]);
        if let Some(vel) = state
            .arena
            .world()
            .and_then(|w| w.motion(spider_body_id()))
            .map(|m| m.linear_velocity)
            && vel.x > 1.0
        {
            spider_knocked = true;
            break;
        }
    }
    assert!(
        spider_knocked,
        "duck body must physically collide with and impart momentum to the spider body"
    );
}

#[test]
fn player_joust_crow_keeps_uninterrupted_digits_and_grounded_jump_on_spider_departure() {
    // CROW_DIGITS stays intact across Spider admission and natural Spider
    // departure (filtered with !SPIDER_BODY), so neither a standing Duck nor a
    // grounded Joust Crow loses digit support.
    let mut state = visited(ASPECT, ClockFont::Classic, 13);
    state.config.events.duck = true;
    state.config.duck_course_pattern = Some(ClockDuckCoursePattern::Dense2d);
    sync(&mut state, &[ClockAction::toggle_player_crow(2)]);
    assert!(state.has_player_crow());
    tick(&mut state, &[]);
    let crow_digits = PhysicsId::new(canonical::CROW_DIGITS.start);
    assert!(
        state
            .arena
            .world()
            .is_some_and(|w| w.contains_entity(crow_digits)),
        "Joust crow builds CROW_DIGITS when solo"
    );

    // Put a Duck standing directly on top of a Joust digit cell and verify
    // admitting Spider does NOT drop the Duck through the digit.
    sync(&mut state, &[ClockAction::toggle_player_duck(1)]);
    for _ in 0..80 {
        tick(&mut state, &[]);
    }
    let layout = Layout::new(ASPECT);
    let top_perch = crate::crow::digit_perches(layout, &state.segments, None, None, 1)[0];
    let duck_r = state.duck_body_radius().expect("duck radius");
    if let Some(world) = state.arena.held_mut(Owner::Visit) {
        let on_digit = top_perch + Vec2::new(0.0, duck_r + 0.05);
        assert!(world.set_pose(duck_body_id(), on_digit, 0.0, true));
        assert!(world.set_velocity(duck_body_id(), Vec2::ZERO, 0.0, true));
    }
    for _ in 0..20 {
        tick(&mut state, &[]);
    }
    let duck_y_before = state
        .arena
        .world()
        .and_then(|w| w.motion(duck_body_id()))
        .expect("duck motion")
        .position
        .y;

    preview(&mut state, ClockEventKind::Spider);
    assert!(state.spider_state().is_some());
    assert!(state.has_player_crow());
    for _ in 0..45 {
        tick(&mut state, &[]);
    }
    assert!(
        state
            .arena
            .world()
            .is_some_and(|w| w.contains_entity(crow_digits)),
        "CROW_DIGITS must stay active alongside Spider so neither Joust crow nor duck loses support"
    );
    let duck_y_after = state
        .arena
        .world()
        .and_then(|w| w.motion(duck_body_id()))
        .expect("duck motion")
        .position
        .y;
    assert!(
        (duck_y_after - duck_y_before).abs() < 0.25,
        "duck standing on Joust digit fell when spider arrived ({duck_y_before:.3} -> {duck_y_after:.3})"
    );
    // Dismiss duck so we can test the Joust crow cleanly at natural Spider departure.
    sync(&mut state, &[ClockAction::toggle_player_duck(1)]);
    for _ in 0..40 {
        tick(&mut state, &[]);
    }

    // Seat the player crow on a solid digit perch and advance until the tick
    // right before natural Spider departure, then press Flap on the departure tick.
    let (session_id, seat) = state.player_crow_session().expect("player crow session");
    let perch = crate::crow::digit_perches(layout, &state.segments, None, None, 0)[0];
    let crow_body = BodyId::new(PhysicsId::new(canonical::CROW.start), BodyRole::PRIMARY);
    if let Some(crow) = state.player_crow.as_mut() {
        crow.position = perch + Vec2::new(0.0, 0.02);
        if let Some(world) = state.arena.held_mut(Owner::Crow) {
            assert!(world.set_pose(crow_body, perch + Vec2::new(0.0, 0.02), 0.0, true));
            assert!(world.set_velocity(crow_body, Vec2::ZERO, 0.0, true));
        }
    }
    let mut departed = false;
    for _ in 0..6000 {
        // Keep the crow seated gently on its digit until spider is about to exit.
        if let Some(s) = state.spider_state()
            && s.phase == ClockSpiderPhase::Leaving
            && s.position_milli[1] as f32 / 1000.0 > layout.bounds_max.y
        {
            let before_state = state.player_crow_state().expect("crow state");
            let energy_before = before_state.energy_milli;
            // Press flap on every final exit tick until natural departure occurs.
            tick(
                &mut state,
                &[ClockAction::player_crow_input(crate::ClockCrowInput {
                    session_id,
                    player: seat,
                    move_x_milli: 0,
                    flap_y_milli: 0,
                    flap: true,
                    peck: false,
                })],
            );
            if state.spider_state().is_none() {
                departed = true;
                // A grounded leg jump drains JUMP_ENERGY_COST (0.08 = 80 milli)
                // and leaves `energy_milli` around 920 (higher than neutral flap's
                // 0.0825 AND without triggering an airborne wingbeat stroke).
                // More directly: if the crow was grounded before the press, CROW_DIGITS
                // stayed intact throughout the departure tick.
                assert!(
                    state
                        .arena
                        .world()
                        .is_some_and(|w| w.contains_entity(crow_digits)),
                    "CROW_DIGITS must remain uninterrupted on natural spider departure"
                );
                let after_state = state.player_crow_state().expect("crow state");
                if before_state.grounded {
                    assert!(
                        energy_before.saturating_sub(after_state.energy_milli) <= 82,
                        "grounded crow jump on spider departure tick should stay a leg jump, not a wingbeat flap (before={energy_before}, after={})",
                        after_state.energy_milli
                    );
                }
                break;
            }
            // Re-seat crow if spider hadn't exited on this tick yet.
            if let Some(crow) = state.player_crow.as_mut() {
                crow.position = perch + Vec2::new(0.0, 0.02);
                if let Some(world) = state.arena.held_mut(Owner::Crow) {
                    assert!(world.set_pose(crow_body, perch + Vec2::new(0.0, 0.02), 0.0, true));
                    assert!(world.set_velocity(crow_body, Vec2::ZERO, 0.0, true));
                }
            }
            for _ in 0..20 {
                tick(&mut state, &[]);
                if state.spider_state().is_none() {
                    departed = true;
                    break;
                }
            }
            if departed {
                break;
            }
        } else {
            tick(&mut state, &[]);
        }
    }
    assert!(departed, "spider should depart naturally");
}

#[test]
fn spider_duck_and_crow_co_stage_simultaneously_and_stay_within_arena_capacity() {
    let orders = [
        [
            ClockEventKind::Spider,
            ClockEventKind::Duck,
            ClockEventKind::Crow,
        ],
        [
            ClockEventKind::Duck,
            ClockEventKind::Crow,
            ClockEventKind::Spider,
        ],
        [
            ClockEventKind::Crow,
            ClockEventKind::Spider,
            ClockEventKind::Duck,
        ],
    ];
    for order in orders {
        let mut state = visited(ASPECT, ClockFont::Classic, 29);
        state.config.events.duck = true;
        state.config.events.crow = true;
        for kind in order {
            assert!(
                state.trigger_staged_event(kind, Some(2), false, None),
                "co-staging {kind:?} in order {order:?} must succeed"
            );
        }
        assert!(state.spider_state().is_some(), "{order:?}");
        assert!(state.duck_state().is_some(), "{order:?}");
        assert_eq!(state.crow_states().len(), 2, "{order:?}");

        // Incompatible events (e.g., Meltdown, Rain) still wait while Spider is visiting,
        // while Tanks, DigitSlide, and ColorCycle are compatible.
        assert!(!state.event_blocked_by_spider(ClockEventKind::Tanks));
        assert!(state.event_blocked_by_spider(ClockEventKind::Meltdown));
        assert!(state.event_blocked_by_spider(ClockEventKind::Rain));

        // DigitSlide / ColorCycle still stay compatible beside all three visitors.
        assert!(!state.event_blocked_by_spider(ClockEventKind::ColorCycle));
        preview(&mut state, ClockEventKind::ColorCycle);
        assert_eq!(state.event_kind(), Some(ClockEventKind::ColorCycle));

        let mut all_three_ticks = 0u64;
        for _ in 0..360 {
            tick(&mut state, &[]);
            if state.spider_state().is_some()
                && state.duck_state().is_some()
                && !state.crow_states().is_empty()
            {
                all_three_ticks += 1;
            }
        }
        assert!(
            all_three_ticks >= 300,
            "all three visitors should coexist smoothly for {order:?}, got {all_three_ticks}"
        );
    }
}

#[test]
fn crawling_spider_reverses_away_from_nearby_crow_on_digit() {
    let mut state = visited(ASPECT, ClockFont::Classic, 7);
    preview(&mut state, ClockEventKind::Spider);

    // Wait until the spider is steadily crawling along a digit cell.
    let mut crawling = false;
    for _ in 0..1200 {
        tick(&mut state, &[]);
        if state
            .spider_state()
            .is_some_and(|s| s.phase == ClockSpiderPhase::Crawling && s.phase_tick >= 5)
        {
            crawling = true;
            break;
        }
    }
    assert!(crawling, "spider should reach Crawling on a digit");

    let fixture = state.spider_fixture_state().expect("spider fixture");
    let pos = fixture.spider.position;
    let up = fixture.spider.up;
    let r = fixture.spider.radius;
    // Measure current crawl direction along the surface tangent.
    let dir_before = fixture.spider.intent.crawl;
    assert!(
        dir_before.abs() > 0.5,
        "expected active crawling intent, got {dir_before}"
    );
    let tangent = Vec2::new(up.y, -up.x) * dir_before.signum();

    // Bring in a player crow positioned slightly ahead of the spider along its
    // crawl direction (within 3.2r) so the spider reverses to skitter away.
    sync(&mut state, &[ClockAction::toggle_player_crow(1)]);
    assert!(state.has_player_crow());
    let crow_radius = Layout::new(ASPECT).pitch * crate::crow::body::RADIUS_PITCH;
    let ahead_center = pos + tangent * (2.4 * r);
    if let Some(crow) = state.player_crow.as_mut() {
        crow.position = ahead_center - Vec2::new(0.0, crow_radius);
        if let Some(world) = state.arena.held_mut(Owner::Crow) {
            let crow_body = BodyId::new(PhysicsId::new(canonical::CROW.start), BodyRole::PRIMARY);
            assert!(world.set_pose(crow_body, ahead_center, 0.0, true));
            assert!(world.set_velocity(crow_body, Vec2::ZERO, 0.0, true));
        }
    }

    tick(&mut state, &[]);
    let after = state.spider_fixture_state().expect("spider still present");
    assert_eq!(
        after.spider.intent.crawl.signum(),
        -dir_before.signum(),
        "spider crawling toward a close crow must reverse direction to skitter away"
    );
}

#[test]
fn peer_visiting_duck_can_enter_while_spider_is_visiting() {
    let mut state = visited(ASPECT, ClockFont::Classic, 19);
    state.config.events.duck = true;
    preview(&mut state, ClockEventKind::Spider);
    for _ in 0..60 {
        tick(&mut state, &[]);
    }
    assert!(state.spider_state().is_some());
    assert!(
        state.can_admit_visiting_duck(),
        "peer visiting duck must be admissible beside an active spider"
    );
    let admitted = state.admit_visiting_duck(crate::DuckTraveler {
        visit_id: 77,
        home: "peer-clock".into(),
        from: "peer-clock".into(),
        returning: false,
        exited_right: true,
        profile: engine_common::ClockDuckJumpProfile::Careful,
        scarf: 1,
    });
    assert!(admitted);
    for _ in 0..60 {
        tick(&mut state, &[]);
    }
    assert!(state.spider_state().is_some());
    assert!(state.duck_state().is_some());
}

#[test]
fn spider_exits_cleanly_across_duck_courses_with_automatic_and_stationary_duck() {
    // Broad regression coverage across all 6 shipped course patterns with both
    // automatic and stationary player ducks, including overhead platform climbs
    // (Overhangs), elevated/pinched slab layouts (Dense2d), and stationary-duck
    // floor evasion (Steps).
    let cases = [
        (ClockDuckCoursePattern::Overhangs, 1u64, true),
        (ClockDuckCoursePattern::Overhangs, 1, false),
        (ClockDuckCoursePattern::Dense2d, 1, true),
        (ClockDuckCoursePattern::Dense2d, 8, true),
        (ClockDuckCoursePattern::Dense2d, 8, false),
        (ClockDuckCoursePattern::Dense2d, 24, false),
        (ClockDuckCoursePattern::Steps, 3, true),
        (ClockDuckCoursePattern::Steps, 3, false),
        (ClockDuckCoursePattern::Forks, 5, true),
        (ClockDuckCoursePattern::Parkour2d, 7, true),
        (ClockDuckCoursePattern::Platforms, 11, true),
        (ClockDuckCoursePattern::Platforms, 11, false),
    ];
    for (pattern, seed, stationary_player) in cases {
        let context = format!("pattern={pattern:?}, seed={seed}, stationary={stationary_player}");
        let mut cfg = config(ASPECT, ClockFont::Classic, FixtureStart::None);
        cfg.events.spider = true;
        cfg.events.duck = true;
        cfg.events.crow = true;
        cfg.duck_course_pattern = Some(pattern);
        let mut state = ClockScenario::init(cfg, seed);
        sync(&mut state, &[ClockAction::set_reading(reading(12, 39, 58))]);
        preview(&mut state, ClockEventKind::Duck);
        for _ in 0..80 {
            tick(&mut state, &[]);
        }
        if stationary_player {
            sync(&mut state, &[ClockAction::toggle_player_duck(1)]);
            assert!(state.player_duck_state().is_some(), "{context}");
        }
        preview(&mut state, ClockEventKind::Spider);
        assert!(state.spider_state().is_some(), "{context}");
        let visit = run(&mut state, |_| {});
        assert_eq!(
            state.spider_accounting().departed,
            1,
            "{context}: spider failed to depart ({visit:?})"
        );
        assert_eq!(state.spider_accounting().failed_exits, 0, "{context}");
    }

    // Flat course with a stationary duck near a side rail.
    let mut state = visited(ASPECT, ClockFont::Classic, 3);
    state.config.events.duck = true;
    assert!(state.trigger_staged_event(ClockEventKind::Duck, None, true, None));
    for _ in 0..80 {
        tick(&mut state, &[]);
    }
    sync(&mut state, &[ClockAction::toggle_player_duck(1)]);
    let layout = Layout::new(ASPECT);
    if let Some(world) = state.arena.held_mut(Owner::Visit) {
        let rail_x = layout.bounds_max.x - layout.frame_width - 5.0;
        assert!(world.set_pose(
            duck_body_id(),
            Vec2::new(rail_x, layout.floor_y + 1.4),
            0.0,
            true
        ));
        assert!(world.set_velocity(duck_body_id(), Vec2::ZERO, 0.0, true));
    }
    preview(&mut state, ClockEventKind::Spider);
    let visit = run(&mut state, |_| {});
    assert_eq!(
        state.spider_accounting().departed,
        1,
        "flat course stationary duck: spider must depart ({visit:?})"
    );
    assert_eq!(state.spider_accounting().failed_exits, 0);
}

#[test]
fn crow_prefers_distant_safe_perch_over_hopping_beneath_spider() {
    // When the only nearby adjacent perch is crowded by the spider, a perched
    // crow should fly to a safe distant perch rather than relaxing Spider
    // avoidance early and hopping right beneath the spider.
    let mut state = visited(ASPECT, ClockFont::Classic, 17);
    state.config.events.crow = true;
    sync(&mut state, &[ClockAction::set_reading(reading(12, 34, 0))]);
    assert!(state.preview_crows(1));

    // Wait for the crow to settle on a digit perch.
    let mut perched_feet = None;
    for _ in 0..600 {
        tick(&mut state, &[]);
        if let Some(c) = state.crow_state()
            && c.phase == ClockCrowPhase::Perched
        {
            perched_feet = Some(Vec2::new(
                c.position_milli[0] as f32 / 1000.0,
                c.position_milli[1] as f32 / 1000.0,
            ));
            break;
        }
    }
    let feet = perched_feet.expect("crow should perch");
    let layout = Layout::new(ASPECT);
    let pitch = layout.pitch;

    // Find an adjacent same-level perch within hop range (<= 2.1*pitch) and
    // place a spider directly above it (crowding that adjacent perch, while
    // staying outside the crow's own 1.5*pitch immediate startle box).
    let all_perches: Vec<Vec2> = (0..4)
        .flat_map(|slot| crate::crow::digit_perches(layout, &state.segments, None, None, slot))
        .collect();
    let adjacent = all_perches
        .iter()
        .copied()
        .find(|p| {
            let d = *p - feet;
            d.x.abs() > 0.1 && d.x.abs() <= pitch * 2.1 && d.y.abs() <= 0.01
        })
        .expect("12:34 digit perch has an adjacent hop candidate");
    let spider_pos = Vec2::new(
        adjacent.x + (adjacent.x - feet.x).signum() * pitch * 0.9,
        adjacent.y + pitch * 0.7,
    );
    assert_eq!(state.admit_spider(spider_pos), Ok(()));
    assert!(state.set_spider_intent(SpiderIntent::default()));

    // Step until the crow leaves its current perch for its next move.
    let mut next_move = None;
    for _ in 0..600 {
        if let Some(world) = state.arena.held_mut(Owner::Spider) {
            assert!(world.set_pose(spider_body_id(), spider_pos, 0.0, true));
            assert!(world.set_velocity(spider_body_id(), Vec2::ZERO, 0.0, true));
        }
        tick(&mut state, &[]);
        let Some(c) = state.crow_state() else {
            break;
        };
        if c.phase != ClockCrowPhase::Perched {
            let dest = state.crow().and_then(|crow| crow.destination());
            next_move = Some((c.phase, dest));
            break;
        }
    }
    let (phase, dest) = next_move.expect("crow should leave its perch");
    if let Some(target_pos) = dest {
        let crowded = (spider_pos.x - target_pos.x).abs() < pitch * 2.0
            && (spider_pos.y - target_pos.y).abs() < pitch * 1.8;
        assert!(
            !crowded,
            "crow picked spider-crowded perch {target_pos:?} (phase={phase:?}) despite safe distant perches"
        );
    }
}

#[test]
#[ignore = "384-visit Duck+Spider course sweep; run explicitly with --ignored"]
fn spider_exits_cleanly_across_384_seeded_duck_course_visits() {
    let patterns = [
        ClockDuckCoursePattern::Overhangs,
        ClockDuckCoursePattern::Forks,
        ClockDuckCoursePattern::Dense2d,
        ClockDuckCoursePattern::Steps,
        ClockDuckCoursePattern::Parkour2d,
        ClockDuckCoursePattern::Platforms,
    ];
    let mut failures = Vec::new();
    for &stationary_player in &[true, false] {
        for &pattern in &patterns {
            for seed in 1u64..=32 {
                let mut cfg = config(ASPECT, ClockFont::Classic, FixtureStart::None);
                cfg.events.spider = true;
                cfg.events.duck = true;
                cfg.events.crow = true;
                cfg.duck_course_pattern = Some(pattern);
                let mut state = ClockScenario::init(cfg, seed);
                sync(&mut state, &[ClockAction::set_reading(reading(12, 39, 58))]);
                preview(&mut state, ClockEventKind::Duck);
                for _ in 0..80 {
                    tick(&mut state, &[]);
                }
                if stationary_player {
                    sync(&mut state, &[ClockAction::toggle_player_duck(1)]);
                }
                preview(&mut state, ClockEventKind::Spider);
                let visit = run(&mut state, |_| {});
                if state.spider_accounting().departed != 1
                    || state.spider_accounting().failed_exits != 0
                {
                    failures.push(format!(
                        "stationary={stationary_player} pattern={pattern:?} seed={seed} last={:?}",
                        visit
                            .last
                            .map(|s| (s.phase, s.position_milli, s.support, s.anchor))
                    ));
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} / 384 visits failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn directed_spider_moves_to_digit_holds_dives_and_exits_cleanly() {
    let mut state = visited(ASPECT, ClockFont::Classic, 19);
    sync(&mut state, &[ClockAction::set_reading(reading(12, 34, 0))]);
    preview(&mut state, ClockEventKind::Spider);
    let visit_id = state.spider_visit_id().expect("spider visit id");

    // 1. Move physically onto digit slot 2 (the '3' in 12:34).
    let layout = Layout::new(ASPECT);
    let slot2_perches = crate::crow::digit_perches(layout, &state.segments, None, None, 2);
    let slot2_target = slot2_perches[slot2_perches.len() / 2];
    assert!(state.direct_spider(Some(crate::ClockSpiderGoal::MoveTo {
        target: slot2_target,
        slot: Some(2),
        arrival_radius: 4.5,
        require_support: false,
        floor_goal: false,
    })));
    let mut reached_slot2 = false;
    for _ in 0..1800 {
        tick(&mut state, &[]);
        if let Some(s) = state.spider_state() {
            let pos = Vec2::new(
                s.position_milli[0] as f32 / 1000.0,
                s.position_milli[1] as f32 / 1000.0,
            );
            if s.support.is_some() && (pos - slot2_target).length() <= 6.0 {
                reached_slot2 = true;
                break;
            }
        }
    }
    assert!(
        reached_slot2,
        "directed spider should reach digit slot 2: {:?}",
        state.spider_state()
    );

    // 2. Hold pauses the visit departure timer and keeps the spider pinned on stage.
    assert!(state.direct_spider(Some(crate::ClockSpiderGoal::Hold)));
    let held_before = state.spider_state().expect("spider present");
    let remaining_before = held_before.remaining_ticks;
    for _ in 0..240 {
        tick(&mut state, &[]);
    }
    let held_after = state
        .spider_state()
        .expect("spider must stay present while held");
    assert_eq!(
        held_after.remaining_ticks, remaining_before,
        "remaining_ticks should pause during Hold"
    );
    let drift = Vec2::new(
        (held_after.position_milli[0] - held_before.position_milli[0]) as f32 / 1000.0,
        (held_after.position_milli[1] - held_before.position_milli[1]) as f32 / 1000.0,
    )
    .length();
    assert!(
        drift < 1.5,
        "held spider should stay near its perch (drift={drift:.2}m)"
    );

    // 3. Dive emote drops and swings on silk, then hop emote recoils back up onto support.
    assert!(state.direct_spider(Some(crate::ClockSpiderGoal::Emote { dive: true })));
    let mut swung = false;
    for _ in 0..1200 {
        tick(&mut state, &[]);
        if let Some(s) = state.spider_state()
            && s.phase == ClockSpiderPhase::Swinging
            && s.support.is_none()
            && s.line_length_milli.is_some()
        {
            swung = true;
            break;
        }
    }
    assert!(
        swung,
        "dive emote should drop the spider onto a silk swing: {:?}",
        state.spider_state()
    );

    assert!(state.direct_spider(Some(crate::ClockSpiderGoal::Emote { dive: false })));
    let mut recoiled = false;
    for _ in 0..600 {
        tick(&mut state, &[]);
        if let Some(s) = state.spider_state()
            && s.support.is_some()
        {
            recoiled = true;
            break;
        }
    }
    assert!(
        recoiled,
        "hop emote should reel the spider back onto support: {:?}",
        state.spider_state()
    );

    // 4. Exit climbs cleanly out through the ceiling hatch and records physical departure.
    assert!(state.direct_spider(Some(crate::ClockSpiderGoal::Exit)));
    for _ in 0..3600 {
        tick(&mut state, &[]);
        if state.spider_state().is_none() {
            break;
        }
    }
    assert!(
        state.spider_state().is_none(),
        "spider should depart on Exit"
    );
    assert_eq!(state.spider_accounting().departed, 1);
    assert_eq!(state.spider_accounting().failed_exits, 0);
    assert!(state.spider_departed_physically(visit_id));
}

#[test]
fn directed_spider_dangles_above_floor_target_and_resumes_autonomy_on_clear() {
    let mut state = visited(ASPECT, ClockFont::Classic, 23);
    state.config.events.duck = true;
    sync(&mut state, &[ClockAction::set_reading(reading(12, 34, 0))]);
    assert!(state.trigger_staged_event(ClockEventKind::Duck, None, true, None));
    for _ in 0..80 {
        tick(&mut state, &[]);
    }
    preview(&mut state, ClockEventKind::Spider);

    let layout = Layout::new(ASPECT);
    let digit_low_y = layout.digit_band()[0];
    let target = Vec2::new(-18.0, (digit_low_y - 6.0).max(layout.floor_y + 5.0));
    assert!(state.direct_spider(Some(crate::ClockSpiderGoal::MoveTo {
        target,
        slot: None,
        arrival_radius: 3.0,
        require_support: false,
        floor_goal: false,
    })));
    let mut dangled_below_digits = false;
    for _ in 0..1800 {
        tick(&mut state, &[]);
        if let Some(s) = state.spider_state() {
            let pos = Vec2::new(
                s.position_milli[0] as f32 / 1000.0,
                s.position_milli[1] as f32 / 1000.0,
            );
            if pos.y < digit_low_y - 2.0
                && pos.y > layout.floor_y + 1.5
                && (pos.x - target.x).abs() < 12.0
            {
                dangled_below_digits = true;
                break;
            }
        }
    }
    assert!(
        dangled_below_digits,
        "directed spider should dangle below the digit band toward {target:?}: {:?}",
        state.spider_state()
    );

    // Clearing the director goal hands control back to autonomous exit cleanly.
    assert!(state.direct_spider(None));
    for _ in 0..6000 {
        tick(&mut state, &[]);
        if state.spider_state().is_none() {
            break;
        }
    }
    assert!(
        state.spider_state().is_none(),
        "spider should depart autonomously after clear"
    );
    assert_eq!(state.spider_accounting().departed, 1);
    assert_eq!(state.spider_accounting().failed_exits, 0);
}

#[test]
fn directed_spider_recovers_floor_to_digit_center_gap_post_hop_and_revocable_exit() {
    let layout = Layout::new(ASPECT);
    let r = SpiderFixture::spec(layout).radius;
    let floor_center = Vec2::new(0.0, layout.floor_y + r);

    // B1 + B3 + B4 + N1: Floor(0) at tick 120 -> digit(2) (climb floor silk) ->
    // floor(0) (center-gap descent from digit) -> long hold -> hop to beam ->
    // digit(2) (descend off beam without entering Leaving).
    let mut state = visited(ASPECT, ClockFont::Classic, 42);
    sync(&mut state, &[ClockAction::set_reading(reading(12, 34, 0))]);
    preview(&mut state, ClockEventKind::Spider);
    for _ in 0..120 {
        tick(&mut state, &[]);
    }

    // 1. Go to floor(0) from tick 120 and settle.
    assert!(state.direct_spider(Some(crate::ClockSpiderGoal::MoveTo {
        target: floor_center,
        slot: None,
        arrival_radius: 3.0,
        require_support: true,
        floor_goal: true,
    })));
    let mut reached_floor = false;
    for _ in 0..3600 {
        tick(&mut state, &[]);
        if let Some(s) = state.spider_state() {
            let pos = Vec2::new(
                s.position_milli[0] as f32 / 1000.0,
                s.position_milli[1] as f32 / 1000.0,
            );
            if s.support.is_some() && (pos - floor_center).length() <= 3.0 {
                reached_floor = true;
                break;
            }
        }
    }
    assert!(
        reached_floor,
        "B3: spider should reach floor(0): {:?}",
        state.spider_state()
    );

    // 2. B1: From floor(0), climb silk up onto digit(2) (no cut/refire loop).
    let slot2_perches = crate::crow::digit_perches(layout, &state.segments, None, None, 2);
    let slot2_target = slot2_perches[slot2_perches.len() / 2];
    assert!(state.direct_spider(Some(crate::ClockSpiderGoal::MoveTo {
        target: slot2_target,
        slot: Some(2),
        arrival_radius: 4.5,
        require_support: false,
        floor_goal: false,
    })));
    let mut reached_slot2 = false;
    for _ in 0..3600 {
        tick(&mut state, &[]);
        if let Some(s) = state.spider_state() {
            let pos = Vec2::new(
                s.position_milli[0] as f32 / 1000.0,
                s.position_milli[1] as f32 / 1000.0,
            );
            if s.support.is_some() && (pos - slot2_target).length() <= 4.5 {
                reached_slot2 = true;
                break;
            }
        }
    }
    assert!(
        reached_slot2,
        "B1: spider gripping floor should climb silk to digit(2): {:?}",
        state.spider_state()
    );

    // 3. B3: Redirect from occupied digit(2) back to center-gap floor(0).
    assert!(state.direct_spider(Some(crate::ClockSpiderGoal::MoveTo {
        target: floor_center,
        slot: None,
        arrival_radius: 3.0,
        require_support: true,
        floor_goal: true,
    })));
    let mut returned_floor = false;
    for _ in 0..3600 {
        tick(&mut state, &[]);
        if let Some(s) = state.spider_state() {
            let pos = Vec2::new(
                s.position_milli[0] as f32 / 1000.0,
                s.position_milli[1] as f32 / 1000.0,
            );
            if s.support.is_some() && (pos - floor_center).length() <= 3.0 {
                returned_floor = true;
                break;
            }
        }
    }
    assert!(
        returned_floor,
        "B3: spider on digit(2) should descend to center-gap floor(0): {:?}",
        state.spider_state()
    );

    // 4. N1: Hold for 2400 ticks on floor, then hop — must NOT trigger Leaving.
    for _ in 0..2400 {
        tick(&mut state, &[]);
    }
    assert!(state.direct_spider(Some(crate::ClockSpiderGoal::Emote { dive: false })));
    for _ in 0..360 {
        tick(&mut state, &[]);
        let s = state
            .spider_state()
            .expect("N1: spider must not depart during hop after long directed stay");
        assert_ne!(
            s.phase,
            ClockSpiderPhase::Leaving,
            "N1: hop after long directed stay must not enter Leaving: {s:?}"
        );
    }

    // 5. B4: Hop until reaching a high frame/beam perch (or from tick 120 hop),
    // then move to digit(2) — must descend cleanly and never enter Leaving.
    let mut hop_state = visited(ASPECT, ClockFont::Classic, 42);
    sync(
        &mut hop_state,
        &[ClockAction::set_reading(reading(12, 34, 0))],
    );
    preview(&mut hop_state, ClockEventKind::Spider);
    for _ in 0..120 {
        tick(&mut hop_state, &[]);
    }
    assert!(hop_state.direct_spider(Some(crate::ClockSpiderGoal::Emote { dive: false })));
    for _ in 0..300 {
        tick(&mut hop_state, &[]);
        if let Some(s) = hop_state.spider_state()
            && matches!(
                s.support,
                Some(engine_common::ClockSpiderHold::Frame { .. })
            )
        {
            break;
        }
    }
    let slot2_hop = crate::crow::digit_perches(layout, &hop_state.segments, None, None, 2);
    let slot2_hop_target = slot2_hop[slot2_hop.len() / 2];
    assert!(
        hop_state.direct_spider(Some(crate::ClockSpiderGoal::MoveTo {
            target: slot2_hop_target,
            slot: Some(2),
            arrival_radius: 4.5,
            require_support: false,
            floor_goal: false,
        }))
    );
    let mut descended_from_beam = false;
    for _ in 0..3600 {
        tick(&mut hop_state, &[]);
        let s = hop_state
            .spider_state()
            .expect("B4: spider must not depart on MoveTo after hop");
        assert_ne!(
            s.phase,
            ClockSpiderPhase::Leaving,
            "B4: MoveTo after hop must not enter Leaving: {s:?}"
        );
        let pos = Vec2::new(
            s.position_milli[0] as f32 / 1000.0,
            s.position_milli[1] as f32 / 1000.0,
        );
        if s.support.is_some() && (pos - slot2_hop_target).length() <= 4.5 {
            descended_from_beam = true;
            break;
        }
    }
    assert!(
        descended_from_beam,
        "B4: spider should descend off beam to digit(2): {:?}",
        hop_state.spider_state()
    );

    // 6. Revocable early Exit: clearing Exit while remaining_ticks > 0 revokes
    // Leaving instead of departing immediately.
    let mut rev_state = visited(ASPECT, ClockFont::Classic, 42);
    sync(
        &mut rev_state,
        &[ClockAction::set_reading(reading(12, 34, 0))],
    );
    preview(&mut rev_state, ClockEventKind::Spider);
    for _ in 0..120 {
        tick(&mut rev_state, &[]);
    }
    assert!(rev_state.direct_spider(Some(crate::ClockSpiderGoal::Exit)));
    for _ in 0..10 {
        tick(&mut rev_state, &[]);
    }
    assert_eq!(
        rev_state.spider_state().expect("spider present").phase,
        ClockSpiderPhase::Leaving
    );
    assert!(rev_state.direct_spider(None));
    for _ in 0..300 {
        tick(&mut rev_state, &[]);
    }
    let after_revoke = rev_state
        .spider_state()
        .expect("clearing early Exit should keep spider visiting autonomously");
    assert_ne!(
        after_revoke.phase,
        ClockSpiderPhase::Leaving,
        "clearing early Exit should revoke Leaving when budget remains"
    );
}

#[test]
fn directed_spider_reaches_60_digit_and_floor_targets_across_timings() {
    let layout = Layout::new(ASPECT);
    let r = SpiderFixture::spec(layout).radius;
    let (room_lo, room_hi) = SpiderFixture::room(layout);
    let min_x = room_lo.x + 2.5 * r;
    let max_x = room_hi.x - 2.5 * r;

    // 16 floor targets evenly spanning the full room (including center gap x=0)
    // plus all 4 digit slots, issued at spawn (0), tick 120, and tick 600.
    let mut floor_xs = Vec::with_capacity(16);
    for i in 0..15 {
        let t = i as f32 / 14.0;
        floor_xs.push(min_x + t * (max_x - min_x));
    }
    floor_xs.push(0.0);

    let mut failures = Vec::new();
    for &issue_tick in &[0u32, 120, 600] {
        // 4 digits
        for slot in 0..4u8 {
            let mut state = visited(ASPECT, ClockFont::Classic, 42);
            sync(&mut state, &[ClockAction::set_reading(reading(12, 34, 0))]);
            preview(&mut state, ClockEventKind::Spider);
            for _ in 0..issue_tick {
                tick(&mut state, &[]);
            }
            let perches =
                crate::crow::digit_perches(layout, &state.segments, None, None, usize::from(slot));
            let target = perches[perches.len() / 2];
            assert!(state.direct_spider(Some(crate::ClockSpiderGoal::MoveTo {
                target,
                slot: Some(slot),
                arrival_radius: 4.5,
                require_support: false,
                floor_goal: false,
            })));
            let mut arrived = false;
            for _ in 0..3600 {
                tick(&mut state, &[]);
                if let Some(s) = state.spider_state() {
                    let pos = Vec2::new(
                        s.position_milli[0] as f32 / 1000.0,
                        s.position_milli[1] as f32 / 1000.0,
                    );
                    if (pos - target).length() <= 4.5 {
                        arrived = true;
                        break;
                    }
                }
            }
            if !arrived {
                failures.push(format!(
                    "tick={issue_tick} digit({slot}) target={target:?} last={:?}",
                    state.spider_state()
                ));
            }
        }
        // 16 floor positions
        for &fx in &floor_xs {
            let mut state = visited(ASPECT, ClockFont::Classic, 42);
            sync(&mut state, &[ClockAction::set_reading(reading(12, 34, 0))]);
            preview(&mut state, ClockEventKind::Spider);
            for _ in 0..issue_tick {
                tick(&mut state, &[]);
            }
            let target = Vec2::new(fx, layout.floor_y + r);
            assert!(state.direct_spider(Some(crate::ClockSpiderGoal::MoveTo {
                target,
                slot: None,
                arrival_radius: 3.0,
                require_support: true,
                floor_goal: true,
            })));
            let mut arrived = false;
            for _ in 0..3600 {
                tick(&mut state, &[]);
                if let Some(s) = state.spider_state() {
                    let pos = Vec2::new(
                        s.position_milli[0] as f32 / 1000.0,
                        s.position_milli[1] as f32 / 1000.0,
                    );
                    if s.support.is_some() && (pos - target).length() <= 3.0 {
                        arrived = true;
                        break;
                    }
                }
            }
            if !arrived {
                failures.push(format!(
                    "tick={issue_tick} floor({fx:.1}) target={target:?} last={:?}",
                    state.spider_state()
                ));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} / 60 directed spider moves failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn directed_spider_hold_from_hatch_descends_into_view_and_floor_dive_climbs_first() {
    let layout = Layout::new(ASPECT);
    let r = SpiderFixture::spec(layout).radius;
    let mut state = visited(ASPECT, ClockFont::Classic, 42);
    sync(&mut state, &[ClockAction::set_reading(reading(12, 34, 0))]);
    preview(&mut state, ClockEventKind::Spider);

    // 1. Hold immediately after spawn descends below canopy_y - 4.0*r and settles in place.
    assert!(state.direct_spider(Some(crate::ClockSpiderGoal::Hold)));
    let mut descended_into_view = false;
    for _ in 0..600 {
        tick(&mut state, &[]);
        if let Some(s) = state.spider_state() {
            let py = s.position_milli[1] as f32 / 1000.0;
            let vy = s.velocity_milli[1] as f32 / 1000.0;
            if py <= layout.canopy_y - 4.0 * r
                && vy.abs() <= 2.0 * r
                && s.line_length_milli.is_some()
            {
                descended_into_view = true;
                break;
            }
        }
    }
    assert!(
        descended_into_view,
        "Hold at spawn should descend visibly into view and settle: {:?}",
        state.spider_state()
    );
    let held_y = state.spider_state().unwrap().position_milli[1] as f32 / 1000.0;
    for _ in 0..120 {
        tick(&mut state, &[]);
    }
    let after_y = state.spider_state().unwrap().position_milli[1] as f32 / 1000.0;
    assert!(
        (after_y - held_y).abs() < 1.5,
        "Hold should stay pinned once settled in view (held_y={held_y:.2}, after_y={after_y:.2})"
    );

    // 2. Move to floor(0), assert arrival, then issue Emote { dive: true }:
    // spider must genuinely acquire digit support before entering Swinging.
    let floor_center = Vec2::new(0.0, layout.floor_y + r);
    assert!(state.direct_spider(Some(crate::ClockSpiderGoal::MoveTo {
        target: floor_center,
        slot: None,
        arrival_radius: 3.0,
        require_support: true,
        floor_goal: true,
    })));
    let mut reached_floor = false;
    for _ in 0..1800 {
        tick(&mut state, &[]);
        if let Some(s) = state.spider_state() {
            let pos = Vec2::new(
                s.position_milli[0] as f32 / 1000.0,
                s.position_milli[1] as f32 / 1000.0,
            );
            if s.support.is_some() && (pos - floor_center).length() <= 3.0 {
                reached_floor = true;
                break;
            }
        }
    }
    assert!(
        reached_floor,
        "spider should reach floor(0) before testing floor dive: {:?}",
        state.spider_state()
    );
    assert!(state.direct_spider(Some(crate::ClockSpiderGoal::Emote { dive: true })));
    let mut acquired_digit = false;
    let mut swung_high = false;
    for _ in 0..1800 {
        tick(&mut state, &[]);
        if let Some(s) = state.spider_state() {
            if matches!(
                s.support,
                Some(engine_common::ClockSpiderHold::Surface { .. })
            ) {
                acquired_digit = true;
            }
            let py = s.position_milli[1] as f32 / 1000.0;
            let len = s.line_length_milli.unwrap_or(0) as f32 / 1000.0;
            if s.phase == ClockSpiderPhase::Swinging
                && s.support.is_none()
                && py > layout.floor_y + 2.5 * r
                && len >= 2.0 * r
            {
                assert!(
                    acquired_digit,
                    "B1: floor-origin Dive entered Swinging without first gripping a digit: {s:?}"
                );
                swung_high = true;
                break;
            }
        }
    }
    assert!(
        acquired_digit && swung_high,
        "Emote dive from floor should acquire a digit and swing off the floor: {:?}",
        state.spider_state()
    );

    // 3. B2: Floor Dive on non-flat Duck courses (Steps & Platforms) reuses
    // course-aware recovery and reaches a digit + swings cleanly without looping.
    for (pattern, seed) in [
        (ClockDuckCoursePattern::Steps, 8u64),
        (ClockDuckCoursePattern::Platforms, 14u64),
    ] {
        let mut cfg = config(ASPECT, ClockFont::Classic, FixtureStart::None);
        cfg.events.spider = true;
        cfg.events.duck = true;
        cfg.duck_course_pattern = Some(pattern);
        let mut cstate = ClockScenario::init(cfg, seed);
        sync(&mut cstate, &[ClockAction::set_reading(reading(12, 34, 0))]);
        preview(&mut cstate, ClockEventKind::Duck);
        for _ in 0..80 {
            tick(&mut cstate, &[]);
        }
        preview(&mut cstate, ClockEventKind::Spider);
        assert!(cstate.direct_spider(Some(crate::ClockSpiderGoal::MoveTo {
            target: floor_center,
            slot: None,
            arrival_radius: 4.0,
            require_support: true,
            floor_goal: true,
        })));
        for _ in 0..1200 {
            tick(&mut cstate, &[]);
            if let Some(s) = cstate.spider_state()
                && matches!(s.support, Some(engine_common::ClockSpiderHold::Floor))
            {
                break;
            }
        }
        assert!(cstate.direct_spider(Some(crate::ClockSpiderGoal::Emote { dive: true })));
        let mut course_digit = false;
        let mut course_swung = false;
        for _ in 0..2400 {
            tick(&mut cstate, &[]);
            if let Some(s) = cstate.spider_state() {
                if matches!(
                    s.support,
                    Some(engine_common::ClockSpiderHold::Surface { .. })
                ) {
                    course_digit = true;
                }
                if s.phase == ClockSpiderPhase::Swinging && s.support.is_none() {
                    assert!(
                        course_digit,
                        "B2 ({pattern:?} seed={seed}): Swinging before acquiring digit: {s:?}"
                    );
                    course_swung = true;
                    break;
                }
            }
        }
        assert!(
            course_digit && course_swung,
            "B2 ({pattern:?} seed={seed}): course-floor Dive should acquire digit and swing: {:?}",
            cstate.spider_state()
        );
    }

    // 4. B3: Hold interrupting Exit while Spider is on the vertical hatch wall
    // crawls smoothly down out of the hatch into visible view (tested on seed 1
    // matching Codex's exact reproduction).
    let mut hstate = visited(ASPECT, ClockFont::Classic, 1);
    sync(&mut hstate, &[ClockAction::set_reading(reading(12, 34, 0))]);
    preview(&mut hstate, ClockEventKind::Spider);
    for _ in 0..380 {
        tick(&mut hstate, &[]);
    }
    assert!(hstate.direct_spider(Some(crate::ClockSpiderGoal::Exit)));
    for _ in 0..584 {
        tick(&mut hstate, &[]);
    }
    assert!(
        hstate.spider_state().is_some(),
        "spider should still be inside/above hatch before Hold interrupt"
    );
    assert!(hstate.direct_spider(Some(crate::ClockSpiderGoal::Hold)));
    let mut escaped_hatch = false;
    for _ in 0..1800 {
        tick(&mut hstate, &[]);
        if let Some(s) = hstate.spider_state() {
            let py = s.position_milli[1] as f32 / 1000.0;
            let vy = s.velocity_milli[1] as f32 / 1000.0;
            if py <= layout.canopy_y - 4.0 * r
                && vy.abs() <= 2.5 * r
                && (s.support.is_some() || s.line_length_milli.is_some())
            {
                escaped_hatch = true;
                break;
            }
        }
    }
    assert!(
        escaped_hatch,
        "B3: Hold interrupting Exit on vertical hatch wall should descend into view: {:?}",
        hstate.spider_state()
    );
}
