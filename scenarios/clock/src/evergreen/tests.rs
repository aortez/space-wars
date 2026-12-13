use super::*;
mod grove;
mod lights;
mod perches;
use crate::{
    ClockAction, ClockConfig, ClockReading, ClockScenario, arena_fixture::FixtureStart,
    grass::PlantPlayback,
};
use engine_common::{ClockArenaOwner, ClockEventKind as Event, ClockEventProfile, Scenario};
use engine_rapier::world::physics_activity;
use std::time::Duration;
const FRAME: Duration = Duration::from_nanos(16_666_667);
fn clock() -> ClockState {
    let mut state = ClockScenario::init(
        ClockConfig {
            aspect_ratio: 4. / 3.,
            event_profile: ClockEventProfile::Off,
            ..Default::default()
        },
        9,
    );
    read(&mut state, 34);
    state
}
fn read(state: &mut ClockState, minute: u8) {
    ClockScenario::step(
        state,
        &[ClockAction::set_reading(
            ClockReading::new(12, minute, 0).unwrap(),
        )],
        Duration::ZERO,
    );
}
fn advance(s: &mut ClockState, n: usize) {
    for _ in 0..n {
        let before = s.arena_accounting().steps;
        ClockScenario::step(s, &[], FRAME);
        assert_eq!(s.arena_accounting().steps, before + 1);
    }
}
fn toggle(state: &mut ClockState) {
    ClockScenario::step(state, &[ClockAction::toggle_player_duck(1)], Duration::ZERO);
}
fn grown() -> ClockState {
    let mut s = clock();
    s.admit_evergreen().unwrap();
    s
}
fn stores(t: &EvergreenState) -> [u64; 3] {
    let mut total = [0; 3];
    for tissue in &t.biology.tissues {
        for (sum, value) in total.iter_mut().zip(tissue.stores) {
            *sum += value
        }
    }
    total
}

#[test]
fn admission_pause_playback_and_the_grass_share_one_timeline() {
    let mut s = grown();
    assert_eq!(
        FixtureStart::from_override(Some("evergreen")),
        FixtureStart::Evergreen
    );
    let t = s.evergreen().unwrap();
    assert_eq!(
        (
            t.age,
            t.biology.tissues.len(),
            t.wood.len(),
            t.anchors.len()
        ),
        (600, 119, 54, 28)
    );
    assert_eq!(t.paid_growth, [0; 3]);
    assert_eq!(stores(&t), t.imported.reserves);
    assert!(t.ball.mass > 0. && t.plate.mass > 0.);
    assert_eq!(s.arena_state().claims[0].owner, ClockArenaOwner::Evergreen);
    assert_eq!(s.admit_evergreen(), Err(Unavailable::Residents));
    read(&mut s, 35);
    assert_eq!(s.evergreen().unwrap(), t);
    s.admit_soil();
    s.plant_grass(100).unwrap();
    s.set_plant_playback(PlantPlayback::Preview16);
    let before = physics_activity();
    advance(&mut s, 60);
    assert_eq!(physics_activity().steps, before.steps + 60);
    let after = s.evergreen().unwrap();
    assert_eq!(after.age, 616);
    assert_eq!(s.plants().plants.observe().tick, after.biology.tick);
    assert!(!s.plants().plants.observe().tissues.is_empty());
    assert!(after.light_queries > 0 && after.light_queries <= MAX_LIGHT_QUERIES);
    assert_eq!(s.plants.optical_refusals, 0);
    assert_eq!((after.breaks, after.pulled), (0, 0));
    assert_eq!(after.ball.body, t.ball.body);
    assert_eq!(after.imported, t.imported);
    assert!(after.biology.ledger.intake[0] > 0 && after.biology.ledger.intake[2] > 0);
    let dropped = physics_activity().dropped;
    drop(s);
    assert_eq!(physics_activity().dropped, dropped + 1);
    assert!(clock().evergreen().is_none());
}

#[test]
fn an_event_a_player_and_an_automatic_visit_leave_the_tree_in_place() {
    let mut s = grown();
    let original = s.evergreen().unwrap();
    advance(&mut s, 90);
    s.preview_event(Event::Falling);
    advance(&mut s, 30);
    let joined = s.evergreen().unwrap();
    toggle(&mut s);
    assert!(s.duck_visit.is_some());
    assert_eq!(joined, s.evergreen().unwrap());
    advance(&mut s, 60);
    toggle(&mut s);
    for _ in 0..300 {
        if s.duck_visit.is_none() {
            break;
        }
        advance(&mut s, 1);
    }
    assert!(s.arena.vacant.is_some());
    toggle(&mut s);
    assert!(s.duck_visit.is_some());
    advance(&mut s, 30);
    toggle(&mut s);
    for _ in 0..1500 {
        if s.duck_visit.is_none() && s.event_kind().is_none() {
            break;
        }
        advance(&mut s, 1);
    }
    assert!(s.duck_visit.is_none() && s.event_kind().is_none());
    assert_eq!(s.arena_accounting().claims, 1);
    read(&mut s, 35);
    s.preview_event(Event::Rain);
    advance(&mut s, 15);
    s.preview_event(Event::Duck);
    assert!(s.duck_visit.is_some());
    for _ in 0..=crate::DUCK_TICKS {
        if s.duck_visit.is_none() {
            break;
        }
        advance(&mut s, 1);
    }
    assert!(s.duck_visit.is_none());
    advance(&mut s, 60);
    let after = s.evergreen().unwrap();
    assert_eq!(after.imported, original.imported);
    assert_eq!(after.ball.body, original.ball.body);
    assert!(after.age > joined.age);
    assert_eq!(s.arena_accounting().claims, 1);
}

#[test]
fn resize_moves_all_the_joints_together() {
    let mut s = grown();
    advance(&mut s, 120);
    for ratio in [0.6, 16. / 9., 4. / 3.] {
        let old = s.evergreen().unwrap();
        s.set_aspect_ratio(ratio);
        assert!(!s.arena.layout_incompatible());
        let new = s.evergreen().unwrap();
        assert_eq!(old.biology, new.biology);
        let delta = new.ball.motion.position - old.ball.motion.position;
        assert!(delta.length() > 1.);
        for (a, b) in old
            .wood
            .iter()
            .chain([&old.plate])
            .zip(new.wood.iter().chain([&new.plate]))
        {
            assert_eq!(a.body, b.body);
            assert_eq!(a.motion.linear_velocity, b.motion.linear_velocity);
            assert!((a.motion.position + delta - b.motion.position).length() < 0.001);
        }
        advance(&mut s, 60);
        let t = s.evergreen().unwrap();
        assert_eq!((t.breaks, t.pulled), (0, 0));
    }
}

#[test]
fn the_bank_supports_the_ball_and_the_open_drain_does_not() {
    for x in [-47., 0.] {
        let mut s = clock();
        s.admit_evergreen_at(x).unwrap();
        advance(&mut s, 90);
        let from = s.evergreen().unwrap().ball.motion.position;
        s.preview_event(Event::Falling);
        advance(&mut s, 36);
        let to = s.evergreen().unwrap().ball.motion.position;
        if x == 0. {
            assert!(to.y < from.y - 1.0, "{from:?} -> {to:?}");
        } else {
            assert!((to.y - from.y).abs() < 0.05);
        }
    }
    let mut s = clock();
    s.admit_evergreen_at(-24.).unwrap();
    advance(&mut s, 60);
    let ball = s.evergreen().unwrap().ball.motion;
    s.preview_event(Event::Rain);
    advance(&mut s, 180);
    let moved = s.evergreen().unwrap().ball.motion;
    assert!(moved.position.distance_to(ball.position) > 0.1, "{moved:?}");
}

#[test]
fn broken_wood_keeps_its_motion_and_only_its_share_of_the_stores() {
    let mut s = grown();
    advance(&mut s, 30);
    let before = s.evergreen().unwrap();
    let tree = s.grove.first_mut().unwrap();
    let world = s.arena.world_mut().unwrap();
    let b = tree.wood.values().last().unwrap();
    let (body, hinge) = (b.body, b.hinge());
    let motion = world.motion(body);
    tree.separate(world, hinge);
    assert_eq!(world.motion(body), motion);
    assert!(!world.contains_joint(hinge));
    let joint = *tree.anchors.values().next().unwrap();
    tree.separate(world, joint);
    let split = s.evergreen().unwrap();
    assert_eq!(stores(&split), stores(&before));
    assert!(
        split
            .biology
            .tissues
            .iter()
            .any(|t| t.organism != split.imported.organism)
    );
    assert_eq!((split.breaks, split.pulled), (1, 1));
    advance(&mut s, 120);
    let after = s.evergreen().unwrap();
    assert_eq!(after.pulled, 1);
    assert!(s.arena.world().unwrap().motion(body).unwrap().position.y < motion.unwrap().position.y);
    assert!(after.wood.len() <= MAX_WOOD);
    assert_eq!(s.admit_evergreen(), Err(Unavailable::Residents));
}

fn plant_ticks(s: &mut ClockState, n: usize) {
    for _ in 0..n {
        s.advance_plants(crate::grass::PLANT_INTERVAL);
    }
}

#[test]
fn a_short_drought_can_end_but_dead_wood_never_regrows() {
    let mut s = grown();
    advance(&mut s, 60);
    s.set_plant_conditions(0, [0; 2]);
    plant_ticks(&mut s, 8);
    let dry = s.evergreen().unwrap();
    s.set_plant_conditions(1000, [1000; 2]);
    plant_ticks(&mut s, 40);
    let wet = s.evergreen().unwrap();
    assert!(stores(&wet)[0] > stores(&dry)[0]);
    assert!(wet.paid_growth.iter().any(|&x| x > 0));
    s.set_plant_conditions(0, [0; 2]);
    plant_ticks(&mut s, 240);
    let dead = s.evergreen().unwrap();
    assert!(dead.biology.tissues.iter().all(|t| t.health == 0));
    assert!(!dead.anchors.is_empty());
    assert!(!dead.wood.is_empty() && dead.wood.iter().all(|b| !b.alive));
    s.set_plant_conditions(1000, [1000; 2]);
    plant_ticks(&mut s, 30);
    let still = s.evergreen().unwrap();
    assert_eq!(stores(&still), [0; 3]);
    assert_eq!(still.biology.ledger.maintenance, [0; 3]);
    assert_eq!(still.wood, dead.wood);
    assert_eq!(still.anchors, dead.anchors);
    assert_eq!(still.paid_growth, dead.paid_growth);
    assert_eq!(s.admit_evergreen(), Err(Unavailable::Residents));
    s.arena
        .world_mut()
        .unwrap()
        .apply_impulse(dead.wood[0].body, Vec2::X * 10., true);
    advance(&mut s, 2);
    assert_ne!(s.evergreen().unwrap().wood[0].motion, dead.wood[0].motion);
}

#[test]
#[ignore = "workstation timing, run alone with --ignored --nocapture"]
fn idle_evergreen_cost() {
    for (name, mut s) in [("bare", clock()), ("evergreen", grown())] {
        for _ in 0..120 {
            ClockScenario::step(&mut s, &[], FRAME);
        }
        let mut physics = Duration::ZERO;
        let start = std::time::Instant::now();
        for _ in 0..1800 {
            ClockScenario::step(&mut s, &[], FRAME);
            physics += s.arena.metrics().wall_time;
        }
        let elapsed = start.elapsed().as_secs_f64();
        eprintln!(
            "{name} {:.2} us/tick, {:.2} us physics, {} arena steps",
            elapsed * 1e6 / 1800.,
            physics.as_secs_f64() * 1e6 / 1800.,
            s.arena_accounting().steps
        );
    }
}

#[test]
fn immersion_uses_the_current_solids_and_clears_when_the_pool_leaves() {
    use engine_water::{Boundary, PoolSpec, WaterWorld};
    let mut s = grown();
    advance(&mut s, 60);
    let layout = Layout::new(s.aspect_ratio());
    let mut water = WaterWorld::new(
        crate::floor::responsive::water_config(layout),
        vec![PoolSpec {
            left: -80.,
            column_width: 1.,
            bed: vec![f64::from(layout.floor_y); 64],
            boundaries: [Boundary::Closed; 2],
        }],
    )
    .unwrap();
    for i in 0..64 {
        water.add_to_pool(0, -79.5 + f64::from(i), 10.).unwrap();
    }
    let tree = s.grove.first_mut().unwrap();
    let world = s.arena.world_mut().unwrap();
    tree.water(world, Some(&water));
    assert!(tree.wet > 1 && tree.wet < tree.wood.len() + 1);
    world.step(crate::events::duck::DT);
    tree.observe(world, layout);
    tree.water(world, None);
    assert_eq!(tree.wet, 0);
    let summary = s.arena_state().evergreen.unwrap();
    assert_eq!(summary.reserves, stores(&s.evergreen().unwrap()));
    assert_eq!(
        summary.imported_sizes,
        s.evergreen().unwrap().imported.sizes
    );
}

#[test]
fn a_piece_out_of_view_retires_without_freeing_the_tree_slot() {
    let mut s = grown();
    advance(&mut s, 60);
    let tree = s.grove.first_mut().unwrap();
    let world = s.arena.world_mut().unwrap();
    let b = tree.wood.values().last().unwrap();
    let (body, joint) = (b.body, b.hinge());
    tree.separate(world, joint);
    world.set_pose(body, Vec2::new(0., -200.), 0., true);
    advance(&mut s, 1);
    assert!(!s.arena.world().unwrap().contains_body(body));
    let t = s.evergreen().unwrap();
    assert_eq!(t.fallen, 1);
    assert_eq!(s.admit_evergreen(), Err(Unavailable::Residents));
    let world = s.arena.world_mut().unwrap();
    for b in t.wood.iter().chain([&t.ball, &t.plate]) {
        world.set_pose(
            b.body,
            b.motion.position - Vec2::Y * 200.,
            b.motion.angle,
            true,
        );
    }
    advance(&mut s, 1);
    assert!(s.evergreen().is_none());
    assert_eq!(s.arena_accounting().released, 1);
    assert!(s.arena.world().is_none());
}

#[test]
fn an_impact_can_exhaust_a_real_hinge() {
    let mut s = grown();
    advance(&mut s, 60);
    let t = s.evergreen().unwrap();
    let branch = t.wood.last().unwrap();
    s.arena
        .world_mut()
        .unwrap()
        .apply_impulse(branch.body, Vec2::X * 20., true);
    advance(&mut s, 12);
    let broken = s.evergreen().unwrap();
    assert!(broken.breaks > 0);
    assert!(broken.wood.iter().any(|b| !b.attached));
    assert!(
        broken
            .biology
            .tissues
            .iter()
            .any(|t| t.organism != broken.imported.organism)
    );
}

#[test]
fn admission_on_an_occupied_site_leaves_the_other_owner_alone() {
    use crate::arena_fixture::FixtureBall;
    let mut s = clock();
    let layout = Layout::new(s.aspect_ratio());
    s.admit_arena_fixture(&[FixtureBall {
        position: Vec2::new(0., layout.floor_y + 2.),
        velocity: Vec2::ZERO,
    }])
    .unwrap();
    let before = s.arena_fixtures();
    assert_eq!(s.admit_evergreen_at(0.), Err(Unavailable::Placement));
    assert_eq!(s.arena_fixtures(), before);
    assert_eq!(s.arena_accounting().claims, 1);
    assert!(s.evergreen().is_none());
    s.admit_evergreen().unwrap();
    advance(&mut s, 60);
    assert_eq!(s.arena_accounting().residents, 2);
}

#[test]
fn planted_at_grade_with_one_step_per_six_seconds() {
    let mut s = grown();
    let floor = Layout::new(s.aspect_ratio()).floor_y;
    let original = s.evergreen().unwrap();
    assert!((original.plate.motion.position.y - floor).abs() < 0.001);
    assert!((original.ball.mass - 56.).abs() < 0.01);
    let soil = s.grove[0].soil(s.arena.world().unwrap());
    assert_eq!(soil.at.y + HALF.y, floor + 0.5);
    assert_eq!(soil.at.y - HALF.y, floor - 6.5);
    s.admit_soil();
    s.plant_grass(100).unwrap();
    advance(&mut s, 359);
    read(&mut s, 35);
    assert_eq!(s.evergreen().unwrap().age, original.age);
    assert_eq!(s.plants().plants.observe().tick, 0);
    advance(&mut s, 1);
    let settled = s.evergreen().unwrap();
    assert_eq!(settled.age, original.age + 1);
    assert_eq!(s.plants().plants.observe().tick, 1);
    assert!((settled.plate.motion.position.y - floor).abs() < 0.1);
    assert_eq!((settled.breaks, settled.pulled), (0, 0));
}

/// Advance biology against the actual lamps, face and settled tree. Only
/// the reading changes between samples. A separate test checks frame pacing.
#[test]
fn the_established_crown_survives_the_night_and_refills_in_daylight() {
    for aspect in [16. / 9., 4. / 3., 5. / 3., 0.6] {
        let mut s = ClockScenario::init(
            ClockConfig {
                aspect_ratio: aspect,
                event_profile: ClockEventProfile::Off,
                ..Default::default()
            },
            9,
        );
        let at = |s: &mut ClockState, minute: u64| {
            let reading =
                ClockReading::new(((minute / 60) % 24) as u8, (minute % 60) as u8, 0).unwrap();
            ClockScenario::step(s, &[ClockAction::set_reading(reading)], Duration::ZERO);
        };
        at(&mut s, 22 * 60);
        s.admit_evergreen().unwrap();
        advance(&mut s, 60);
        let needles = |t: &EvergreenState| {
            t.biology
                .tissues
                .iter()
                .filter(|t| t.role == Role::Shoot && t.health > 0)
                .map(|t| t.id)
                .collect::<Vec<_>>()
        };
        let original = s.evergreen().unwrap();
        let per_minute = 60 / crate::grass::PLANT_INTERVAL.as_secs() as usize;
        // The half-hour fades are part of the test. An intermediate lamp
        // setting can leave just a few needles above the shade threshold.
        for minute in 22 * 60..(24 + 6) * 60 + 30 {
            at(&mut s, minute);
            plant_ticks(&mut s, per_minute);
        }
        let dawn = s.evergreen().unwrap();
        assert_eq!(needles(&dawn), needles(&original), "aspect {aspect}");
        let low = stores(&dawn)[2];
        assert!(low > 0 && low < stores(&original)[2], "{aspect}: {low}");
        for minute in 390..450 {
            at(&mut s, minute);
            plant_ticks(&mut s, per_minute);
        }
        let day = s.evergreen().unwrap();
        assert_eq!(needles(&day), needles(&original), "aspect {aspect}");
        assert!(stores(&day)[2] > low);
        assert_eq!(s.plants.optical_refusals, 0);
        assert!(day.paid_growth.iter().all(|&amount| amount > 0));
        let mut cones = day.biology.tissues.iter().filter(|t| t.role == Role::Cone);
        assert_eq!(cones.clone().count(), 2);
        assert!(cones.any(|t| t.size == 3));
    }
}

#[test]
fn switching_playback_preserves_fractional_plant_time() {
    let mut s = grown();
    let age = s.evergreen().unwrap().age;
    s.advance_plants(Duration::from_secs(3));
    assert_eq!(s.plants().pending_ns(), 500_000_000);
    s.set_plant_playback(PlantPlayback::Preview16);
    s.advance_plants(Duration::from_micros(31_250));
    assert_eq!(s.evergreen().unwrap().age, age + 1);
    s.set_plant_playback(PlantPlayback::Normal);
    s.advance_plants(Duration::from_secs(6));
    assert_eq!(s.evergreen().unwrap().age, age + 2);
    assert_eq!(s.plants().pending_ns(), 0);
}

#[test]
fn one_seed_grows_before_the_first_snow_and_keeps_the_damage() {
    use crate::EventPhase;
    let mut s = clock();
    s.preview_event(Event::Evergreen);
    let id = s.event_id();
    assert_eq!(s.event_kind(), Some(Event::Evergreen));
    assert_eq!(s.event_phase(), Some(EventPhase::Growing));
    let seed = s.evergreen().unwrap();
    assert_eq!(seed.age, 0);
    assert_eq!(seed.biology.tissues.len(), 1);
    assert_eq!(seed.biology.tissues[0].role, Role::Root);
    assert!(seed.wood.is_empty());
    advance(&mut s, 180);
    let sapling = s.evergreen().unwrap();
    assert_eq!(sapling.age, 96);
    assert!(!sapling.wood.is_empty());
    read(&mut s, 35);
    assert_eq!(s.evergreen().unwrap(), sapling);
    assert_eq!(s.phase_tick(), 180);
    advance(&mut s, 419);
    assert_eq!(s.event_phase(), Some(EventPhase::Growing));
    assert_eq!(s.snow_state().unwrap().emitted, 0);
    advance(&mut s, 1);
    assert_eq!(s.event_phase(), Some(EventPhase::Snowing));
    assert_eq!((s.event_id(), s.phase_tick()), (id, 0));
    let grown = s.evergreen().unwrap();
    assert_eq!(grown.age, 320);
    assert_eq!(grown.imported, seed.imported);
    assert!(grown.wood.len() > sapling.wood.len());
    assert!(grown.anchors.len() > sapling.anchors.len());
    assert!(
        grown
            .biology
            .tissues
            .iter()
            .any(|t| t.role == Role::Shoot && t.health > 0)
    );
    assert!(grown.paid_growth.into_iter().all(|n| n > 0));
    assert!(grown.wood.iter().all(|b| b.attached && b.alive));
    assert_eq!(grown.pulled, 0);
    advance(&mut s, crate::events::snow::TICKS as usize);
    assert_eq!(s.event_kind(), None);
    let end = s.snow_state().unwrap();
    assert!(end.finished && end.peak_tree_load_kg > 0 && end.drained > 0);
    assert_eq!((end.frozen, end.pooled, end.in_flight), (0, 0, 0));
    assert_eq!(s.evergreen().unwrap().age, 327);
    assert_eq!(s.arena.owners(), [Owner::Evergreen]);
    advance(&mut s, 121);
    for event in [Event::Evergreen, Event::Snow] {
        let survivor = s.evergreen().unwrap();
        assert_eq!(survivor.imported, seed.imported);
        assert!(survivor.wood.iter().any(|b| b.attached && b.alive));
        s.preview_event(event);
        assert_eq!(s.event_kind(), Some(event));
        assert_eq!(s.event_phase(), Some(EventPhase::Snowing));
        assert_eq!(s.evergreen().unwrap(), survivor);
        advance(&mut s, 60);
        assert!(s.snow_state().unwrap().emitted > 0);
    }
}

#[test]
fn the_boost_belongs_only_to_the_new_tree_and_ends_on_interruption() {
    let mut s = clock();
    s.config.lamp_plant_light = false;
    s.preview_event(Event::Evergreen);
    s.admit_soil();
    s.plant_grass(100).unwrap();
    assert!(s.set_plant_conditions(0, [0; 2]));
    advance(&mut s, 360);
    let tree = s.evergreen().unwrap();
    assert_eq!(tree.age, 192);
    assert!(tree.wood.len() > 10);
    assert_eq!(s.plants().plants.observe().tick, 1);
    assert_eq!(s.plants().availability, [0; 2]);
    assert_eq!(s.plants().intensity, 0);
    s.preview_event(Event::ColorCycle);
    assert_eq!(s.evergreen().unwrap(), tree);
    assert!(s.snow_state().unwrap().interrupted);
    advance(&mut s, 360);
    let after = s.evergreen().unwrap();
    assert_eq!(s.plants().plants.observe().tick, 2);
    assert_eq!(after.age, tree.age + 1);
    assert_eq!(after.biology.ledger.intake, [0; 3]);
    assert!(after.light_queries > 0);
    s.preview_event(Event::Evergreen);
    assert_eq!(s.event_phase(), Some(crate::EventPhase::Snowing));
    assert_eq!(s.evergreen().unwrap(), after);
}

#[test]
fn a_seed_uses_the_other_bank_or_leaves_occupied_ground_alone() {
    use crate::arena_fixture::FixtureBall;
    for both in [false, true] {
        let mut s = clock();
        let left = s.left_bank();
        let floor = Layout::new(s.aspect_ratio()).floor_y;
        let ball = |x| FixtureBall {
            position: Vec2::new(x, floor + 2.),
            velocity: Vec2::ZERO,
        };
        let mut balls = vec![ball(left)];
        if both {
            balls.push(ball(-left));
        }
        s.admit_arena_fixture(&balls).unwrap();
        let before = s.arena_fixtures();
        assert_eq!(
            s.event_blocked_by_arena(Event::Evergreen),
            both.then_some(Unavailable::Placement)
        );
        s.preview_event(Event::Evergreen);
        assert_eq!(s.arena_fixtures(), before);
        if both {
            assert!(s.evergreen().is_none());
            assert!(s.event_kind().is_none());
            assert_eq!(s.arena.owners(), [Owner::Fixture(0)]);
        } else {
            assert_eq!(s.evergreen().unwrap().plate.motion.position.x, -left);
            assert_eq!(s.event_kind(), Some(Event::Evergreen));
        }
    }
}

#[test]
fn the_second_hour_digit_shades_the_crown_at_noon() {
    let energy = |x| {
        let mut s = clock();
        s.config.lamps = engine_common::ClockLampMode::Steady;
        read(&mut s, 0);
        s.admit_evergreen_at(x).unwrap();
        advance(&mut s, 60);
        plant_ticks(&mut s, 1);
        s.evergreen().unwrap().biology.ledger.intake[2]
    };
    let s = clock();
    let layout = Layout::new(s.aspect_ratio());
    let bank = energy(s.left_bank());
    let under_two = energy(layout.digit_origin(1).x + 2.5 * layout.pitch);
    assert!(bank > under_two, "bank {bank}, under the 2 {under_two}");
}

#[test]
fn a_shed_bough_falls_together_and_regrows_when_the_tree_can_supply_needles() {
    fn shed(tree: &mut Evergreen, world: &mut PhysicsWorld, tissue: u64) {
        let tick = tree.plants.observe().tick;
        tree.plants
            .tick(
                tick,
                false,
                1,
                &[plants::Intent::Shed { tissue }],
                &biology::Habitat::at_rest(tree.tree.support),
            )
            .unwrap();
        tree.sync(world);
    }

    let mut s = grown();
    advance(&mut s, 30);
    let tree = &mut s.grove[0];
    let world = s.arena.world_mut().unwrap();

    // Shed the last two segments of the lowest right bough as one piece.
    let at = |o: &Observation, x| {
        o.tissues
            .iter()
            .find(|t| t.cell == [x, 3] && t.role == Role::Wood)
            .unwrap()
            .id
    };
    let before = tree.plants.observe();
    let (parent, base, tip) = (at(&before, 4), at(&before, 5), at(&before, 6));
    let body = tree.wood[&base].body;
    let motion = world.motion(body).unwrap();
    let mass = world.body_mass(body);
    shed(tree, world, base);
    let after = tree.plants.observe();
    assert!(after.tissues.iter().all(|t| t.id != base && t.id != tip));
    assert!(!world.contains_joint(tree.wood[&base].hinge()));
    assert!(world.contains_joint(tree.wood[&parent].hinge()));
    assert!(world.contains_joint(tree.wood[&tip].hinge()));
    assert_eq!(world.motion(body).unwrap(), motion);
    assert_eq!(world.body_mass(body), mass);
    assert!(!tree.wood[&base].alive && !tree.wood[&tip].alive);
    assert_eq!(tree.breaks, 0);
    assert_eq!(tree.summary().recovery, ClockBranchRecovery::default());

    advance(&mut s, 60);
    let tree = &mut s.grove[0];
    let world = s.arena.world_mut().unwrap();
    let fallen = world.motion(body).unwrap().position;
    assert!(fallen.y < motion.position.y - 1.);
    let piece = world.piece_of(body.entity);
    assert_ne!(piece, world.piece_of(tree.plate().entity));
    assert_eq!(piece, world.piece_of(tree.wood[&tip].body.entity));

    // Even in full light, the remaining crown fills the trunk's capacity
    // before the tip can extend. The stump waits without spending wood.
    for _ in 0..16 {
        tree.grow_tick(world);
    }
    assert_eq!(tree.summary().recovery, ClockBranchRecovery::default());
    assert!(world.contains_joint(tree.wood[&parent].hinge()));

    // Losing a mature fan on the other side makes room for new needles.
    let crown = tree.plants.observe();
    let fan = crown
        .tissues
        .iter()
        .find(|t| t.role == Role::Shoot && t.cell[0] < 0 && t.size == tree::MATURE)
        .unwrap();
    shed(tree, world, fan.id);
    for _ in 0..16 {
        tree.grow_tick(world);
    }
    let replacement = &tree.wood[&at(&tree.plants.observe(), 5)];
    assert_ne!(replacement.body, body);
    assert!(world.contains_joint(replacement.hinge()));
    let fresh = world.motion(replacement.body).unwrap().position;
    assert!(fresh.distance_to(fallen) > 1.);
    assert_eq!(world.motion(body).unwrap().position, fallen);
    assert_ne!(at(&tree.plants.observe(), 6), tip);
    let recovery = s.evergreen().unwrap().recovery;
    assert_eq!(s.arena_state().evergreen.unwrap().recovery, recovery);
    // Both segments and a new fan belong to the same replacement.
    assert_eq!(
        recovery,
        ClockBranchRecovery {
            started: 1,
            sprouted: 1,
            matured: 0
        }
    );
}

#[test]
fn recovery_counts_each_bough_once_and_a_second_cut_starts_a_new_attempt() {
    use plants::Intent::{Grow, Shed};
    let mut s = grown();
    let tree = &mut s.grove[0];
    let world = s.arena.world_mut().unwrap();
    let support = Some(tree.tree.support);
    let mut step = |tree: &mut Evergreen, intent| {
        let tick = tree.plants.observe().tick;
        tree.plants
            .tick(
                tick,
                false,
                1,
                &[intent],
                &biology::Habitat::at_rest(tree.tree.support),
            )
            .unwrap();
        assert_eq!(tree.plants.observe().ledger.results, [Ok(())]);
        tree.sync(world);
    };
    let at = |tree: &Evergreen, x| {
        tree.plants
            .observe()
            .tissues
            .into_iter()
            .find(|t| t.cell == [x, 3])
            .unwrap()
            .id
    };
    let wood = |parent, x| Grow {
        parent,
        role: Role::Wood,
        cell: [x, 3],
        size: 1,
        support,
    };
    let fan = |parent, x, size| Grow {
        parent,
        role: Role::Shoot,
        cell: [x, 4],
        size,
        support,
    };

    // Specify each growth decision to test the counters independently of light.
    let stump = at(tree, 4);
    let old = at(tree, 5);
    step(tree, Shed { tissue: old });
    step(tree, wood(stump, 5));
    let base = at(tree, 5);
    step(tree, wood(base, 6));
    let tip = at(tree, 6);
    step(tree, fan(tip, 6, 1));
    let sprout = tree.summary().recovery;
    assert_eq!(sprout.sprouted, 1);
    assert_eq!(sprout.matured, 0);
    step(tree, fan(base, 5, tree::MATURE));
    let first = ClockBranchRecovery {
        started: 1,
        sprouted: 1,
        matured: 1,
    };
    assert_eq!(tree.summary().recovery, first);
    step(tree, Shed { tissue: tip });
    assert_eq!(tree.summary().recovery, first);

    step(tree, wood(base, 6));
    let retry = at(tree, 6);
    assert_eq!(
        tree.summary().recovery,
        ClockBranchRecovery {
            started: 2,
            ..first
        }
    );
    step(tree, fan(retry, 6, tree::MATURE));
    // The counts outlive both the original replacement and its new tip.
    step(tree, Shed { tissue: base });
    assert_eq!(
        serde_json::to_value(s.arena_state()).unwrap()["evergreen"]["recovery"],
        serde_json::json!({"started": 2, "sprouted": 2, "matured": 2})
    );
}

#[test]
fn a_fallen_tip_frees_its_growth_site_but_keeps_its_wood() {
    let mut s = clock();
    s.config.lamps = engine_common::ClockLampMode::Steady;
    s.preview_event(Event::Evergreen);
    advance(&mut s, GROW_TICKS as usize);
    s.finish_event();

    // The outside of the right bank receives enough light for a new tip.
    let crown = s.evergreen().unwrap();
    let tip = crown
        .biology
        .tissues
        .iter()
        .filter(|t| t.role == Role::Wood)
        .max_by_key(|t| t.cell[0])
        .unwrap();
    let tree = s.grove.first_mut().unwrap();
    let branch = &tree.wood[&tip.id];
    let old_body = branch.body;
    tree.separate(s.arena.world_mut().unwrap(), branch.hinge());
    advance(&mut s, 120);
    let fallen = s.evergreen().unwrap();
    assert_eq!(fallen.recovery, ClockBranchRecovery::default());
    assert!(
        fallen
            .biology
            .tissues
            .iter()
            .any(|t| t.id == tip.id && t.organism != tip.organism && t.health > 0)
    );
    let paid = fallen.paid_growth;
    // A half-hour of ordinary biology, with a new reading each minute.
    for minute in 0..30 {
        read(&mut s, minute);
        plant_ticks(&mut s, 10);
    }
    let after = s.evergreen().unwrap();
    assert_eq!(after.recovery.started, 1);
    assert_eq!(after.recovery.sprouted, 1);
    let new = after
        .biology
        .tissues
        .iter()
        .find(|t| t.cell == tip.cell && t.organism == tip.organism && t.role == Role::Wood)
        .expect("a new tip in the freed cell");
    assert_ne!(new.id, tip.id);
    assert!(after.biology.tissues.iter().all(|t| t.id != tip.id));
    assert!(after.paid_growth[2] > paid[2]);
    assert!(
        after
            .wood
            .iter()
            .any(|p| p.body == old_body && !p.attached && !p.alive)
    );
    assert!(
        after
            .wood
            .iter()
            .any(|p| p.tissue == Some(new.id) && p.body != old_body && p.attached && p.alive)
    );
}

#[test]
fn the_last_of_the_meltwater_leaves_the_panels_level_without_a_kick() {
    let mut s = ClockScenario::init(
        ClockConfig {
            aspect_ratio: 16. / 9.,
            event_profile: ClockEventProfile::Off,
            ..Default::default()
        },
        4242,
    );
    read(&mut s, 34);
    s.preview_event(Event::Evergreen);
    let end = GROW_TICKS + crate::events::snow::TICKS;
    advance(&mut s, end as usize - 120);
    let before = s.evergreen().unwrap();
    assert!(s.snow_state().unwrap().peak_tree_load_kg > 0);
    // One broken hinge can take a whole branch with it. Count only the
    // wood that still belongs to the rooted tree.
    let crown = before
        .biology
        .tissues
        .iter()
        .filter(|t| t.organism == before.imported.organism && t.role == Role::Wood && t.health > 0)
        .count();
    assert!(crown >= 50, "{crown} living segments left on the tree");
    let lip_drop = |s: &ClockState| {
        let panels = s.arena.vacant.as_ref().unwrap().responsive_floor().unwrap();
        panels.opening * panels.shape.max_drop
    };
    assert!(lip_drop(&s) > 0.1);
    advance(&mut s, 119);
    assert!(lip_drop(&s) < 0.001);
    advance(&mut s, 121);
    let after = s.evergreen().unwrap();
    assert_eq!(after.breaks, before.breaks);
    assert_eq!(after.pulled, before.pulled);
    assert!(s.snow_state().unwrap().finished);
}
