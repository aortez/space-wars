//! A match's government garrison (#232): one tank of the initial government,
//! placed in the match's first step on the planet where no seat starts.
use super::*;
use crate::surface_sortie::garrison::{GARRISON_SITES, GarrisonRefusal, GarrisonStatus};
use crate::{
    Allegiance,
    tanks::{MAX_TANKS, TankId},
};
use engine_rapier::world::RayCastOptions;
use engine_terrain::{Brush, EditMode, TerrainEdit};
use std::f32::consts::TAU;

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

/// A match that asks for a garrison places one government tank in its first
/// step, on the planet where no seat starts, at the site whose ground lies
/// farthest from both seats' ships. The tank is braked and guarded, and once
/// its wheels touch the ground, a few steps on, the planet's claim counts it
/// against both seats.
#[test]
fn a_garrison_takes_the_free_planet_in_the_first_step_and_opposes_both_seats() {
    for seed in 0..6 {
        let mut state = garrisoned(seed);
        let garrison = state.garrison().unwrap();
        assert_eq!(garrison.planet, Some(1), "{seed}");
        assert_eq!(garrison.status, GarrisonStatus::Planned, "{seed}");
        // The site whose ground lies farthest from the nearer seat's ship as
        // the match begins.
        let planet = state.world.planets[1];
        let ships = [state.world.ships[0].position, state.world.ships[1].position];
        let clearance = |site| {
            let at =
                planet.position + out(site).rotate_radians(planet.wrapper_angle) * planet.radius;
            ships
                .iter()
                .map(|ship| ship.distance_to(at))
                .fold(f32::INFINITY, f32::min)
        };
        let farthest = (0..GARRISON_SITES)
            .max_by(|&a, &b| clearance(a).total_cmp(&clearance(b)))
            .unwrap();
        idle(&mut state, 1);
        let (tank, site) = admitted(&state);
        let GarrisonStatus::Admitted { tick, .. } = state.garrison().unwrap().status else {
            unreachable!()
        };
        assert_eq!(tick, 1, "{seed}");
        assert_eq!(site, 0, "{seed}");
        assert_eq!(state.world.tank_ids().collect::<Vec<_>>(), [tank]);
        let snapshot = state.world.tank_snapshot(tank).unwrap();
        assert_eq!(snapshot.allegiance, Allegiance::INITIAL_GOVERNMENT);
        assert!(snapshot.command.brake, "{seed}");
        assert!(state.world.tank_guard(tank).is_some(), "{seed}");
        // The tank stands at that site, within half the spacing of sites.
        let planet = state.world.planets[1];
        let way = (snapshot.assembly.chassis.position - planet.position)
            .rotate_radians(-planet.wrapper_angle)
            .normalized();
        let half = (TAU / GARRISON_SITES as f32 / 2.0).cos();
        assert!(way.dot(out(farthest)) > half, "{seed} {way:?}");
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

/// The garrison's tank is placed once. Once it is lost nothing replaces it,
/// and the planet's claim no longer counts it.
#[test]
fn a_lost_garrison_is_never_replaced() {
    let mut state = garrisoned(3);
    idle(&mut state, 1);
    let (tank, _) = admitted(&state);
    let status = state.garrison().unwrap().status;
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
    idle(&mut state, 1);
    assert_eq!(refusal(&state), Some(GarrisonRefusal::NoSite));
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
    state.admit_garrison();
    assert_eq!(refusal(&state), Some(GarrisonRefusal::TankLimit));
    assert_eq!(state.world.tank_ids().count(), MAX_TANKS);
}

/// Admission waits for the world's material queries to settle, and gives the
/// garrison up if they never do.
#[test]
fn a_garrison_whose_queries_never_settle_gives_up() {
    let mut state = garrisoned(5);
    for _ in 0..59 {
        state.world.physics.material_queries_dirty = true;
        state.admit_garrison();
        assert_eq!(state.garrison().unwrap().status, GarrisonStatus::Planned);
    }
    state.world.physics.material_queries_dirty = true;
    state.admit_garrison();
    assert_eq!(refusal(&state), Some(GarrisonRefusal::Unsettled));
    idle(&mut state, 2);
    assert_eq!(state.world.tank_ids().count(), 0);
}
