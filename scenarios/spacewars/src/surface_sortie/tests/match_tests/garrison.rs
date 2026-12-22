//! The normal match's government garrison (#232): one tank of the initial
//! government, placed early in the match on the planet where no seat starts.
use super::*;
use crate::surface_sortie::garrison::{GARRISON_SITES, GarrisonRefusal, GarrisonStatus};
use crate::{
    Allegiance,
    tanks::{MAX_TANKS, TankId},
};
use engine_rapier::world::RayCastOptions;
use engine_terrain::{Brush, EditMode, TerrainEdit};
use std::f32::consts::{PI, TAU};

/// The garrison's tank and the rank of its site, once it is admitted.
pub(super) fn admitted(state: &SurfaceSortieState) -> (TankId, usize) {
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

pub(super) fn ground_units(state: &SurfaceSortieState, planet: usize, player: usize) -> u16 {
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
pub(super) fn way_out(state: &SurfaceSortieState, index: usize, tank: TankId) -> Vec2 {
    let chassis = state.world.tank_snapshot(tank).unwrap().assembly.chassis;
    (chassis.position - state.world.planets[index].position).normalized()
}

/// Whether a tank's ground lies nearly as far from both seats' ships, as
/// `start` held them when the match began, as the farthest ground a sweep of
/// the planet finds: whether its clearance falls short of the best by less
/// than half a site's spacing round the planet. Clearance changes slowly near
/// its best, so a few sites either side of the best one pass.
fn on_the_far_side(start: &SurfaceSortieState, state: &SurfaceSortieState, tank: TankId) -> bool {
    let radius = start.world.planets[1].radius;
    let half_spacing = radius * PI / GARRISON_SITES as f32;
    clearance(start, 1, way_out(state, 1, tank)) > best_clearance(start, 1) - half_spacing
}

/// Asserts that both seats' ships, positions, velocities and landings in
/// `state` match those in `plain`, a match on the same seed without a
/// garrison.
fn assert_seats_alike(plain: &SurfaceSortieState, state: &SurfaceSortieState, label: &str) {
    for seat in 0..2 {
        let (a, b) = (plain.observation(seat), state.observation(seat));
        let vehicle = state.pilots[seat].vehicle.0;
        let ships = (&state.world.ships[vehicle], &plain.world.ships[vehicle]);
        assert_eq!(ships.0, ships.1, "{label} {seat}");
        assert_eq!(
            (b.position, b.velocity),
            (a.position, a.velocity),
            "{label} {seat}"
        );
        assert_eq!(b.landing, a.landing, "{label} {seat}");
    }
}

/// A match on `seed` after its first step, with another tank put where its
/// garrison would stand, on the ground at the top-ranked site. Returns the
/// match, the other tank and that site's way out from the planet.
fn blocked(seed: u64) -> (SurfaceSortieState, TankId, Vec2) {
    let mut state = SurfaceSortieScenario::init_material_match(seed);
    let mut unblocked = state.clone();
    idle(&mut unblocked, 2);
    let (tank, site) = admitted(&unblocked);
    assert_eq!(site, 0, "{seed}");
    let first = way_out(&unblocked, 1, tank);
    idle(&mut state, 1);
    let at = ground(&state, 1, first).unwrap();
    let government = Allegiance::INITIAL_GOVERNMENT;
    let blocker = state.world.place_tank(at + first * 6.0, -first, government);
    (state, blocker.unwrap(), first)
}

/// Where a cast from above planet `index` first meets its material under
/// `up`.
pub(super) fn ground(state: &SurfaceSortieState, index: usize, up: Vec2) -> Option<Vec2> {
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

/// The normal match places one government tank in its second step, the
/// first after its queries settle, on the planet where no seat starts, on the
/// ground that lies farthest from both seats' ships. The tank is braked and
/// guarded, and once its wheels touch the ground, a few steps on, the
/// planet's claim counts it against both seats. Seeds 17 and 57 give that
/// planet a radius under 16, where placing a tank off the world's axes takes
/// the most work.
#[test]
fn a_garrison_takes_the_free_planet_in_the_second_step_and_opposes_both_seats() {
    for seed in [0, 1, 2, 3, 4, 5, 17, 57] {
        let mut state = SurfaceSortieScenario::init_material_match(seed);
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
        let mut plain = SurfaceSortieScenario::init_material_match_without_garrison(seed);
        assert!(plain.garrison().is_none(), "{seed}");
        let mut state = SurfaceSortieScenario::init_material_match(seed);
        for tick in 1..=300 {
            idle(&mut plain, 1);
            idle(&mut state, 1);
            assert!(!state.world.physics.material_queries_dirty, "{seed} {tick}");
            assert_seats_alike(&plain, &state, &format!("{seed} {tick}"));
        }
        admitted(&state);
    }
}

/// While a seat's wings move, each step changes its ship's hull before the
/// seats' controls, so the world's material queries are stale at the point in
/// the step where the garrison would be placed. The garrison waits, however long the wings keep
/// moving, and is placed in the first step where they rest, while both seats
/// fly exactly as they would in a match without a garrison.
#[test]
fn a_garrison_waits_while_a_seats_wings_move() {
    let dt = Duration::from_secs_f64(1.0 / 60.0);
    let brake = SurfaceSortieAction {
        brake_held: true,
        ..SurfaceSortieAction::default()
    };
    for seed in [0, 1, 2] {
        let mut plain = SurfaceSortieScenario::init_material_match_without_garrison(seed);
        assert!(plain.garrison().is_none(), "{seed}");
        let mut state = SurfaceSortieScenario::init_material_match(seed);
        let vehicle = state.pilots[0].vehicle.0;
        let mut placed = None;
        for tick in 1..=300u64 {
            // From the second step to the 120th, the first seat's wing key
            // flips every 10 steps, sooner than its wings can fold or open,
            // so they never rest. Its brake holds its ship against the thrust
            // that folded wings give, once neutral input in the first step
            // has armed its controls.
            let closed = (2..=120).contains(&tick) && (tick - 2) / 10 % 2 == 0;
            let input = if tick == 1 {
                SurfaceSortieAction::default()
            } else {
                brake
            };
            let actions = [
                input.encode(PlayerId::PLAYER_1),
                SurfaceWingAction { closed }.encode(PlayerId::PLAYER_1),
            ];
            let wings = state.world.ships[vehicle].wing_theta;
            SurfaceSortieScenario::step(&mut plain, &actions, dt);
            SurfaceSortieScenario::step(&mut state, &actions, dt);
            let moved = state.world.ships[vehicle].wing_theta != wings;
            assert!(!state.world.physics.material_queries_dirty, "{seed} {tick}");
            assert_seats_alike(&plain, &state, &format!("{seed} {tick}"));
            match state.garrison().unwrap().status {
                GarrisonStatus::Planned => assert!(tick == 1 || moved, "{seed} {tick}"),
                GarrisonStatus::Admitted { tick: at, .. } if placed.is_none() => {
                    assert!(!moved, "{seed} {tick}");
                    assert_eq!(at, tick, "{seed}");
                    placed = Some(tick);
                }
                GarrisonStatus::Admitted { .. } => {}
                status => panic!("{seed} {status:?}"),
            }
        }
        assert!(placed.is_some_and(|tick| tick > 120), "{seed} {placed:?}");
    }
}

/// The sites turn with their planet. A planet turned a third of the way round
/// before the match begins still takes its garrison on the ground farthest
/// from both seats' ships.
#[test]
fn a_turned_planet_takes_its_garrison_on_the_side_away_from_both_seats() {
    for seed in 0..3 {
        let mut state = SurfaceSortieScenario::init_material_match_without_garrison(seed);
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
    let (mut state, blocker, first) = blocked(5);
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
    let apart = libm::acosf(way_out(&state, 1, tank).dot(first));
    let spacing = TAU / GARRISON_SITES as f32;
    assert!((apart - spacing).abs() < spacing / 4.0, "{apart}");
}

/// The sites admission tries share the query work it may spend, so however
/// many refuse the tank, the step that places it spends no more. With the
/// top-ranked site blocked, admission places the tank at the next site given
/// exactly the work the top site's refusal and that placement take, and runs
/// out given a unit less.
#[test]
fn a_garrison_shares_its_work_among_the_sites_it_tries() {
    let (state, blocker, _) = blocked(5);
    let admit = |work: Option<usize>| {
        let mut state = state.clone();
        if let Some(work) = work {
            state.garrison.as_mut().unwrap().work = work;
        }
        idle(&mut state, 2);
        state
    };
    let ample = admit(None);
    assert_eq!(admitted(&ample).1, 1);
    let placing = ample.world.tank_admission_work().traversal;
    // Given only what placing the tank takes, the top site's refusal leaves
    // too little, and the placement runs out partway.
    let short = admit(Some(placing));
    assert_eq!(refusal(&short), Some(GarrisonRefusal::WorkLimit));
    assert_eq!(short.world.tank_ids().collect::<Vec<_>>(), [blocker]);
    let refusing = placing - short.world.tank_admission_work().traversal;
    assert!(refusing > 0);
    assert_eq!(admitted(&admit(Some(refusing + placing))).1, 1);
    let under = admit(Some(refusing + placing - 1));
    assert_eq!(refusal(&under), Some(GarrisonRefusal::WorkLimit));
}

/// Ground dug or blasted anywhere in the world leaves its material queries
/// stale from the start of the step that changes it, so that step can't place
/// the garrison, and the next one does.
#[test]
fn a_garrison_waits_out_a_step_that_changes_the_ground() {
    let mut state = SurfaceSortieScenario::init_material_match(5);
    idle(&mut state, 1);
    // A hole in the core of the first seat's planet, far from anything on it.
    let field = state.world.planet_terrain(0).unwrap();
    let center = field.local_to_cell(Vec2::ZERO).unwrap();
    let edit = TerrainEdit {
        brush: Brush::Circle { center, radius: 2 },
        mode: EditMode::Remove,
    };
    state.world.queue_planet_edit(0, edit).unwrap();
    idle(&mut state, 1);
    assert_eq!(state.garrison().unwrap().status, GarrisonStatus::Planned);
    idle(&mut state, 1);
    let GarrisonStatus::Admitted { tick, .. } = state.garrison().unwrap().status else {
        panic!("{:?}", state.garrison());
    };
    assert_eq!(tick, 3);
}

/// The garrison's tank is placed once. Once it is lost nothing replaces it,
/// and the planet's claim no longer counts it.
#[test]
fn a_lost_garrison_is_never_replaced() {
    let mut state = SurfaceSortieScenario::init_material_match(3);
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
        let mut state = SurfaceSortieScenario::init_material_match(11);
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
    let mut state = SurfaceSortieScenario::init_material_match_without_garrison(5);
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
    assert_eq!(state.garrison().unwrap().planet, None);
    assert_eq!(refusal(&state), Some(GarrisonRefusal::NoFreePlanet));
    idle(&mut state, 2);
    assert_eq!(state.world.tank_ids().count(), 0);
}

/// A planet with no ground at any site leaves the match without a garrison,
/// and says so.
#[test]
fn a_planet_without_ground_for_a_tank_has_no_garrison() {
    let mut state = SurfaceSortieScenario::init_material_match(5);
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

/// A garrison that runs out of the query work its admission may spend says
/// so, rather than that its planet has no ground for a tank.
#[test]
fn a_garrison_whose_placements_run_out_of_work_says_so() {
    let mut state = SurfaceSortieScenario::init_material_match(5);
    state.garrison.as_mut().unwrap().work = 256;
    idle(&mut state, 2);
    assert_eq!(refusal(&state), Some(GarrisonRefusal::WorkLimit));
    assert_eq!(state.world.tank_ids().count(), 0);
}

/// A world that already holds as many tanks as it may has no garrison, and
/// says so.
#[test]
fn a_world_full_of_tanks_has_no_garrison() {
    let mut state = SurfaceSortieScenario::init_material_match(5);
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

/// Admission waits for a step whose material queries are settled at the point
/// in it where the tank is placed, however many steps that takes. The test holds them stale
/// through a minute's attempts, then lets the next step's physics settle
/// them, and the step after places the tank.
#[test]
fn a_garrison_waits_however_long_the_queries_stay_stale() {
    let mut state = SurfaceSortieScenario::init_material_match(5);
    idle(&mut state, 1);
    for _ in 0..3600 {
        state.world.physics.material_queries_dirty = true;
        state.garrison.as_mut().unwrap().admit(&mut state.world);
        assert_eq!(state.garrison().unwrap().status, GarrisonStatus::Planned);
    }
    idle(&mut state, 1);
    assert_eq!(state.garrison().unwrap().status, GarrisonStatus::Planned);
    assert_eq!(state.world.tank_ids().count(), 0);
    idle(&mut state, 1);
    let (tank, _) = admitted(&state);
    assert_eq!(state.world.tank_ids().collect::<Vec<_>>(), [tank]);
}

/// A garrison's tank knocked off its planet is still a tank. Thrown hard into
/// space, it is never removed, its planet's claim stops counting it, and the
/// world's edge turns it back as it does every other body.
#[test]
fn a_garrison_thrown_into_space_stays_a_tank_inside_the_world() {
    let mut state = SurfaceSortieScenario::init_material_match(4);
    idle(&mut state, 120);
    let (tank, _) = admitted(&state);
    let planet = state.garrison().unwrap().planet.unwrap();
    assert_eq!(ground_units(&state, planet, 0), 1);
    let chassis = state.world.tank_snapshot(tank).unwrap().assembly.chassis;
    let out = (chassis.position - state.world.planets[planet].position).normalized();
    let body = state.world.physics.planet_body(planet);
    let ground = state
        .world
        .physics
        .world
        .motion(body)
        .unwrap()
        .linear_velocity;
    for body in state.world.tank_bodies(tank).unwrap() {
        let world = &mut state.world.physics.world;
        assert!(world.set_velocity(body, ground + out * 250.0, 0.0, true));
    }
    let radius = state.world.config.universe_radius as f32;
    let middle = Vec2::splat(radius);
    let mut farthest = 0.0f32;
    for tick in 1..=600 {
        idle(&mut state, 1);
        let chassis = state.world.tank_snapshot(tank).unwrap().assembly.chassis;
        farthest = farthest.max(chassis.position.distance_to(middle));
        assert!(farthest < radius, "{tick}: {farthest} of {radius}");
        if tick > 60 {
            assert_eq!(ground_units(&state, planet, 0), 0, "{tick}");
        }
    }
    assert!(
        farthest > radius - 5.0,
        "it reached the edge: {farthest} of {radius}"
    );
    assert!(matches!(
        state.garrison().unwrap().status,
        GarrisonStatus::Admitted { .. }
    ));
}

/// A garrison's tank thrown at the sun strikes it as a ship does, rather than
/// passing through, and the blow destroys it.
#[test]
fn a_garrison_thrown_at_the_sun_strikes_it() {
    // Seed 6's garrison stands on the side of its planet that faces the sun.
    let mut state = SurfaceSortieScenario::init_material_match(6);
    idle(&mut state, 120);
    let (tank, _) = admitted(&state);
    let planet = state.garrison().unwrap().planet.unwrap();
    let sun = state.world.sun.unwrap();
    let chassis = state.world.tank_snapshot(tank).unwrap().assembly.chassis;
    let toward = (sun.position - chassis.position).normalized();
    let out = (chassis.position - state.world.planets[planet].position).normalized();
    assert!(out.dot(toward) > 0.3, "its planet stands in the way");
    for body in state.world.tank_bodies(tank).unwrap() {
        let world = &mut state.world.physics.world;
        assert!(world.set_velocity(body, toward * 250.0, 0.0, true));
    }
    let mut nearest = f32::INFINITY;
    for _ in 0..240 {
        idle(&mut state, 1);
        let Some(tank) = state.world.tank_snapshot(tank) else {
            break;
        };
        let distance = tank.assembly.chassis.position.distance_to(sun.position);
        nearest = nearest.min(distance);
    }
    assert!(nearest > sun.radius - 10.0, "{nearest} of {}", sun.radius);
    assert!(state.world.tank_snapshot(tank).is_none(), "it survived");
}
