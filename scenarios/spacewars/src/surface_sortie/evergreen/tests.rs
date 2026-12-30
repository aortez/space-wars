use super::*;
use crate::surface_sortie::{
    SurfaceSortieAction, SurfaceSortieScenario, SurfaceWingAction,
    heavy_launch::HeavyLaunchObservation,
};
use engine_common::{MatchClimate, Scenario};
use engine_terrain::{Brush, EditMode, TerrainEdit};

const STEP: Duration = Duration::from_nanos(16_666_667);

fn hold_tool(owner: PlayerId) -> Vec<Action> {
    vec![
        SurfaceSortieAction::default().encode(owner),
        SurfaceWingAction { closed: true }.encode(owner),
    ]
}

fn step_ticks(state: &mut SurfaceSortieState, actions: &[Action], ticks: usize) {
    for _ in 0..ticks {
        SurfaceSortieScenario::step(state, actions, STEP);
    }
}

fn place_pilot_on_planet(state: &mut SurfaceSortieState, player: usize, planet: usize, pos: Vec2) {
    let frame = state.planet_frame(planet);
    let up = (pos - frame.position).normalized();
    let angle = rotation_for_direction(up);
    let vel = motion::point_velocity(frame, pos);
    let body = state.pilots[player].body().expect("pilot on foot").body();
    let _ = state.world.physics.world.set_pose(body, pos, angle, true);
    let _ = state
        .world
        .physics
        .world
        .set_velocity(body, vel, frame.angular_velocity, true);
    state.pilots[player].planet = planet;
}

#[test]
fn seeded_planetary_evergreens_root_on_orbiting_planets_without_disturbing_grass() {
    let mut grass_only = SurfaceSortieScenario::init_material_match(7);
    grass_only.enable_match_plants_with_climate(MatchClimate::Varied);

    let mut with_trees = SurfaceSortieScenario::init_material_match(7);
    with_trees.enable_match_plants_with_climate(MatchClimate::Varied);
    let planted = with_trees.enable_planetary_evergreens(7);

    assert!(
        planted >= 2,
        "expected a multi-tree evergreen grove across vegetated planets in seeded match, got {planted}"
    );
    assert_eq!(
        with_trees.match_planting(),
        grass_only.match_planting(),
        "seeding evergreens must preserve exact MatchPlanting"
    );
    assert_eq!(
        with_trees.grass_observation(),
        grass_only.grass_observation(),
        "seeding evergreens must preserve exact initial grass state"
    );
    assert_eq!(with_trees.planets(), grass_only.planets());
    assert_eq!(
        with_trees.wet_planet_indices(),
        grass_only.wet_planet_indices()
    );

    let barren: BTreeSet<usize> = with_trees
        .match_planting()
        .map(|p| p.barren.iter().map(|b| b.planet).collect())
        .unwrap_or_default();

    let initial = with_trees.evergreen_trees();
    assert_eq!(initial.len(), planted);
    let initial_radii: Vec<f32> = initial
        .iter()
        .map(|t| {
            assert!(!barren.contains(&t.planet), "never plant on barren planets");
            assert!(t.rooted, "planted tree {} must be rooted", t.slot);
            assert!(t.alive, "planted tree {} must be alive", t.slot);
            assert!(
                t.anchors > 0,
                "planted tree {} must hold root anchors",
                t.slot
            );
            assert!(
                t.wood_segments >= 10,
                "established conifer should have full crown"
            );
            t.position
                .distance_to(with_trees.world.planets[t.planet].position)
        })
        .collect();

    // Advance 3 seconds on orbiting, rotating planets with N-body gravity.
    step_ticks(&mut with_trees, &[], 180);

    let after = with_trees.evergreen_trees();
    assert_eq!(after.len(), initial.len());
    for (tree, start_r) in after.iter().zip(initial_radii.iter()) {
        assert!(
            tree.rooted,
            "tree {} lost footing while orbiting",
            tree.slot
        );
        assert!(
            tree.alive,
            "tree {} died unexpectedly while orbiting",
            tree.slot
        );
        assert_eq!(
            tree.breaks, 0,
            "orbiting motion must not snap tree {} hinges",
            tree.slot
        );
        let r = tree
            .position
            .distance_to(with_trees.world.planets[tree.planet].position);
        assert!(
            (r - start_r).abs() < 1.5,
            "tree {} drifted off its orbiting planet: start_r={start_r:.2}, now={r:.2}",
            tree.slot
        );
    }

    // Smoke-test rendering with living trees on moving planets.
    let frame = SurfaceSortieScenario::render_frame(&with_trees);
    assert!(!frame.layers.is_empty());
}

#[test]
fn cannon_blast_snaps_evergreen_boughs_and_cratering_uproots_and_kills_tree() {
    let mut state = SurfaceSortieScenario::init_material_match(11);
    let planet = 0usize;
    let frame = state.planet_frame(planet);
    let up = Vec2::Y;
    let surface = state
        .evergreen_surface_point(planet, frame, state.world.planets[planet].radius, up)
        .expect("surface point on planet 0");
    let slot = state
        .plant_evergreen_at(planet, surface)
        .expect("plant evergreen on planet 0");

    step_ticks(&mut state, &[], 30);
    let before = state.evergreen_trees()[slot];
    assert!(before.rooted && before.alive && before.breaks == 0);

    // Target an outer bough with direct laser + shell + cannon blast.
    let (target_entity, target_pos) = {
        let tree = &state.world.terrain.evergreens.trees[slot];
        let world = &state.world.physics.world;
        let frame = state.planet_frame(planet);
        let p = tree
            .prunable_branches(world, frame)
            .into_iter()
            .next()
            .expect("prunable outer bough");
        (p.body.entity, p.position)
    };

    assert!(record_evergreen_hit(
        &mut state.world.terrain,
        target_entity,
        EVERGREEN_SHELL_DAMAGE,
        target_pos,
        Vec2::X * 40.0,
    ));
    record_evergreen_blast(
        &mut state.world.terrain,
        target_pos,
        crate::cannon::BLAST.radius,
    );
    apply_evergreen_damage(&mut state.world);
    step_ticks(&mut state, &[], 30);

    let after_blast = state.evergreen_trees()[slot];
    assert!(
        after_blast.breaks >= 1,
        "direct cannon hit + blast must snap at least one evergreen bough hinge"
    );

    // Now crater straight beneath the tree's root anchors using a real queued TerrainEdit.
    let plate_pos = state.evergreen_trees()[slot].position;
    let local_root = state
        .world
        .physics
        .world
        .world_point_to_body(state.world.physics.planet_body(planet), plate_pos)
        .expect("planet-local root position");
    let center = state.world.terrain.planets[&planet]
        .field
        .local_to_cell(local_root)
        .expect("root cell");
    state
        .world
        .queue_planet_edit(
            planet,
            TerrainEdit {
                brush: Brush::Circle { center, radius: 8 },
                mode: EditMode::Remove,
            },
        )
        .expect("queue crater edit");

    step_ticks(&mut state, &[], 20);
    let uprooted = state.evergreen_trees()[slot];
    assert!(
        !uprooted.rooted && uprooted.anchors == 0,
        "cratering beneath roots must release all unsupported root anchors: {uprooted:?}"
    );

    // Advance biology ticks until the uprooted tree dies from water/root loss.
    let sun_pos = state.world.sun.map(|s| s.position);
    for _ in 0..120 {
        let planet_pos = state.world.planets[planet].position;
        let pt = state.world.terrain.planets.get(&planet);
        state.world.terrain.evergreens.trees[slot].step_biology(
            &mut state.world.physics.world,
            pt,
            planet_pos,
            sun_pos,
        );
        if !state.evergreen_trees()[slot].alive {
            break;
        }
    }
    let dead = state.evergreen_trees()[slot];
    assert!(
        !dead.alive && dead.live_wood == 0,
        "uprooted tree must die biologically: {dead:?}"
    );
}

#[test]
fn live_bough_pruning_and_crosscut_yield_75kg_timber_while_tree_regrows() {
    let mut state =
        SurfaceSortieScenario::init_crewed_escape_trial(42).expect("crewed escape pad initializes");
    let planet = 0usize;
    let frame = state.planet_frame(planet);
    let planet_rad = state.world.planets[planet].radius;
    // Plant on the opposite hemisphere well clear of the heavy launch pad.
    let up = Vec2::from_radians(std::f32::consts::FRAC_PI_2 + 1.2);
    let surface = state
        .evergreen_surface_point(planet, frame, planet_rad, up)
        .expect("clear surface point");
    let slot = state
        .plant_evergreen_at(planet, surface)
        .expect("plant established conifer");

    // Disable heavy launch interference and move pilot 0 right beside a low prunable bough.
    state.world.terrain.heavy_launches.clear();
    state.pilots[0].controls_armed = true;
    step_ticks(&mut state, &[], 20);

    let (parent_body, bough_hinge, expected_yield) = {
        let tree = &state.world.terrain.evergreens.trees[slot];
        let world = &state.world.physics.world;
        let frame = state.planet_frame(planet);
        let p = tree
            .prunable_branches(world, frame)
            .into_iter()
            .filter(|p| (p.yield_mass - EVERGREEN_FUEL_BLOCK_MASS).abs() < 0.005)
            .min_by(|a, b| {
                a.hinge_pos
                    .distance_to(surface)
                    .total_cmp(&b.hinge_pos.distance_to(surface))
            })
            .expect("75 kg-yielding outer bough");
        let parent_id = tree
            .wood
            .values()
            .find(|b| b.body == p.body)
            .expect("prunable branch entry")
            .parent;
        let parent_body = tree.wood[&parent_id].body;
        (parent_body, p.hinge_pos, p.yield_mass)
    };
    assert!(
        (expected_yield - EVERGREEN_FUEL_BLOCK_MASS).abs() < 0.005,
        "expected 75 kg fuel yield from Crosscut::Half, got {expected_yield:.4} t"
    );

    // Perch pilot squarely on the sturdy inner parent bough right beside the
    // outer bough's base hinge (just as players jetpack onto a lower bough).
    let half_h = SurfaceSortieState::spec().half_height();
    let pframe = state.planet_frame(planet);
    let ppose = state.world.physics.world.motion(parent_body).unwrap();
    let pup = (ppose.position - pframe.position).normalized();
    let _ = bough_hinge;
    place_pilot_on_planet(
        &mut state,
        0,
        planet,
        ppose.position + pup * (half_h + 0.36),
    );
    step_ticks(&mut state, &[], 35);

    let cue = state
        .evergreen_cut_observation(0)
        .expect("saw cue near prunable bough");
    assert_eq!(cue.kind, EvergreenCutKind::PruneBough);
    assert!(cue.ready_to_cut, "pilot should be ready to prune: {cue:?}");

    // Check HUD prompt & status text + render while cutting.
    let owner = state.pilots[0].owner;
    let saw_cmd = hold_tool(owner);
    step_ticks(&mut state, &saw_cmd, 30);
    let mid = state
        .evergreen_cut_observation(0)
        .expect("active pruning observation");
    assert!(
        mid.cutting && mid.progress > 0.1,
        "expected active pruning mid={mid:?}"
    );
    let hud = state.player_hud(0);
    assert!(
        hud.prompt
            .as_ref()
            .is_some_and(|p| p.title.contains("Pruning")),
        "expected pruning HUD prompt, got {:?}",
        hud.prompt
    );
    assert!(
        hud.note.contains("SAWING"),
        "expected SAWING HUD note, got {:?}",
        hud.note
    );
    let _ = SurfaceSortieScenario::render_frame(&state);

    // Finish the 1.2 s prune.
    step_ticks(&mut state, &saw_cmd, 75);
    assert_eq!(
        state.evergreen_prunes_completed(),
        1,
        "holding RB / J for 1.2 s should complete bough prune"
    );
    let tree_after_prune = state.evergreen_trees()[slot];
    assert!(tree_after_prune.rooted && tree_after_prune.alive);
    assert!(tree_after_prune.breaks >= 1);

    // Let the pruned 150 kg log fall and settle on the planet surface.
    step_ticks(&mut state, &[], 120);
    let loose_log = state.world.terrain.evergreens.trees[slot]
        .loose_segments(&state.world.physics.world)
        .next()
        .expect("fallen loose log segment");
    let log_pos = state
        .world
        .physics
        .world
        .motion(loose_log)
        .unwrap()
        .position;

    // Stand pilot beside the fallen log and crosscut it for 1.2 s.
    let lframe = state.planet_frame(planet);
    let lup = (log_pos - lframe.position).normalized();
    let lright = Vec2::new(lup.y, -lup.x);
    let stand_surface = state
        .evergreen_surface_point(
            planet,
            lframe,
            planet_rad,
            (log_pos + lright * 0.9 - lframe.position).normalized(),
        )
        .unwrap_or(log_pos);
    let stand_up = (stand_surface - lframe.position).normalized();
    place_pilot_on_planet(
        &mut state,
        0,
        planet,
        stand_surface + stand_up * (half_h + 0.08),
    );
    for tick in 0..90 {
        if state
            .evergreen_cut_observation(0)
            .is_some_and(|c| c.kind == EvergreenCutKind::CrosscutLog && c.ready_to_cut)
        {
            break;
        }
        let need_up = state
            .spaceling_snapshot(0)
            .is_some_and(|s| s.needs_get_up());
        let act = if need_up && tick % 16 < 6 {
            vec![
                SurfaceSortieAction {
                    primary_held: true,
                    ..Default::default()
                }
                .encode(owner),
            ]
        } else {
            Vec::new()
        };
        SurfaceSortieScenario::step(&mut state, &act, STEP);
    }

    let cut_cue = state
        .evergreen_cut_observation(0)
        .expect("crosscut cue near fallen log");
    assert_eq!(cut_cue.kind, EvergreenCutKind::CrosscutLog);
    assert!(
        cut_cue.ready_to_cut,
        "pilot should be ready to crosscut: {cut_cue:?}, suit={:?}",
        state.spaceling_snapshot(0)
    );

    let log_entity = cut_cue.target_entity.expect("target log entity");
    let target_log = BodyId::new(PhysicsId::new(log_entity), BodyRole::PRIMARY);
    let log_mass_before = state
        .world
        .physics
        .world
        .body_mass(target_log)
        .expect("target log mass before crosscut");
    step_ticks(&mut state, &saw_cmd, 95);
    assert_eq!(
        state.evergreen_crosscuts_completed(),
        1,
        "holding RB / J for 1.2 s should crosscut fallen log into fuel block (obs={:?}, suit={:?})",
        state.evergreen_cut_observation(0),
        state.spaceling_snapshot(0),
    );
    let offcuts = state.evergreen_offcuts();
    assert_eq!(offcuts.len(), 1);
    let block = offcuts[0];
    assert!(
        (block.mass - EVERGREEN_FUEL_BLOCK_MASS).abs() < 0.003,
        "crosscut timber block must weigh 75.0 kg (0.075 t), got {:.4} t",
        block.mass
    );
    assert!(
        state
            .world
            .terrain
            .wood
            .contains_key(&PhysicsId::new(block.id)),
        "harvested timber block must be registered in terrain.wood for gripping"
    );
    let rem_mass = state
        .world
        .physics
        .world
        .body_mass(target_log)
        .expect("shortened parent log mass");
    assert!(
        ((block.mass + rem_mass) - log_mass_before).abs() < 0.002,
        "crosscut must conserve mass exactly: {:.4} + {:.4} != {:.4}",
        block.mass,
        rem_mass,
        log_mass_before
    );
    let _ = SurfaceSortieScenario::render_frame(&state);

    // Verify the living rooted tree biologically regrows new wood once the
    // detached bough fragment withers and frees its cell on the crown.
    let wood_after_prune = state.evergreen_trees()[slot].wood_segments;
    let bright_sun = Some(lframe.position + up * 500.0);
    for _ in 0..400 {
        let planet_pos = state.world.planets[planet].position;
        let pt = state.world.terrain.planets.get(&planet);
        state.world.terrain.evergreens.trees[slot].step_biology(
            &mut state.world.physics.world,
            pt,
            planet_pos,
            bright_sun,
        );
        let obs = state.evergreen_trees()[slot];
        if obs.regrown_wood > 0 || obs.wood_segments > wood_after_prune {
            break;
        }
    }
    let regrown = state.evergreen_trees()[slot];
    assert!(
        regrown.regrown_wood > 0 || regrown.wood_segments > wood_after_prune,
        "living pruned conifer should biologically regrow new wood: {regrown:?}"
    );
}

#[test]
fn harvested_75kg_evergreen_timber_fuels_heavy_tank_via_fuel_press_and_bot() {
    let mut state =
        SurfaceSortieScenario::init_crewed_escape_trial(42).expect("crewed escape pad initializes");
    let planet = 0usize;
    // Remove all pre-staged feedstock blocks so ONLY Evergreen timber can fuel the rocket!
    for piece in state.world.terrain.heavy_launches[0].feedstock.drain(..) {
        state.world.terrain.wood.remove(&piece.body.entity);
        state.world.physics.world.remove_entity(piece.body.entity);
    }
    assert_eq!(state.heavy_launch(0).unwrap().feedstock_count, 0);
    assert_eq!(state.heavy_launch(0).unwrap().ore_on_gantry, 0);

    // Plant an established conifer on the planet, prune a 150 kg bough, and
    // crosscut it into a real 75.0 kg harvested timber block.
    let frame = state.planet_frame(planet);
    let planet_rad = state.world.planets[planet].radius;
    let tree_up = Vec2::from_radians(std::f32::consts::FRAC_PI_2 + 1.4);
    let tree_surface = state
        .evergreen_surface_point(planet, frame, planet_rad, tree_up)
        .expect("surface point for conifer");
    let slot = state
        .plant_evergreen_at(planet, tree_surface)
        .expect("plant conifer");
    step_ticks(&mut state, &[], 10);

    let bough = {
        let tree = &state.world.terrain.evergreens.trees[slot];
        let world = &state.world.physics.world;
        tree.prunable_branches(world, state.planet_frame(planet))
            .into_iter()
            .find(|p| (p.yield_mass - EVERGREEN_FUEL_BLOCK_MASS).abs() < 0.005)
            .expect("75 kg-yielding outer bough")
            .body
    };
    assert!(
        state.world.terrain.evergreens.trees[slot]
            .prune_branch(&mut state.world.physics.world, bough)
    );
    let (choice, mass) = state.world.terrain.evergreens.trees[slot]
        .best_crosscut(&state.world.physics.world, bough)
        .expect("best crosscut for 150 kg bough");
    assert!((mass - EVERGREEN_FUEL_BLOCK_MASS).abs() < 0.003);
    let offcut = state.world.terrain.evergreens.trees[slot]
        .split_log(
            &mut state.world.physics.world,
            &mut state.world.terrain.wood,
            bough,
            choice,
        )
        .expect("split 75 kg timber fuel block");

    // Stage the harvested 75 kg timber block on GANTRY_DECK right where a pilot
    // airlifts fuel feedstock, and confirm heavy launch observations recognize it.
    let (pad_origin, pad_up, pad_right) = state.heavy_pad_pose_for(0).expect("heavy pad pose");
    let gantry_top = state.heavy_gantry_top();
    let deck_pos = pad_origin + pad_right * (-2.35) + pad_up * (gantry_top + offcut.half.y + 0.03);
    let pframe = state.planet_frame(planet);
    let _ = state.world.physics.world.set_pose(
        offcut.body,
        deck_pos,
        rotation_for_direction(pad_up),
        true,
    );
    let _ = state.world.physics.world.set_velocity(
        offcut.body,
        motion::point_velocity(pframe, deck_pos),
        pframe.angular_velocity,
        true,
    );
    step_ticks(&mut state, &[], 15);

    let staged: HeavyLaunchObservation = state.heavy_launch(0).unwrap();
    assert_eq!(staged.feedstock_count, 1);
    assert_eq!(staged.ore_on_gantry, 1);
    assert!(staged.tank.fuel < 1e-4, "tank starts completely dry");

    // Hand off to canonical CrewLauncher: it must lock sled, mount tank, and
    // press the harvested 75 kg Evergreen timber block directly into HeavyTank!
    let mut crew = state
        .crew_launch_controller_for(0)
        .expect("crew launcher controller");
    let mut fueled = false;
    for _ in 0..3_600 {
        let actions = state
            .crew_launcher_actions_for(0, &mut crew)
            .expect("crew launcher actions");
        SurfaceSortieScenario::step(&mut state, &actions, STEP);
        let obs = state.heavy_launch(0).unwrap();
        if obs.tank.fuel >= 0.074 {
            fueled = true;
            break;
        }
    }
    let after = state.heavy_launch(0).unwrap();
    assert!(
        fueled && after.tank.fuel >= 0.074,
        "CrewLauncher + FuelPress must press 75 kg Evergreen timber into HeavyTank (fuel={:.4} t, stage={:?})",
        after.tank.fuel,
        crew.stage()
    );
    assert!(
        state.evergreen_offcuts().is_empty(),
        "consumed timber block must be removed from evergreens.offcuts"
    );
    assert!(
        !state.world.terrain.wood.contains_key(&offcut.body.entity),
        "consumed timber block must be removed from terrain.wood"
    );
}

#[test]
fn seeded_evergreens_survive_base_placement_storms_and_ccd_substeps() {
    use crate::surface_sortie::MatchRoster;
    let mut state =
        SurfaceSortieScenario::init_material_match_roster(7, MatchRoster::free_for_all(4));
    state.enable_seeded_atmospheres(7);
    state.enable_seeded_wind(7);
    state.enable_seeded_storms(7);
    state.enable_seeded_planet_water(7);
    state.enable_water_cycle(MatchClimate::Varied);
    assert!(state.enable_planetary_start());
    state.enable_lake_wildlife();
    state.enable_match_plants_with_climate(MatchClimate::Varied);
    let planted = state.enable_planetary_evergreens(7);
    assert!(
        planted >= 4,
        "expected seeded evergreen forest, got {planted}"
    );

    // Drive seat 0 through homeworld claim, Base placement (which inserts a
    // CCD-enabled Base body and triggers multi-substep CCD), and ORE mining.
    let mut launcher = state
        .foundry_controller_for(0)
        .expect("seat 0 foundry launcher");
    for _ in 0..1_200 {
        let actions = state.foundry_actions(&mut launcher).unwrap_or_default();
        SurfaceSortieScenario::step(&mut state, &actions, STEP);
    }

    assert!(
        state.base(0).is_some(),
        "seat 0 should claim homeworld and place its Base within 1200 ticks"
    );
    let after = state.evergreen_trees();
    assert_eq!(after.len(), planted);
    for tree in &after {
        assert!(
            tree.rooted && tree.alive && tree.breaks == 0,
            "tree {} must survive storms, Base CCD substeps, and mining intact: {tree:?}",
            tree.slot
        );
    }
    let audit = state.terrain_diagnostics();
    assert!(audit.issues.is_empty(), "terrain audit failed: {audit:?}");
    assert!(
        audit.max_speed < 60.0,
        "evergreen hinges must not explode on CCD substeps: {audit:?}"
    );
}
