//! A match's government garrison (#232): one tank of the initial government,
//! placed in the match's second step on the planet where no seat starts.
use super::*;
use crate::surface_sortie::garrison::{GARRISON_SITES, GarrisonRefusal, GarrisonStatus};
use crate::{
    Allegiance,
    tanks::{MAX_TANKS, TankId},
};
use engine_rapier::world::RayCastOptions;
use engine_terrain::{Brush, EditMode, TerrainEdit};
use std::f32::consts::{PI, TAU};

/// A match on `seed` that asked for a garrison, before its first step.
fn garrisoned(seed: u64) -> SurfaceSortieState {
    let mut state = SurfaceSortieScenario::init_material_match(seed);
    state.enable_garrisons();
    state
}

/// The garrison's tank and the rank of its site, once it is admitted.
fn admitted(state: &SurfaceSortieState) -> (TankId, usize) {
    match state.garrison().unwrap().status {
        GarrisonStatus::Admitted { tank, site, .. } => (tank, site),
        status => panic!("{status:?}"),
    }
}

fn refusal(state: &SurfaceSortieState) -> Option<GarrisonRefusal> {
    match state.garrison()?.status {
        GarrisonStatus::Refused(why) => Some(why),
        _ => None,
    }
}

fn ground_units(state: &SurfaceSortieState, planet: usize, player: usize) -> u16 {
    state
        .claim_observation(planet, player)
        .unwrap()
        .opposition
        .ground_units
}

/// The site's way out, in the planet's own frame.
fn out(site: usize) -> Vec2 {
    Vec2::Y.rotate_radians(site as f32 * TAU / GARRISON_SITES as f32)
}

/// How far the ground under `way` out from planet `index`'s center, at its
/// radius, lies from the nearer seat's ship.
fn clearance(state: &SurfaceSortieState, index: usize, way: Vec2) -> f32 {
    let planet = state.world.planets[index];
    let ground = planet.position + way * planet.radius;
    (0..2)
        .map(|seat| state.world.ships[state.pilots[seat].vehicle.0].position)
        .map(|ship| ship.distance_to(ground))
        .fold(f32::INFINITY, f32::min)
}

/// The most clearance any ground round planet `index` has, swept a quarter
/// of a degree at a time.
fn best_clearance(state: &SurfaceSortieState, index: usize) -> f32 {
    (0..1440)
        .map(|step| {
            clearance(
                state,
                index,
                Vec2::Y.rotate_radians(step as f32 * TAU / 1440.0),
            )
        })
        .fold(0.0, f32::max)
}

/// The tank's way out from planet `index`'s center.
fn way_out(state: &SurfaceSortieState, index: usize, tank: TankId) -> Vec2 {
    let chassis = state.world.tank_snapshot(tank).unwrap().assembly.chassis;
    (chassis.position - state.world.planets[index].position).normalized()
}

/// Whether a tank stands within half a site's spacing of the ground that lies
/// farthest from both seats' ships: whether its clearance, as `start` held it
/// when the match began, falls short of the best by less than half a site's
/// spacing round the planet.
fn on_the_far_side(start: &SurfaceSortieState, state: &SurfaceSortieState, tank: TankId) -> bool {
    let radius = start.world.planets[1].radius;
    let half_spacing = radius * PI / GARRISON_SITES as f32;
    clearance(start, 1, way_out(state, 1, tank)) > best_clearance(start, 1) - half_spacing
}

/// Where a cast from above planet `index` first meets its material under
/// `up`.
fn ground(state: &SurfaceSortieState, index: usize, up: Vec2) -> Option<Vec2> {
    let planet = state.world.planets[index];
    let above = planet.radius + 20.0;
    let options = RayCastOptions {
        max_distance: above,
        collision_groups: physics::tank_material_groups(),
        ..Default::default()
    };
    let from = planet.position + up * above;
    let hit = state.world.physics.world.cast_ray(from, -up, options)?;
    Some(hit.point)
}

/// A match that asks for a garrison places one government tank in its second
/// step, the first after its queries settle, on the planet where no seat
/// starts, on the ground that lies farthest from both seats' ships. The tank
/// is braked and guarded, and once its wheels touch the ground, a few steps
/// on, the planet's claim counts it against both seats. Seeds 17 and 57 give
/// that planet a radius under 16, where placing a tank off the world's axes
/// takes the most work.
#[test]
fn a_garrison_takes_the_free_planet_in_the_second_step_and_opposes_both_seats() {
    for seed in [0, 1, 2, 3, 4, 5, 17, 57] {
        let mut state = garrisoned(seed);
        let start = state.clone();
        let garrison = state.garrison().unwrap();
        assert_eq!(garrison.planet, Some(1), "{seed}");
        assert_eq!(garrison.status, GarrisonStatus::Planned, "{seed}");
        idle(&mut state, 1);
        assert_eq!(state.garrison().unwrap().status, GarrisonStatus::Planned);
        assert_eq!(state.world.tank_ids().count(), 0, "{seed}");
        idle(&mut state, 1);
        let (tank, site) = admitted(&state);
        let GarrisonStatus::Admitted { tick, .. } = state.garrison().unwrap().status else {
            unreachable!()
        };
        assert_eq!(tick, 2, "{seed}");
        assert_eq!(site, 0, "{seed}");
        assert_eq!(state.world.tank_ids().collect::<Vec<_>>(), [tank]);
        let snapshot = state.world.tank_snapshot(tank).unwrap();
        assert_eq!(snapshot.allegiance, Allegiance::INITIAL_GOVERNMENT);
        assert!(snapshot.command.brake, "{seed}");
        assert!(state.world.tank_guard(tank).is_some(), "{seed}");
        assert!(on_the_far_side(&start, &state, tank), "{seed}");
        let mut steps = 0;
        while (0..2).any(|seat| ground_units(&state, 1, seat) == 0) {
            assert!(steps < 15, "{seed}");
            idle(&mut state, 1);
            steps += 1;
        }
        idle(&mut state, 120);
        for seat in 0..2 {
            assert_eq!(ground_units(&state, 1, seat), 1, "{seed} {seat}");
        }
    }
}

/// Placing a tank leaves the world's material queries stale until the next
/// physics. The garrison's tank is placed just before a step's physics, so no
/// seat's controls or observations ever read them stale, and both seats fly
/// and land exactly as they would in a match without a garrison.
#[test]
fn a_garrison_leaves_both_seats_as_they_would_be_without_it() {
    for seed in 0..8 {
        let mut plain = SurfaceSortieScenario::init_material_match(seed);
        let mut state = garrisoned(seed);
        for tick in 1..=300 {
            idle(&mut plain, 1);
            idle(&mut state, 1);
            assert!(!state.world.physics.material_queries_dirty, "{seed} {tick}");
            for seat in 0..2 {
                let (a, b) = (plain.observation(seat), state.observation(seat));
                let vehicle = state.pilots[seat].vehicle.0;
                let ships = (&state.world.ships[vehicle], &plain.world.ships[vehicle]);
                assert_eq!(ships.0, ships.1, "{seed} {tick} {seat}");
                assert_eq!((b.position, b.velocity), (a.position, a.velocity));
                assert_eq!(b.landing, a.landing, "{seed} {tick} {seat}");
            }
        }
        admitted(&state);
    }
}

/// The sites turn with their planet. A planet turned a third of the way round
/// before the match begins still takes its garrison on the ground farthest
/// from both seats' ships.
#[test]
fn a_turned_planet_takes_its_garrison_on_the_side_away_from_both_seats() {
    for seed in 0..3 {
        let mut state = SurfaceSortieScenario::init_material_match(seed);
        let planet = &mut state.world.planets[1];
        let turn = TAU / 3.0;
        planet.wrapper_angle = turn;
        let position = planet.position;
        let body = state.world.physics.planet_body(1);
        let world = &mut state.world.physics.world;
        assert!(world.set_pose(body, position, turn, false));
        state.enable_garrisons();
        let start = state.clone();
        idle(&mut state, 2);
        let (tank, _) = admitted(&state);
        assert!(on_the_far_side(&start, &state, tank), "{seed}");
    }
}

/// A site that can't take the tank passes it to the next. Another tank put
/// where the garrison would stand leaves its site no room, so the garrison
/// stands at the site ranked next. Putting that tank there leaves the world's
/// queries stale for a step, and admission waits the step out.
#[test]
fn a_site_that_cant_take_the_tank_passes_it_to_the_next() {
    let mut state = garrisoned(5);
    let mut unblocked = state.clone();
    idle(&mut unblocked, 2);
    let (tank, site) = admitted(&unblocked);
    assert_eq!(site, 0);
    let first = way_out(&unblocked, 1, tank);
    idle(&mut state, 1);
    let at = ground(&state, 1, first).unwrap();
    let government = Allegiance::INITIAL_GOVERNMENT;
    let blocker = state.world.place_tank(at + first * 6.0, -first, government);
    let blocker = blocker.unwrap();
    idle(&mut state, 1);
    assert_eq!(state.garrison().unwrap().status, GarrisonStatus::Planned);
    idle(&mut state, 1);
    let (tank, site) = admitted(&state);
    assert_ne!(tank, blocker);
    assert_eq!(site, 1);
    let GarrisonStatus::Admitted { tick, .. } = state.garrison().unwrap().status else {
        unreachable!()
    };
    assert_eq!(tick, 3);
    // The next site round the planet, a site's spacing from the first.
    let apart = way_out(&state, 1, tank).dot(first).acos();
    let spacing = TAU / GARRISON_SITES as f32;
    assert!((apart - spacing).abs() < spacing / 4.0, "{apart}");
}

/// The garrison's tank is placed once. Once it is lost nothing replaces it,
/// and the planet's claim no longer counts it.
#[test]
fn a_lost_garrison_is_never_replaced() {
    let mut state = garrisoned(3);
    idle(&mut state, 2);
    let (tank, _) = admitted(&state);
    let status = state.garrison().unwrap().status;
    let mut steps = 0;
    while (0..2).any(|seat| ground_units(&state, 1, seat) == 0) {
        assert!(steps < 15);
        idle(&mut state, 1);
        steps += 1;
    }
    assert!(state.world.remove_tank(tank));
    idle(&mut state, 120);
    assert_eq!(state.world.tank_ids().count(), 0);
    assert_eq!(state.garrison().unwrap().status, status);
    for seat in 0..2 {
        assert_eq!(ground_units(&state, 1, seat), 0, "{seat}");
    }
}

/// A seed places its garrison at the same site in every run, and the tank
/// moves alike in each.
#[test]
fn a_seed_places_its_garrison_alike_in_every_run() {
    let run = || {
        let mut state = garrisoned(11);
        idle(&mut state, 60);
        let (tank, site) = admitted(&state);
        let chassis = state.world.tank_snapshot(tank).unwrap().assembly.chassis;
        (site, chassis.position, chassis.linear_velocity)
    };
    assert_eq!(run(), run());
}

/// A match selects its garrison before its first step, as it does its rules.
#[test]
#[should_panic(expected = "select garrisons before stepping")]
fn a_garrison_is_selected_before_the_match_steps() {
    let mut state = SurfaceSortieScenario::init_material_match(5);
    idle(&mut state, 1);
    state.enable_garrisons();
}

/// Of the planets where no seat starts, the garrison holds the first.
#[test]
fn a_garrison_holds_the_first_planet_where_no_seat_starts() {
    let layout = mission::ArenaLayout {
        planets: 5,
        ..mission::ArenaLayout::STANDARD
    };
    let mut state = SurfaceSortieScenario::init_material_match_layout(5, layout);
    state.enable_garrisons();
    assert_eq!(state.garrison().unwrap().planet, Some(1));
    idle(&mut state, 15);
    admitted(&state);
    for seat in 0..2 {
        assert_eq!(ground_units(&state, 1, seat), 1, "{seat}");
    }
}

/// A match where a seat starts on every planet has no garrison, and says so.
#[test]
fn a_match_where_seats_start_on_every_planet_has_no_garrison() {
    let layout = mission::ArenaLayout {
        planets: 2,
        ..mission::ArenaLayout::STANDARD
    };
    let mut state = SurfaceSortieScenario::init_material_match_layout(5, layout);
    state.enable_garrisons();
    assert_eq!(state.garrison().unwrap().planet, None);
    assert_eq!(refusal(&state), Some(GarrisonRefusal::NoFreePlanet));
    idle(&mut state, 2);
    assert_eq!(state.world.tank_ids().count(), 0);
}

/// A planet with no ground at any site leaves the match without a garrison,
/// and says so.
#[test]
fn a_planet_without_ground_for_a_tank_has_no_garrison() {
    let mut state = garrisoned(5);
    let field = state.world.planet_terrain(1).unwrap();
    let center = field.local_to_cell(Vec2::ZERO).unwrap();
    let radius = field.width().max(field.height());
    let edit = TerrainEdit {
        brush: Brush::Circle { center, radius },
        mode: EditMode::Remove,
    };
    state.world.queue_planet_edit(1, edit).unwrap();
    idle(&mut state, 2);
    assert_eq!(refusal(&state), Some(GarrisonRefusal::NoSite));
    assert_eq!(state.world.tank_ids().count(), 0);
}

/// A garrison whose placements all run out of the query work they may spend
/// says so, rather than that its planet has no ground for a tank.
#[test]
fn a_garrison_whose_placements_run_out_of_work_says_so() {
    let mut state = garrisoned(5);
    state.garrison.as_mut().unwrap().work = 256;
    idle(&mut state, 2);
    assert_eq!(refusal(&state), Some(GarrisonRefusal::WorkLimit));
    assert_eq!(state.world.tank_ids().count(), 0);
}

/// A world that already holds as many tanks as it may has no garrison, and
/// says so.
#[test]
fn a_world_full_of_tanks_has_no_garrison() {
    let mut state = garrisoned(5);
    // The world alone steps between placements, as each needs, so the
    // garrison has no chance before the world is full.
    let dt = Duration::from_secs_f32(1.0 / 60.0);
    let world_step = |state: &mut SurfaceSortieState| {
        SpacewarsScenario::step_with_surface_pilots(
            &mut state.world,
            &[],
            dt,
            &mut state.pilots,
            None,
            None,
            false,
            None,
        );
    };
    let mut placed = 0;
    for (index, site) in [0, 2]
        .into_iter()
        .flat_map(|i| (0..GARRISON_SITES).map(move |s| (i, s)))
    {
        if placed == MAX_TANKS {
            break;
        }
        world_step(&mut state);
        let up = out(site);
        let Some(at) = ground(&state, index, up) else {
            continue;
        };
        let government = Allegiance::INITIAL_GOVERNMENT;
        if state
            .world
            .place_tank(at + up * 6.0, -up, government)
            .is_some()
        {
            placed += 1;
        }
    }
    assert_eq!(placed, MAX_TANKS);
    world_step(&mut state);
    assert_eq!(state.garrison().unwrap().status, GarrisonStatus::Planned);
    state.garrison.as_mut().unwrap().admit(&mut state.world);
    assert_eq!(refusal(&state), Some(GarrisonRefusal::TankLimit));
    assert_eq!(state.world.tank_ids().count(), MAX_TANKS);
}

/// Admission waits for the world's material queries to settle, and gives the
/// garrison up if they never do. After the match's first step, only a step
/// that changes the world's bodies before its physics could keep them
/// unsettled, so the test holds them so.
#[test]
fn a_garrison_whose_queries_never_settle_gives_up() {
    let mut state = garrisoned(5);
    for _ in 0..59 {
        state.world.physics.material_queries_dirty = true;
        state.garrison.as_mut().unwrap().admit(&mut state.world);
        assert_eq!(state.garrison().unwrap().status, GarrisonStatus::Planned);
    }
    state.world.physics.material_queries_dirty = true;
    state.garrison.as_mut().unwrap().admit(&mut state.world);
    assert_eq!(refusal(&state), Some(GarrisonRefusal::Unsettled));
    idle(&mut state, 2);
    assert_eq!(state.world.tank_ids().count(), 0);
}
