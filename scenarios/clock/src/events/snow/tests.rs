use super::*;
use crate::{
    ClockAction, ClockConfig, ClockReading, ClockScenario, ClockState, events::ActiveEvent,
};
use engine_common::ClockEventKind::Snow as KIND;
use engine_common::{ClockEventKind as Event, ClockEventProfile, Scenario};
use std::time::Duration;
const FRAME: Duration = Duration::from_nanos(16_666_667);

fn clock(aspect_ratio: f32, tree: bool) -> ClockState {
    clock_with_amount(aspect_ratio, tree, ClockSnowAmount::Flurry)
}
fn clock_with_amount(aspect_ratio: f32, tree: bool, snow_amount: ClockSnowAmount) -> ClockState {
    let mut s = ClockScenario::init(
        ClockConfig {
            aspect_ratio,
            event_profile: ClockEventProfile::Off,
            snow_amount,
            ..Default::default()
        },
        9,
    );
    read(&mut s, 34);
    if tree {
        s.admit_evergreen().unwrap();
    }
    s
}
fn read(s: &mut ClockState, minute: u8) {
    ClockScenario::step(
        s,
        &[ClockAction::set_reading(
            ClockReading::new(12, minute, 0).unwrap(),
        )],
        Duration::ZERO,
    );
}
fn advance(s: &mut ClockState, ticks: u64) {
    let before = s.arena_accounting();
    for _ in 0..ticks {
        ClockScenario::step(s, &[], FRAME);
        if let Some(ledger) = s.snow_state() {
            check(ledger)
        }
    }
    assert_eq!(s.arena_accounting().steps, before.steps + ticks);
}
fn check(l: ClockSnowState) {
    assert_eq!(
        l.admitted,
        l.frozen + l.exited + l.melted + l.reclaimed_snow,
        "{l:?}"
    );
    assert!(
        l.melted
            .abs_diff(l.pooled + l.in_flight + l.drained + l.reclaimed_water)
            <= 2,
        "{l:?}"
    );
    let counted = (l.airborne + l.on_tree + l.on_floor + l.on_actor + l.on_digits) as u64 * UNIT;
    if l.deep_drift {
        assert!(
            counted >= l.frozen && counted - l.frozen < UNIT,
            "{l:?}: counted={counted} frozen={}",
            l.frozen
        );
    } else {
        assert_eq!(l.frozen, counted, "{l:?}");
    }
    assert!(l.shed <= l.emitted as u64);
    assert!(
        l.peak_live <= LIMIT
            && l.peak_contacts <= CONTACT_WORK
            && l.peak_water_parcels <= WATER_LIMIT
    );
}

#[test]
fn two_storms_on_one_tree() {
    let mut s = clock(4. / 3., true);
    let first = s.evergreen().unwrap();
    for i in 0..2 {
        let before = s.evergreen().unwrap();
        s.preview_event(KIND);
        assert_eq!(s.event_kind(), Some(KIND));
        assert_eq!(before, s.evergreen().unwrap());
        advance(&mut s, MELT);
        let settled = s.snow_state().unwrap();
        let t = s.evergreen().unwrap();
        eprintln!(
            "settled: {settled:?}, breaks {}, ball {:?}, anchors {}",
            t.breaks,
            t.ball.motion.position,
            t.anchors.len()
        );
        assert!(settled.on_digits > 0 && settled.on_floor > 0 && settled.peak_tree_load_kg > 0);
        let still = s.evergreen().unwrap();
        ClockScenario::step(&mut s, &[], Duration::ZERO);
        assert_eq!(s.snow_state(), Some(settled));
        assert_eq!(s.evergreen().unwrap(), still);
        read(&mut s, 35 + i);
        advance(&mut s, DRAIN - MELT);
        let melted = s.snow_state().unwrap();
        assert!(melted.melted > 0 && melted.frozen == 0);
        advance(&mut s, TICKS - DRAIN);
        let after = s.evergreen().unwrap();
        let end = s.snow_state().unwrap();
        eprintln!(
            "completed: {end:?}, breaks {}, ball {:?}, anchors {}",
            after.breaks,
            after.ball.motion.position,
            after.anchors.len()
        );
        assert!(end.finished && !end.interrupted && end.drained > 0);
        assert_eq!((end.frozen, end.pooled, end.in_flight), (0, 0, 0));
        assert_eq!(after.imported, first.imported);
        assert_eq!(after.ball.body, first.ball.body);
        assert!(after.breaks >= before.breaks && after.age > before.age);
        assert!(!after.anchors.is_empty());
        assert_eq!(s.arena_accounting().worlds, 1);
        assert_eq!(s.arena_accounting().claims, 1);
        assert_eq!(s.plants.optical_refusals, 0);
        advance(&mut s, 121);
    }
}

#[test]
fn vacant_panels_player_handoff_and_interrupted_cleanup() {
    let mut s = clock(800. / 480., false);
    s.preview_event(KIND);
    advance(&mut s, 450);
    let toggle = |s: &mut ClockState| {
        ClockScenario::step(s, &[ClockAction::toggle_player_duck(1)], Duration::ZERO);
    };
    let before = s.snow_state();
    toggle(&mut s);
    assert!(s.duck_visit.is_some());
    assert_eq!(s.snow_state(), before);
    advance(&mut s, 150);
    toggle(&mut s);
    advance(&mut s, 300);
    assert!(s.arena.vacant.is_some());
    toggle(&mut s);
    advance(&mut s, 400);
    assert_eq!(s.arena_accounting().worlds, 1);
    let wet = s.snow_state().unwrap();
    assert!(wet.melted > 0 && wet.frozen > 0);
    s.preview_event(Event::ColorCycle);
    let end = s.snow_state().unwrap();
    check(end);
    assert!(end.interrupted && end.reclaimed_snow > 0 && end.reclaimed_water > 0);
    assert_eq!(s.arena_accounting().claims, 1);
    assert!(s.duck_visit.is_some());
    assert!(
        !s.arena
            .world()
            .unwrap()
            .entity_ids()
            .any(|i| SNOW.contains(&i.value()))
    );
}

#[test]
fn an_existing_duck_keeps_the_course_and_snow_uses_its_gaps() {
    let mut s = clock(4. / 3., false);
    s.preview_event(Event::Duck);
    advance(&mut s, 100);
    let course = s
        .duck_visit
        .as_ref()
        .unwrap()
        .terrain
        .course
        .as_ref()
        .unwrap()
        .surfaces
        .len();
    s.preview_event(KIND);
    assert_eq!(s.event_kind(), Some(KIND));
    assert!(matches!(&s.active_event,Some(ActiveEvent::Snow(e)) if e.water.pools().len()==course));
    advance(&mut s, TICKS);
    let end = s.snow_state().unwrap();
    assert!(end.finished && !end.interrupted && end.exited > 0);
    assert_eq!(s.arena_accounting().claims, 1);
    assert!(s.duck_visit.is_some());
}

fn active(s: &mut ClockState) -> (&mut Snow, &mut PhysicsWorld) {
    let Some(ActiveEvent::Snow(event)) = &mut s.active_event else {
        panic!("no storm")
    };
    (event, s.arena.world_mut().unwrap())
}

#[test]
fn the_last_digit_releases_a_real_pile_and_the_floor_catches_it() {
    let mut s = clock(4. / 3., false);
    read(&mut s, 38);
    s.preview_event(KIND);
    // The left edge of the last eight vanishes when it becomes a one.
    let (snow, world) = active(&mut s);
    let left = snow.layout.digit_origin(3).x;
    let top = snow
        .cells
        .iter()
        .filter(|c| c.min.x > left - snow.layout.pitch * 0.5)
        .max_by(|a, b| {
            a.max
                .y
                .total_cmp(&b.max.y)
                .then(b.min.x.total_cmp(&a.min.x))
        })
        .unwrap();
    let start = Vec2::new((top.min.x + top.max.x) * 0.5, top.max.y + HALF.y + 0.01);
    snow.tick = FALL;
    snow.insert(world, start);
    let body = snow.flakes[0].body;
    world.set_velocity(body, Vec2::ZERO, 0., true);
    advance(&mut s, 35);
    assert_eq!(s.snow_state().unwrap().on_digits, 1);
    read(&mut s, 41);
    let (snow, world) = active(&mut s);
    let floor = snow.layout.floor_y;
    snow.flakes[0].thaw = DRAIN - 1;
    assert!((world.motion(body).unwrap().position.y - start.y).abs() < 0.1);
    advance(&mut s, 65);
    assert_eq!(s.snow_state().unwrap().airborne, 1);
    advance(&mut s, 420);
    assert_eq!(s.snow_state().unwrap().on_floor, 1);
    assert!(
        (s.arena.world().unwrap().motion(body).unwrap().position.y - floor - HALF.y).abs() < 0.15
    );
}

#[test]
fn a_full_water_queue_keeps_each_body_until_its_own_transfer() {
    let mut s = clock(4. / 3., false);
    s.preview_event(KIND);
    let (snow, world) = active(&mut s);
    let mut config = water_config(snow.layout);
    config.max_parcels = 1;
    snow.water =
        WaterWorld::new(config, FloorShape::clock(snow.layout).pools_at(0.).to_vec()).unwrap();
    for x in [-7., 7.] {
        snow.insert(world, Vec2::new(x, 1.));
    }
    for flake in &snow.flakes {
        let mass = world.body_mass(flake.body).unwrap();
        assert!((mass - 0.160).abs() < 1e-6);
        assert_eq!((mass * 1e6).round() as u64, UNIT);
    }
    snow.tick = DRAIN;
    snow.melt(world);
    let id = snow.flakes[0].body;
    assert!(world.motion(id).is_some());
    let first = snow.diagnostics();
    check(first);
    assert_eq!(
        (first.deferred, first.frozen, first.melted),
        (1, UNIT, UNIT)
    );
    snow.water.reclaim();
    snow.melt(world);
    snow.melt(world);
    assert!(world.motion(id).is_none());
    let end = snow.diagnostics();
    check(end);
    assert_eq!(
        (end.frozen, end.melted, end.reclaimed_water),
        (0, 2 * UNIT, UNIT)
    );
}

#[test]
fn player_can_push_a_resting_clump_and_stays_after_drainage() {
    for tree in [false, true] {
        let mut s = clock(4. / 3., tree);
        s.preview_event(KIND);
        ClockScenario::step(
            &mut s,
            &[ClockAction::toggle_player_duck(1)],
            Duration::ZERO,
        );
        active(&mut s).0.tick = FALL;
        advance(&mut s, 100);
        let (session_id, player) = s.player_duck_session().unwrap();
        let duck = s.duck_visit.as_ref().unwrap().actor_body().unwrap();
        let pos = s.arena.world().unwrap().motion(duck).unwrap().position;
        if tree {
            assert!(pos.x > 0., "entrance overlaps the root ball: {pos:?}");
        }
        let dir = if pos.x > 0. { -1. } else { 1. };
        let (snow, world) = active(&mut s);
        let start = Vec2::new(pos.x + dir * 5., snow.layout.floor_y + HALF.y);
        snow.insert(world, start);
        snow.flakes[0].thaw = DRAIN - 1;
        let body = snow.flakes[0].body;
        world.set_velocity(body, Vec2::ZERO, 0., true);
        advance(&mut s, 30);
        assert_eq!(s.snow_state().unwrap().on_floor, 1);
        let walk = ClockAction::player_duck_input(crate::ClockDuckInput {
            session_id,
            player,
            move_milli: (1000. * dir) as i16,
            jump: false,
            run: false,
            dive: false,
        });
        for _ in 0..150 {
            ClockScenario::step(&mut s, std::slice::from_ref(&walk), FRAME);
        }
        let after = s.arena.world().unwrap().motion(body).unwrap().position;
        assert!(
            (after.x - start.x) * dir > 1.,
            "duck at {pos:?}, snow {start:?} -> {after:?}"
        );
        let stop = ClockAction::player_duck_input(crate::ClockDuckInput {
            session_id,
            player,
            move_milli: 0,
            jump: false,
            run: false,
            dive: false,
        });
        ClockScenario::step(&mut s, &[stop], FRAME);
        let rest = TICKS - s.snow_state().unwrap().ticks;
        advance(&mut s, rest);
        assert_eq!(s.player_duck_session(), Some((session_id, player)));
        assert_eq!(s.arena_accounting().claims, if tree { 2 } else { 1 });
    }
}

#[test]
fn resize_in_each_phase_releases_only_the_lease() {
    for t in [120, FALL, MELT + 120, DRAIN + 60, CLEAR + 1] {
        let mut s = clock(4. / 3., true);
        s.preview_event(KIND);
        advance(&mut s, t);
        let before = s.evergreen().unwrap();
        s.set_aspect_ratio(800. / 480.);
        let after = s.snow_state().unwrap();
        check(after);
        assert!(after.finished && after.interrupted);
        assert_eq!((after.frozen, after.pooled, after.in_flight), (0, 0, 0));
        let tree = s.evergreen().unwrap();
        assert_eq!((tree.age, tree.breaks), (before.age, before.breaks));
        assert_eq!(s.arena_accounting().claims, 1);
        assert!(
            !s.arena
                .world()
                .unwrap()
                .collider_ids()
                .any(crate::evergreen::needle_catcher)
        );
    }
}

#[test]
fn each_font_has_repeatable_support_and_defers_the_next_font() {
    use engine_common::ClockFont;
    for font in ClockFont::ALL {
        let run = || {
            let mut s = clock(4. / 3., false);
            let mut settings = s.settings();
            settings.fonts.selected = font;
            s.configure(settings);
            s.preview_event(KIND);
            advance(&mut s, 480);
            settings.fonts.selected = if font == ClockFont::Classic {
                ClockFont::Serif
            } else {
                ClockFont::Classic
            };
            s.configure(settings);
            assert_eq!(s.active_font(), font);
            let state = s.snow_state().unwrap();
            assert!(state.on_digits > 0);
            let frame = ClockScenario::render_frame(&s);
            s.preview_event(Event::ColorCycle);
            (state, frame)
        };
        assert_eq!(run(), run());
    }
}

#[test]
#[ignore = "full-cycle workstation timing, run separately"]
fn profile_snow() {
    use std::time::Instant;
    for tree in [false, true] {
        let mut s = clock(4. / 3., tree);
        s.preview_event(KIND);
        let mut updates = Vec::new();
        let mut frames = Vec::new();
        for _ in 0..TICKS {
            let t = Instant::now();
            ClockScenario::step(&mut s, &[], FRAME);
            updates.push(t.elapsed().as_micros());
            let t = Instant::now();
            std::hint::black_box(ClockScenario::render_frame(&s));
            frames.push(t.elapsed().as_micros());
        }
        let stats = |mut v: Vec<u128>| {
            v.sort_unstable();
            [v[v.len() / 2], v[v.len() * 95 / 100], v[v.len() - 1]]
        };
        eprintln!(
            "tree={tree} update and frame construction us (p50/p95/max) {:?} {:?} {:?}",
            stats(updates),
            stats(frames),
            s.snow_state().unwrap()
        );
    }
}

#[test]
fn intact_dead_wood_still_carries_snow() {
    let mut s = clock(4. / 3., true);
    advance(&mut s, 60);
    s.set_plant_conditions(0, [0; 2]);
    for _ in 0..260 {
        s.advance_plants(crate::grass::PLANT_INTERVAL);
    }
    let tree = s.evergreen().unwrap();
    assert!(tree.wood.iter().all(|b| !b.alive));
    s.preview_event(KIND);
    advance(&mut s, MELT);
    let snow = s.snow_state().unwrap();
    assert!(snow.peak_tree_load_kg > 0 && snow.shed > 0);
    assert!(s.evergreen().unwrap().wood.iter().all(|b| !b.alive));
    s.preview_event(Event::ColorCycle);
    check(s.snow_state().unwrap());
    assert_eq!(s.evergreen().unwrap().imported, tree.imported);
}

#[test]
fn deep_snowpack_builds_strictly_from_landed_clumps_and_melts_cleanly() {
    for tree in [false, true] {
        let mut s = clock_with_amount(800. / 480., tree, ClockSnowAmount::Deep);
        let layout = Layout::new(800. / 480.);
        s.preview_event(KIND);
        assert_eq!(s.event_kind(), Some(KIND));

        // Before any flake has had time to reach the floor, the snowpack stays
        // strictly at zero height — nothing rises on a scripted timer.
        advance(&mut s, 20);
        {
            let (snow, _) = active(&mut s);
            let pack = snow.snowpack.as_ref().expect("deep snowpack active");
            assert_eq!(pack.packed_units, 0, "tree={tree}: packed too early");
            assert_eq!(
                pack.max_height(),
                0.0,
                "tree={tree}: height rose before flakes landed"
            );
            assert_eq!(pack.total_area(), 0.0);
        }

        // Advance through the blizzard and Act 2 snowman build into the calm showcase.
        advance(&mut s, DEEP_MELT - 20 - 40);
        let showcase = s.snow_state().unwrap();
        assert!(showcase.deep_drift, "tree={tree}: expected deep snowpack");
        {
            let (snow, world) = active(&mut s);
            let pack = snow.snowpack.as_ref().unwrap();
            assert!(
                pack.packed_units > 700,
                "tree={tree}: expected hundreds of packed clumps, got {}",
                pack.packed_units
            );
            // Granular packing, carving & relaxation strictly conserve total packed area.
            let expected_area = pack.packed_units as f32 * PACK_AREA;
            assert!(
                (pack.total_area() - expected_area).abs() < 0.05,
                "tree={tree}: area mismatch total={} expected={expected_area}",
                pack.total_area()
            );
            // Adjacent settled columns respect the dry angle of repose.
            let max_step = pack.dx * REPOSE_SLOPE + 0.35;
            for pair in pack.heights.windows(2) {
                assert!(
                    (pair[0] - pair[1]).abs() <= max_step,
                    "tree={tree}: slope exceeded repose: {:?} (max {max_step:.2})",
                    pair
                );
            }
            // Genuine wind-drifted relief (not a flat uniform rectangle).
            let min_h = pack.heights.iter().copied().fold(f32::INFINITY, f32::min);
            let max_h = pack.max_height();
            assert!(
                max_h - min_h > 3.0,
                "tree={tree}: expected natural drift relief, min={min_h:.2} max={max_h:.2}"
            );
            assert!(
                world
                    .entity_ids()
                    .any(|id| SNOW_DRIFT.contains(&id.value())),
                "tree={tree}: snowpack collider missing"
            );
            // Pixel-art solid snowman stands squarely stacked with exact carved snow
            // mass AND exact conserved cross-sectional area (`B5`).
            let snowman = snow.snowman.as_ref().expect("Act 2 snowman built");
            assert_eq!(snowman.placed_tier_count(), SNOWMAN_TIERS, "tree={tree}");
            assert_eq!(
                snowman.total_micro_units(),
                snowman::TOTAL_SNOWMAN_UNITS as u64 * UNIT,
                "tree={tree}"
            );
            let combined_units = pack.packed_units + snowman::TOTAL_SNOWMAN_UNITS;
            let combined_area = pack.total_area() + snowman.total_area();
            let want_combined_area = combined_units as f32 * PACK_AREA;
            assert!(
                (combined_area - want_combined_area).abs() < 0.05,
                "tree={tree}: combined area mismatch total={combined_area:.4} want={want_combined_area:.4}"
            );
            assert!(snowman.hat_placed, "tree={tree}: crow should place hat");
            let base = snowman.tiers[0].unwrap();
            let torso = snowman.tiers[1].unwrap();
            let head = snowman.tiers[2].unwrap();
            for tier in [base, torso, head] {
                let mass = world.body_mass(tier.body).unwrap();
                let want = tier.micro_units as f32 / 1e6;
                assert!(
                    (mass - want).abs() < 1e-3,
                    "tree={tree} tier {}: mass={mass:.4} want={want:.4}",
                    tier.index
                );
            }
            let gap_01 = (torso.position.y - torso.half.y) - (base.position.y + base.half.y);
            let gap_12 = (head.position.y - head.half.y) - (torso.position.y + torso.half.y);
            assert!(
                gap_01.abs() < 0.20 && gap_12.abs() < 0.20,
                "tree={tree}: snowman gap_01={gap_01:.3} gap_12={gap_12:.3}"
            );
            assert!(
                (torso.position.x - base.position.x).abs() < 0.45
                    && (head.position.x - torso.position.x).abs() < 0.45,
                "tree={tree}: snowman misaligned base={:?} torso={:?} head={:?}",
                base.position,
                torso.position,
                head.position
            );
        }
        // Floor sits 16.36 m below digit bottom (-18 m) and 34.36 m below digit
        // midpoint (0 m); packed drifts should genuinely pile up into the digits.
        let crest_y = layout.floor_y + showcase.peak_drift_milli as f32 / 1000.0;
        let digit_bottom = layout.face_origin.y;
        assert!(
            crest_y > digit_bottom + 7.0,
            "tree={tree}: expected packed drift crest ({crest_y:.2} m) well into digits (bottom {digit_bottom:.2} m)"
        );
        // Frame renders cleanly without panicking.
        let frame = ClockScenario::render_frame(&s);
        assert!(!frame.layers.is_empty());

        // Step to the end of melting and verify zero frozen snow or snowman bodies remain.
        advance(&mut s, DEEP_DRAIN - (DEEP_MELT - 40));
        let melted = s.snow_state().unwrap();
        assert!(melted.melted > 0, "tree={tree}: {melted:?}");
        assert_eq!(
            melted.frozen, 0,
            "tree={tree}: leftover frozen snow at drain start"
        );
        {
            let (snow, world) = active(&mut s);
            assert_eq!(
                snow.snowman.as_ref().map_or(0, Snowman::placed_tier_count),
                0
            );
            assert!(
                !world.entity_ids().any(|id| SNOWMAN.contains(&id.value())),
                "tree={tree}: snowman bodies remained after melt"
            );
        }

        // Finish draining and clearing.
        advance(&mut s, DEEP_TICKS - DEEP_DRAIN);
        let end = s.snow_state().unwrap();
        assert!(end.finished && !end.interrupted, "tree={tree}: {end:?}");
        assert_eq!((end.frozen, end.pooled, end.in_flight), (0, 0, 0));
        assert!(end.melted > 0 && end.drained > 0, "tree={tree}: {end:?}");
        if let Some(world) = s.arena.world() {
            assert!(
                !world.entity_ids().any(|id| {
                    SNOW.contains(&id.value())
                        || SNOW_DRIFT.contains(&id.value())
                        || SNOWMAN.contains(&id.value())
                }),
                "tree={tree}: leftover snow bodies after deep storm"
            );
        }
        if tree {
            let after_tree = s
                .evergreen()
                .expect("resident evergreen survives deep storm");
            assert!(
                after_tree.anchors.len() >= 10 && after_tree.breaks <= 4,
                "tree lost too many branches in deep storm: anchors={} breaks={}",
                after_tree.anchors.len(),
                after_tree.breaks
            );
        }
    }
}

#[test]
fn deep_snowpack_interrupted_cleanup_leaves_zero_bodies_and_conserves_mass() {
    let mut s = clock_with_amount(4. / 3., true, ClockSnowAmount::Deep);
    s.preview_event(KIND);
    advance(&mut s, DEEP_FALL + 60);
    assert!(s.snow_state().unwrap().peak_drift_milli > 5_000);
    s.preview_event(Event::ColorCycle);
    let end = s.snow_state().unwrap();
    check(end);
    assert!(end.finished && end.interrupted && end.reclaimed_snow > 0);
    assert_eq!(end.frozen, 0);
    let world = s.arena.world().unwrap();
    assert!(!world.entity_ids().any(|id| {
        SNOW.contains(&id.value())
            || SNOW_DRIFT.contains(&id.value())
            || SNOWMAN.contains(&id.value())
    }));
}

#[test]
fn tanks_can_replace_deep_snow_but_must_leave_room_for_residents() {
    use crate::{arena::Unavailable, arena_fixture::FixtureBall, events::tanks};

    let aspect = 1.85;
    let layout = Layout::new(aspect);
    let mut s = clock_with_amount(aspect, false, ClockSnowAmount::Deep);
    s.preview_event(KIND);
    advance(&mut s, DEEP_FALL);

    // The drift occupies the hills, but only the resident ball will still
    // be there when the tanks arrive.
    let seed = s.schedule.next_seed(Event::Tanks);
    assert!(tanks::placement(layout, s.arena.world(), Some(seed)).is_none());
    let fixture = s
        .admit_arena_fixture(&[FixtureBall {
            position: Vec2::new(0.0, layout.floor_y + 10.0),
            velocity: Vec2::ZERO,
        }])
        .unwrap();
    assert_eq!(
        s.event_blocked_by_arena(Event::Tanks),
        Some(Unavailable::Placement)
    );
    s.preview_event(Event::Tanks);
    assert_eq!(s.event_kind(), Some(KIND));

    assert!(s.remove_arena_fixture(fixture));
    assert_eq!(s.event_refusal(Event::Tanks), None);
    s.preview_event(Event::Tanks);
    assert_eq!(s.event_kind(), Some(Event::Tanks));
    assert!(s.snow_state().unwrap().interrupted);
}

#[test]
fn snowman_is_solid_physics_across_layouts_and_conserves_mass_when_bumped_or_interrupted() {
    // 1. Mid-roll interruption preserves exact mass conservation with zero leaked bodies.
    let mut mid = clock_with_amount(4. / 3., false, ClockSnowAmount::Deep);
    mid.preview_event(KIND);
    advance(&mut mid, DEEP_FALL + 240);
    {
        let (snow, _) = active(&mut mid);
        let sm = snow.snowman.as_ref().expect("snowman rolling");
        assert!(sm.rolling.is_some(), "expected duck rolling base snowball");
        assert!(sm.total_micro_units() > 0);
    }
    mid.preview_event(Event::ColorCycle);
    let end = mid.snow_state().unwrap();
    check(end);
    assert!(end.finished && end.interrupted && end.reclaimed_snow > 0);
    assert_eq!(end.frozen, 0);
    if let Some(world) = mid.arena.world() {
        assert!(!world.entity_ids().any(|id| {
            SNOW.contains(&id.value())
                || SNOW_DRIFT.contains(&id.value())
                || SNOWMAN.contains(&id.value())
        }));
    }

    // 2. Solid physics on 16:9 widescreen (including resident evergreens):
    //    all 3 tiers stack upright and aligned on the compacted pad, bumping
    //    the finished head tier knocks it off physically, and all 3 tiers
    //    still melt cleanly with exact mass conservation.
    let mut bump = clock_with_amount(16. / 9., true, ClockSnowAmount::Deep);
    bump.preview_event(KIND);
    advance(&mut bump, DEEP_MELT - 50);
    let before_head_x = {
        let (snow, world) = active(&mut bump);
        let sm = snow.snowman.as_ref().expect("snowman standing");
        assert_eq!(sm.placed_tier_count(), SNOWMAN_TIERS);
        let base = sm.tiers[0].unwrap();
        let torso = sm.tiers[1].unwrap();
        let head = sm.tiers[2].unwrap();
        for tier in [base, torso, head] {
            assert!(
                tier.angle.abs() < 0.15,
                "16:9 snowman tier {} tilted: angle={:.3} rad",
                tier.index,
                tier.angle
            );
        }
        assert!(
            (torso.position.x - base.position.x).abs() < 0.45
                && (head.position.x - torso.position.x).abs() < 0.45
                && torso.position.y > base.position.y
                && head.position.y > torso.position.y,
            "16:9 snowman did not stay stacked upright: base={:?} torso={:?} head={:?}",
            base.position,
            torso.position,
            head.position
        );
        world.apply_velocity_delta(head.body, Vec2::new(9.5, 2.5), true);
        head.position.x
    };
    advance(&mut bump, 35);
    {
        let (snow, _) = active(&mut bump);
        let head = snow.snowman.as_ref().unwrap().tiers[2].unwrap();
        assert!(
            (head.position.x - before_head_x).abs() > 1.0,
            "solid snowman head did not move after impulse: before={before_head_x:.2} after={:.2}",
            head.position.x
        );
    }
    advance(&mut bump, DEEP_TICKS - (DEEP_MELT - 15));
    let done = bump.snow_state().unwrap();
    check(done);
    assert!(done.finished && !done.interrupted && done.frozen == 0 && done.drained > 0);
}

#[test]
fn snowpack_does_not_block_player_duck_ledge_catches() {
    // Regression for B1: Deep Snow snowpack colliders (`SNOW_CATCH_COLLISION`)
    // must not obstruct a player duck's ledge clearance casts.
    let mut s = clock_with_amount(800. / 480., false, ClockSnowAmount::Deep);
    s.preview_event(KIND);
    advance(&mut s, 1800);
    ClockScenario::step(
        &mut s,
        &[ClockAction::toggle_player_duck(1)],
        Duration::ZERO,
    );
    let (session_id, player) = s.player_duck_session().expect("player duck session active");
    advance(&mut s, 36);
    let d = s.duck_visit.as_ref().expect("player duck admitted");
    let (direction, width, radius) = (d.direction, d.width, d.radius);
    let mut obstructed = 0u32;
    let mut caught = 0u32;
    for _ in 0..65 {
        let dd = s.player_duck_state().unwrap().duck;
        let x = dd.position_milli.unwrap()[0] as f32 / 1000. * direction + width * 0.5;
        let move_milli = if x > radius * 5.6 {
            (-direction * 300.) as i16
        } else {
            0
        };
        let jump = if dd.jumps == 0 { dd.grounded } else { true };
        let input = crate::ClockDuckInput {
            session_id,
            player,
            move_milli,
            jump,
            run: false,
            dive: false,
        };
        ClockScenario::step(&mut s, &[ClockAction::player_duck_input(input)], FRAME);
        let dd = s.player_duck_state().unwrap().duck;
        if dd.ledge.reason == Some(engine_common::ClockDuckLedgeReason::Obstructed) {
            obstructed += 1;
        }
        caught = dd.ledge.catches;
        if caught > 0 {
            break;
        }
    }
    assert_eq!(
        obstructed, 0,
        "snowpack drift collider obstructed player ledge catch"
    );
    assert!(
        caught > 0,
        "player duck failed to catch entrance flap ledge while Deep Snow drift collider was present"
    );
}

#[test]
fn deep_snowpack_respects_open_pits_and_ignores_elevated_crow_perches() {
    // Regression for B2 & B4:
    // 1) Over Duck-course pits across multiple seeds (including edge-straddling
    //    seed 123), NO supported snowpack column's full [col_left, col_right]
    //    interval may extend into any open pit, and falling flakes exit cleanly.
    for seed in [9u64, 123, 17, 42, 77] {
        let mut s = ClockScenario::init(
            ClockConfig {
                aspect_ratio: 800. / 480.,
                event_profile: ClockEventProfile::Off,
                snow_amount: ClockSnowAmount::Deep,
                ..Default::default()
            },
            seed,
        );
        read(&mut s, 34);
        s.preview_event(Event::Duck);
        advance(&mut s, 90);
        s.preview_event(KIND);
        let floor_slabs: Vec<(f32, f32)> = {
            let visit = s.duck_visit.as_ref().expect("duck visit active");
            let geom = CourseGeometry::from_terrain(&visit.terrain);
            let floor_y = geom.layout.floor_y;
            let mut spans: Vec<(f32, f32)> = geom
                .slabs()
                .into_iter()
                .filter(|&(_min, max)| (max.y - floor_y).abs() < 0.25)
                .map(|(min, max)| (min.x, max.x))
                .collect();
            spans.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut merged: Vec<(f32, f32)> = Vec::new();
            for (a, b) in spans {
                if let Some(last) = merged.last_mut()
                    && a <= last.1 + 1e-3
                {
                    last.1 = last.1.max(b);
                } else {
                    merged.push((a, b));
                }
            }
            merged
        };
        let steps = if seed == 9 || seed == 123 {
            DEEP_FALL
        } else {
            180
        };
        advance(&mut s, steps);
        {
            let (snow, _) = active(&mut s);
            let pack = snow.snowpack.as_ref().unwrap();
            let mut saw_unsupported = false;
            for col in 0..PACK_COLUMNS {
                let col_left = pack.left + col as f32 * pack.dx;
                let col_right = col_left + pack.dx;
                if pack.supported[col] {
                    // Every supported column's ENTIRE width [col_left, col_right]
                    // must lie inside a continuous floor-height terrain slab (zero overhang).
                    let covered = floor_slabs
                        .iter()
                        .any(|&(a, b)| a <= col_left + 1e-3 && b >= col_right - 1e-3);
                    assert!(
                        covered,
                        "seed={seed}: supported column {col} [{col_left:.3}, {col_right:.3}] overhangs floor slabs {floor_slabs:?}"
                    );
                } else {
                    saw_unsupported = true;
                    assert_eq!(
                        pack.heights[col], 0.0,
                        "seed={seed}: unsupported column {col} accumulated snowpack"
                    );
                }
            }
            assert!(
                saw_unsupported,
                "seed={seed}: expected pit/raised obstacle to produce unsupported columns"
            );
        }
        if seed == 9 {
            assert!(
                s.snow_state().unwrap().exited > 0,
                "expected flakes falling through open Duck pit to record exits"
            );
        }
    }

    // 2) With a visiting Crow during Deep Snow, foreground flakes never catch
    //    on elevated crow perches and never teleport from perches into the
    //    ground snowpack (B3 & B4).
    let mut c = clock_with_amount(800. / 480., true, ClockSnowAmount::Deep);
    c.preview_event(Event::Crow);
    advance(&mut c, 120);
    c.preview_event(KIND);
    let mut prev_packed = 0usize;
    for _ in 0..600 {
        ClockScenario::step(&mut c, &[], FRAME);
        let (snow, _world) = active(&mut c);
        let pack = snow.snowpack.as_ref().unwrap();
        // Foreground flakes (`FLAKE_FORE`) must never claim phantom digit or
        // evergreen tree support from solver-disabled contacts or perches (B3 & B4).
        for f in &snow.flakes {
            if f.foreground {
                assert_ne!(
                    f.support,
                    Support::Digit,
                    "foreground flake claimed phantom digit/perch support at {:?}",
                    f.position
                );
                assert_ne!(
                    f.support,
                    Support::Tree,
                    "foreground flake claimed phantom tree support at {:?}",
                    f.position
                );
            }
        }
        // Only near-floor flakes may consolidate into the snowpack (B4).
        if pack.packed_units > prev_packed {
            assert!(
                pack.max_height() < 25.0,
                "snowpack height spiked unexpectedly"
            );
            prev_packed = pack.packed_units;
        }
    }
    advance(&mut c, DEEP_TICKS - 600);
    check(c.snow_state().unwrap());

    // 3) Falling drain terrain leased through an active duck visit (including
    //    wide aspect 2.5 where edge columns straddle the drain lip): NO
    //    supported snowpack column may overhang (-drain_half, +drain_half).
    for aspect in [800. / 480., 2.5] {
        let mut f = clock_with_amount(aspect, false, ClockSnowAmount::Deep);
        f.preview_event(Event::Falling);
        for _ in 0..30 {
            ClockScenario::step(&mut f, &[], FRAME);
        }
        ClockScenario::step(
            &mut f,
            &[ClockAction::toggle_player_duck(1)],
            Duration::ZERO,
        );
        advance(&mut f, 30);
        f.preview_event(KIND);
        let drain_half = active(&mut f).0.layout.drain_half_width();
        advance(&mut f, 600);
        {
            let (snow, _) = active(&mut f);
            let pack = snow.snowpack.as_ref().unwrap();
            let center_col = pack.column_for_x(0.0);
            assert!(
                !pack.supported[center_col],
                "aspect={aspect}: center drain column {center_col} should be unsupported"
            );
            for col in 0..PACK_COLUMNS {
                let col_left = pack.left + col as f32 * pack.dx;
                let col_right = col_left + pack.dx;
                if col_right > -drain_half + 1e-3 && col_left < drain_half - 1e-3 {
                    assert!(
                        !pack.supported[col],
                        "aspect={aspect}: column {col} [{col_left:.3}, {col_right:.3}] overhangs Falling drain [-{drain_half:.3}, {drain_half:.3}]"
                    );
                }
                if !pack.supported[col] {
                    assert_eq!(
                        pack.heights[col], 0.0,
                        "aspect={aspect}: unsupported drain column {col} accumulated snowpack"
                    );
                }
            }
        }
    }
}

/// Exact separating-axis overlap test between an axis-aligned rectangle
/// `(min, max)` and an oriented box `(center, half, angle)`.
fn aabb_overlaps_obb(a_min: Vec2, a_max: Vec2, center: Vec2, half: Vec2, angle: f32) -> bool {
    let a_center = (a_min + a_max) * 0.5;
    let a_half = (a_max - a_min) * 0.5;
    let d = center - a_center;
    let u = Vec2::X.rotate_radians(angle);
    let v = Vec2::Y.rotate_radians(angle);
    let axes = [Vec2::X, Vec2::Y, u, v];
    for axis in axes {
        let ra = a_half.x * axis.x.abs() + a_half.y * axis.y.abs();
        let rb = half.x * u.dot(axis).abs() + half.y * v.dot(axis).abs();
        if d.dot(axis).abs() >= ra + rb - 1e-4 {
            return false;
        }
    }
    true
}

#[test]
fn late_crow_perches_do_not_split_solid_snowman() {
    for (aspect, minute) in [(800.0 / 480.0, 34u8), (4.0, 44u8)] {
        let mut s = ClockScenario::init(
            ClockConfig {
                aspect_ratio: aspect,
                event_profile: ClockEventProfile::Off,
                snow_amount: ClockSnowAmount::Deep,
                ..Default::default()
            },
            9,
        );
        let mut settings = s.settings();
        settings.fonts.selected = engine_common::ClockFont::Serif;
        ClockScenario::step(&mut s, &[ClockAction::configure(settings)], Duration::ZERO);
        read(&mut s, minute);
        s.preview_event(KIND);
        advance(&mut s, 2380);
        let before_head = {
            let (snow, _) = active(&mut s);
            let sm = snow
                .snowman
                .as_ref()
                .expect("snowman built before tick 2380");
            assert_eq!(sm.placed_tier_count(), SNOWMAN_TIERS);
            sm.tiers[2].unwrap().position
        };
        s.preview_event(Event::Crow);
        advance(&mut s, DEEP_MELT - 2380 - 10);
        {
            let (snow, _) = active(&mut s);
            let sm = snow.snowman.as_ref().unwrap();
            assert_eq!(sm.placed_tier_count(), SNOWMAN_TIERS);
            let base = sm.tiers[0].unwrap();
            let torso = sm.tiers[1].unwrap();
            let head = sm.tiers[2].unwrap();
            let gap_01 =
                ((torso.position.y - torso.half.y) - (base.position.y + base.half.y)).abs();
            let gap_12 =
                ((head.position.y - head.half.y) - (torso.position.y + torso.half.y)).abs();
            assert!(
                gap_01 < 0.25 && gap_12 < 0.25,
                "aspect={aspect}: Crow perches split snowman tiers (gap_01={gap_01:.3}, gap_12={gap_12:.3})"
            );
            let head_shift = (head.position - before_head).length();
            assert!(
                head_shift < 0.8 && head.angle.abs() < 0.2,
                "aspect={aspect}: Crow perches displaced/toppled snowman head (shift={head_shift:.3} m, angle={:.3} rad)",
                head.angle
            );
        }
        advance(&mut s, DEEP_TICKS - (DEEP_MELT - 10));
        check(s.snow_state().unwrap());
    }
}

#[test]
fn snowman_melt_caps_to_one_row_per_step_under_capacity_and_emits_in_removed_row() {
    // 1) Capacity recovery (B7 blocking): saturate the real WaterWorld's parcel
    //    slots right before DEEP_MELT and verify recovery removes strictly at
    //    most ONE row per step across the entire snowman (never multi-row bursts).
    let mut s = clock_with_amount(800. / 480., false, ClockSnowAmount::Deep);
    s.preview_event(KIND);
    advance(&mut s, DEEP_MELT);
    let initial_rows = {
        let (snow, _) = active(&mut s);
        let floor_y = snow.layout.floor_y;
        let top_y = snow.layout.canopy_y - 2.0;
        let sm = snow.snowman.as_ref().unwrap();
        let rows = sm.total_visible_rows();
        assert_eq!(rows, 22);
        let mut injected = 0usize;
        for i in 0..WATER_LIMIT {
            let x = snow.layout.bounds_min.x + 6.0 + (i % 40) as f32 * 2.0;
            let y = (top_y - (i / 40) as f32 * 0.8).max(floor_y + 10.0);
            if snow
                .water
                .add_falling(Parcel {
                    position: Vec2::new(x, y),
                    velocity: Vec2::new(0.0, 2.0),
                    volume: 0.001,
                    duration: 0.09,
                    horizontal_bounds: None,
                })
                .is_ok()
            {
                injected += 1;
            }
        }
        assert!(injected > 300, "failed to saturate water parcel slots");
        rows
    };
    let mut prev_rows = initial_rows;
    for step_idx in 0..(DEEP_DRAIN - DEEP_MELT) {
        ClockScenario::step(&mut s, &[], FRAME);
        let (snow, _) = active(&mut s);
        let cur_rows = snow.snowman.as_ref().unwrap().total_visible_rows();
        assert!(
            prev_rows.saturating_sub(cur_rows) <= 1,
            "capacity recovery melted {} rows in one tick at melt+{step_idx} ({prev_rows} -> {cur_rows})",
            prev_rows.saturating_sub(cur_rows)
        );
        prev_rows = cur_rows;
    }
    assert_eq!(prev_rows, 0, "snowman should still finish melting cleanly");
    assert!(
        s.snow_state().unwrap().deferred > 0,
        "expected capacity-deferred melt attempts during saturation"
    );

    // 2) Tier-local emission coordinates (B7 non-blocking): verify emitted melt
    //    parcels lie strictly inside the removed top row in tier-local space
    //    even for a final 1-row Base resting on the floor AND an inverted tier.
    let mut local_test = clock_with_amount(0.25, false, ClockSnowAmount::Deep);
    local_test.preview_event(KIND);
    advance(&mut local_test, DEEP_MELT);
    let floor_y = active(&mut local_test).0.layout.floor_y;
    for angle in [0.0_f32, std::f32::consts::PI] {
        let (snow, world) = active(&mut local_test);
        let sm = snow.snowman.as_mut().unwrap();
        // Keep only Base with 1 row (upright) or 4 rows (inverted) resting on floor.
        for idx in [1usize, 2] {
            if let Some(t) = sm.tiers[idx].take() {
                let _ = world.remove_entity(t.body.entity);
            }
        }
        let rows = if angle == 0.0 { 1 } else { 4 };
        let half = snowman::TIER_SPECS[0].half_for_rows(rows);
        let base = sm.tiers[0].as_mut().unwrap();
        let pos = Vec2::new(base.position.x, floor_y + half.y);
        base.visible_rows = rows;
        base.half = half;
        base.position = pos;
        base.angle = angle;
        base.micro_units = rows as u64 * snowman::TIER_SPECS[0].row_micro_units();
        let before_parcels = snow.water.parcels().len();
        let mut deferred = 0u64;
        sm.step_melt(
            DEEP_DRAIN - 60,
            DEEP_MELT,
            DEEP_DRAIN - 60,
            world,
            &mut snow.water,
            &mut snow.rng,
            &mut deferred,
        );
        assert_eq!(deferred, 0);
        assert_eq!(snow.water.parcels().len(), before_parcels + 1);
        let emitted = snow.water.parcels().last().unwrap().position;
        let local = (emitted - pos).rotate_radians(-angle);
        assert!(
            local.x.abs() <= half.x + 1e-4,
            "angle={angle:.2}: emitted parcel x={:.3} outside tier half_x={:.3}",
            local.x,
            half.x
        );
        assert!(
            local.y >= half.y - snowman::PIXEL - 1e-4 && local.y <= half.y + 1e-4,
            "angle={angle:.2}: emitted parcel local.y={:.3} outside removed row [{:.3}, {:.3}] (world={emitted:?}, floor_y={floor_y:.3})",
            local.y,
            half.y - snowman::PIXEL,
            half.y
        );
        // Re-seed a fresh clock for the second angle case.
        local_test = clock_with_amount(0.25, false, ClockSnowAmount::Deep);
        local_test.preview_event(KIND);
        advance(&mut local_test, DEEP_MELT);
    }
}

#[test]
fn snowman_suppression_row_melt_and_continuous_builder_choreography() {
    // 1. B6 — Player duck joining mid-roll drops rolling snow back to pack and
    //    prevents invisible tier/hat construction.
    let mut sup = clock_with_amount(800. / 480., false, ClockSnowAmount::Deep);
    sup.preview_event(KIND);
    advance(&mut sup, DEEP_FALL + 240);
    let (before_units, before_area) = {
        let (snow, _) = active(&mut sup);
        let pack = snow.snowpack.as_ref().unwrap();
        let sm = snow.snowman.as_ref().unwrap();
        assert!(sm.rolling.is_some());
        (
            pack.packed_units * snowman::CELLS_PER_UNIT
                + (sm.total_micro_units() / snowman::CELL_MICRO_UNITS) as usize,
            pack.total_area() + sm.total_area(),
        )
    };
    ClockScenario::step(
        &mut sup,
        &[ClockAction::toggle_player_duck(1)],
        Duration::ZERO,
    );
    ClockScenario::step(&mut sup, &[], FRAME);
    {
        let (snow, _) = active(&mut sup);
        let pack = snow.snowpack.as_ref().unwrap();
        let sm = snow.snowman.as_ref().unwrap();
        assert!(sm.duck_suppressed);
        assert!(
            sm.rolling.is_none(),
            "rolling snow must return immediately on suppression"
        );
        assert_eq!(sm.placed_tier_count(), 0);
        let after_units = pack.packed_units * snowman::CELLS_PER_UNIT;
        assert_eq!(after_units, before_units);
        assert!((pack.total_area() - before_area).abs() < 0.05);
    }
    // Advancing to melt start must not invisibly build tiers or place the hat.
    advance(&mut sup, DEEP_MELT - (DEEP_FALL + 241) - 10);
    {
        let (snow, _) = active(&mut sup);
        let sm = snow.snowman.as_ref().unwrap();
        assert_eq!(
            sm.placed_tier_count(),
            0,
            "tiers built invisibly while suppressed"
        );
        assert!(!sm.hat_placed, "hat placed invisibly while suppressed");
    }

    // 2. B7 & N1 — Full build + row-by-row melt: continuous duck motion (zero
    //    teleports, zero rendered-silhouette overlap with DoorPanel or Base),
    //    strict 1-row aggregate melt transitions with preserved lower face.
    let mut s = clock_with_amount(800. / 480., false, ClockSnowAmount::Deep);
    s.preview_event(KIND);
    advance(&mut s, DEEP_FALL);
    let mut prev_duck_pos: Option<Vec2> = None;
    for build_step in 0..(DEEP_MELT - DEEP_FALL) {
        ClockScenario::step(&mut s, &[], FRAME);
        let (snow, _) = active(&mut s);
        let sm = snow.snowman.as_ref().unwrap();
        if sm.duck.present {
            if let Some(prev) = prev_duck_pos {
                let step_dx = (sm.duck.position.x - prev.x).abs();
                assert!(
                    step_dx < 1.2,
                    "builder duck teleported {step_dx:.2} m in one tick at build+{build_step}"
                );
            }
            let rects = crate::render::duck_silhouette_rects(
                sm.duck.position,
                DUCK_RADIUS,
                sm.duck.facing,
                sm.duck.stride,
                sm.duck.lean,
                sm.duck.hop,
            );
            if let Some(door) = sm.door() {
                for &(rmin, rmax) in &rects {
                    assert!(
                        !aabb_overlaps_obb(
                            rmin,
                            rmax,
                            door.center(),
                            door.half_extents(),
                            door.angle
                        ),
                        "build+{build_step}: duck pixel [{rmin:?}, {rmax:?}] overlapped door (angle={:.3}, open={:.2})",
                        door.angle,
                        sm.door_open
                    );
                }
            }
            if let Some(base) = sm.tiers[0] {
                for &(rmin, rmax) in &rects {
                    assert!(
                        !aabb_overlaps_obb(rmin, rmax, base.position, base.half, base.angle),
                        "build+{build_step}: duck pixel [{rmin:?}, {rmax:?}] overlapped Base (pos={:?}, half={:?}, lean={:.2})",
                        base.position,
                        base.half,
                        sm.duck.lean
                    );
                }
            }
            prev_duck_pos = Some(sm.duck.position);
        } else {
            prev_duck_pos = None;
        }
    }
    // Track every melt tick from the very first melt step: aggregate snowman
    // rows must drop by at most 1 per tick and keep each tier's lower face flush.
    let mut prev_total_rows = 22usize;
    let mut prev_rows = [8usize, 8, 6];
    let mut prev_bottom = [0.0_f32; 3];
    let mut init = false;
    for melt_step in 0..(DEEP_DRAIN - DEEP_MELT) {
        ClockScenario::step(&mut s, &[], FRAME);
        let (snow, _) = active(&mut s);
        let sm = snow.snowman.as_ref().unwrap();
        let cur_total = sm.total_visible_rows();
        assert!(
            prev_total_rows.saturating_sub(cur_total) <= 1,
            "melt+{melt_step}: aggregate snowman rows dropped {} -> {}",
            prev_total_rows,
            cur_total
        );
        prev_total_rows = cur_total;
        for idx in 0..SNOWMAN_TIERS {
            let cur_rows = sm.tiers[idx].map_or(0, |t| t.visible_rows);
            let cur_bottom = sm.tiers[idx].map_or(0.0, |t| t.position.y - t.half.y);
            if init {
                assert!(
                    prev_rows[idx].saturating_sub(cur_rows) <= 1,
                    "tier {idx} skipped rows during melt: {} -> {}",
                    prev_rows[idx],
                    cur_rows
                );
                if cur_rows > 0 && cur_rows + 1 == prev_rows[idx] {
                    assert!(
                        (cur_bottom - prev_bottom[idx]).abs() < 0.25,
                        "tier {idx} lower face jumped on row melt: {:.3} -> {:.3}",
                        prev_bottom[idx],
                        cur_bottom
                    );
                }
            }
            prev_rows[idx] = cur_rows;
            prev_bottom[idx] = cur_bottom;
        }
        init = true;
    }
    advance(&mut s, DEEP_TICKS - DEEP_DRAIN);
    check(s.snow_state().unwrap());
}

#[test]
fn varied_snow_mixes_flurry_and_deep_and_favors_deep_in_december() {
    let mut dec_deep = 0usize;
    let mut other_deep = 0usize;
    for seed in 0..200u64 {
        if choose_deep(&Start::Snow, ClockSnowAmount::Varied, seed, true) {
            dec_deep += 1;
        }
        if choose_deep(&Start::Snow, ClockSnowAmount::Varied, seed, false) {
            other_deep += 1;
        }
    }
    assert!(dec_deep > 80 && dec_deep < 140, "dec_deep={dec_deep}");
    assert!(
        other_deep > 35 && other_deep < 85,
        "other_deep={other_deep}"
    );
    assert!(dec_deep > other_deep);
    assert!(!choose_deep(
        &Start::Resident,
        ClockSnowAmount::Deep,
        0,
        true
    ));
}

#[test]
fn snow_duration_reports_latched_storm_length_and_allows_evergreen_replacement() {
    let flurry = clock_with_amount(800. / 480., false, ClockSnowAmount::Flurry);
    assert_eq!(flurry.event_duration_ticks(KIND), TICKS);

    let varied = clock_with_amount(800. / 480., false, ClockSnowAmount::Varied);
    assert_eq!(varied.event_duration_ticks(KIND), DEEP_TICKS);

    let mut deep = clock_with_amount(800. / 480., false, ClockSnowAmount::Deep);
    assert_eq!(deep.event_duration_ticks(KIND), DEEP_TICKS);
    deep.preview_event(KIND);
    assert_eq!(deep.event_duration_ticks(KIND), DEEP_TICKS);
    advance(&mut deep, 1200);
    // Outgoing deep snowpack must not block Evergreen placement when replacing Snow.
    assert_eq!(deep.event_blocked_by_arena(Event::Evergreen), None);
    assert!(deep.event_refusal(Event::Evergreen).is_none());

    // Cumulative thaw spreads even a small snowpack across the full melt window.
    let (snow, world) = active(&mut deep);
    let pack = snow.snowpack.as_mut().unwrap();
    pack.area = [0.0; PACK_COLUMNS];
    pack.heights = [0.0; PACK_COLUMNS];
    pack.packed_units = 0;
    pack.thaw_start_packed = 0;
    for i in 0..100 {
        pack.deposit(pack.column_center_x(i % PACK_COLUMNS), PACK_AREA);
    }
    snow.flakes.clear();
    snow.tick = DEEP_MELT;
    for _ in 0..((DEEP_DRAIN - DEEP_MELT) / 2) {
        snow.melt(world);
        snow.tick += 1;
    }
    let mid_packed = snow.snowpack.as_ref().unwrap().packed_units;
    assert!(
        (35..=65).contains(&mid_packed),
        "small snowpack exhausted unevenly at midpoint: {mid_packed}/100"
    );
}

#[test]
fn portrait_snowman_foundation_pad_stays_stable_until_thaw() {
    // Regression for B8: once the snowman foundation pad is leveled, late
    // consolidation and snowpack relaxation must never abruptly grow the
    // occupied pad collider underneath resting tiers (including 1:4 portrait).
    let mut s = clock_with_amount(0.25, false, ClockSnowAmount::Deep);
    s.preview_event(KIND);
    advance(&mut s, DEEP_FALL);
    let mut locked_pad_heights: Option<((usize, usize), Vec<f32>)> = None;
    for step_idx in 0..(DEEP_MELT - DEEP_FALL) {
        advance(&mut s, 1);
        let (e, _) = active(&mut s);
        let pack = e.snowpack.as_ref().unwrap();
        let sm = e
            .snowman
            .as_ref()
            .expect("expected snowman on portrait crest");
        let pad = sm.pad_cols();
        let cur: Vec<f32> = (pad.0..=pad.1).map(|c| pack.heights[c]).collect();
        if let Some((prev_pad, prev_h)) = &locked_pad_heights {
            assert_eq!(*prev_pad, pad);
            for (c, (&a, &b)) in prev_h.iter().zip(&cur).enumerate() {
                assert!(
                    b <= a + 1e-4 && (a - b) <= 0.06,
                    "pad column {} jumped at build+{step_idx}: {a:.4} -> {b:.4}",
                    pad.0 + c
                );
            }
        }
        locked_pad_heights = Some((pad, cur));
    }
    let (e, _) = active(&mut s);
    let [Some(base), Some(torso), Some(head)] = e.snowman.as_ref().unwrap().tiers else {
        panic!("expected a complete snowman before thaw");
    };
    for (lower, upper) in [(torso, head), (base, torso)] {
        let top = lower.position + Vec2::Y.rotate_radians(lower.angle) * lower.half.y;
        let bottom = upper.position - Vec2::Y.rotate_radians(upper.angle) * upper.half.y;
        let gap = (top - bottom).length();
        assert!(
            gap <= snowman::PIXEL,
            "face centers separated by {gap:.3} m"
        );
    }
    advance(&mut s, DEEP_TICKS - DEEP_MELT);
    check(s.snow_state().unwrap());
}

#[test]
fn leased_bank_site_selection_leaves_room_for_rolling_and_counts_all_opportunities() {
    // Regression for N1 (leased Duck bank) and N5 (emission opportunity count).
    let mut s = ClockScenario::init(
        ClockConfig {
            aspect_ratio: 800. / 480.,
            event_profile: ClockEventProfile::Off,
            snow_amount: ClockSnowAmount::Deep,
            ..Default::default()
        },
        4,
    );
    read(&mut s, 34);
    s.preview_event(Event::Duck);
    advance(&mut s, 100);
    let toggle = |s: &mut ClockState| {
        ClockScenario::step(s, &[ClockAction::toggle_player_duck(1)], Duration::ZERO);
    };
    toggle(&mut s);
    s.preview_event(KIND);
    advance(&mut s, 45);
    toggle(&mut s);
    advance(&mut s, DEEP_FALL - 45);
    assert!(!s.has_duck_visit());
    let mut left = f32::INFINITY;
    let mut right = f32::NEG_INFINITY;
    let mut reached_crest = false;
    for _ in DEEP_FALL..DEEP_MELT {
        advance(&mut s, 1);
        let (e, _) = active(&mut s);
        let sm = e.snowman.as_ref().expect("a viable bank exists");
        if sm.rolling.is_some() && sm.duck.present {
            let p = sm.duck.position;
            left = left.min(p.x);
            right = right.max(p.x);
            reached_crest |= p.y >= e.snowpack.as_ref().unwrap().surface_y(p.x);
        }
        if sm.duck.present {
            let rects = crate::render::duck_silhouette_rects(
                sm.duck.position,
                DUCK_RADIUS,
                sm.duck.facing,
                sm.duck.stride,
                sm.duck.lean,
                sm.duck.hop,
            );
            if let Some(door) = sm.door() {
                for &(rmin, rmax) in &rects {
                    assert!(!aabb_overlaps_obb(
                        rmin,
                        rmax,
                        door.center(),
                        door.half_extents(),
                        door.angle
                    ));
                }
            }
            if let Some(base) = sm.tiers[0] {
                for &(rmin, rmax) in &rects {
                    assert!(!aabb_overlaps_obb(
                        rmin,
                        rmax,
                        base.position,
                        base.half,
                        base.angle
                    ));
                }
            }
        }
    }
    assert!(
        right - left > 3.0 && reached_crest,
        "builder during rolls: x range {left:.2}..{right:.2} m, reached_crest={reached_crest}"
    );

    // Regression for N5: every scheduled Deep Snow emission opportunity must
    // be accounted for as either emitted or throttled (`emitted + throttled == emit_cap`).
    let mut narrow = clock_with_amount(480. / 800., false, ClockSnowAmount::Deep);
    narrow.preview_event(KIND);
    advance(&mut narrow, DEEP_FALL);
    let (e, _) = active(&mut narrow);
    assert_eq!(
        e.stats.emitted as u64 + e.stats.throttled,
        e.timings.emit_cap as u64
    );

    // Regression for B8 (thaw transition on leased floors) & N1 (rolling starts
    // stay on the snowpack crest past the adaptive doorway ramp).
    let lease_for_deep_snow = |asp: f32, seed: u64, course: Event| -> ClockState {
        let mut s = ClockScenario::init(
            ClockConfig {
                aspect_ratio: asp,
                event_profile: ClockEventProfile::Off,
                snow_amount: ClockSnowAmount::Deep,
                ..Default::default()
            },
            seed,
        );
        read(&mut s, 34);
        let toggle = |s: &mut ClockState| {
            ClockScenario::step(s, &[ClockAction::toggle_player_duck(1)], Duration::ZERO)
        };
        s.preview_event(course);
        if course == Event::Falling {
            toggle(&mut s);
        }
        advance(&mut s, 100);
        if course == Event::Duck {
            toggle(&mut s);
        }
        assert!(s.player_duck_session().is_some());
        s.preview_event(KIND);
        advance(&mut s, 45);
        toggle(&mut s);
        advance(&mut s, DEEP_FALL - 45);
        assert!(!s.has_duck_visit());
        s
    };

    for (asp, seed, course) in [
        (0.25_f32, 9u64, Event::Duck),
        (0.25, 2, Event::Falling),
        (480. / 800., 2, Event::Duck),
    ] {
        let mut s = lease_for_deep_snow(asp, seed, course);
        advance(&mut s, DEEP_MELT - DEEP_FALL);
        let (lo, hi, footprint, mut prev_solid) = {
            let (e, _) = active(&mut s);
            let sm = e.snowman.as_ref().expect("expected snowman on leased bank");
            let base = sm.tiers[0].unwrap();
            let (lo, hi) = sm.pad_cols();
            let p = e.snowpack.as_ref().unwrap();
            let footprint: Vec<usize> = (lo..=hi)
                .filter(|&c| {
                    (p.column_center_x(c) - base.position.x).abs() < p.dx * 0.5 + base.half.x
                })
                .collect();
            assert!(!footprint.is_empty());
            (lo, hi, footprint, p.synced_solid)
        };
        // Check across the first two seconds of melting: occupied Base pad
        // support must never abruptly rise underneath resting tiers.
        for melt_step in 0..120 {
            advance(&mut s, 1);
            let (e, _) = active(&mut s);
            let base_present = e.snowman.as_ref().is_some_and(|sm| sm.tiers[0].is_some());
            let after = e.snowpack.as_ref().unwrap().synced_solid;
            if base_present {
                let max_rise = footprint
                    .iter()
                    .map(|&c| after[c] - prev_solid[c])
                    .fold(0.0_f32, f32::max);
                assert!(
                    max_rise <= snowman::PIXEL,
                    "asp={asp} seed={seed} course={course:?} melt+{melt_step}: pad support rose {max_rise:.4} m under Base (cols {lo}..={hi})"
                );
            }
            prev_solid = after;
        }
        advance(&mut s, DEEP_TICKS - DEEP_MELT - 120);
        check(s.snow_state().unwrap());
    }

    for seed in [4u64, 7, 2] {
        let mut s = lease_for_deep_snow(800. / 480., seed, Event::Duck);
        advance(&mut s, 141);
        let (e, _) = active(&mut s);
        let sm = e.snowman.as_ref().expect("expected a usable bank");
        let d = sm.duck;
        let r = sm.rolling.unwrap();
        assert!(d.present && d.lean > 0.0 && r.angle.abs() < 0.001 && r.units == 1);
        let top = crate::render::duck_silhouette_rects(
            d.position,
            DUCK_RADIUS,
            d.facing,
            d.stride,
            d.lean,
            d.hop,
        )
        .into_iter()
        .map(|(_, b)| b.y)
        .fold(f32::NEG_INFINITY, f32::max);
        let bottom = r.position.y - snowman::RollingBall::half_height(r.units);
        assert!(
            bottom - top <= 2.0 * DUCK_RADIUS,
            "seed {seed}: roll starts {:.4} m above highest rendered duck pixel",
            bottom - top
        );
    }
}
