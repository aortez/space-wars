use super::*;

#[test]
fn a_damaged_overturned_defender_outlives_the_base_and_keeps_the_rebuilt_outpost_full() {
    use crate::surface_sortie::tests::tank_access_tests::roll_over;
    let mut s = ready(recipe(1, 1, 1));
    let job = due_in(&mut s, 1);
    idle(&mut s, 1);
    let bodies = s.world.tank_bodies(job.id);
    shoot(&mut s, job.id);
    idle(&mut s, 45);
    roll_over(&mut s, job.id);
    let roof = s.tank_snapshot(job.id).unwrap();
    assert!(roof.health < crate::tanks::TANK_HEALTH);
    let assigned = TankProduction::Assigned { job, owner: P1 };
    damage::shot(&mut s, 300., false);
    idle(&mut s, 3);
    assert_eq!(s.base_losses()[0].last_hit.id, job.base);
    assert!(s.tank_losses().is_empty());
    assert_eq!(status(&s), assigned);
    assert_eq!(s.tank_snapshot(job.id).unwrap().health, roof.health);
    assert_eq!(s.surface_forces.opposition(0, P2).ground_units, 1);
    wait_for(&mut s, |s| project(s).operational_for(P1));
    let replacement = project(&s).id.unwrap();
    assert_ne!(replacement, job.base);
    assert_eq!(stock(&s).energy.amount, 0.);
    idle(&mut s, 120);
    assert_eq!(s.world.tank_bodies(job.id), bodies);
    let live = s.tank_snapshot(job.id).unwrap();
    assert_eq!(live.allegiance, roof.allegiance);
    assert!(live.health <= roof.health);
    assert_eq!(status(&s), assigned);
    assert_eq!(s.world.tank_ids().collect::<Vec<_>>(), [job.id]);
    assert!(stock(&s).minerals.amount >= 1.);
    accounted(stock(&s), 0., 0., 0.);
    assert_eq!(s.tank_search(0).unwrap().tick, job.started);
    assert!(s.world.remove_tank(job.id));
    idle(&mut s, 1);
    assert_eq!(
        status(&s),
        TankProduction::Lost {
            job,
            reason: TankLossReason::Retired
        }
    );
    wait_for(&mut s, |s| status(s).occupant().is_some());
    let fresh = status(&s).occupant().unwrap();
    assert_ne!(fresh.id, job.id);
    assert_eq!(fresh.base, replacement);
    assert_eq!(work(&s, fresh.id), Duration::ZERO);
    accounted(stock(&s), 1., 1., 0.);
}

#[test]
fn the_last_few_wreck_slots_are_shared_and_expire_without_leaking_bodies_into_a_rematch() {
    let mut s = ready(recipe(1, 1, 3));
    idle(&mut s, 155);
    let job = status(&s).occupant().unwrap();
    // Leave room for the shot chip, six frame pieces, and two base pieces.
    for i in 0..asteroids::MAX_LIVE - 9 {
        s.world.debris.push(DebrisState::new(
            DebrisKind::Asteroid,
            Vec2::new(380. + i as f32 * 8., 695.),
            Vec2::ZERO,
            1.,
            0.,
            Color::WHITE,
        ));
    }
    damage::shot(&mut s, 300., false);
    idle(&mut s, 3);
    assert_eq!(s.base_losses()[0].pieces, 2);
    assert_eq!(s.tank_losses()[0].id, job.id);
    assert_eq!(s.world.physics.bases.wreck_count(), 8);
    assert_eq!(s.world.debris.len(), asteroids::MAX_LIVE);
    let pieces: Vec<_> = s
        .world
        .debris
        .iter()
        .filter(|d| d.kind == DebrisKind::Fragment && d.physics_id != 0)
        .map(|d| physics::primary_body(PhysicsId::new(d.physics_id)))
        .collect();
    assert_eq!(pieces.len(), 8);
    assert_eq!(physics_counts(&s).2, 0);
    // No other purchases during the expiry check.
    s.enable_tank_production(TankRecipe::default());
    idle(&mut s, 1);
    assert!(
        pieces
            .iter()
            .all(|id| s.world.physics.world.contains_body(*id))
    );
    idle(&mut s, asteroids::MAX_AGE_TICKS as usize + 1);
    assert!(
        pieces
            .iter()
            .all(|id| !s.world.physics.world.contains_body(*id))
    );
    assert_eq!(s.world.physics.bases.wreck_count(), 0);
    assert!(s.world.tank_ids().next().is_none());
    let mut fresh = setup(DT);
    fresh.enable_tank_production(job.recipe);
    assert!(fresh.tank_losses().is_empty() && fresh.base_losses().is_empty());
    assert_eq!(fresh.world.physics.bases.wreck_count(), 0);
    assert!(fresh.world.debris.is_empty());
    assert!(fresh.tank_search(0).is_none());
    assert_eq!(fresh.world.tank_ids().count(), 0);
    assert!(fresh.surface_force_observations().is_empty());
    assert_eq!(
        status(&fresh),
        TankProduction::Waiting {
            recipe: job.recipe,
            reason: TankWait::Base
        }
    );
}

#[test]
fn destroying_a_full_build_waiting_to_arm_also_forfeits_the_job() {
    let (mut s, job, free) = admission::awaiting_activation();
    damage::shot(&mut s, 300., false);
    idle(&mut s, 2);
    assert_eq!(status(&s), TankProduction::Ready { job, owner: P1 });
    s.unregister_ground_surface_force(free);
    idle(&mut s, 1);
    assert_eq!(
        status(&s),
        TankProduction::Lost {
            job,
            reason: TankLossReason::BaseDestroyed
        }
    );
    assert!(s.tank_snapshot(job.id).is_none());
    assert!(s.world.tank_guard(job.id).is_none());
    assert_eq!(s.tank_losses().len(), 1);
    accounted(s.base_losses()[0].lost, 1., 1., 0.);
}

#[test]
fn the_wreck_and_an_occupied_opposite_door_block_repurchase_until_a_site_clears() {
    use crate::tanks::{TANK_HEALTH, TankDamage, TankDamageCause};
    let mut s = ready(recipe(1, 1, 10));
    idle(&mut s, 175);
    let job = status(&s).occupant().unwrap();
    let m = s.base(0).unwrap().motion;
    let axis = Vec2::X.rotate_radians(m.angle);
    let pos = s.tank_snapshot(job.id).unwrap().assembly.chassis.position;
    assert!((pos - m.position).dot(axis) > 0.);
    let blocked = obstruct(&mut s, m.position - axis * 6., 4.);
    s.world.physics.tanks.damage(
        job.id,
        TankDamage {
            amount: TANK_HEALTH,
            tick: s.tick() + 1,
            cause: TankDamageCause::Laser,
            source: None,
        },
    );
    idle(&mut s, 1);
    assert_eq!(s.world.physics.bases.wreck_count(), 6);
    assert_eq!(
        status(&s),
        TankProduction::Lost {
            job,
            reason: TankLossReason::TankDestroyed
        }
    );
    idle(&mut s, 1);
    waiting(&s, TankWait::Occupied);
    let attempt = s.tank_search(0).unwrap();
    assert_eq!(attempt.tick, s.tick());
    assert_eq!(attempt.candidates, TANK_CANDIDATES);
    assert_eq!(s.world.physics.bases.wreck_count(), 6);
    accounted(stock(&s), 1., 1., 0.);
    assert!(s.world.physics.world.remove_entity(blocked));
    idle(&mut s, 29);
    assert_eq!(s.tank_search(0).unwrap().tick, attempt.tick);
    assert_eq!(s.world.tank_ids().count(), 0);
    idle(&mut s, 1);
    let new = status(&s).occupant().unwrap();
    let new_pos = s.tank_snapshot(new.id).unwrap().assembly.chassis.position;
    assert!((new_pos - m.position).dot(axis) < 0.);
    assert_eq!(work(&s, new.id), Duration::ZERO);
    assert!(s.world.physics.bases.wreck_count() > 0);
    accounted(stock(&s), 2., 2., 0.);
}

#[test]
fn a_missing_physics_lookup_cannot_release_a_live_actor_slot() {
    let mut s = ready(recipe(1, 1, 2));
    let job = due_in(&mut s, 1);
    for active in [false, true] {
        if active {
            idle(&mut s, 1);
        }
        let mut unavailable = s.clone();
        let before = status(&s);
        assert!(
            unavailable
                .world
                .physics
                .world
                .remove_entity(PhysicsId::new(job.id.entity()))
        );
        assert!(unavailable.tank_snapshot(job.id).is_none());
        unavailable.update_tank_production();
        assert_eq!(status(&unavailable), before);
        assert_eq!(stock(&unavailable), stock(&s));
        assert_eq!(unavailable.world.tank_ids().collect::<Vec<_>>(), [job.id]);
    }
}

#[test]
fn a_crewed_outpost_tank_releases_the_same_pilot_and_one_set_of_wreckage() {
    let mut s = ready(recipe(1, 1, 2));
    let job = due_in(&mut s, 1);
    idle(&mut s, 1);
    let chassis = s.tank_snapshot(job.id).unwrap().assembly.chassis;
    let base = s.base(0).unwrap().motion;
    let offset = (chassis.position - base.position).rotate_radians(-base.angle);
    service::place(
        &mut s,
        P1,
        offset.x + physics::tank_spec().chassis_half_width + 1.,
        0.,
        0.,
    );
    idle(&mut s, 45);
    let pilot = s.pilots[0].id;
    s.pilots[0].vitals.as_mut().unwrap().health = 83.;
    tick(
        &mut s,
        SurfaceSortieAction {
            interact_held: true,
            ..Default::default()
        },
    );
    assert_eq!(s.location(0), PilotLocation::InTank(job.id));
    assembly::destroy(&mut s, job.id);
    assert_eq!(s.location(0), PilotLocation::OnFoot);
    assert_eq!(s.observation(0).spaceling, pilot);
    let vitals = s.pilots[0].vitals.unwrap();
    assert_eq!(vitals.health, 83.);
    assert_eq!(
        vitals.protected_until_tick,
        s.tick() + match_rules::EJECTION_PROTECTION_TICKS
    );
    assert_eq!(
        status(&s),
        TankProduction::Lost {
            job,
            reason: TankLossReason::TankDestroyed
        }
    );
    assert_eq!(s.world.physics.bases.wreck_count(), 6);
    let counts = physics_counts(&s);
    s.release_lost_tank_crews();
    assert_eq!(physics_counts(&s), counts);
    assert_eq!(s.world.physics.bases.wreck_count(), 6);
    assert_eq!(s.match_outcome(), None);
    accounted(stock(&s), 1., 1., 0.);
}
