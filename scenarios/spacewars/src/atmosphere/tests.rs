use super::*;
use crate::{
    SpacewarsConfig, SpacewarsScenario,
    surface_sortie::{SurfaceMotionPreset, SurfaceSortieScenario},
};
use engine_common::Scenario;
use std::time::Duration;

#[test]
fn seeded_bags_cover_small_empty_and_large_systems_and_all_six_orders() {
    let mut orders = Vec::new();
    for seed in 0..32 {
        let all = assignments(seed, MAX_PLANETS);
        for count in [0, 1, 2, 3, 4, 5, MAX_PLANETS] {
            assert_eq!(&*assignments(seed, count), &all[..count]);
        }
        for bag in all.as_chunks::<3>().0 {
            assert!(bag.contains(&Profile::Airless));
            assert!(bag.contains(&Profile::Thin));
            assert!(bag.contains(&Profile::Thick));
        }
        let order = [all[0], all[1], all[2]];
        if !orders.contains(&order) {
            orders.push(order);
        }
    }
    assert_eq!(orders.len(), 6);
}

#[test]
fn air_does_not_change_generation_lakes_or_spawns_and_survives_bed_edits() {
    let seed = 7;
    let mut dry = SurfaceSortieScenario::init_material_match(seed);
    let mut with_air = SurfaceSortieScenario::init_material_match(seed);
    assert!(dry.atmosphere_profiles().is_empty());
    with_air.enable_seeded_atmospheres(seed);
    assert_eq!(dry.planets(), with_air.planets());
    let profiles = with_air.atmosphere_profiles().to_vec();
    let initial = with_air.atmosphere_field().unwrap();
    assert!(!initial.layers().is_empty());
    assert!(dry.enable_seeded_planet_water(seed) > 0);
    with_air.enable_seeded_planet_water(seed);
    assert_eq!(dry.wet_planet_indices(), with_air.wet_planet_indices());
    let columns = |state: &SurfaceSortieState| {
        state
            .world
            .planetary_water()
            .unwrap()
            .planets()
            .iter()
            .map(|p| p.volumes().to_vec())
            .collect::<Vec<_>>()
    };
    assert_eq!(columns(&dry), columns(&with_air));
    for (a, b) in dry.world.ships.iter().zip(&with_air.world.ships) {
        assert_eq!((a.position, a.velocity), (b.position, b.velocity));
    }
    let mut copy = with_air.clone();
    copy.world.planets[0].owner_id = Some(1);
    SurfaceSortieScenario::step(&mut copy, &[], Duration::ZERO);
    assert_eq!(copy.atmosphere_profiles(), profiles);
    // Rebuilding terrain can move the solver COM. Compare the field at each
    // surface point, independent of the internal mass distribution.
    for layer in initial.layers() {
        let point = layer.center + Vec2::Y * layer.radius;
        assert_eq!(
            copy.atmosphere_field().unwrap().sample(point),
            initial.sample(point)
        );
    }
    dry.enable_seeded_atmospheres(seed);
    assert_eq!(dry.atmosphere_profiles(), profiles);
    assert_eq!(dry.atmosphere_field(), copy.atmosphere_field());
}

fn shell(index: u32, profile: Profile, velocity: Vec2) -> Layer {
    Layer {
        planet: PlanetId(index),
        profile,
        center: Vec2::ZERO,
        radius: 40.0,
        wind_m_s: 0.,
        storm_track: None,
        center_of_mass: Vec2::ZERO,
        velocity,
        spin: 0.0,
    }
}

#[test]
fn seeded_winds_are_repeatable_opposing_and_only_on_planets_with_air() {
    let mut game = SurfaceSortieScenario::init_material_match(7);
    let mut speeds = std::collections::BTreeSet::new();
    game.enable_seeded_wind(7);
    assert!(game.planet_winds().is_empty());
    for seed in 0..16 {
        game.enable_seeded_atmospheres(seed);
        assert!(game.planet_winds().is_empty());
        let calm = game.atmosphere_field().unwrap();
        game.enable_seeded_wind(seed);
        let windy = game.atmosphere_field().unwrap();
        assert_eq!(game.planet_winds().len(), game.planets().len());
        let mut previous = 0;
        for (&p, &v) in game.atmosphere_profiles().iter().zip(game.planet_winds()) {
            if p == Profile::Airless {
                assert_eq!(v, 0);
            } else {
                assert!(matches!(v.abs(), 2 | 4 | 6));
                assert!(previous * v <= 0);
                previous = v;
                speeds.insert(v);
            }
        }
        for (a, b) in calm.layers().iter().zip(windy.layers()) {
            assert_eq!(a.center, b.center);
            let r = a.radius + FREE_WIND_HEIGHT + 1.;
            for u in [Vec2::Y, Vec2::X, -Vec2::Y, -Vec2::X] {
                let p = a.center + u * r;
                assert_eq!(a.density(p), b.density(p));
                let delta = b.velocity_at(p) - a.velocity_at(p);
                assert!(delta.distance_to(Vec2::new(-u.y, u.x) * b.wind_m_s) < 1e-4);
            }
        }
        game.enable_seeded_wind(seed);
        assert_eq!(windy, game.atmosphere_field().unwrap());
        game.disable_atmospheres();
        assert!(game.planet_winds().is_empty());
    }
    assert_eq!(speeds.len(), 6);
}

#[test]
fn wind_follows_the_geometric_center_and_overlaps_blend_once() {
    let mut a = shell(0, Profile::Thick, Vec2::new(3., -1.));
    a.center_of_mass = Vec2::X * 4.;
    a.spin = 0.5;
    a.wind_m_s = 6.;
    assert_eq!(a.velocity_at(a.center), Vec2::new(3., -3.));
    assert_eq!(a.wind_at(Vec2::X * 20.), Vec2::ZERO);
    assert_eq!(a.wind_at(Vec2::X * 40.), Vec2::ZERO);
    assert_eq!(a.wind_at(Vec2::X * 44.), Vec2::Y * 3.);
    assert_eq!(a.wind_at(Vec2::X * 48.), Vec2::Y * 6.);
    let mut b = shell(1, Profile::Thick, Vec2::ZERO);
    b.wind_m_s = -2.;
    let field = AtmosphereField { layers: vec![a, b] };
    let p = Vec2::X * 48.;
    let sample = field.sample(p).unwrap().air;
    assert_eq!(sample.velocity, Vec2::new(1.5, 12.5));
    assert_eq!(sample.density, 2. * a.density(p));
    assert_eq!(field.sample(Vec2::Y * 79.).unwrap().air, Air::default());
    let moving = AtmosphereField { layers: vec![a] };
    let shifted = p + a.velocity_at(a.center) * 2.;
    assert_eq!(moving.sample_after(shifted, 2.), moving.sample(p));
}

#[test]
fn compact_profiles_have_a_flat_floor_and_smooth_finite_edge() {
    let thin = Profile::Thin.v1();
    let thick = Profile::Thick.v1();
    assert!(thick.height > thin.height && thick.surface_density > 2.0 * thin.surface_density);
    assert_ne!(thin.color, thick.color);
    for profile in [Profile::Thin, Profile::Thick] {
        let layer = shell(0, profile, Vec2::X);
        let params = profile.v1();
        let field = AtmosphereField {
            layers: vec![layer],
        };
        let at = |alt| field.sample(Vec2::Y * (layer.radius + alt)).unwrap();
        assert_eq!(at(-10.0), at(0.0));
        assert_eq!(at(0.0).air.density, params.surface_density);
        assert_eq!(
            at(params.height / 2.0).air.density,
            params.surface_density / 2.0
        );
        let mut previous = params.surface_density;
        for i in 1..100 {
            let rho = at(params.height * i as f32 / 100.0).air.density;
            assert!(rho > 0.0 && rho < previous);
            previous = rho;
        }
        assert!(previous < 0.001 * params.surface_density);
        assert_eq!(at(params.height), Sample::default());
        assert_eq!(at(params.height + 1.0), Sample::default());
    }
}

#[test]
fn overlapping_layers_contribute_to_just_one_velocity_in_planet_order() {
    let a = shell(1, Profile::Thin, Vec2::X * 3.0);
    let b = shell(98, Profile::Thick, Vec2::Y * -4.0);
    let field = AtmosphereField { layers: vec![a, b] };
    let sample = field.sample(Vec2::ZERO).unwrap();
    assert_eq!(sample.sources().collect::<Vec<_>>(), [a.planet, b.planet]);
    let rho_a = a.profile.v1().surface_density;
    let rho_b = b.profile.v1().surface_density;
    assert_eq!(sample.air.density, rho_a + rho_b);
    let expected = (a.velocity * rho_a + b.velocity * rho_b) / (rho_a + rho_b);
    assert!((sample.air.velocity - expected).length() < 1.0e-6);
}

#[test]
fn classic_empty_off_and_airless_worlds_are_vacuum() {
    for use_planets in [true, false] {
        let mut world = SpacewarsScenario::init(
            SpacewarsConfig {
                use_planets,
                ..Default::default()
            },
            0,
        );
        assert_eq!(world.planets.is_empty(), !use_planets);
        assert_eq!(
            world.atmosphere_field(0.0).unwrap(),
            AtmosphereField::default()
        );
        world.atmospheres = vec![Profile::Airless; world.planets.len()].into_boxed_slice();
        assert_eq!(
            world.atmosphere_field(0.0).unwrap().sample(Vec2::ZERO),
            Ok(Sample::default())
        );
    }
}

#[test]
fn prescribed_translation_and_rotation_come_from_the_solver_even_with_stale_orbit_data() {
    let mut state = SurfaceSortieScenario::init(SurfaceMotionPreset::Stationary, 9);
    let world = &mut state.world;
    world.atmospheres = Box::new([Profile::Thick]);
    world.planets[0].orbit_omega = 2.0;
    world.planets[0].wrapper_omega = 4.0;
    let body = world.physics.planet_body(0);
    let initial = world.physics.world.motion(body).unwrap();
    let arm = Vec2::X * world.planets[0].radius;
    let dt = 1.0 / 60.0;
    let at_surface = |world: &SpacewarsState, dt| {
        let field = world.atmosphere_field(dt).unwrap();
        field
            .sample(field.layers()[0].center + arm)
            .unwrap()
            .air
            .velocity
    };
    assert_eq!(at_surface(world, dt), Vec2::ZERO);
    let next = initial.position + Vec2::new(0.25, -0.125);
    assert!(
        world
            .physics
            .world
            .set_next_kinematic_pose(body, next, initial.angle + dt * 0.5)
    );
    let pending = at_surface(world, dt);
    // The fixture's surface terminal puts its center of mass off-axis.
    // Compare the same arm from the COM on each side of the step.
    let com_before = world.physics.world.center_of_mass(body).unwrap();
    let offset = initial.position + arm - com_before;
    assert_ne!(at_surface(world, 0.0), pending);
    world.physics.world.step(dt);
    let com_after = world.physics.world.center_of_mass(body).unwrap();
    let actual = world
        .physics
        .world
        .velocity_at_point(body, next + arm)
        .unwrap();
    assert_eq!(at_surface(world, 0.0), actual);
    let expected = world
        .physics
        .world
        .velocity_at_point(body, com_after + offset)
        .unwrap();
    assert!(
        (pending - expected).length() < 0.002,
        "{pending:?} {expected:?}"
    );
    assert!((world.physics.world.motion(body).unwrap().angular_velocity - 0.5).abs() < 1.0e-5);
    assert_eq!(at_surface(world, dt), Vec2::ZERO);
}

#[test]
fn live_orbit_samples_match_the_completed_surface_velocity() {
    let mut state = SurfaceSortieScenario::init(SurfaceMotionPreset::Orbit, 3);
    state.world.atmospheres = Box::new([Profile::Thin]);
    for _ in 0..8 {
        SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
        let field = state.atmosphere_field().unwrap();
        let layer = field.layers()[0];
        let point = layer.center + Vec2::Y * (layer.radius + 5.0);
        let sample = field.sample(point).unwrap();
        let physics = &state.world.physics;
        let carried = physics
            .world
            .velocity_at_point(physics.planet_body(0), point)
            .unwrap();
        assert!(carried.length() > 1.0);
        assert_eq!(carried - sample.air.velocity, Vec2::ZERO);
    }
}

#[test]
fn malformed_samples_are_diagnosed() {
    let mut state = SurfaceSortieScenario::init(SurfaceMotionPreset::Stationary, 9);
    state.world.atmospheres = Box::new([Profile::Thick]);
    let field = state.atmosphere_field().unwrap();
    for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(
            field.sample(Vec2::splat(invalid)),
            Err(FieldError::InvalidPoint)
        );
        assert_eq!(
            state.world.atmosphere_field(invalid),
            Err(FieldError::InvalidStep)
        );
        state.world.planets[0].radius = invalid;
        assert_eq!(
            state.atmosphere_field(),
            Err(FieldError::InvalidPlanet(PlanetId(0)))
        );
    }
    assert_eq!(
        state.world.atmosphere_field(-0.1),
        Err(FieldError::InvalidStep)
    );
    state.world.planets.clear();
    assert_eq!(
        state.atmosphere_field(),
        Err(FieldError::MismatchedAssignments)
    );
}

#[test]
fn real_surface_ship_wings_and_pod_change_the_drag_on_the_same_body_id() {
    use crate::{MAX_WING_THETA, ShipForm};
    use engine_rapier::world::drag::{DragGeometry, DragModel};

    let mut state = SurfaceSortieScenario::init_material_match(7);
    let world = &mut state.world;
    world.atmospheres = vec![Profile::Thin; world.planets.len()].into_boxed_slice();
    let field = world.atmosphere_field(0.0).unwrap();
    let layer = field.layers()[0];
    let physics = &mut world.physics;
    let body = physics.ship_body(0);
    let mut geometry = DragGeometry::default();
    let mut ship = world.ships[0].clone();
    let mut areas = Vec::new();
    for (form, wing) in [
        (ShipForm::Ship, 0.),
        (ShipForm::Ship, MAX_WING_THETA),
        (ShipForm::EscapePod, 0.),
    ] {
        ship.form = form;
        ship.wing_theta = wing;
        ship.rotation_radians = 0.0;
        ship.velocity = Vec2::Y * 100.;
        ship.position = layer.center + Vec2::Y * layer.radius;
        physics.reconcile_surface_vehicle(0, &ship);
        let solver = &mut physics.world;
        let report = solver
            .apply_air_drag(
                body,
                &mut geometry,
                DragModel::default(),
                1. / 60.,
                |point| Some(field.sample(point).unwrap().air),
            )
            .unwrap();
        assert!(report.air.density > 0.);
        assert!((solver.body_mass(body).unwrap() - ship.mass()).abs() < 1.0e-4);
        assert!(report.impulse.y < 0.);
        areas.push(report.area);
    }
    assert!((areas[0] - 11.0).abs() < 1.0e-5);
    assert!(areas[0] > areas[1] && areas[1] > areas[2], "{areas:?}");
}

#[test]
fn one_second_reference_coast_in_uniform_surface_air() {
    use engine_rapier::world::drag::{DragGeometry, DragModel};
    let mut state = SurfaceSortieScenario::init_material_match(7);
    let physics = &mut state.world.physics;
    let body = physics.ship_body(0);
    let mut ship = state.world.ships[0].clone();
    ship.wing_theta = 0.0;
    ship.rotation_radians = 0.0;
    physics.reconcile_surface_vehicle(0, &ship);
    let mut geometry = DragGeometry::default();
    for (profile, expected) in [
        (Profile::Airless, 100.0),
        (Profile::Thin, 73.533_74),
        (Profile::Thick, 47.619_05),
    ] {
        let solver = &mut physics.world;
        assert!(solver.set_velocity(body, Vec2::Y * 100., 0., true));
        let air = Air {
            density: profile.v1().surface_density,
            velocity: Vec2::ZERO,
        };
        // Hold altitude and attitude fixed and isolate only the drag impulse.
        for _ in 0..60 {
            solver
                .apply_air_drag(body, &mut geometry, DragModel::default(), 1. / 60., |_| {
                    Some(air)
                })
                .unwrap();
        }
        let v = solver.motion(body).unwrap().linear_velocity;
        assert!(
            (v - Vec2::Y * expected).length() < 0.0001,
            "{profile:?} {v:?}"
        );
    }
}

#[test]
fn storms_follow_the_planet_and_forecasts_advance_the_same_local_front() {
    let mut game = SurfaceSortieScenario::init_material_match(18);
    game.enable_seeded_storms(18);
    assert!(!game.storms_enabled());
    game.enable_seeded_atmospheres(18);
    game.enable_seeded_wind(18);
    let steady = game.atmosphere_field().unwrap();
    game.enable_seeded_storms(18);
    let mut windy = game.atmosphere_field().unwrap();
    for a in steady.layers() {
        let p = a.center + Vec2::Y * (a.radius + 10.);
        assert_eq!(windy.sample(p), steady.sample(p));
    }
    let mut found = false;
    for tick in (0..60 * 160).step_by(10) {
        game.world.tick = tick;
        let field = game.atmosphere_field().unwrap();
        for layer in field.layers() {
            let i = layer.planet.index();
            let Some(front) = layer.storm() else { continue };
            let local = game.world.local_storm(i).unwrap();
            let angle = local.angle + game.planets()[i].wrapper_angle;
            assert!((front.gust_at(angle) - local.gust_m_s).abs() < 0.001);
            let up = Vec2::from_radians(front.angle);
            let flow = layer.flow_at(up);
            assert!(flow.abs() <= 12. && flow.signum() == layer.wind_m_s.signum());
            assert_eq!(layer.flow_at(-up), layer.wind_m_s);
            assert_eq!(
                layer.wind_at(layer.center + up * (layer.radius - 1.)),
                Vec2::ZERO
            );
            assert!(front.gust_at(angle + std::f32::consts::PI).abs() < 1e-5);
            if found || local.gust_m_s.abs() < 4. {
                continue;
            }
            found = true;
            let p = layer.center + up * (layer.radius + 10.);
            assert!((layer.wind_at(p).length() - flow.abs()).abs() < 0.001);
            let future = field
                .sample_after(p + layer.velocity_at(layer.center) * 0.5, 0.5)
                .unwrap();
            windy = field.clone();
            windy.advance_storms(0.5, 0.);
            let predicted = windy.sample(p).unwrap();
            assert!(future.air.velocity.distance_to(predicted.air.velocity) < 0.001);
        }
    }
    assert!(found);
    game.enable_seeded_wind(18);
    assert!(!game.storms_enabled());
    game.enable_seeded_storms(18);
    game.disable_atmospheres();
    assert!(!game.storms_enabled());
}

#[test]
fn storm_sweeps_a_live_lake_and_a_mid_storm_clone_replays_the_waves() {
    let mut base = SurfaceSortieScenario::init_material_match(18);
    base.enable_seeded_atmospheres(18);
    base.enable_seeded_wind(18);
    base.enable_seeded_planet_water(18);
    let mut gust = base.clone();
    gust.enable_seeded_storms(18);
    fn pool(game: &SurfaceSortieState) -> &engine_water::planetary::PolarPlanet {
        &game.world.planetary_water().unwrap().planets()[0]
    }
    let initial = pool(&base).total_volume();
    let dt = Duration::from_nanos(16_666_667);
    let mut rise = 0_f64;
    let mut speed = 0_f64;
    for _ in 0..16 * 60 {
        for g in [&mut base, &mut gust] {
            SurfaceSortieScenario::step(g, &[], dt);
            assert!((g.world.planetary_water().unwrap().total_volume() - initial).abs() < 1e-6);
        }
        if gust.tick().is_multiple_of(15) {
            let a = pool(&base);
            let b = pool(&gust);
            for i in 0..a.columns() {
                if a.depth_at(i) > 0.5 {
                    rise = rise.max(b.surface_radius_at(i) - a.surface_radius_at(i));
                    speed = speed.max(b.column_tangential_velocity(i).abs());
                }
            }
        }
    }
    eprintln!("storm lake rise {rise:.3} m, peak current {speed:.3} m/s");
    assert!(rise > 0.05 && rise < 3.);
    assert!(speed > 0.1);
    let mut copy = gust.clone();
    let frame = SurfaceSortieScenario::player_frame(&gust, 0);
    assert_eq!(frame, SurfaceSortieScenario::player_frame(&gust, 0));
    for _ in 0..120 {
        SurfaceSortieScenario::step(&mut gust, &[], dt);
        SurfaceSortieScenario::step(&mut copy, &[], dt);
    }
    assert_eq!(pool(&gust).volumes(), pool(&copy).volumes());
    assert_eq!(pool(&gust).face_velocities(), pool(&copy).face_velocities());
    assert_eq!(gust.atmosphere_field(), copy.atmosphere_field());
}
