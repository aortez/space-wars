use super::*;
use engine_rapier::world::{
    BodyId, BodyKind, BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec,
};
use engine_terrain::{Brush, Cell, CellDeposit, EditMode, TerrainEdit};

const DT: Duration = Duration::from_nanos(16_666_667);

pub(super) fn advance(state: &mut SurfaceSortieState, frames: usize) {
    for _ in 0..frames {
        SurfaceSortieScenario::step(state, &[], DT);
    }
}

fn fixture(seed: u64) -> SurfaceSortieState {
    SurfaceSortieScenario::init_grass_fixture(seed, None).unwrap()
}

// Hold the existing planet at local noon to isolate an occluder from sunset.
fn noon() -> SurfaceSortieState {
    let mut game = fixture(7);
    game.motion_preset = SurfaceMotionPreset::Stationary;
    game.world.planets[0].wrapper_omega = 0.;
    game
}

fn origin(state: &SurfaceSortieState) -> CellCoord {
    let [x, y] = state.grass.as_ref().unwrap().primary().origin;
    CellCoord::new(x, y)
}

#[test]
fn admission_is_bounded_repeatable_and_preserves_ore_footings_and_spawns() {
    let mut plain = SurfaceSortieScenario::material_surface_on(
        SurfaceSortieScenario::init(SurfaceMotionPreset::Orbit, 7),
        1,
        engine_terrain::TerrainSurface::Blocks,
    );
    assert!(plain.grass_observation().is_none());
    assert!(plain.cut_grass_bed().is_err());
    let original = plain.planet_terrain(0).unwrap();
    assert!(original.material(SOIL.id).is_none());
    assert_eq!(
        original.hash(),
        terrain::generate_field(SURFACE_RADIUS, 7).unwrap().hash()
    );
    let planted = fixture(7);
    let reset = fixture(7);
    assert_eq!(
        SurfaceSortieScenario::observe(&planted).payload,
        SurfaceSortieScenario::observe(&reset).payload
    );
    assert_eq!(
        plain.world.ships[0].position,
        planted.world.ships[0].position
    );
    let observation = planted.grass_observation().unwrap();
    assert!(
        observation.rejected_sites > 0 && observation.rejected_sites < FACES.len() * OFFSETS.len()
    );
    let field = planted.planet_terrain(0).unwrap();
    assert_eq!(field.revision(), 0);
    assert_ne!(field.hash(), original.hash());
    let mut changed = 0;
    for (before, after) in original.cells().iter().zip(field.cells()) {
        if before != after {
            changed += 1;
            assert_eq!(before.material, ROCK);
            assert_eq!(after.material, SOIL.id);
            assert_eq!(after.durability, SOIL.hardness);
        }
    }
    assert_eq!(changed, 14);
    for y in [-3., 0., 3.] {
        let c = field
            .local_to_cell(Vec2::new(
                SURFACE_RADIUS * BODY_BOUNDS_RADIUS_SCALE - 1.5,
                y,
            ))
            .unwrap();
        assert_eq!(field.cell(c), original.cell(c));
    }
    let mut ordinary = SurfaceSortieScenario::init_material_match(7);
    advance(&mut ordinary, 60);
    assert!(ordinary.grass.is_none());
    let payload: serde_json::Value =
        serde_json::from_slice(&SurfaceSortieScenario::observe(&ordinary).payload).unwrap();
    assert!(payload.get("grass").is_none());
    assert!(
        ordinary
            .world
            .terrain
            .planets
            .values()
            .all(|p| p.field.material(SOIL.id).is_none())
    );
}

#[test]
fn orbit_and_spin_have_the_same_paid_growth_in_all_dirt_modes() {
    let mut reference = None;
    for mode in [None, Some(DirtMode::Round), Some(DirtMode::Angular)] {
        let mut state = SurfaceSortieScenario::init_grass_fixture(7, mode).unwrap();
        let start = state.grass_observation().unwrap();
        let mut control = state.clone();
        control.grass = None;
        let mut paid = 0;
        for second in 1..=21 {
            advance(&mut state, 60);
            advance(&mut control, 60);
            let o = state.grass_observation().unwrap();
            assert_eq!(o.tick, second);
            assert!(o.tissues.len() <= MAX_TISSUES);
            assert_eq!(o.tissues.len(), (second as usize + 1).min(MAX_TISSUES));
            assert!(o.accepted[0] <= o.offered[0] && o.accepted[1] <= o.offered[1]);
            assert_eq!(o.offered[2], 0);
            paid += o.growth[0];
            let planet = state.world.planets[0];
            let local = state.planet_terrain(0).unwrap().cell_center(origin(&state));
            assert!(
                o.position
                    .distance_to(planet.position + local.rotate_radians(planet.wrapper_angle))
                    < 0.001
            );
            assert!(o.up.dot((o.position - planet.position).normalized()) > 0.99);
        }
        let end = state.grass_observation().unwrap();
        assert!(paid > 0);
        assert_eq!(end.contacts, 7);
        assert_eq!(end.offered, [112, 112, 0]);
        assert!(end.accepted[0] < end.offered[0]);
        assert_eq!(
            end.tissues.iter().filter(|t| t.role == Role::Shoot).count(),
            7
        );
        assert!(end.position.distance_to(start.position) > 100.);
        assert!(end.up.dot(start.up) < 0.97);
        assert_eq!(
            control.terrain_diagnostics().motion_hash,
            state.terrain_diagnostics().motion_hash
        );
        let history: Vec<_> = end
            .tissues
            .iter()
            .map(|t| (t.role, t.health, t.stores))
            .collect();
        assert_eq!(reference.get_or_insert(history.clone()), &history);
    }
}

#[test]
fn pause_clone_and_excavation_reconcile_before_further_intake() {
    let mut state = fixture(7);
    advance(&mut state, 1200);
    state.cut_grass_bed().unwrap();
    let before = SurfaceSortieScenario::observe(&state).payload;
    SurfaceSortieScenario::step(&mut state, &[], Duration::ZERO);
    assert_eq!(before, SurfaceSortieScenario::observe(&state).payload);
    let mut replay = state.clone();
    for copy in [&mut state, &mut replay] {
        advance(copy, 1);
        let cut = copy.grass_observation().unwrap();
        assert_eq!(cut.tick, 20);
        assert_eq!(cut.contacts, 6);
        assert!(cut.detached > 0);
        assert!(
            cut.tissues
                .iter()
                .all(|t| t.cell != cut.origin || t.support.is_none())
        );
        assert_eq!(
            copy.planet_terrain(0).unwrap().cell(origin(copy)),
            Some(Cell::VOID)
        );
        assert!(copy.world.terrain.mined_ore_sites.is_empty());
        assert!(copy.terrain_diagnostics().issues.is_empty());
        advance(copy, 59);
        let o = copy.grass_observation().unwrap();
        assert_eq!(o.offered, [96, 96, 0]);
        assert_eq!(o.tick, 21);
    }
    assert_eq!(
        SurfaceSortieScenario::observe(&state).payload,
        SurfaceSortieScenario::observe(&replay).payload
    );
    assert_eq!(
        state.grass.as_ref().unwrap().plants,
        replay.grass.as_ref().unwrap().plants
    );
}

#[test]
fn only_real_soil_supplies_roots_and_repeated_samples_do_not_feed_them() {
    let mut state = noon();
    let r = uptake(&state.world, [1000; 2]).unwrap();
    let before = state.grass_observation().unwrap();
    for id in [ROCK, ORE, MaterialId::VOID, SOIL.id] {
        let i = r
            .terrain
            .cells()
            .iter()
            .position(|c| c.material == id)
            .unwrap() as i32;
        let w = r.terrain.width() as i32;
        assert_eq!(r.soil([i % w, i / w]), (id == SOIL.id).then_some([1000; 2]));
    }
    for _ in 0..100 {
        assert_eq!(r.soil(before.origin), Some([1000; 2]));
        assert_eq!(state.grass_observation().unwrap(), before);
    }
    advance(&mut state, 60);
    let o = state.grass_observation().unwrap();
    assert_eq!(o.offered, [16, 16, 0]);
    assert_eq!(o.accepted, [10, 10, 0]);
    let mut dry = state.clone();
    dry.grass.as_mut().unwrap().availability = [1000, 0];
    advance(&mut state, 85 * 60);
    advance(&mut dry, 85 * 60);
    let healthy = state.grass_observation().unwrap();
    let stressed = dry.grass_observation().unwrap();
    assert_eq!(stressed.offered[1], 0);
    assert_eq!(stressed.accepted[1], 0);
    assert!(stressed.tissues.len() < healthy.tissues.len());
    assert!(stressed.tissues.iter().any(|t| t.health < 100));
    assert!(healthy.tissues.iter().all(|t| t.health == 100));
}

#[test]
fn damaged_soil_keeps_identity_and_quantity_through_release_and_deposit() {
    let mut state = fixture(1);
    let c = origin(&state);
    let brush = Brush::Circle {
        center: c,
        radius: 0,
    };
    state
        .world
        .queue_planet_edit(
            0,
            TerrainEdit {
                brush,
                mode: EditMode::Damage(20),
            },
        )
        .unwrap();
    advance(&mut state, 1);
    let field = state.planet_terrain(0).unwrap();
    let mut copy: Terrain = serde_json::from_slice(&serde_json::to_vec(field).unwrap()).unwrap();
    assert_eq!(copy.hash(), field.hash());
    let released = copy
        .apply_releasing(TerrainEdit {
            brush,
            mode: EditMode::Damage(40),
        })
        .unwrap();
    assert_eq!(released.cells.len(), 1);
    assert_eq!(copy.cell(c), Some(Cell::VOID));
    let sample = released.cells[0];
    assert_eq!(
        sample.cell,
        Cell {
            material: SOIL.id,
            durability: 40
        }
    );
    copy.deposit_cells(&[CellDeposit {
        cell: sample.cell,
        cell_size: sample.cell_size,
        coordinate: c,
    }])
    .unwrap();
    assert_eq!(copy.cells(), field.cells());
    for mode in [DirtMode::Round, DirtMode::Angular] {
        let mut game = state.clone();
        game.enable_dirt_mode(mode);
        let p = field.cell_center(c);
        let initial = game.terrain_diagnostics().occupied_cells;
        game.world.queue_fixture_release(0, p, 0).unwrap();
        advance(&mut game, 1);
        let audit = game.terrain_diagnostics();
        assert_eq!(initial, audit.occupied_cells + audit.loose_cells as u64);
        assert_eq!(
            game.world
                .loose_terrain()
                .unwrap()
                .iter()
                .next()
                .unwrap()
                .cell(),
            sample.cell
        );
        assert!(game.world.terrain.mined_ore_sites.is_empty());
        assert_eq!(game.grass_observation().unwrap().contacts, 1);
    }
}

fn block(world: &mut SpacewarsState, id: u64, point: Vec2, half: f32) {
    let entity = PhysicsId::new(id);
    let shape = ColliderSpec::cuboid(
        ColliderId::new(entity, ColliderRole::PRIMARY, 0),
        half,
        half,
    );
    assert!(world.physics.world.insert_body(
        BodyId::new(entity, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            position: point,
            ..Default::default()
        },
        &[shape],
    ));
}

#[test]
fn obstruction_rejects_the_whole_site_and_also_blocks_new_shoots() {
    let mut raw = SurfaceSortieScenario::init(SurfaceMotionPreset::Orbit, 1);
    let field = terrain::generate_field(SURFACE_RADIUS, 1).unwrap();
    let initial = field.hash();
    let (site, _) = choose_site(&raw.world, &field).unwrap();
    let center = raw.world.planets[0].position;
    let edge = field.cell_center(site.cell(HALF_WIDTH, 1));
    let angle = raw.world.planets[0].wrapper_angle;
    block(
        &mut raw.world,
        90001,
        center + edge.rotate_radians(angle),
        0.2,
    );
    assert!(!site.fits(&raw.world, 0, &field));
    block(&mut raw.world, 90002, center, 80.);
    assert!(choose_site(&raw.world, &field).is_err());
    assert_eq!(initial, field.hash());
    assert!(raw.world.planet_terrain(0).is_none());

    let mut game = fixture(1);
    let o = game.grass_observation().unwrap();
    let shoot = site.cell(0, 1);
    let clear = |game: &SurfaceSortieState| {
        let r = uptake(&game.world, [1000; 2]).unwrap();
        Habitat(&r, None).space_available([shoot.x, shoot.y], Role::Shoot, 1)
    };
    assert!(clear(&game));
    block(&mut game.world, 90003, o.position + o.up, 0.2);
    assert!(!clear(&game));
    assert_eq!(game.grass_observation().unwrap().contacts, 1);
}

#[test]
fn changing_soil_to_rock_or_replacing_the_body_cannot_revive_the_patch() {
    let mut state = fixture(1);
    advance(&mut state, 60);
    let mut replacement = state.clone();
    let same = replacement.planet_terrain(0).unwrap().clone();
    replacement.world.install_planet_field(0, same).unwrap();
    advance(&mut replacement, 1);
    let stale = replacement.grass_observation().unwrap();
    assert_eq!(stale.stale_support, 1);
    assert_eq!(stale.detached, 2);
    assert_eq!(stale.contacts, 0);

    let c = origin(&state);
    let field = &mut state.world.terrain.planets.get_mut(&0).unwrap().field;
    field.extract_individual_cells(&[c]).unwrap();
    field
        .deposit_cells(&[CellDeposit {
            cell: Cell {
                material: ROCK,
                durability: 100,
            },
            coordinate: c,
            cell_size: field.cell_size(),
        }])
        .unwrap();
    terrain::refresh_planet_terrain(&mut state.world, 0);
    advance(&mut state, 1);
    let after = state.grass_observation().unwrap();
    assert_eq!(after.detached, 2);
    assert_eq!(after.stale_support, 0);
    assert_eq!(after.crushed, 1);
    assert_eq!(after.tissues.len(), 1);
    assert!(after.tissues[0].support.is_none());
    advance(&mut state, 119);
    assert_eq!(state.grass_observation().unwrap().offered, [0; 3]);
}

mod barren;
mod damage_tests;
mod habitats;
mod matches;
pub(super) mod mixed;
mod pocket;
pub(super) mod recovery;
mod shoreline;
mod sunlight;
mod transfer;
