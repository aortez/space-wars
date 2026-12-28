//! Run the actual material host, including its controls, contact capture,
//! damage, removal and motion synchronization.
use super::*;
use crate::atmosphere::Profile::{self, Airless, Thick, Thin};

fn set_profile(state: &mut SurfaceSortieState, profile: Profile) {
    state.world.atmospheres = vec![profile; state.planets().len()].into_boxed_slice();
}

fn airborne(profile: Profile, form: ShipForm) -> SurfaceSortieState {
    let mut state = round();
    weightless(&mut state);
    set_profile(&mut state, profile);
    let p = state.world.planets[0];
    let origin = p.position + Vec2::Y * (p.radius + 12.);
    for (seat, ship) in state.world.ships.iter_mut().enumerate() {
        let pivot = if seat == 0 && form == ShipForm::EscapePod {
            ship.change_to_escape_pod();
            ship.life = POD_HULL_HEALTH;
            POD_PIVOT
        } else {
            SHIP_PIVOT
        };
        ship.position = origin + Vec2::Y * (100. * seat as f32) - pivot;
        ship.direction = Vec2::X;
        ship.rotation_radians = rotation_for_direction(Vec2::X);
        ship.velocity = Vec2::ZERO;
        ship.omega = 0.;
    }
    idle(&mut state, 1);
    state
}

#[test]
fn hull_and_pod_coast_by_one_center_impulse_with_no_damage() {
    use engine_rapier::world::drag::{DragGeometry, DragModel};
    for form in [ShipForm::Ship, ShipForm::EscapePod] {
        let speeds = [Airless, Thin, Thick].map(|profile| {
            let mut state = airborne(profile, form);
            let initial = Vec2::X * 100.;
            let ship = &mut state.world.ships[0];
            ship.velocity = initial;
            let health = ship.life;
            let model = DragModel {
                thickness: ship.health_map().section.thickness,
                ..Default::default()
            };
            let field = state.atmosphere_field().unwrap();
            let body = state.world.physics.ship_body(0);
            let mut expected = state.world.physics.world.clone();
            assert!(expected.set_velocity(body, initial, 0., true));
            let report = expected
                .apply_air_drag(
                    body,
                    &mut DragGeometry::default(),
                    model,
                    1. / 60.,
                    |point| Some(field.sample(point).unwrap().air),
                )
                .unwrap();
            idle(&mut state, 1);
            let ship = &state.world.ships[0];
            let drag = state.last_step_metrics().drag;
            assert_eq!(ship.life, health);
            assert_eq!(ship.form, form);
            assert_eq!(drag.rejected, 0);
            assert_eq!(drag.affected, usize::from(profile != Airless));
            assert!(
                (ship.velocity - expected.motion(body).unwrap().linear_velocity).length() < 1.0e-4
            );
            assert!((drag.total_impulse - f64::from(report.impulse.length())).abs() < 1.0e-4);
            idle(&mut state, 59);
            state.world.ships[0].velocity.x
        });
        eprintln!("{form:?} one-second coast {speeds:?}");
        assert!(
            speeds[0] > speeds[1] && speeds[1] > speeds[2] && speeds[2] > 0.,
            "{form:?} {speeds:?}"
        );
    }
}

#[test]
fn a_fired_round_loses_range_from_launch_while_its_ship_keeps_recoil() {
    let ranges = [Airless, Thin, Thick].map(|profile| {
        let mut state = airborne(profile, ShipForm::Ship);
        let fire = combat::SurfaceWeaponAction {
            laser: false,
            cannon: true,
        }
        .encode(PlayerId::PLAYER_1);
        let start = state.world.ships[0].position;
        SurfaceSortieScenario::step(&mut state, &[fire], Duration::from_nanos(16_666_667));
        assert!(state.world.ships[0].velocity.x < 0.);
        if profile != Airless {
            let d = state.last_step_metrics().drag;
            assert_eq!((d.candidates, d.affected, d.rejected), (3, 2, 0));
            assert!(d.peak_relative_speed > 290.);
        }
        idle(&mut state, 6);
        let shell = state
            .world
            .debris
            .iter()
            .find(|d| d.kind == DebrisKind::Shell)
            .unwrap();
        assert_eq!(shell.mass(), weapons::ROUND_MASS);
        assert_eq!(shell.life, 1.);
        assert_eq!(state.combat_telemetry(0).shells_fired, 1);
        shell.position.x - start.x
    });
    eprintln!("seven ticks from ship origin {ranges:?}");
    assert!(ranges[0] > ranges[1] && ranges[1] > ranges[2], "{ranges:?}");
}

#[test]
fn a_tank_round_and_the_three_parts_of_the_tank_join_the_same_step() {
    let mut field = tank_shots::field();
    let tank = tank_shots::place(&mut field, 0., tank_shots::FIRST);
    idle(&mut field, 60);
    let distance = [Airless, Thick].map(|profile| {
        let mut state = field.clone();
        set_profile(&mut state, profile);
        tank_shots::fire(&mut state, tank, tank_shots::LOB, None);
        if profile == Thick {
            let d = state.last_step_metrics().drag;
            assert_eq!((d.candidates, d.in_air, d.rejected), (6, 6, 0));
        }
        idle(&mut state, 30);
        let shot = state
            .world
            .debris
            .iter()
            .find(|d| d.tank_round.is_some())
            .unwrap();
        (shot.position.y - state.world.planets[0].position.y).abs()
    });
    assert!(distance[0] > distance[1], "{distance:?}");
}

#[test]
fn lasers_keep_the_same_trace_and_charge_through_thick_air() {
    let hits = [Airless, Thick].map(|profile| {
        let mut state = airborne(profile, ShipForm::Ship);
        state.world.ships[1].position = state.world.ships[0].position + Vec2::X * 25.;
        let fire = combat::SurfaceWeaponAction {
            laser: true,
            cannon: false,
        }
        .encode(PlayerId::PLAYER_1);
        SurfaceSortieScenario::step(&mut state, &[fire], Duration::from_nanos(16_666_667));
        assert!(
            state
                .world
                .laser_hits
                .iter()
                .any(|h| h.target == LaserTarget::Ship(1) && h.damage > 0.)
        );
        state.world.laser_hits
    });
    assert_eq!(hits[0], hits[1]);
}

#[test]
fn moving_match_replays_across_pause_with_lakes_and_dirt_then_returns_to_vacuum() {
    let mut live = SurfaceSortieScenario::init_material_match(7);
    live.enable_seeded_atmospheres(7);
    live.enable_seeded_wind(7);
    live.enable_seeded_planet_water(7);
    live.enable_dirt_mode(engine_common::DirtMode::Angular);
    idle(&mut live, 30);
    let field = live.atmosphere_field().unwrap();
    let old = field.layers()[0].center;
    let before = live.last_step_metrics().drag;
    assert!(
        before.candidates >= 5 && before.in_air > 0 && before.rejected == 0,
        "{before:?}"
    );
    let mut replay = live.clone();
    let frame = SurfaceSortieScenario::player_frame(&live, 0);
    SurfaceSortieScenario::step(&mut live, &[], Duration::ZERO);
    assert_eq!(frame, SurfaceSortieScenario::player_frame(&live, 0));
    assert_eq!(live.last_step_metrics().drag, before);
    for _ in 0..60 {
        idle(&mut live, 1);
        idle(&mut replay, 1);
        assert_eq!(
            live.last_step_metrics().drag.total_impulse,
            replay.last_step_metrics().drag.total_impulse
        );
    }
    assert_ne!(old, live.atmosphere_field().unwrap().layers()[0].center);
    assert_eq!(
        SurfaceSortieScenario::observe(&live).payload,
        SurfaceSortieScenario::observe(&replay).payload
    );
    live.disable_atmospheres();
    assert!(live.planet_winds().is_empty());
    set_profile(&mut replay, Airless);
    idle(&mut live, 30);
    idle(&mut replay, 30);
    assert_eq!(live.last_step_metrics().drag, Default::default());
    assert_eq!(
        SurfaceSortieScenario::observe(&live).payload,
        SurfaceSortieScenario::observe(&replay).payload
    );
}

#[test]
fn exposure_tracks_the_pilot_and_the_parked_hull_through_transfers() {
    let mut state = round();
    set_profile(&mut state, Thick);
    idle(&mut state, 180);
    let health = vitals(&state, 0).health;
    assert_eq!(state.last_step_metrics().drag.candidates, 2);
    disembark(&mut state);
    let d = state.last_step_metrics().drag;
    assert_eq!((d.candidates, d.in_air, d.rejected), (3, 3, 0));
    interact(&mut state);
    assert_eq!(state.pilots[0].last_transfer, TransferResult::Boarded);
    assert_eq!(state.last_step_metrics().drag.candidates, 2);
    assert_eq!(vitals(&state, 0).health, health);
    let ship = &mut state.world.ships[0];
    ship.translate_life(-ship.life_max);
    idle(&mut state, 2);
    assert_eq!(state.world.ships[0].form, ShipForm::EscapePod);
    assert_eq!(vitals(&state, 0).health, health);
    assert_eq!(state.last_step_metrics().drag.rejected, 0);
}

#[test]
fn two_fast_rounds_cross_the_boundary_then_hit_the_ground_once_each() {
    let mut state = airborne(Thin, ShipForm::Ship);
    let planet = state.world.planets[0];
    for side in [-1., 1.] {
        let normal = Vec2::X * side;
        let mut shell = DebrisState::new_shell(
            0,
            state.world.tick,
            planet.position + normal * (planet.radius + 24.),
            -normal * 900.,
            0.,
        );
        shell.inertial_mass = Some(weapons::ROUND_MASS);
        state.world.debris.push(shell);
    }
    idle(&mut state, 1);
    assert_eq!(state.world.debris.len(), 2);
    let ids = state
        .world
        .debris
        .iter()
        .map(|d| {
            assert_eq!(d.velocity.length(), 900.);
            d.physics_id
        })
        .collect::<Vec<_>>();
    idle(&mut state, 1);
    for id in ids {
        let motion = state
            .world
            .physics
            .pre_step_motion(MechanicalEntity::Debris(id))
            .unwrap();
        let incoming = motion.linear_velocity.length();
        assert!(incoming > 0. && incoming < 900., "{incoming}");
    }
    assert_eq!(state.last_step_metrics().drag.affected, 2);
    idle(&mut state, 4);
    assert_eq!(state.terrain_diagnostics().cannon_hits, 2);
    assert!(
        !state
            .world
            .debris
            .iter()
            .any(|d| d.kind == DebrisKind::Shell)
    );
    assert!(state.world.shot_hits.is_empty());
}

#[test]
fn smaller_fragments_slow_more_and_retiring_them_removes_their_drag() {
    let mut state = airborne(Thick, ShipForm::Ship);
    let p = state.world.planets[0];
    for (side, size) in [(-1., 1.), (1., 2.)] {
        let mut piece = DebrisState::new_fragment(
            p.position - Vec2::Y * (p.radius + 12.) + Vec2::X * side * 10.,
            [Vec2::new(-1., -1.), Vec2::new(2., 0.), Vec2::new(-1., 1.)].map(|v| v * size),
            Vec2::X * 80.,
            0.,
            Color::WHITE,
        );
        piece.inertial_mass = Some(size * size);
        state.world.debris.push(piece);
    }
    idle(&mut state, 1);
    let pieces = &mut state.world.debris;
    assert!(pieces[0].velocity.x < pieces[1].velocity.x && pieces[1].velocity.x < 80.);
    for piece in pieces.iter_mut() {
        assert_eq!(piece.life, piece.life_max);
    }
    assert_eq!(state.last_step_metrics().drag.affected, 2);
    state.world.debris.clear();
    idle(&mut state, 1);
    let d = state.last_step_metrics().drag;
    assert_eq!((d.candidates, d.affected, d.rejected), (2, 0, 0));
}

#[test]
fn full_dirt_pool_and_asteroid_limit_have_no_participant_cutoff() {
    use engine_rapier::world::BodyMotion;
    use engine_terrain::Cell;
    let mut state = round();
    set_profile(&mut state, Thick);
    state.enable_dirt_mode(engine_common::DirtMode::Angular);
    let world = &mut state.world;
    let p = world.planets[0];
    let pool = world.terrain.loose.as_mut().unwrap();
    let grains = pool.config().max_grains;
    for n in 0..grains {
        let position =
            p.position + Vec2::new(p.radius + 10. + (n % 12) as f32, (n / 12) as f32 - 8.);
        pool.launch_cell(
            &mut world.physics.world,
            PhysicsId::new(terrain::FRAGMENT_ID_BASE + 10000 + n as u64),
            Cell {
                material: terrain::ROCK,
                durability: 100,
            },
            0.5,
            BodyMotion {
                position,
                angle: 0.,
                linear_velocity: Vec2::Y * 3.,
                angular_velocity: 0.,
            },
        )
        .unwrap();
    }
    for n in 0..MAX_ASTEROIDS {
        let position =
            p.position + Vec2::new((n % 40) as f32 - 20., p.radius + 11. + (n / 40) as f32);
        world.debris.push(DebrisState::new(
            DebrisKind::Asteroid,
            position,
            Vec2::X * 5.,
            0.25,
            0.,
            Color::WHITE,
        ));
    }
    let mut total = Duration::ZERO;
    for _ in 0..12 {
        idle(&mut state, 1);
        let d = state.last_step_metrics().drag;
        let expected = MAX_ASTEROIDS + grains + 2;
        assert_eq!(d.candidates, expected);
        assert!(d.affected >= expected - 2, "{d:?}");
        assert_eq!(d.rejected, 0);
        assert!(d.total_impulse.is_finite());
        total += d.elapsed;
    }
    assert_eq!(state.world.debris.len(), MAX_ASTEROIDS);
    assert_eq!(state.terrain_diagnostics().loose_cells, grains);
    eprintln!(
        "{} bodies, mean drag time {:?}",
        MAX_ASTEROIDS + grains + 2,
        total / 12
    );
}

#[test]
fn rotating_terrain_releases_and_repacks_dirt_under_heavy_asteroid_pressure() {
    use engine_common::{MaterialAsteroidSettings, MaterialAsteroidSeverity};
    let mut state = SurfaceSortieScenario::init_material_combat(42);
    set_profile(&mut state, Thick);
    state.enable_loose_terrain();
    state.set_asteroid_pressure(MaterialAsteroidSettings {
        interval_seconds: 1,
        severity: MaterialAsteroidSeverity::Heavy,
    });
    let initial = state.terrain_diagnostics().occupied_cells;
    let mut peak = 0;
    for tick in 1..=1800 {
        idle(&mut state, 1);
        let d = state.last_step_metrics().drag;
        assert_eq!(d.rejected, 0);
        let loose = state.world.loose_terrain().unwrap().len();
        peak = peak.max(loose);
        assert!(d.candidates >= loose);
        if tick % 60 == 0 {
            let audit = state.terrain_diagnostics();
            assert!(audit.issues.is_empty(), "{:?}", audit.issues);
            assert_eq!(audit.occupied_cells + audit.loose_cells as u64, initial);
            assert_eq!(audit.removed_cells, 0);
        }
    }
    let audit = state.terrain_diagnostics();
    assert!(peak > 0 && audit.deposited_cells > 0);
    eprintln!(
        "peak loose cells {peak}, deposited {}",
        audit.deposited_cells
    );
}

#[test]
fn atmosphere_bands_follow_solver_motion_in_both_panes_and_maps() {
    let mut state = SurfaceSortieScenario::init_material_match(7);
    state.enable_seeded_atmospheres(7);
    let frames = |state: &SurfaceSortieState| {
        [0, 1].map(|seat| {
            [
                SurfaceSortieScenario::player_frame(state, seat),
                SurfaceSortieScenario::minimap_frame(state, seat, 0.6),
            ]
        })
    };
    for _ in 0..2 {
        idle(&mut state, 8);
        let field = state.atmosphere_field().unwrap();
        assert_eq!(field.layers().len(), 2);
        // Ignore any differences in metadata. Removing the air layer alone
        // should recover all the same planet, projectile and HUD primitives.
        let mut vacuum = state.clone();
        vacuum.disable_atmospheres();
        for (mut frame, reference) in frames(&state)
            .into_iter()
            .flatten()
            .zip(frames(&vacuum).into_iter().flatten())
        {
            let air = frame.layers.remove(0);
            assert_eq!(frame.layers, reference.layers);
            assert!(reference.layers.iter().all(|l| l.z > air.z));
            let mut bands = air.primitives.iter().peekable();
            for shell in field.layers() {
                let params = shell.profile.v1();
                let mut radius = f32::INFINITY;
                let mut opacity = 0.;
                while let Some(RenderPrimitive::Circle(disk)) = bands.peek() {
                    if disk.center != render_point(shell.center) {
                        break;
                    }
                    assert!(disk.stroke.is_none());
                    let c = disk.fill.unwrap().color;
                    assert_eq!(
                        (c.r, c.g, c.b),
                        (params.color.r, params.color.g, params.color.b)
                    );
                    if radius.is_infinite() {
                        assert_eq!(disk.radius, shell.radius + params.height);
                        assert!(c.a < 0.01);
                    }
                    assert!(disk.radius < radius && disk.radius > shell.radius);
                    assert!(c.a > 0. && c.a < 1.);
                    opacity += (1. - opacity) * c.a;
                    radius = disk.radius;
                    bands.next();
                }
                assert!((0.2..0.6).contains(&opacity));
            }
            assert!(bands.next().is_none());
        }
    }
}

#[test]
fn pilot_reads_live_drag_before_and_after_hull_loss_and_preserves_off() {
    for form in [ShipForm::Ship, ShipForm::EscapePod] {
        let mut state = airborne(Thick, form);
        state.world.ships[0].velocity = Vec2::X * 38.;
        idle(&mut state, 1);
        let o = state.flight_pilot_observation(0, None);
        let p = &o.pilot;
        let air = p.atmosphere.as_ref().unwrap();
        assert_eq!(&*air.profiles, state.atmosphere_profiles());
        assert!(air.density > 0. && air.acceleration.x < 0.);
        assert_eq!(p.flight_acceleration(), p.gravity + air.acceleration);
        assert!(
            o.flight.stopping_distance
                < o.flight.relative_speed.powi(2) / (2. * o.flight.limits.brake_acceleration)
        );
        let before = state.world.ships[0].velocity;
        idle(&mut state, 1);
        let after = state.world.ships[0].velocity;
        assert!(
            after.distance_to(before + air.acceleration / 60.) < 1e-4,
            "{form:?} measured={:?} predicted={:?}",
            after - before,
            air.acceleration / 60.
        );
        state.disable_atmospheres();
        let off = state.pilot_observation(0, None);
        assert!(off.atmosphere.is_none());
        assert_eq!(off.flight_acceleration(), off.gravity);
    }
}

#[test]
fn atmosphere_cannon_lead_extends_in_thin_air_and_withholds_an_unreachable_shot() {
    let mut leads = Vec::new();
    for profile in [Airless, Thin, Thick] {
        let state = airborne(profile, ShipForm::Ship);
        let p = state.pilot_observation(0, None);
        let air = p.atmosphere.unwrap();
        let mut target = p.ship;
        target.position += Vec2::X * 30.;
        target.velocity += Vec2::Y * 10.;
        let trial = Vec2::new(30., 1.);
        let lead = air.cannon_aim(p.ship, target, trial);
        leads.push(lead);
    }
    assert_eq!(leads[0], Some(Vec2::new(30., 1.)));
    assert!(leads[1].unwrap().y > 1.05, "{leads:?}");
    assert!(leads[2].is_none(), "{leads:?}");
}

#[test]
fn headwinds_and_tailwinds_change_actual_coasting_and_cannon_range() {
    // At the top of the planet, positive circulation is a headwind for +X.
    let base = airborne(Thick, ShipForm::Ship);
    let trials = [6, 0, -6].map(|speed| {
        let mut state = base.clone();
        state.world.winds = vec![speed; state.planets().len()].into();
        let mut coast = state.clone();
        let predicted = coast
            .pilot_observation(0, None)
            .atmosphere
            .unwrap()
            .acceleration;
        idle(&mut coast, 1);
        let observed = coast.world.ships[0].velocity;
        assert!((observed - predicted / 60.).length() < 1e-4);
        idle(&mut coast, 59);
        let fire = combat::SurfaceWeaponAction {
            laser: false,
            cannon: true,
        }
        .encode(PlayerId::PLAYER_1);
        SurfaceSortieScenario::step(&mut state, &[fire], Duration::from_nanos(16_666_667));
        idle(&mut state, 6);
        let shell = state
            .world
            .debris
            .iter()
            .find(|d| d.kind == DebrisKind::Shell)
            .unwrap();
        assert_eq!(shell.life, 1.);
        (
            coast.world.ships[0].velocity.x,
            shell.position.x - base.world.ships[0].position.x,
        )
    });
    eprintln!("headwind, calm, tailwind (coast m/s, shell m) {trials:?}");
    let [head, calm, tail] = trials;
    assert!(head.0 < calm.0 && calm.0 < tail.0);
    assert!(head.1 < calm.1 && calm.1 < tail.1);
}

#[test]
fn crosswinds_shift_the_same_orbital_approach_without_preventing_touchdown() {
    let mut start = approach_in(
        SurfaceMotionPreset::Orbit,
        std::f32::consts::FRAC_PI_2,
        18.,
        0.,
        5.,
        0.,
    );
    set_profile(&mut start, Thick);
    let offsets = [6, 0, -6].map(|speed| {
        let mut state = start.clone();
        state.world.winds = vec![speed; state.planets().len()].into();
        for _ in 0..900 {
            idle(&mut state, 1);
            if state.vehicle_settled(0) {
                break;
            }
        }
        assert!(state.vehicle_settled(0), "wind={speed}");
        assert_eq!(state.pilots[0].motion_metrics.ship_damage, 0.);
        let planet = state.world.planets[0];
        let arm = state.world.ships[0].position + SHIP_PIVOT - planet.position;
        // The surface normal at the approach bearing starts at local +X.
        arm.rotate_radians(-planet.wrapper_angle).y
    });
    eprintln!("landing y in the rotating frame {offsets:?}");
    assert!(offsets[0] > offsets[1] && offsets[1] > offsets[2]);
}

#[test]
fn wind_trails_move_in_the_player_view_and_stay_off_the_minimap() {
    let mut state = SurfaceSortieScenario::init_material_match(7);
    state.enable_seeded_atmospheres(7);
    let map = SurfaceSortieScenario::minimap_frame(&state, 0, 0.6);
    let frame = SurfaceSortieScenario::player_frame(&state, 0);
    state.enable_seeded_wind(7);
    assert_eq!(map, SurfaceSortieScenario::minimap_frame(&state, 0, 0.6));
    let mut windy = SurfaceSortieScenario::player_frame(&state, 0);
    let trails = windy.layers.remove(1);
    assert_eq!(frame.layers, windy.layers);
    assert!(!trails.primitives.is_empty());
    assert!(trails.primitives.len() <= 2 * 24 * 4);
    assert!(
        trails
            .primitives
            .iter()
            .all(|p| matches!(p, RenderPrimitive::Line(_)))
    );
    idle(&mut state, 1);
    assert_ne!(
        trails,
        SurfaceSortieScenario::player_frame(&state, 0).layers[1]
    );
}

#[test]
fn crossing_a_storm_changes_a_real_landing_and_warns_on_the_map() {
    let mut start = approach_in(
        SurfaceMotionPreset::Orbit,
        std::f32::consts::FRAC_PI_2,
        18.,
        0.,
        5.,
        0.,
    );
    set_profile(&mut start, Thick);
    start.world.winds = vec![6; start.planets().len()].into();
    // On the orbit fixture the front in seed 0 crosses the landing
    // meridian at 26 seconds. Use the same instant for both descents.
    start.world.tick = 26 * 60;
    let mut gust = start.clone();
    gust.enable_seeded_storms(0);
    assert!(gust.world.local_storm(0).unwrap().gust_at(0.) > 5.7);
    let map = |s| SurfaceSortieScenario::minimap_frame(s, 0, 0.6);
    assert_ne!(map(&start), map(&gust));
    let offsets = [start, gust].map(|mut state| {
        for _ in 0..900 {
            idle(&mut state, 1);
            assert_eq!(state.last_step_metrics().drag.rejected, 0);
            if state.vehicle_settled(0) {
                break;
            }
        }
        assert!(state.vehicle_settled(0));
        assert_eq!(state.pilots[0].motion_metrics.ship_damage, 0.);
        let p = state.planets()[0];
        let arm = state.world.ships[0].position + SHIP_PIVOT - p.position;
        arm.rotate_radians(-p.wrapper_angle).y
    });
    eprintln!("steady and storm landings in meters {offsets:?}");
    assert!(offsets[1] > offsets[0] + 0.1);
}
