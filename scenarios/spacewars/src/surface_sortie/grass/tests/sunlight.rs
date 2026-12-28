use super::*;

fn light(state: &SurfaceSortieState) -> Sunlight {
    state.grass_observation().unwrap().sunlight.unwrap()
}

fn moon(game: &mut SurfaceSortieState, angular_velocity: f32, phase: f32) {
    let mut planet = game.world.planets[0];
    planet.radius = 12.;
    planet.mass = surface_mass(planet.radius);
    planet.wrapper_angle = 0.;
    planet.wrapper_omega = 0.;
    planet.orbit_radius = 115.;
    planet.orbit_angle = phase;
    planet.orbit_omega = angular_velocity;
    planet.position =
        game.world.sun.unwrap().position + Vec2::from_radians(phase) * planet.orbit_radius;
    game.world.planets.push(planet);
}

#[test]
fn passing_planet_eclipses_the_sun_then_uncovers_it() {
    let mut game = fixture(7);
    moon(&mut game, 0.25, -0.5);
    advance(&mut game, 120);
    let day = light(&game);
    assert_eq!(day.samples.len(), 1);
    assert_eq!(day.samples[0].intensity, 1000);
    advance(&mut game, 59);
    assert_eq!(light(&game), day);
    advance(&mut game, 1);
    let eclipse = light(&game);
    assert_eq!(eclipse.step, 180);
    let ray = &eclipse.samples[0];
    assert_eq!(ray.intensity, 0);
    assert_eq!(ray.blocker.unwrap()[0], physics::planet_entity(1).value());
    assert_eq!(game.grass_observation().unwrap().energy, 0);
    advance(&mut game, 60);
    let sun = game.world.sun.unwrap();
    let clear = &light(&game).samples[0];
    assert_eq!(clear.blocker, None);
    assert_eq!(clear.intensity, 1000);
    assert!((clear.endpoint.distance_to(sun.position) - sun.radius).abs() < 0.001);
    assert!((clear.direction - (sun.position - clear.origin).normalized()).length() < 0.001);
    assert!(
        game.grass_observation()
            .unwrap()
            .tissues
            .iter()
            .all(|t| t.shade_seconds == 0 && t.health == 100)
    );
}

#[test]
fn a_real_tunnel_in_intervening_terrain_transmits_sunlight() {
    let mut game = noon();
    moon(&mut game, 0., 0.);
    advance(&mut game, 1);
    game.world.enable_planet_terrain(1).unwrap();
    advance(&mut game, 119);
    let dark = light(&game);
    assert_eq!(
        dark.samples[0].blocker.unwrap()[0],
        physics::planet_entity(1).value()
    );
    advance(&mut game, 59);
    let field = game.planet_terrain(1).unwrap();
    let middle = field.local_to_cell(Vec2::ZERO).unwrap();
    game.world
        .queue_planet_edit(
            1,
            TerrainEdit {
                brush: Brush::Capsule {
                    start: CellCoord::new(0, middle.y),
                    end: CellCoord::new(field.width() as i32 - 1, middle.y),
                    radius: 1,
                },
                mode: EditMode::Remove,
            },
        )
        .unwrap();
    advance(&mut game, 1);
    assert_eq!(
        game.planet_terrain(1).unwrap().cell(middle),
        Some(Cell::VOID)
    );
    assert_eq!(
        light(&game).samples[0].intensity,
        1000,
        "{:?}",
        light(&game)
    );
    assert!(game.grass_observation().unwrap().energy > 0);
    // The cut split the moon. Its detached half falls back across the
    // beam. Sampling the original terrain alone would still report daylight.
    let half = game.world.terrain_fragments().next().unwrap().id();
    advance(&mut game, 60);
    assert_eq!(light(&game).samples[0].blocker.unwrap()[0], half.value());
    assert_eq!(game.grass_observation().unwrap().energy, 0);
}

#[test]
fn long_local_shadow_kills_only_the_covered_shoot() {
    let mut game = noon();
    advance(&mut game, 21 * 60);
    let clear = light(&game);
    assert_eq!(clear.samples.len(), 7);
    assert!(clear.samples.iter().all(|s| s.intensity == 1000));
    let target = &clear.samples[0];
    let point = target.origin + target.direction * 4.;
    block(&mut game.world, 90011, point, 0.2);
    advance(&mut game, 60);
    let shade = light(&game);
    assert_eq!(shade.samples[0].blocker.unwrap()[0], 90011);
    assert_eq!(shade.samples.iter().filter(|s| s.intensity > 0).count(), 6);
    let mut sustained = game.clone();
    let body = physics::primary_body(PhysicsId::new(90011));
    assert!(
        game.world
            .physics
            .world
            .set_pose(body, point + Vec2::Y * 8., 0., true)
    );
    advance(&mut game, 60);
    assert_eq!(
        light(&game).samples[0].intensity,
        1000,
        "{:?}",
        light(&game)
    );
    assert!(game.world.physics.world.set_pose(body, point, 0., true));
    advance(&mut game, 65 * 60);
    let shoot = |state: &SurfaceSortieState| {
        state
            .grass_observation()
            .unwrap()
            .tissues
            .into_iter()
            .find(|s| s.id == target.tissue)
            .unwrap()
    };
    assert_eq!(shoot(&game).health, 95);
    assert!(game.world.physics.world.remove_entity(body.entity));
    advance(&mut game, 5 * 60);
    assert_eq!(shoot(&game).health, 100);
    assert_eq!(shoot(&game).shade_seconds, 0);
    advance(&mut sustained, 159 * 60);
    assert_eq!(shoot(&sustained).health, 0);
    let o = sustained.grass_observation().unwrap();
    assert!(o.energy > 0);
    assert!(
        o.tissues
            .iter()
            .filter(|t| t.id != target.tissue)
            .all(|t| t.health == 100 && t.shade_seconds == 0)
    );
    assert_eq!(
        sustained
            .grass
            .as_ref()
            .unwrap()
            .plants
            .observe()
            .connections
            .len(),
        20
    );
}

#[test]
fn light_follows_bearing_rotation_and_orbit_and_only_living_shoots_sample_it() {
    let mut bearings = BTreeSet::new();
    for (seed, count) in [(1, 15), (2, 4), (7, 21)] {
        let mut game = fixture(seed);
        bearings.insert(game.grass.as_ref().unwrap().primary().up);
        advance(&mut game, 1200);
        let o = game.grass_observation().unwrap();
        assert_eq!(o.tissues.len(), count);
        assert_eq!(o.sunlight.unwrap().step, 1200);
        advance(&mut game, 60 * 60);
        let o = game.grass_observation().unwrap();
        assert_eq!(o.tissues.len(), MAX_TISSUES);
        assert_eq!(o.contacts, 7);
    }
    assert_eq!(bearings.len(), FACES.len());
    let mut game = fixture(7);
    advance(&mut game, 20 * 60);
    let mut replay = game.clone();
    let mut saw_tissue_shadow = false;
    for second in 21..=126 {
        let before = game.grass.as_ref().unwrap().plants.observe();
        advance(&mut game, 60);
        advance(&mut replay, 60);
        let o = game.grass_observation().unwrap();
        let sun = o.sunlight.as_ref().unwrap();
        assert_eq!(sun.status, SunStatus::Sampled);
        assert_eq!(sun.step, second * 60);
        assert_eq!(sun.samples.len(), 7);
        assert!(sun.collider_records <= 7 * engine_rapier::world::MAX_LIGHT_COLLIDERS as u64);
        assert!(sun.footprint_tests <= 7 * MAX_TISSUES as u64);
        let mut energy = 0;
        for sample in &sun.samples {
            let tissue = before
                .tissues
                .iter()
                .find(|t| t.id == sample.tissue)
                .unwrap();
            assert_eq!(tissue.role, Role::Shoot);
            assert!(tissue.health > 0);
            assert_eq!(
                sample.intensity,
                if sample.blocker.is_some() { 0 } else { 1000 }
            );
            energy += u64::from(tissue.size)
                * u64::from(sample.intensity)
                * before.config.shoot_energy_per_size
                / 1000;
            if let Some([namespace, other]) = sample.blocker {
                if namespace == super::super::sunlight::GRASS_NAMESPACE {
                    assert_ne!(other, sample.tissue);
                    saw_tissue_shadow = true;
                }
            }
        }
        assert_eq!(o.energy, energy);
        if second == 60 {
            assert_eq!(o.energy, 0);
            assert!(
                sun.samples
                    .iter()
                    .all(|s| s.blocker.unwrap()[0] == physics::planet_entity(0).value())
            );
        }
        if second == 90 {
            assert!(
                o.tissues
                    .iter()
                    .any(|t| t.shade_seconds > 60 && t.health < 100)
            );
        }
        if second == 126 {
            assert!(
                o.energy > 0
                    && o.tissues
                        .iter()
                        .all(|t| t.health == 100 && t.shade_seconds == 0)
            );
        }
        if second % 5 == 0 {
            SurfaceSortieScenario::step(&mut game, &[], Duration::ZERO);
            for h in [5., 600.] {
                let _ = SurfaceSortieScenario::player_frame_with_camera(
                    &game,
                    0,
                    Camera2::new(render_point(o.position), h),
                    Some(RenderPoint::new(800., 480.)),
                );
            }
            assert_eq!(o, game.grass_observation().unwrap());
        }
        assert_eq!(o, replay.grass_observation().unwrap());
    }
    assert!(saw_tissue_shadow);
}

#[test]
fn sensor_and_distant_solid_pass_light_but_another_surface_at_either_end_blocks() {
    let mut game = noon();
    advance(&mut game, 120);
    let ray = light(&game).samples[0].clone();
    let sensor = PhysicsId::new(90120);
    let mut shape = ColliderSpec::ball(ColliderId::new(sensor, ColliderRole::PRIMARY, 0), 2.);
    shape.sensor = true;
    assert!(game.world.physics.world.insert_body(
        physics::primary_body(sensor),
        BodySpec {
            kind: BodyKind::Fixed,
            position: ray.origin + ray.direction * 10.,
            ..Default::default()
        },
        &[shape]
    ));
    // A solid behind the far side of the sun cannot shadow this shoot.
    block(
        &mut game.world,
        90121,
        ray.endpoint + ray.direction * 60.,
        1.,
    );
    advance(&mut game, 60);
    assert_eq!(light(&game).samples[0].blocker, None);
    for (i, point) in [ray.origin, ray.endpoint].into_iter().enumerate() {
        let mut obstructed = game.clone();
        let id = 90122 + i as u64;
        block(&mut obstructed.world, id, point, 0.02);
        advance(&mut obstructed, 60);
        assert_eq!(light(&obstructed).samples[0].blocker.unwrap()[0], id);
    }
}

#[test]
fn missing_sun_and_invalid_source_never_reuse_last_seconds_intake() {
    let mut game = noon();
    advance(&mut game, 120);
    assert!(game.grass_observation().unwrap().energy > 0);
    let sun = game.world.sun.take();
    advance(&mut game, 60);
    let dark = game.grass_observation().unwrap();
    assert_eq!(dark.energy, 0);
    assert_eq!(dark.sunlight.unwrap().status, SunStatus::Missing);
    assert!(dark.tissues.iter().any(|t| t.shade_seconds == 1));
    // Test invalid optical input without injecting invalid bodies into Rapier.
    game.world.sun = sun;
    game.world.sun.as_mut().unwrap().radius = f32::NAN;
    let tissues = game.grass.as_ref().unwrap().plants.observe().tissues;
    let roots = uptake(&game.world, [1000; 2]).unwrap();
    let bad = Sunlight::measure(
        &game.world,
        &game.grass.as_ref().unwrap().poses,
        &tissues,
        MAX_TISSUES,
        None,
    );
    assert_eq!(bad.status, SunStatus::Invalid);
    assert!(bad.samples.is_empty());
    assert!(
        tissues
            .iter()
            .all(|t| Habitat(&roots, Some(&bad)).exposure(t).light == 0)
    );
}

#[test]
fn excessive_tissue_or_geometry_rejects_the_entire_batch_before_traversal() {
    use engine_rapier::world::MAX_LIGHT_COLLIDERS;
    let mut game = noon();
    advance(&mut game, 120);
    let tissues = game.grass.as_ref().unwrap().plants.observe().tissues;
    let check = |world: &SpacewarsState, tissues: &[Tissue]| {
        let report = Sunlight::measure(world, &BTreeMap::new(), tissues, MAX_TISSUES, None);
        assert_eq!(report.status, SunStatus::Capacity);
        assert_eq!(report.collider_records + report.footprint_tests, 0);
        assert!(report.samples.is_empty());
    };
    check(&game.world, &vec![tissues[0].clone(); MAX_TISSUES + 1]);
    let id = PhysicsId::new(90200);
    let colliders: Vec<_> = (0..MAX_LIGHT_COLLIDERS)
        .map(|i| ColliderSpec::ball(ColliderId::new(id, ColliderRole::PRIMARY, i as u16), 0.01))
        .collect();
    assert!(game.world.physics.world.insert_body(
        physics::primary_body(id),
        BodySpec {
            kind: BodyKind::Fixed,
            ..Default::default()
        },
        &colliders
    ));
    check(&game.world, &tissues);
    // An overloaded visibility query cannot freeze maintenance or spend
    // the previous direct sunlight twice.
    let previous = game.grass_observation().unwrap();
    game.world.tick += 60;
    game.grass
        .as_mut()
        .unwrap()
        .advance(&mut game.world, DT.as_secs_f32(), None);
    let rejected = game.grass_observation().unwrap();
    assert_eq!(rejected.tick, previous.tick + 1);
    assert_eq!(rejected.sunlight.unwrap().status, SunStatus::Capacity);
    assert_eq!(rejected.energy, 0);
    assert_eq!(rejected.growth, [0; 3]);
    assert!(rejected.tissues.iter().any(|t| t.shade_seconds == 1));
}
