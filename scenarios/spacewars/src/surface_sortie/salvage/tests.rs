use super::*;
use crate::surface_sortie::{
    foundry::{FOUNDRY_HALF, FoundryRecipe},
    heavy_launch::{ForwardOutpostBuilder, ForwardOutpostStage, FoundryStage, SILL_TOP},
};
use engine_common::Scenario;

const STEP: Duration = Duration::from_nanos(16_666_667);

fn planetary_start_state(seed: u64) -> SurfaceSortieState {
    let mut state = SurfaceSortieScenario::init_material_match(seed);
    state.enable_seeded_atmospheres(seed);
    state.enable_seeded_planet_water(seed);
    assert!(state.enable_planetary_start());
    state
}

fn anchor_home_foundry(state: &mut SurfaceSortieState, seat: usize) -> usize {
    let home = state.world.terrain.heavy_launch(seat).unwrap().planet;
    let mut bot = state
        .foundry_controller_for(seat)
        .expect("foundry controller");
    for _ in 0..1_200 {
        let actions = state.foundry_actions(&mut bot).unwrap_or_default();
        SurfaceSortieScenario::step(state, &actions, STEP);
        if state.has_anchored_foundry_on(home, seat) {
            break;
        }
    }
    assert!(
        state.has_anchored_foundry_on(home, seat),
        "seat {seat} should anchor homeworld Field Foundry"
    );
    home
}

fn place_pilot_grounded(
    state: &mut SurfaceSortieState,
    player: usize,
    planet: usize,
    world_pos: Vec2,
    facing: f32,
) {
    let frame = state.planet_frame(planet);
    let up = (world_pos - frame.position).normalized();
    let angle = rotation_for_direction(up);
    let pilot_body = state.pilots[player].body().expect("pilot on foot").body();
    let _ = state
        .world
        .physics
        .world
        .set_pose(pilot_body, world_pos, angle, true);
    let _ = state.world.physics.world.set_velocity(
        pilot_body,
        motion::point_velocity(frame, world_pos),
        frame.angular_velocity,
        true,
    );
    state.pilots[player].planet = planet;
    state.pilots[player].controls_armed = true;
    state.pilots[player].facing = facing;
    if let Some(body) = state.pilots[player].body_mut() {
        let _ = body.equip_jetpack(1.0);
    }
}

fn hold_tool_actions(player: PlayerId) -> [Action; 2] {
    [
        SurfaceSortieAction::default().encode(player),
        SurfaceWingAction { closed: true }.encode(player),
    ]
}

#[test]
fn spent_heavy_booster_torch_cut_conserves_mass_drains_energy_and_smelts_in_foundry() {
    let mut state = planetary_start_state(42);
    let home = anchor_home_foundry(&mut state, 0);

    // Move pilot right beside seat 0's active pre-launch 135 kg HeavyBooster.
    let (pad_origin, pad_up, pad_right) = state.heavy_pad_pose_for(0).unwrap();
    let booster_pos = state.heavy_launch(0).unwrap().booster;
    let booster_x = (booster_pos - pad_origin).dot(pad_right);
    let spec = SurfaceSortieState::spec();
    let stand_pos = pad_origin
        + pad_right * (booster_x + 0.95)
        + pad_up * (SILL_TOP + spec.half_height() + 0.04);
    place_pilot_grounded(&mut state, 0, home, stand_pos, -1.0);
    for _ in 0..25 {
        SurfaceSortieScenario::step(&mut state, &[], STEP);
    }

    // Active pre-launch booster must NEVER be torch-cuttable (avoids conflicting
    // with sled locking / tank clamping on J / RB).
    assert!(
        state.salvage_observation(0).is_none(),
        "pre-launch HeavyBooster must not be eligible for torch-cutting"
    );

    // Mark the booster spent (as after stage separation / return, with seat 0's
    // live starship commissioned) and re-check.
    state
        .world
        .terrain
        .heavy_launch_mut(0)
        .unwrap()
        .boarded_once = true;
    state.world.ships[0].dead = false;
    state.world.ships[0].form = ShipForm::Ship;
    state.world.ships[0].life = state.world.ships[0].life_max;
    // Step once to keep pose settled.
    SurfaceSortieScenario::step(&mut state, &[], STEP);
    let ready_obs = state
        .salvage_observation(0)
        .expect("spent HeavyBooster in reach must report SalvageObservation");
    assert!(
        ready_obs.ready_to_cut && !ready_obs.cutting,
        "expected ready_to_cut beside spent booster: {ready_obs:?}"
    );
    assert_eq!(ready_obs.target_kind, SalvageTargetKind::SpentBooster);
    assert!((ready_obs.yield_mass - SALVAGE_INGOT_MASS).abs() < 1e-5);
    let hud_ready = state.player_hud(0);
    assert!(
        hud_ready
            .prompt
            .as_ref()
            .is_some_and(|p| p.title.contains("SALVAGE")),
        "expected SALVAGE HUD prompt beside spent booster, got {:?}",
        hud_ready.prompt
    );

    // Hold J / RB to plasma-cut the 135 kg spent booster (allow extra ticks in
    // case the right sill finishes anchoring first on the same button).
    let energy_start = state.pilots[0].body().unwrap().energy();
    let mut saw_cutting = false;
    let mut saw_cut_hud = false;
    let mut min_energy = energy_start;
    let tool = hold_tool_actions(PlayerId::PLAYER_1);
    for _ in 0..220 {
        SurfaceSortieScenario::step(&mut state, &tool, STEP);
        let energy = state.pilots[0].body().unwrap().energy();
        min_energy = min_energy.min(energy);
        if let Some(s) = state.salvage_observation(0)
            && s.cutting
        {
            saw_cutting = true;
            let hud = state.player_hud(0);
            if hud
                .prompt
                .as_ref()
                .is_some_and(|p| p.title.contains("Torch-cutting"))
            {
                saw_cut_hud = true;
            }
            // Live rendering during active plasma torch cutting must succeed cleanly.
            let frame = SurfaceSortieScenario::render_frame(&state);
            assert!(!frame.layers.is_empty());
        }
        if state.salvage_cuts_completed() > 0 {
            break;
        }
    }
    assert!(saw_cutting, "must enter active plasma torch-cutting state");
    assert!(
        saw_cut_hud,
        "HUD must display Torch-cutting prompt during cut"
    );
    assert!(
        min_energy < energy_start - 0.15,
        "plasma torch cutting must drain real suit energy: start={energy_start:.3}, min={min_energy:.3}"
    );
    assert_eq!(state.salvage_cuts_completed(), 1);

    // HeavyLaunch observation remains valid after booster removal with booster_present == false.
    let post_hl = state
        .heavy_launch(0)
        .expect("heavy_launch observation must survive spent booster salvage");
    assert!(!post_hl.booster_present);
    let post_frame = SurfaceSortieScenario::render_frame(&state);
    assert!(!post_frame.layers.is_empty());

    // Verify exact 75 kg + 60 kg = 135 kg mass conservation on live Rapier bodies.
    let ingots = state.salvage_ingots();
    let scraps = state.salvage_scrap();
    assert_eq!(ingots.len(), 1, "expected 1 x 75 kg alloy ingot");
    assert_eq!(scraps.len(), 1, "expected 1 x 60 kg booster nozzle scrap");
    let ingot_id = PhysicsId::new(ingots[0].id);
    let scrap_id = PhysicsId::new(scraps[0].id);
    let ingot_mass = state
        .world
        .physics
        .world
        .body_mass(physics::primary_body(ingot_id))
        .expect("ingot Rapier mass");
    let scrap_mass = state
        .world
        .physics
        .world
        .body_mass(physics::primary_body(scrap_id))
        .expect("scrap Rapier mass");
    assert!(
        (ingot_mass - SALVAGE_INGOT_MASS).abs() < 1e-4,
        "expected 75 kg ingot, got {ingot_mass}"
    );
    assert!(
        (scrap_mass - BOOSTER_SCRAP_MASS).abs() < 1e-4,
        "expected 60 kg nozzle scrap, got {scrap_mass}"
    );
    assert!(
        (ingot_mass + scrap_mass - engine_rapier::thruster::ThrusterSpec::HEAVY.mass).abs() < 1e-4,
        "exact mass conservation 75 + 60 == 135 kg"
    );
    assert!(scraps[0].from_booster);

    // Stage the freshly cut 75 kg alloy ingot atop the anchored Field Foundry hearth
    // and smelt a real 72 kg DefenseTurret from salvaged booster metal!
    let (pad_origin, pad_up, pad_right) = state.heavy_pad_pose_for(0).unwrap();
    let frame = state.planet_frame(home);
    let foundry_pos = state.heavy_launch(0).unwrap().foundry.unwrap().position;
    let ingot_hearth = foundry_pos + pad_up * (FOUNDRY_HALF.y + SALVAGE_INGOT_HALF.y + 0.02);
    let _ = state.world.physics.world.set_pose(
        physics::primary_body(ingot_id),
        ingot_hearth,
        rotation_for_direction(pad_up),
        true,
    );
    let _ = state.world.physics.world.set_velocity(
        physics::primary_body(ingot_id),
        motion::point_velocity(frame, ingot_hearth),
        frame.angular_velocity,
        true,
    );
    state
        .world
        .terrain
        .heavy_launch_mut(0)
        .unwrap()
        .foundry
        .as_mut()
        .unwrap()
        .selected_recipe = Some(FoundryRecipe::DefenseTurret);
    let smelt_stand = pad_origin
        + pad_right * (super::foundry::FOUNDRY_X + 1.45)
        + pad_up * (SILL_TOP + spec.half_height() + 0.04);
    place_pilot_grounded(&mut state, 0, home, smelt_stand, -1.0);
    for _ in 0..20 {
        SurfaceSortieScenario::step(&mut state, &[], STEP);
    }
    assert!(
        state.heavy_launch(0).unwrap().foundry.unwrap().ore_ready,
        "75 kg salvaged booster ingot on hearth must satisfy DefenseTurret ore_ready"
    );
    for _ in 0..180 {
        SurfaceSortieScenario::step(&mut state, &tool, STEP);
        if state.heavy_launch(0).unwrap().turret.is_some() {
            break;
        }
    }
    assert!(
        state.heavy_launch(0).unwrap().turret.is_some(),
        "anchored Field Foundry must cast DefenseTurret from salvaged 75 kg booster ingot (foundry={:?})",
        state.heavy_launch(0).unwrap().foundry
    );
    assert!(
        state.salvage_ingots().is_empty(),
        "consumed salvage ingot must be removed from salvage registry and physics world"
    );
}

#[test]
fn shattered_defense_drops_56kg_wreck_and_dual_45kg_plates_smelt_72kg_turret() {
    let mut state = planetary_start_state(42);
    let home = anchor_home_foundry(&mut state, 0);
    let spec = SurfaceSortieState::spec();

    // Forge a 72 kg FoundryCanopy onto the anchored homeworld foundry.
    let (pad_origin, pad_up, pad_right) = state.heavy_pad_pose_for(0).unwrap();
    let frame = state.planet_frame(home);
    let foundry_pos = state.heavy_launch(0).unwrap().foundry.unwrap().position;
    let seed_ingot = state.world.terrain.salvage.allocate_id();
    let ingot_pos = foundry_pos + pad_up * (FOUNDRY_HALF.y + SALVAGE_INGOT_HALF.y + 0.02);
    let piece = insert_salvage_body(
        &mut state.world.physics.world,
        &mut state.world.terrain.wood,
        seed_ingot,
        SALVAGE_INGOT_HALF,
        SALVAGE_INGOT_MASS,
        0.9,
        ingot_pos,
        rotation_for_direction(pad_up),
        motion::point_velocity(frame, ingot_pos),
        frame.angular_velocity,
        frame.linear_velocity.length_squared() > 1e-4,
    )
    .unwrap();
    state.world.terrain.salvage.ingots.insert(
        seed_ingot,
        SalvageIngot {
            piece,
            mass: SALVAGE_INGOT_MASS,
            source: SalvageTargetKind::SpentBooster,
        },
    );
    state
        .world
        .terrain
        .heavy_launch_mut(0)
        .unwrap()
        .foundry
        .as_mut()
        .unwrap()
        .selected_recipe = Some(FoundryRecipe::FoundryCanopy);
    let smelt_stand = pad_origin
        + pad_right * (super::foundry::FOUNDRY_X + 1.45)
        + pad_up * (SILL_TOP + spec.half_height() + 0.04);
    place_pilot_grounded(&mut state, 0, home, smelt_stand, -1.0);
    for _ in 0..25 {
        SurfaceSortieScenario::step(&mut state, &[], STEP);
    }
    let tool = hold_tool_actions(PlayerId::PLAYER_1);
    for _ in 0..180 {
        SurfaceSortieScenario::step(&mut state, &tool, STEP);
        if state.heavy_launch(0).unwrap().canopy.is_some() {
            break;
        }
    }
    assert!(
        state.heavy_launch(0).unwrap().canopy.is_some(),
        "expected FoundryCanopy to cast (foundry={:?})",
        state.heavy_launch(0).unwrap().foundry
    );

    // Shatter the 72 kg FoundryCanopy with direct weapon damage -> verify exact
    // 2 × 8 kg spall fragments + 1 × 56 kg CanopyHull BattlefieldWreck = 72 kg!
    let canopy_id = state
        .world
        .terrain
        .heavy_launch(0)
        .unwrap()
        .ids
        .foundry_canopy;
    let c_pos = state.heavy_launch(0).unwrap().canopy.unwrap().position;
    let frags_before = state
        .world
        .debris
        .iter()
        .filter(|d| d.kind == DebrisKind::Fragment)
        .count();
    state
        .world
        .terrain
        .defense_hits
        .push(super::heavy_launch::defense::DefenseHit {
            entity: canopy_id,
            damage: 200.0,
            point: c_pos,
            direction: -pad_up,
        });
    super::heavy_launch::defense::apply_surface_defense_damage(&mut state.world);
    let frags_after = state
        .world
        .debris
        .iter()
        .filter(|d| d.kind == DebrisKind::Fragment)
        .count();
    assert_eq!(
        frags_after - frags_before,
        4,
        "expected 4 × 4.5 kg spall shards"
    );
    let wrecks = state.salvage_wrecks();
    assert_eq!(
        wrecks.len(),
        1,
        "shattered canopy must drop 1 x 56 kg wreck"
    );
    assert_eq!(wrecks[0].kind, WreckKind::CanopyHull);
    assert!((wrecks[0].mass - DEFENSE_WRECK_MASS).abs() < 1e-4);

    // Let spatial queries flush after wreck insertion, then settle the wreck
    // onto the left apron and verify it is NOT grippable before torch-cutting.
    SurfaceSortieScenario::step(&mut state, &[], STEP);
    let wreck_id = PhysicsId::new(wrecks[0].id);
    let (pad_origin, _pad_up, pad_right) = state.heavy_pad_pose_for(0).unwrap();
    let frame = state.planet_frame(home);
    let ray_r = state.world.planets[home].radius * 1.35 + 4.0;
    let cut_dir = (pad_origin - pad_right * 8.2 - frame.position).normalized();
    let ground = state
        .world
        .physics
        .material_ground_ray(home, frame.position + cut_dir * ray_r, -cut_dir, ray_r)
        .expect("ground left of foundry");
    let cut_up = (ground.point - frame.position).normalized();
    let cut_right = Vec2::new(cut_up.y, -cut_up.x);
    let wreck_pos = ground.point + cut_up * 0.14;
    let _ = state.world.physics.world.set_pose(
        physics::primary_body(wreck_id),
        wreck_pos,
        rotation_for_direction(cut_up),
        true,
    );
    let _ = state.world.physics.world.set_velocity(
        physics::primary_body(wreck_id),
        motion::point_velocity(frame, wreck_pos),
        frame.angular_velocity,
        true,
    );
    let p_dir = (ground.point + cut_right * 0.90 - frame.position).normalized();
    let p_ground = state
        .world
        .physics
        .material_ground_ray(home, frame.position + p_dir * ray_r, -p_dir, ray_r)
        .expect("pilot ground left of foundry");
    let p_up = (p_ground.point - frame.position).normalized();
    let pilot_pos = p_ground.point + p_up * (spec.half_height() + 0.03);
    place_pilot_grounded(&mut state, 0, home, pilot_pos, -1.0);
    for _ in 0..30 {
        SurfaceSortieScenario::step(&mut state, &[], STEP);
    }
    // Tapping grip beside an uncut wreck must NOT grip the wreck itself.
    let grip_tap = [SurfaceSortieAction {
        brake_held: true,
        ..Default::default()
    }
    .encode(PlayerId::PLAYER_1)];
    SurfaceSortieScenario::step(&mut state, &grip_tap, STEP);
    assert!(
        state.pilots[0]
            .body()
            .unwrap()
            .grip(&state.world.physics.world)
            .is_none(),
        "uncut BattlefieldWreck must not be accidentally grippable"
    );

    // Torch-cut the 56 kg CanopyHull wreck -> exact 45 kg plate + 11 kg scrap!
    for _ in 0..160 {
        SurfaceSortieScenario::step(&mut state, &tool, STEP);
        if state.salvage_cuts_completed() == 1 {
            break;
        }
    }
    assert_eq!(
        state.salvage_cuts_completed(),
        1,
        "CanopyHull cut failed: obs={:?}, suit={:?}, wrecks={:?}",
        state.salvage_observation(0),
        state.spaceling_snapshot(0),
        state.salvage_wrecks()
    );
    let ingots = state.salvage_ingots();
    let scraps = state.salvage_scrap();
    assert_eq!(ingots.len(), 1);
    assert_eq!(scraps.len(), 1);
    assert!((ingots[0].mass - SALVAGE_PLATE_MASS).abs() < 1e-4);
    assert!((scraps[0].mass - DEFENSE_SCRAP_MASS).abs() < 1e-4);
    assert!((ingots[0].mass + scraps[0].mass - DEFENSE_WRECK_MASS).abs() < 1e-4);

    // Stage the single 45 kg plate on the hearth:
    // - MUST be rejected for 72 kg DefenseTurret (honest mass conservation!)
    // - MUST be accepted for 45 kg HeavyTank
    let plate1_id = PhysicsId::new(ingots[0].id);
    let (_pad_origin, pad_up, pad_right) = state.heavy_pad_pose_for(0).unwrap();
    let frame = state.planet_frame(home);
    let foundry_pos = state.heavy_launch(0).unwrap().foundry.unwrap().position;
    let p1_pos =
        foundry_pos - pad_right * 0.25 + pad_up * (FOUNDRY_HALF.y + SALVAGE_PLATE_HALF.y + 0.02);
    let _ = state.world.physics.world.set_pose(
        physics::primary_body(plate1_id),
        p1_pos,
        rotation_for_direction(pad_up),
        true,
    );
    let _ = state.world.physics.world.set_velocity(
        physics::primary_body(plate1_id),
        motion::point_velocity(frame, p1_pos),
        frame.angular_velocity,
        true,
    );
    state
        .world
        .terrain
        .heavy_launch_mut(0)
        .unwrap()
        .foundry
        .as_mut()
        .unwrap()
        .selected_recipe = Some(FoundryRecipe::DefenseTurret);
    for _ in 0..20 {
        SurfaceSortieScenario::step(&mut state, &[], STEP);
    }
    assert!(
        !state.heavy_launch(0).unwrap().foundry.unwrap().ore_ready,
        "single 45 kg salvage plate must NOT satisfy 72 kg DefenseTurret"
    );
    state
        .world
        .terrain
        .heavy_launch_mut(0)
        .unwrap()
        .foundry
        .as_mut()
        .unwrap()
        .selected_recipe = Some(FoundryRecipe::HeavyTank);
    assert!(
        state.heavy_launch(0).unwrap().foundry.unwrap().ore_ready,
        "single 45 kg salvage plate MUST satisfy 45 kg HeavyTank"
    );

    // Now place a second 45 kg salvage plate on the hearth (total 90 kg >= 72 kg)
    // and verify dual-plate smelting casts a real 72 kg DefenseTurret while
    // consuming BOTH plates honestly!
    let plate2_id = state.world.terrain.salvage.allocate_id();
    let (pad_origin, pad_up, pad_right) = state.heavy_pad_pose_for(0).unwrap();
    let frame = state.planet_frame(home);
    let foundry_pos = state.heavy_launch(0).unwrap().foundry.unwrap().position;
    let p2_pos =
        foundry_pos + pad_right * 0.25 + pad_up * (FOUNDRY_HALF.y + SALVAGE_PLATE_HALF.y + 0.02);
    let piece2 = insert_salvage_body(
        &mut state.world.physics.world,
        &mut state.world.terrain.wood,
        plate2_id,
        SALVAGE_PLATE_HALF,
        SALVAGE_PLATE_MASS,
        0.9,
        p2_pos,
        rotation_for_direction(pad_up),
        motion::point_velocity(frame, p2_pos),
        frame.angular_velocity,
        frame.linear_velocity.length_squared() > 1e-4,
    )
    .unwrap();
    state.world.terrain.salvage.ingots.insert(
        plate2_id,
        SalvageIngot {
            piece: piece2,
            mass: SALVAGE_PLATE_MASS,
            source: SalvageTargetKind::Wreck(WreckKind::TurretHull),
        },
    );
    state
        .world
        .terrain
        .heavy_launch_mut(0)
        .unwrap()
        .foundry
        .as_mut()
        .unwrap()
        .selected_recipe = Some(FoundryRecipe::DefenseTurret);
    let smelt_stand = pad_origin
        + pad_right * (super::foundry::FOUNDRY_X + 1.45)
        + pad_up * (SILL_TOP + spec.half_height() + 0.04);
    place_pilot_grounded(&mut state, 0, home, smelt_stand, -1.0);
    for _ in 0..20 {
        SurfaceSortieScenario::step(&mut state, &[], STEP);
    }
    assert!(
        state.heavy_launch(0).unwrap().foundry.unwrap().ore_ready,
        "two 45 kg salvage plates (90 kg) on hearth must satisfy 72 kg DefenseTurret"
    );
    // Clear any stray spall fragment that may have bounced onto the hearth from
    // shattering the canopy directly overhead earlier in this test.
    state.world.debris.clear();
    SurfaceSortieScenario::step(&mut state, &[], STEP);
    for _ in 0..180 {
        SurfaceSortieScenario::step(&mut state, &tool, STEP);
        if state.heavy_launch(0).unwrap().turret.is_some() {
            break;
        }
    }
    assert!(
        state.heavy_launch(0).unwrap().turret.is_some(),
        "dual 45 kg salvage plates must smelt a real 72 kg DefenseTurret (foundry={:?}, ingots={:?}, suit={:?})",
        state.heavy_launch(0).unwrap().foundry,
        state.salvage_ingots(),
        state.spaceling_snapshot(0).map(|s| s.motion.position)
    );
    assert!(
        state.salvage_ingots().is_empty(),
        "dual-plate cast must consume BOTH 45 kg salvage plates"
    );
}

#[test]
fn downed_ship_and_destroyed_tank_drop_150kg_wrecks_yielding_two_75kg_ingots() {
    let mut state = planetary_start_state(42);
    let home = state.world.terrain.heavy_launch(0).unwrap().planet;
    let spec = SurfaceSortieState::spec();

    // 1. Shoot down seat 1's live Spacewars Ship 16 m above seat 0's homeworld
    //    and verify a 150 kg ShipHull BattlefieldWreck drops onto the battlefield.
    let (pad_origin, pad_up, pad_right) = state.heavy_pad_pose_for(0).unwrap();
    let frame = state.planet_frame(home);
    let mut ship1 = state.replacement_ship(1);
    ship1.dead = true;
    ship1.fragmented = false;
    ship1.form = ShipForm::Ship;
    ship1.life = 0.0;
    ship1.direction = pad_right;
    ship1.rotation_radians = rotation_for_direction(pad_right);
    ship1.position = pad_origin + pad_up * 16.0 - SHIP_PIVOT;
    ship1.velocity = motion::point_velocity(frame, pad_origin + pad_up * 16.0);
    state.world.ships[1] = ship1;
    SurfaceSortieScenario::step(&mut state, &[], STEP);

    let ship_wreck = state
        .salvage_wrecks()
        .into_iter()
        .find(|w| w.kind == WreckKind::ShipHull)
        .expect("downed Spacewars Ship near planet must drop a 150 kg ShipHull wreck");
    assert!((ship_wreck.mass - HEAVY_WRECK_MASS).abs() < 1e-4);
    assert_eq!(ship_wreck.cuts_remaining, 2);

    // 2. Spawn a live Spacewars Tank on homeworld and destroy it -> verify a
    //    150 kg TankHull BattlefieldWreck drops as well.
    let tank_probe = pad_origin + pad_right * (-12.0);
    let tank_hit = state
        .world
        .physics
        .material_ground_ray(home, tank_probe + pad_up * 3.0, -pad_up, 6.0)
        .expect("ground for tank");
    let tank_up = (tank_hit.point - frame.position).normalized();
    let tank_pose = engine_rapier::rover::RoverSpawnPose {
        wheel_center: tank_hit.point + tank_up * 0.72,
        up_angle: libm::atan2f(tank_up.y, tank_up.x),
    };
    let tank_id = state
        .world
        .physics
        .tanks
        .insert(
            &mut state.world.physics.world,
            tank_pose,
            physics::tank_spec(),
            crate::Allegiance::Player(PlayerId::PLAYER_2),
        )
        .expect("spawn tank");
    state.world.physics.tanks.damage(
        tank_id,
        crate::tanks::TankDamage {
            tick: state.tick(),
            cause: crate::tanks::TankDamageCause::Laser,
            amount: 200.0,
            source: Some(crate::Allegiance::Player(PlayerId::PLAYER_1)),
        },
    );
    SurfaceSortieScenario::step(&mut state, &[], STEP);
    let tank_wreck = state
        .salvage_wrecks()
        .into_iter()
        .find(|w| w.kind == WreckKind::TankHull)
        .expect("destroyed Spacewars Tank on planet must drop a 150 kg TankHull wreck");
    assert!((tank_wreck.mass - HEAVY_WRECK_MASS).abs() < 1e-4);
    assert_eq!(tank_wreck.cuts_remaining, 2);

    // 3. Clear flying breakup shrapnel so the settled 150 kg ShipHull wreck
    //    stays undisturbed while we test TWO consecutive 1.5 s plasma torch cuts
    //    -> exact 2 × 75 kg = 150 kg!
    state.world.debris.clear();
    SurfaceSortieScenario::step(&mut state, &[], STEP);
    let ship_wreck_id = PhysicsId::new(ship_wreck.id);
    let (pad_origin, _pad_up, pad_right) = state.heavy_pad_pose_for(0).unwrap();
    let frame = state.planet_frame(home);
    let cut_dir = (pad_origin - pad_right * 8.5 - frame.position).normalized();
    let ray_r = state.world.planets[home].radius * 1.35 + 4.0;
    let cut_ground = state
        .world
        .physics
        .material_ground_ray(home, frame.position + cut_dir * ray_r, -cut_dir, ray_r)
        .expect("cut ground");
    let cut_up = (cut_ground.point - frame.position).normalized();
    // Drop gently from 42 cm clearance so the 1.04 m hull settles onto curved
    // bedrock cleanly without corner penetration kick.
    let w_pos = cut_ground.point + cut_up * 0.42;
    let _ = state.world.physics.world.set_pose(
        physics::primary_body(ship_wreck_id),
        w_pos,
        rotation_for_direction(cut_up),
        true,
    );
    let _ = state.world.physics.world.set_velocity(
        physics::primary_body(ship_wreck_id),
        motion::point_velocity(frame, w_pos),
        frame.angular_velocity,
        true,
    );
    for _ in 0..35 {
        SurfaceSortieScenario::step(&mut state, &[], STEP);
    }
    // Stand pilot beside the settled ShipHull wreck's actual resting position.
    let settled_w = state
        .salvage_wrecks()
        .into_iter()
        .find(|w| w.id == ship_wreck.id)
        .expect("settled ShipHull wreck");
    let frame = state.planet_frame(home);
    let settled_up = (settled_w.position - frame.position).normalized();
    let settled_right = Vec2::new(settled_up.y, -settled_up.x);
    let p_dir = (settled_w.position + settled_right * 0.95 - frame.position).normalized();
    let p_ground = state
        .world
        .physics
        .material_ground_ray(home, frame.position + p_dir * ray_r, -p_dir, ray_r)
        .expect("pilot cut ground");
    let p_up = (p_ground.point - frame.position).normalized();
    let p_pos = p_ground.point + p_up * (spec.half_height() + 0.03);
    place_pilot_grounded(&mut state, 0, home, p_pos, -1.0);
    for _ in 0..25 {
        SurfaceSortieScenario::step(&mut state, &[], STEP);
    }

    let tool = hold_tool_actions(PlayerId::PLAYER_1);
    // Cut 1: 150 kg -> 75 kg ingot + 75 kg half-wreck (`cuts_remaining == 1`).
    for _ in 0..160 {
        SurfaceSortieScenario::step(&mut state, &tool, STEP);
        if state.salvage_cuts_completed() == 1 {
            break;
        }
    }
    assert_eq!(
        state.salvage_cuts_completed(),
        1,
        "Cut 1 on 150 kg ShipHull failed: obs={:?}, suit={:?}, wrecks={:?}",
        state.salvage_observation(0),
        state.spaceling_snapshot(0),
        state.salvage_wrecks()
    );
    assert_eq!(state.salvage_ingots().len(), 1);
    assert!((state.salvage_ingots()[0].mass - SALVAGE_INGOT_MASS).abs() < 1e-4);
    let rem_ship_wreck = state
        .salvage_wrecks()
        .into_iter()
        .find(|w| w.kind == WreckKind::ShipHull)
        .expect("first cut on 150 kg ShipHull must leave 75 kg half-wreck");
    assert_eq!(rem_ship_wreck.cuts_remaining, 1);
    assert!((rem_ship_wreck.mass - SALVAGE_INGOT_MASS).abs() < 1e-4);

    // Recharge suit energy briefly, step beside the remaining 75 kg half-wreck,
    // and perform Cut 2 -> second 75 kg ingot, ShipHull completely salvaged!
    let rem_pos = rem_ship_wreck.position;
    let frame = state.planet_frame(home);
    let rem_up = (rem_pos - frame.position).normalized();
    let rem_right = Vec2::new(rem_up.y, -rem_up.x);
    let p2_dir = (rem_pos + rem_right * 0.85 - frame.position).normalized();
    let p2_ground = state
        .world
        .physics
        .material_ground_ray(home, frame.position + p2_dir * ray_r, -p2_dir, ray_r)
        .expect("pilot cut 2 ground");
    let p2_up = (p2_ground.point - frame.position).normalized();
    place_pilot_grounded(
        &mut state,
        0,
        home,
        p2_ground.point + p2_up * (spec.half_height() + 0.03),
        -1.0,
    );
    for _ in 0..30 {
        SurfaceSortieScenario::step(&mut state, &[], STEP);
    }
    for _ in 0..160 {
        SurfaceSortieScenario::step(&mut state, &tool, STEP);
        if state.salvage_cuts_completed() == 2 {
            break;
        }
    }
    assert_eq!(
        state.salvage_cuts_completed(),
        2,
        "Cut 2 on remaining 75 kg ShipHull failed: obs={:?}, suit={:?}, wrecks={:?}",
        state.salvage_observation(0),
        state.spaceling_snapshot(0),
        state.salvage_wrecks()
    );
    assert_eq!(state.salvage_ingots().len(), 2);
    assert!(
        state
            .salvage_ingots()
            .iter()
            .all(|i| (i.mass - SALVAGE_INGOT_MASS).abs() < 1e-4),
        "both cuts from 150 kg ShipHull must yield 75 kg alloy ingots"
    );
    assert!(
        !state
            .salvage_wrecks()
            .iter()
            .any(|w| w.kind == WreckKind::ShipHull),
        "second cut must finish consuming the 150 kg ShipHull wreck"
    );
}

#[test]
fn forward_outpost_builder_salvages_battlefield_wreck_to_forge_defense_turret_without_ore() {
    let mut state = planetary_start_state(42);
    let home0 = state.world.terrain.heavy_launch(0).unwrap().planet;
    let home1 = state.world.terrain.heavy_launch(1).unwrap().planet;
    let planet1 = (0..state.world.planets.len())
        .find(|&p| p != home0 && p != home1)
        .expect("neutral Planet 1");

    // Advance 2 ticks so Rapier's material query pipeline is fresh after init,
    // and clear neutral garrison tanks cleanly.
    for _ in 0..2 {
        SurfaceSortieScenario::step(&mut state, &[], STEP);
    }
    state.world.clear_tanks();
    SurfaceSortieScenario::step(&mut state, &[], STEP);

    // Mark seat 0 post-launch with Forward Foundry Kit loaded and claim Planet 1.
    state
        .world
        .terrain
        .heavy_launch_mut(0)
        .unwrap()
        .boarded_once = true;
    state.pilots[0].outpost_kit_loaded = true;
    state
        .world
        .terrain
        .heavy_launch_mut(1)
        .unwrap()
        .boarded_once = true;

    let frame1 = state.planet_frame(planet1);
    let ore_pos = state
        .nearest_ore_cell_on_planet(
            planet1,
            frame1.position + Vec2::Y * state.world.planets[planet1].radius,
        )
        .expect("natural dry golden ORE on Planet 1");
    let ore_up = (ore_pos - frame1.position).normalized();
    let ore_right = Vec2::new(ore_up.y, -ore_up.x);
    let ray_r = state.world.planets[planet1].radius * 1.35 + 4.0;
    let ground_hit = state
        .world
        .physics
        .material_ground_ray(
            planet1,
            frame1.position + ore_up * ray_r + ore_right * 3.2,
            -ore_up,
            ray_r,
        )
        .expect("dry solid rock beside Planet 1 ore vein");
    let up = (ground_hit.point - frame1.position).normalized();
    let right = Vec2::new(up.y, -up.x);

    // Strip ALL golden ORE from Planet 1 so the outpost has ZERO ore to mine!
    if let Some(pt) = state.world.terrain.planets.get_mut(&planet1) {
        let mut ore_coords = Vec::new();
        for y in 0..pt.field.height() as i32 {
            for x in 0..pt.field.width() as i32 {
                let coord = engine_terrain::CellCoord::new(x, y);
                if pt
                    .field
                    .cell(coord)
                    .is_some_and(|c| c.material == crate::terrain::ORE)
                {
                    ore_coords.push(coord);
                }
            }
        }
        let _ = pt.field.replace_material(&ore_coords, crate::terrain::ROCK);
    }
    state
        .world
        .terrain
        .planetary_ore_seams
        .retain(|&(p, _)| p != planet1);
    assert!(
        state
            .nearest_ore_cell_on_planet(planet1, ground_hit.point)
            .is_none(),
        "Planet 1 must have zero natural ORE for pure-salvage test"
    );

    // Park seat 0's live starship 10.5 m right of the deploy shelf (matching
    // heavy_launch/tests.rs) and stand pilot 0 on the shelf.
    let ship_up = (ground_hit.point + right * 10.5 - frame1.position).normalized();
    let ship_hit = state
        .world
        .physics
        .material_ground_ray(planet1, frame1.position + ship_up * ray_r, -ship_up, ray_r)
        .expect("ship ground");
    let ship_pos = ship_hit.point + ship_up * 5.8;
    let planet_body1 = state.world.physics.planet_body(planet1);
    let ship_vel1 = state
        .world
        .physics
        .world
        .velocity_at_point(planet_body1, ship_pos)
        .unwrap();
    let planet_spin1 = state
        .world
        .physics
        .world
        .motion(planet_body1)
        .unwrap()
        .angular_velocity;
    let mut ship = state.replacement_ship(0);
    ship.position = ship_pos - SHIP_PIVOT;
    ship.rotation_radians = rotation_for_direction(ship_up);
    ship.direction = ship_up;
    ship.velocity = ship_vel1;
    ship.omega = physics::control_angular_velocity(&ship, planet_spin1);
    ship.dead = false;
    ship.life = ship.life_max;
    ship.form = ShipForm::Ship;
    state.world.ships[0] = ship;
    state
        .world
        .physics
        .reconcile_surface_vehicle(0, &state.world.ships[0]);

    let spec = SurfaceSortieState::spec();
    place_pilot_grounded(
        &mut state,
        0,
        planet1,
        ground_hit.point + up * (spec.half_height() + 0.04),
        -1.0,
    );

    // Earn real flag claim + ship Landed state (~3 s).
    let claim_p1 = [SurfaceSortieAction {
        claim_held: true,
        ..Default::default()
    }
    .encode(PlayerId::PLAYER_1)];
    for _ in 0..320 {
        SurfaceSortieScenario::step(&mut state, &claim_p1, STEP);
        if state.committed_owner(planet1) == Some(PlayerId::PLAYER_1)
            && state.pilots[0].landing.phase == LandingPhase::Landed
        {
            break;
        }
    }
    SurfaceSortieScenario::step(
        &mut state,
        &[SurfaceSortieAction::default().encode(PlayerId::PLAYER_1)],
        STEP,
    );
    assert_eq!(state.committed_owner(planet1), Some(PlayerId::PLAYER_1));
    assert_eq!(state.pilots[0].landing.phase, LandingPhase::Landed);

    // Drive canonical ForwardOutpostBuilder (turret only, no canopy/minerals needed):
    // 1. Deploy Forward Field Foundry on Planet 1 (with ZERO natural ORE).
    // 2. Right after deployment, drop a real 150 kg ShipHull wreck ~4.2 m left
    //    of the hearth (simulating a downed raider).
    // 3. Verify ForwardOutpostBuilder autonomously torch-cuts the ShipHull wreck,
    //    jetpack-hauls the 75 kg alloy ingot onto the hearth, smelts DefenseTurret,
    //    and bolts it on bedrock — all with ZERO natural ore mined!
    let mut builder = ForwardOutpostBuilder::new(0, planet1)
        .with_canopy(false)
        .with_mineral_smelting(false);
    let mut wreck_spawned = false;
    let mut saw_salvage_stage = false;
    let mut saw_turret_anchored = false;
    for _ in 0..4_800 {
        if !wreck_spawned && state.has_anchored_foundry_on(planet1, 0) {
            let outpost_obs = state
                .forward_outpost_observations()
                .into_iter()
                .find(|o| o.planet == planet1)
                .unwrap();
            let f_pos = outpost_obs.foundry.position;
            let f_up = outpost_obs.pad_up;
            let f_right = Vec2::new(f_up.y, -f_up.x);
            let cur_frame = state.planet_frame(planet1);
            // Place the downed 150 kg ShipHull wreck ~3.5 m toward the open side
            // clear of Planet 1's newly constructed Base building!
            let base_pos = state
                .base_project(planet1)
                .and_then(|p| p.id)
                .and_then(|id| state.world.physics.world.motion(id.body()))
                .map(|m| m.position);
            let w_dir = [4.2_f32, -4.2, 5.5, -5.5]
                .into_iter()
                .map(|dx| (f_pos + f_right * dx - cur_frame.position).normalized())
                .find(|&dir| {
                    let Some(hit) = state.world.physics.material_ground_ray(
                        planet1,
                        cur_frame.position + dir * ray_r,
                        -dir,
                        ray_r,
                    ) else {
                        return false;
                    };
                    base_pos.is_none_or(|bp| hit.point.distance_to(bp) > 3.8)
                        && !state.world.is_world_point_wet(planet1, hit.point, 0.35)
                })
                .unwrap_or_else(|| (f_pos + f_right * 4.2 - cur_frame.position).normalized());
            let wreck_ground = state
                .world
                .physics
                .material_ground_ray(planet1, cur_frame.position + w_dir * ray_r, -w_dir, ray_r)
                .expect("wreck ground");
            let w_up = (wreck_ground.point - cur_frame.position).normalized();
            let w_pos = wreck_ground.point + w_up * 0.24;
            let _ = spawn_battlefield_wreck(
                &mut state.world,
                WreckKind::ShipHull,
                w_pos,
                rotation_for_direction(w_up),
                motion::point_velocity(cur_frame, w_pos),
                cur_frame.angular_velocity,
                Color::RED,
                Some(planet1),
            );
            wreck_spawned = true;
        }
        let (act, fasten, mine) = builder.step(&state);
        if builder.stage() == ForwardOutpostStage::SalvageWreck {
            saw_salvage_stage = true;
        }
        let actions = [
            act.encode(PlayerId::PLAYER_1),
            SurfaceWingAction { closed: fasten }.encode(PlayerId::PLAYER_1),
            mine.encode(PlayerId::PLAYER_1),
        ];
        SurfaceSortieScenario::step(&mut state, &actions, STEP);
        if let Some(out) = state
            .forward_outpost_observations()
            .into_iter()
            .find(|o| o.planet == planet1)
            && out.turret.is_some_and(|t| t.anchored)
        {
            saw_turret_anchored = true;
            assert_eq!(
                out.ore_cells_mined, 0,
                "pure-salvage outpost must mine ZERO ore cells"
            );
            break;
        }
    }
    assert!(
        wreck_spawned,
        "ForwardOutpostBuilder must deploy Forward Field Foundry on Planet 1"
    );
    assert!(
        saw_salvage_stage,
        "ForwardOutpostBuilder must enter SalvageWreck stage when wreck sits near outpost"
    );
    assert!(
        state.salvage_cuts_completed() >= 1,
        "ForwardOutpostBuilder must complete a real plasma torch cut on the ShipHull wreck (stage={:?}, obs={:?}, suit={:?}, wrecks={:?})",
        builder.stage(),
        state.salvage_observation(0),
        state.spaceling_snapshot(0),
        state.salvage_wrecks()
    );
    assert!(
        saw_turret_anchored,
        "ForwardOutpostBuilder must smelt and bedrock-anchor DefenseTurret purely from battlefield salvage (stage={:?}, cuts={}, ingots={:?})",
        builder.stage(),
        state.salvage_cuts_completed(),
        state.salvage_ingots()
    );
}

#[test]
fn foundry_launcher_reclaims_nearby_wreck_on_homeworld_pad() {
    let mut state = planetary_start_state(42);
    let home = state.world.terrain.heavy_launch(0).unwrap().planet;
    let mut bot = state.foundry_controller_for(0).unwrap();

    // Let FoundryLauncher anchor the homeworld Field Foundry + both rail sills first.
    for _ in 0..2_000 {
        let actions = state.foundry_actions(&mut bot).unwrap_or_default();
        SurfaceSortieScenario::step(&mut state, &actions, STEP);
        let obs = state.heavy_launch(0).unwrap();
        if obs.foundry.is_some_and(|f| f.anchored)
            && obs.sills[0].is_some()
            && obs.sills[1].is_some()
        {
            break;
        }
    }
    let obs_before = state.heavy_launch(0).unwrap();
    assert!(
        obs_before.foundry.is_some_and(|f| f.anchored)
            && obs_before.sills[0].is_some()
            && obs_before.sills[1].is_some()
    );
    let ore_before = obs_before.ore_cells_mined;
    let casts_before = obs_before.foundry.unwrap().casts_completed;

    // Drop a real 150 kg TankHull wreck onto the left pad apron (~2.6 m left of foundry).
    let (pad_origin, pad_up, pad_right) = state.heavy_pad_pose_for(0).unwrap();
    let frame = state.planet_frame(home);
    let wreck_ground = state
        .world
        .physics
        .material_ground_ray(
            home,
            pad_origin - pad_right * 8.1 + pad_up * 3.0,
            -pad_up,
            6.0,
        )
        .expect("apron ground");
    let w_pos = wreck_ground.point + pad_up * 0.25;
    let _ = spawn_battlefield_wreck(
        &mut state.world,
        WreckKind::TankHull,
        w_pos,
        rotation_for_direction(pad_up),
        motion::point_velocity(frame, w_pos),
        frame.angular_velocity,
        Color::GREEN,
        Some(home),
    );
    // Step briefly and re-sync bot so it spots the wreck immediately.
    for _ in 0..20 {
        SurfaceSortieScenario::step(&mut state, &[], STEP);
    }

    let mut saw_salvage = false;
    let mut cast_done = false;
    for _ in 0..3_200 {
        let actions = state.foundry_actions(&mut bot).unwrap_or_default();
        if matches!(bot.stage(), FoundryStage::SalvageWreck(_)) {
            saw_salvage = true;
        }
        SurfaceSortieScenario::step(&mut state, &actions, STEP);
        let obs = state.heavy_launch(0).unwrap();
        if obs.foundry.unwrap().casts_completed > casts_before {
            cast_done = true;
            assert_eq!(
                obs.ore_cells_mined, ore_before,
                "homeworld FoundryLauncher should cast from salvaged TankHull wreck without mining extra ore"
            );
            break;
        }
    }
    assert!(
        saw_salvage,
        "FoundryLauncher must enter SalvageWreck when a TankHull wreck sits near the homeworld foundry"
    );
    assert!(
        state.salvage_cuts_completed() >= 1,
        "FoundryLauncher must torch-cut the TankHull wreck"
    );
    assert!(
        cast_done,
        "FoundryLauncher must haul salvaged alloy ingot onto the hearth and complete a real cast (stage={:?}, cuts={}, ingots={:?})",
        bot.stage(),
        state.salvage_cuts_completed(),
        state.salvage_ingots()
    );
}
