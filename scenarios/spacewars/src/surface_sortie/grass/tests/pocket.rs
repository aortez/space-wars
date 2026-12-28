use super::*;

const REST: SurfaceSortieAction = SurfaceSortieAction {
    horizontal: 0.,
    primary_held: false,
    interact_held: false,
    brake_held: false,
};
const GRIP: SurfaceSortieAction = SurfaceSortieAction {
    brake_held: true,
    ..REST
};
const TRANSFER: SurfaceSortieAction = SurfaceSortieAction {
    interact_held: true,
    ..REST
};

fn release() -> SurfaceSortieState {
    let mut game = SurfaceSortieScenario::init_material_match(6);
    game.enable_seeded_atmospheres(6);
    game.enable_seeded_planet_water(6);
    game.enable_match_plants_with_climate(MatchClimate::Mild);
    advance(&mut game, 6 * 60);
    game
}

fn press(game: &mut SurfaceSortieState, input: SurfaceSortieAction) {
    SurfaceSortieScenario::step(game, &[input.encode(PlayerId::PLAYER_1)], DT);
}

// Set a ship above the same moving surface with its right hatch just
// short of the landing cell. The hull settles under ordinary gravity.
fn land(game: &mut SurfaceSortieState) {
    let bed = game.grass.as_ref().unwrap();
    let (seed, _) = bed.plants.loose_grass_seed().unwrap();
    let g = &seed.grass;
    let planet = physics::planet_index(PhysicsId::new(g.support.body)).unwrap();
    let body = game.world.physics.planet_body(planet);
    let motion = game.world.physics.world.motion(body).unwrap();
    let r = field(&game.world, g.support.body, [1000; 2]).unwrap();
    let up = vector(g.up).rotate_radians(motion.angle);
    let right = Vec2::new(up.y, -up.x);
    let from =
        position(&r, g.origin) + up * 20. - right * (hatch_offset(ShipForm::Ship, 0).x + 0.35);
    let ground = r
        .world
        .cast_ray(
            from,
            -up,
            engine_rapier::world::RayCastOptions {
                max_distance: 40.,
                collision_groups: physics::material_ground_groups(),
                ..Default::default()
            },
        )
        .unwrap();
    let nose = (ground.point - motion.position).normalized();
    let center = ground.point + nose * 5.8;
    let ship = &mut game.world.ships[0];
    ship.position = center - SHIP_PIVOT;
    ship.rotation_radians = rotation_for_direction(nose);
    ship.direction = nose;
    ship.velocity = game
        .world
        .physics
        .world
        .velocity_at_point(body, center)
        .unwrap();
    ship.omega = physics::control_angular_velocity(ship, motion.angular_velocity);
    game.world.physics.reconcile_surface_vehicle(0, ship);
    advance(game, 120);
    assert_eq!(game.transfer_readiness(0), TransferResult::Ready);
}

fn at_hatch() -> SurfaceSortieState {
    let mut game = release();
    land(&mut game);
    press(&mut game, TRANSFER);
    assert_eq!(game.location(0), PilotLocation::OnFoot);
    press(&mut game, REST);
    advance(&mut game, 15);
    assert!(game.observation(0).grounded);
    assert_eq!(game.player_hud(0).prompt.unwrap().title, "Grass seed");
    game
}

#[test]
fn the_pilot_carries_one_real_seed_aboard_and_back_out() {
    let mut game = at_hatch();
    let mut control = game.clone();
    let bed = game.grass.as_ref().unwrap();
    let (loose, _) = bed.plants.loose_grass_seed().unwrap();
    let seed = CarriedSeed {
        parent: loose.parent,
        reserves: [18; 3],
    };
    assert_eq!(
        game.grass_observation().unwrap().seed_reserves,
        seed.reserves
    );
    press(&mut game, GRIP);
    press(&mut control, REST);
    assert_eq!(game.observation(0).carried_seed, Some(seed));
    assert_eq!(game.observation(1).carried_seed, None);
    assert_eq!(game.grass_observation().unwrap().seed_reserves, [0; 3]);
    assert_eq!(game.observation(0).hand, None);
    assert_eq!(game.spaceling_snapshot(0), control.spaceling_snapshot(0));
    for s in [&mut game, &mut control] {
        press(s, REST);
        assert_eq!(s.transfer_readiness(0), TransferResult::Ready);
        press(s, TRANSFER);
        assert_eq!(s.location(0), PilotLocation::Aboard(VehicleId(0)));
        press(s, REST);
        advance(s, 150);
    }
    assert_eq!(game.observation(0).carried_seed, Some(seed));
    assert!(game.player_hud(0).note.starts_with("Seed"));
    assert_eq!(game.grass_observation().unwrap().seeds_sprouted, 0);
    assert_eq!(control.grass_observation().unwrap().seeds_sprouted, 1);
    let mut departure = game.clone();
    let thrust = SurfaceSortieAction {
        primary_held: true,
        ..REST
    };
    for _ in 0..60 {
        press(&mut departure, thrust);
    }
    assert_eq!(departure.observation(0).landing.phase, LandingPhase::Flying);
    assert_eq!(departure.observation(0).carried_seed, Some(seed));
    press(&mut game, TRANSFER);
    assert_eq!(game.location(0), PilotLocation::OnFoot);
    assert_eq!(game.observation(0).carried_seed, Some(seed));
    assert!(release().observation(0).carried_seed.is_none());
}

#[test]
fn boarding_and_held_brake_cannot_collect_through_the_hatch() {
    let mut game = release();
    land(&mut game);
    press(&mut game, GRIP);
    assert_eq!(game.observation(0).carried_seed, None);
    press(&mut game, TRANSFER);
    assert_eq!(game.location(0), PilotLocation::OnFoot);
    press(&mut game, GRIP);
    advance(&mut game, 15);
    assert!(!game.controls_armed(0));
    assert_eq!(game.observation(0).carried_seed, None);
    press(&mut game, REST);
    SurfaceSortieScenario::step(
        &mut game,
        &[GRIP.encode(PlayerId::PLAYER_1)],
        Duration::ZERO,
    );
    assert_eq!(game.observation(0).carried_seed, None);
    press(&mut game, GRIP);
    assert!(game.observation(0).carried_seed.is_some());
}

#[test]
fn two_free_hands_cannot_take_the_same_seed() {
    let mut game = at_hatch();
    let bed = game.grass.as_ref().unwrap();
    let point = bed
        .loose_seed_position(&game.world, game.world.tick)
        .unwrap();
    let snapshot = game.spaceling_snapshot(0).unwrap();
    let right = Vec2::from_radians(snapshot.motion.angle);
    let center = snapshot.motion.position;
    let pos = center + right * (2. * (point - center).dot(right));
    let body = SpacelingAssembly::insert(
        &mut game.world.physics.world,
        pilot_physics_id(PlayerId::PLAYER_2),
        pos,
        snapshot.motion.angle,
        SurfaceSortieState::spec(),
    )
    .unwrap();
    game.pilots[1].set_on_foot(body);
    game.pilots[1].facing = -1.;
    game.pilots[1].planet = game.pilots[0].planet;
    assert_eq!(
        game.player_hud(1).prompt.unwrap().detail,
        "Pad Down / Num 5 to collect"
    );
    let first = GRIP.encode(PlayerId::PLAYER_1);
    let second = GRIP.encode(PlayerId::PLAYER_2);
    let mut other = game.clone();
    SurfaceSortieScenario::step(&mut other, std::slice::from_ref(&second), DT);
    assert!(other.observation(1).carried_seed.is_some());
    assert_eq!(other.observation(0).carried_seed, None);
    let mut replay = game.clone();
    SurfaceSortieScenario::step(&mut game, &[second.clone(), first.clone()], DT);
    SurfaceSortieScenario::step(&mut replay, &[first, second], DT);
    assert_eq!(
        game.observation(0).carried_seed,
        replay.observation(0).carried_seed
    );
    assert!(game.observation(0).carried_seed.is_some());
    assert_eq!(game.observation(1).carried_seed, None);
    assert_eq!(game.grass_observation().unwrap().seed_reserves, [0; 3]);
}

#[test]
fn a_full_pocket_leaves_a_second_seed_alone() {
    let mut game = at_hatch();
    let cargo = CarriedSeed {
        parent: 1,
        reserves: [18; 3],
    };
    game.pilots[0].carried_seed = Some(cargo);
    let prompt = game.player_hud(0).prompt;
    assert!(!prompt.is_some_and(|p| p.title == "Grass seed"));
    press(&mut game, GRIP);
    assert_eq!(game.observation(0).carried_seed, Some(cargo));
    assert_eq!(game.player_hud(0).prompt.unwrap().title, "Seed pocket full");
    assert_eq!(game.grass_observation().unwrap().seed_reserves, [18; 3]);
}

#[test]
fn the_seed_is_visible_above_the_hatch_then_marked_on_the_suit() {
    let mut game = at_hatch();
    let bed = game.grass.as_ref().unwrap();
    let seed = bed.loose_seed_position(&game.world, game.tick()).unwrap();
    let (hatch, up) = game.boarding_access(0)[0].unwrap();
    let hatch = hatch + up * 0.12;
    assert!(hatch.distance_to(seed) < 0.38);
    let layer = |frame: &RenderFrame, at: Vec2| {
        frame.layers.iter().find_map(|l| {
            l.primitives
                .iter()
                .any(|p| matches!(p, RenderPrimitive::Circle(c) if c.center == render_point(at)))
                .then_some(l.z)
        })
    };
    let before = SurfaceSortieScenario::player_frame(&game, 0);
    assert!(layer(&before, seed).unwrap() > layer(&before, hatch).unwrap());
    press(&mut game, GRIP);
    let after = SurfaceSortieScenario::player_frame(&game, 0);
    let pilot = game.spaceling_snapshot(0).unwrap().motion;
    let badge =
        pilot.position + Vec2::new(0., 0.1 * spaceling_geometry::SCALE).rotate_radians(pilot.angle);
    assert!(layer(&after, badge).is_some());
    assert!(
        game.grass
            .as_ref()
            .unwrap()
            .loose_seed_position(&game.world, game.tick())
            .is_none()
    );
}
