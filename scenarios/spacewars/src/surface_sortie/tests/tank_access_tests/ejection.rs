//! Forced crew release and parked-vehicle losses in the same round (#252).
use super::*;
use match_rules::EJECTION_PROTECTION_TICKS;
use surface_forces::SurfaceForceId;

fn aboard() -> (SurfaceSortieState, TankId) {
    let mut state = round();
    state.pilots[0].jetpack_charge = Some(0.41);
    let (mut state, tank) = beside_own_tank(state);
    state.pilots[0].vitals.as_mut().unwrap().health = 63.0;
    interact(&mut state);
    idle(&mut state, 30);
    assert_eq!(state.location(0), PilotLocation::InTank(tank));
    (state, tank)
}

fn vitals(state: &SurfaceSortieState) -> match_rules::PilotVitals {
    state.pilots[0].vitals.unwrap()
}

fn sun_near(point: Vec2) -> SunState {
    SunState {
        position: point + Vec2::X * 22.0,
        radius: 10.0,
        mass: 0.0,
        color: Color::YELLOW,
    }
}

#[test]
fn a_crush_survives_a_pause_and_releases_the_pilot_once_with_protection() {
    let (mut state, tank) = aboard();
    let charge = state.pilots[0].jetpack_charge.unwrap();
    let chassis = state.world.tank_snapshot(tank).unwrap().assembly.chassis;
    let up = planet_up(&state, chassis.position);
    state.world.debris.push(crate::DebrisState::new(
        crate::DebrisKind::Asteroid,
        chassis.position + up * 9.5,
        -up * 80.0,
        1.5,
        crate::ASTEROID_DAMAGE_SCALAR,
        Color::WHITE,
    ));
    // Pause between the plate taking the hit and the load reaching
    // the running gear. Both continuations must keep that load.
    for _ in 0..12 {
        idle(&mut state, 1);
        if state.world.tank_snapshot(tank).unwrap().health < TANK_HEALTH {
            break;
        }
    }
    let plate = state.world.tank_snapshot(tank).unwrap().health;
    assert!(plate > 0.0 && plate < TANK_HEALTH);
    let mut paused = state.clone();
    SurfaceSortieScenario::step(&mut paused, &[], Duration::ZERO);
    assert_eq!(paused.location(0), PilotLocation::InTank(tank));
    for branch in [&mut state, &mut paused] {
        idle(branch, 1);
        let [loss] = branch.world.tank_losses.as_slice() else {
            panic!("expected one crush")
        };
        assert_eq!(loss.id, tank);
        assert_eq!(loss.damage.cause, TankDamageCause::Crush);
        assert_eq!(loss.damage.source, None);
        assert_eq!(branch.location(0), PilotLocation::OnFoot);
        assert_eq!(vitals(branch).health, 63.0);
        assert_eq!(
            branch.pilots[0].body().unwrap().jetpack().unwrap().charge,
            charge
        );
        let until = branch.world.tick + EJECTION_PROTECTION_TICKS;
        assert_eq!(vitals(branch).protected_until_tick, until);
        idle(branch, 1);
        assert!(branch.world.tank_losses.is_empty());
        assert_eq!(vitals(branch).protected_until_tick, until);
    }
}

#[test]
fn one_release_keeps_the_pilot_and_the_original_protection_deadline() {
    let (mut state, tank) = aboard();
    let id = state.pilots[0].id;
    let charge = state.pilots[0].jetpack_charge.unwrap();
    let before = state.world.physics.world.body_count();
    destroy(&mut state, tank);
    SurfaceSortieScenario::step(&mut state, &[], Duration::ZERO);
    assert_eq!(state.location(0), PilotLocation::InTank(tank));
    assert_eq!(vitals(&state).protected_until_tick, 0);
    idle(&mut state, 1);
    let tick = state.world.tick;
    let until = tick + EJECTION_PROTECTION_TICKS;
    let body = state.pilots[0].body().unwrap();
    assert_eq!(body.jetpack().unwrap().charge, charge);
    assert_eq!(state.observation(0).spaceling, id);
    assert_eq!(state.world.physics.world.body_count(), before - 2);
    assert_eq!(state.world.tank_losses.len(), 1);
    assert_eq!(state.world.tank_ids().count(), 0);
    assert_eq!(vitals(&state).health, 63.0);
    assert_eq!(vitals(&state).protected_until_tick, until);
    let position = state.spaceling_snapshot(0).unwrap().motion.position;
    state.release_lost_tank_crews();
    assert_eq!(state.world.physics.world.body_count(), before - 2);
    assert_eq!(
        state.spaceling_snapshot(0).unwrap().motion.position,
        position
    );
    let mut replay = state.clone();
    idle(&mut state, 178);
    idle(&mut replay, 178);
    assert_eq!(
        SurfaceSortieScenario::observe(&state).payload,
        SurfaceSortieScenario::observe(&replay).payload
    );
    assert_eq!(state.world.tick, until - 2);
    assert_eq!(vitals(&state).health, 63.0);
    assert_eq!(vitals(&state).protected_until_tick, until);
    assert!(state.world.tank_losses.is_empty());
    let position = state.spaceling_snapshot(0).unwrap().motion.position;
    state.world.sun = Some(sun_near(position));
    assert!((state.solar_exposure(0).unwrap().intensity - 0.5).abs() < 0.001);
    idle(&mut state, 1);
    assert_eq!(vitals(&state).health, 63.0);
    idle(&mut state, 1);
    assert!(vitals(&state).health < 63.0);
    assert_eq!(vitals(&state).last_damage.unwrap().tick, until);
    let damage = state.damage_observation(0);
    assert_eq!(damage.last_damage_tick, Some(until));
    assert_eq!(damage.last_source, Some("solar heat"));
}

#[test]
fn the_survivor_blocks_capture_on_the_loss_step_and_after_landing() {
    let (mut state, tank) = aboard();
    let pilot = SurfaceForceId::Pilot(state.pilots[0].id.0);
    let ground = SurfaceForceId::Ground(PhysicsId::new(tank.entity()));
    destroy(&mut state, tank);
    for _ in 0..120 {
        idle(&mut state, 1);
        let forces = state.surface_force_observations();
        assert!(!forces.iter().any(|f| f.id == ground));
        assert_eq!(
            forces
                .iter()
                .filter(|f| f.id == pilot && f.planet == 0)
                .count(),
            1,
            "{forces:?}"
        );
        let opposition = state.claim_observation(0, 1).unwrap().opposition;
        assert_eq!((opposition.pilots, opposition.ground_units), (1, 0));
    }
    assert!(state.spaceling_snapshot(0).unwrap().grounded());
}

#[test]
fn a_falling_crew_keeps_its_motion_but_cannot_block_a_distant_flag() {
    let (mut state, tank) = aboard();
    turn_tank(&mut state, tank, 0.5, 22.0);
    for body in state.world.tank_bodies(tank).unwrap() {
        state
            .world
            .physics
            .world
            .set_velocity(body, Vec2::new(-5.0, 2.0), 0.5, true);
    }
    destroy(&mut state, tank);
    idle(&mut state, 1);
    let pilot = state.spaceling_snapshot(0).unwrap().motion;
    let hull = state.world.tank_losses[0].chassis.unwrap();
    let offset = pilot.position - hull.position;
    assert!(offset.length() < 3.0);
    assert!(!state.spaceling_snapshot(0).unwrap().grounded());
    let carried = hull.linear_velocity + Vec2::new(-offset.y, offset.x) * hull.angular_velocity;
    assert!((pilot.linear_velocity - carried).length() < 1.0e-4);
    assert_eq!(state.claim_observation(0, 1).unwrap().opposition.pilots, 0);
}

#[test]
fn blocked_exits_leave_a_local_clear_capsule_and_all_six_fragments() {
    for boxed in [false, true] {
        let (mut state, tank) = aboard();
        state.world.planets[0].wrapper_omega = 0.0;
        let mut obstacles = vec![(3.5, -0.4), (-3.5, -0.4)];
        if boxed {
            obstacles.extend([(0.0, 1.85), (-1.9, 1.85), (1.9, 1.85)]);
        }
        let blocks = block(&mut state, tank, &obstacles);
        idle(&mut state, 2);
        assert!(
            state
                .tank_hatches(tank, None)
                .unwrap()
                .1
                .iter()
                .all(Option::is_none)
        );
        destroy(&mut state, tank);
        idle(&mut state, 1);
        let hull = state.world.tank_losses[0].chassis.unwrap();
        let pilot = state.spaceling_snapshot(0).unwrap().motion;
        let spec = SurfaceSortieState::spec();
        let world = &state.world.physics.world;
        assert!(world.capsule_is_clear_except(
            pilot.position,
            pilot.angle,
            spec.half_segment,
            spec.radius,
            spec.collision_groups,
            Some(pilot_physics_id(state.pilots[0].owner))
        ));
        assert!(
            blocks
                .iter()
                .all(|&id| world.motion(BodyId::new(id, BodyRole::PRIMARY)).is_some())
        );
        let pieces: Vec<_> = state
            .world
            .debris
            .iter()
            .filter(|piece| {
                piece.kind == DebrisKind::Fragment && piece.spawn_tick + 1 == state.world.tick
            })
            .collect();
        assert_eq!(pieces.len(), 6);
        for piece in pieces {
            let shape = ColliderSpec::convex_polygon(
                ColliderId::new(PhysicsId::new(1), ColliderRole::PRIMARY, 0),
                piece.fragment_shape.unwrap().to_vec(),
            );
            let clear = engine_rapier::world::PhysicsWorld::capsule_assembly_clearance_test(
                &[shape],
                spec.half_segment,
                spec.radius,
                spec.collision_groups,
            );
            assert!(clear(
                pilot.position,
                pilot.angle,
                piece.position,
                piece.rotation_radians
            ));
        }
        let distance = pilot.position.distance_to(hull.position);
        if boxed {
            assert!(distance < 0.2, "{distance}");
        } else {
            assert!((0.9..1.2).contains(&distance), "{distance}");
        }
    }
}

#[test]
fn losing_the_parked_ship_does_not_interrupt_driving_and_recovery_waits_for_footing() {
    let (mut state, tank) = aboard();
    state.world.planets[0].owner_id = Some(0);
    assert!(state.pilots[0].controls_armed);
    state.world.sun = Some(sun_near(chassis(&state, tank).position));
    let heat = state.solar_exposure(0).unwrap();
    assert!((heat.intensity - 0.5).abs() < 0.001);
    assert_eq!(heat.damage_percent_per_second, 0.0);
    let damage = state.damage_observation(0);
    state.world.ships[0].life = 0.1;
    state.world.sun = Some(sun_near(state.world.ships[0].position + SHIP_PIVOT));
    assert_eq!(state.solar_exposure(0).unwrap().intensity, 0.0);
    idle(&mut state, 1);
    state.world.sun = None;
    assert!(state.world.ships[0].dead);
    assert_eq!(state.damage_observation(0), damage);
    assert!(state.pilots[0].controls_armed);
    let driver = state.mission_observation(0, None);
    let p = &driver.local.combat.recovery.flight.pilot;
    assert!(!p.ship_available);
    assert_eq!(p.location, PilotLocation::InTank(tank));
    assert!(driver.tanks[0].station.is_some());
    let observer = state.mission_observation(1, None);
    assert_eq!(observer.opponent.unwrap().tank, Some(tank));
    assert_eq!(observer.local.combat.target.unwrap().tank, Some(tank));
    assert_eq!(state.location(0), PilotLocation::InTank(tank));
    assert_eq!(vitals(&state).protected_until_tick, 0);
    idle(&mut state, 500);
    let recovery = state.observation(0).recovery.unwrap();
    assert_eq!((recovery.rebuilds, recovery.pod_ejections), (0, 0));
    assert_eq!(recovery.rebuild_progress, 0.0);
    destroy(&mut state, tank);
    idle(&mut state, 1);
    assert!(!state.observation(0).ship_available);
    for _ in 0..1200 {
        idle(&mut state, 1);
        if state.observation(0).ship_available {
            break;
        }
    }
    let recovery = state.observation(0).recovery.unwrap();
    assert_eq!(recovery.rebuilds, 1, "{recovery:?}");
    assert_eq!(state.location(0), PilotLocation::OnFoot);
    assert_eq!(vitals(&state).health, 63.0);
}

#[test]
fn neither_an_empty_tank_nor_a_voluntary_exit_grants_protection() {
    let (mut state, tank) = aboard();
    interact(&mut state);
    assert_eq!(state.location(0), PilotLocation::OnFoot);
    let id = state.pilots[0].id;
    destroy(&mut state, tank);
    idle(&mut state, 1);
    assert_eq!(state.pilots[0].id, id);
    assert_eq!(vitals(&state).protected_until_tick, 0);
    let empty = place(&mut state, -Vec2::X, THEIRS);
    destroy(&mut state, empty);
    idle(&mut state, 1);
    assert!(state.pilots[1].aboard_ship());
    assert_eq!(state.pilots[1].vitals.unwrap().protected_until_tick, 0);
}

#[test]
fn loss_never_revives_a_dead_occupant_or_changes_the_outcome() {
    use match_rules::MatchOutcome;
    for both in [false, true] {
        let (mut state, tank) = aboard();
        let last = usize::from(both);
        for pilot in &mut state.pilots[..=last] {
            let vitals = pilot.vitals.as_mut().unwrap();
            vitals.health = 0.0;
            vitals.death_tick = Some(state.world.tick);
        }
        destroy(&mut state, tank);
        idle(&mut state, 1);
        let expected = if both {
            MatchOutcome::Draw
        } else {
            MatchOutcome::Winner(PlayerId::PLAYER_2)
        };
        assert_eq!(state.match_outcome(), Some(expected));
        assert_eq!(state.world.tank_losses.len(), 1);
        assert!(!vitals(&state).alive());
        assert_eq!(vitals(&state).protected_until_tick, 0);
        assert!(state.pilots[0].tank().is_none());
        assert!(!state.pilots[0].controls_armed);
        assert!(!state.surface_force_observations().iter().any(|f| {
            f.id == SurfaceForceId::Ground(PhysicsId::new(tank.entity()))
                || f.id == SurfaceForceId::Pilot(state.pilots[0].id.0)
        }));
        let end = SurfaceSortieScenario::observe(&state).payload;
        idle(&mut state, 2);
        assert_eq!(SurfaceSortieScenario::observe(&state).payload, end);
    }
}

#[test]
fn final_support_counts_on_landing_but_a_foreign_platform_ends_the_old_membership() {
    let (mut state, tank) = aboard();
    // Forget the previous contact, as if this were the first landing.
    state.unregister_ground_surface_force(PhysicsId::new(tank.entity()));
    destroy(&mut state, tank);
    idle(&mut state, 1);
    assert_eq!(state.claim_observation(0, 1).unwrap().opposition.pilots, 1);

    let (mut state, tank) = aboard();
    turn_tank(&mut state, tank, 0.0, 4.0);
    // A detached support within the ordinary eight-meter grace distance.
    let height = physics::tank_spec().chassis_half_height;
    block(&mut state, tank, &[(0.0, -height - 1.09)]);
    destroy(&mut state, tank);
    idle(&mut state, 1);
    assert_eq!(state.claim_observation(0, 1).unwrap().opposition.pilots, 0);
}

#[test]
fn an_airborne_release_does_not_restart_the_surface_contact_clock() {
    let (mut state, tank) = aboard();
    turn_tank(&mut state, tank, 0.0, 4.0);
    idle(&mut state, 10);
    let old = state
        .surface_force_observations()
        .into_iter()
        .find(|f| f.id == SurfaceForceId::Ground(PhysicsId::new(tank.entity())))
        .unwrap();
    assert!(old.contact_gap_seconds > 0.1);
    destroy(&mut state, tank);
    idle(&mut state, 1);
    let survivor = state
        .surface_force_observations()
        .into_iter()
        .find(|f| f.id == SurfaceForceId::Pilot(state.pilots[0].id.0))
        .unwrap();
    assert!((survivor.contact_gap_seconds - old.contact_gap_seconds - 1.0 / 60.0).abs() < 0.0001);
}

#[test]
fn the_survivors_protection_does_not_cover_an_empty_pod() {
    let (mut state, tank) = aboard();
    state.world.ships[0].change_to_escape_pod();
    state.world.ships[0].life = 0.01;
    destroy(&mut state, tank);
    idle(&mut state, 1);
    let until = vitals(&state).protected_until_tick;
    state.world.sun = Some(sun_near(state.world.ships[0].position + POD_PIVOT));
    idle(&mut state, 1);
    assert!(state.world.ships[0].dead);
    assert_eq!(state.observation(0).recovery.unwrap().pods_lost, 1);
    assert_eq!(state.location(0), PilotLocation::OnFoot);
    assert_eq!(vitals(&state).protected_until_tick, until);
    assert_eq!(vitals(&state).health, 63.0);
}
