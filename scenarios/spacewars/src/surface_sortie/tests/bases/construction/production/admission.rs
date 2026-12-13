use super::*;

#[test]
fn one_missing_ledger_increment_blocks_the_whole_purchase() {
    let mut saved = ready(recipe(1, 1, 1));
    idle(&mut saved, 59);
    for (resource, shortage) in [
        (Resource::Energy, Shortage::Energy),
        (Resource::Minerals, Shortage::Minerals),
    ] {
        let mut s = saved.clone();
        // Sixty steps credit exactly 1,000,000,020 increments at 1 unit/s.
        let id = project(&s).id.unwrap();
        assert_eq!(s.spend_base_resource(id, P1, resource, 21e-9), Some(21e-9));
        idle(&mut s, 1);
        waiting(&s, TankWait::Resources(shortage));
        assert_eq!(stock(&s).expenses, Default::default());
        assert_eq!(stock(&s).energy.spent + stock(&s).minerals.spent, 21e-9);
        assert_eq!(s.world.tank_ids().count(), 0);
        assert!(s.tank_search(0).is_none());
        idle(&mut s, 1);
        assert_eq!(status(&s).occupant().unwrap().started, s.tick());
        assert_eq!(stock(&s).expenses.tank_energy, 1.);
        assert_eq!(stock(&s).expenses.tank_minerals, 1.);
    }
}

#[test]
fn an_occupied_site_retries_on_eligible_time_without_prebooking_a_slot() {
    let mut s = ready(recipe(1, 1, 3));
    idle(&mut s, 59);
    let center = s.base(0).unwrap().motion.position;
    let block = obstruct(&mut s, center, 12.);
    let count = physics_counts(&s);
    idle(&mut s, 1);
    waiting(&s, TankWait::Occupied);
    let pass = s.tank_search(0).unwrap();
    assert_eq!(pass.failure, Some(TankAdmissionError::Occupied));
    let blocked = s.player_hud(0);
    assert_eq!(blocked.production.as_deref(), Some("Tank · site blocked"));
    assert_eq!(
        blocked.production_detail.as_deref(),
        Some("Cost 1M 1E · 3s")
    );
    assert_eq!(pass.candidates, TANK_CANDIDATES);
    assert_eq!(pass.tick, s.tick());
    assert_eq!(physics_counts(&s), count);
    assert!(s.world.physics.world.remove_entity(block));
    idle(&mut s, 29);
    assert_eq!(s.tank_search(0).unwrap().tick, pass.tick);
    waiting(&s, TankWait::Occupied);
    assert_eq!(s.player_hud(0).production, blocked.production);
    accounted(stock(&s), 0., 0., 0.);
    assert_eq!(s.world.tank_ids().count(), 0);
    idle(&mut s, 1);
    let job = status(&s).occupant().unwrap();
    assert_eq!(job.started, pass.tick + 30);
    assert_eq!(s.tank_search(0).unwrap().failure, None);
    assert_eq!(work(&s, job.id), Duration::ZERO);
    accounted(stock(&s), 1., 1., 0.);
}

#[test]
fn missing_ground_leaves_the_price_in_the_stores_and_explains_the_wait() {
    let mut s = ready(recipe(1, 1, 3));
    idle(&mut s, 50);
    assembly::trench(&mut s, 3., 11.);
    assembly::trench(&mut s, -11., -3.);
    idle(&mut s, 20);
    waiting(&s, TankWait::Unsupported);
    assert_eq!(
        s.player_hud(0).production.as_deref(),
        Some("Tank · no footing")
    );
    assert!(s.world.tank_ids().next().is_none());
    accounted(stock(&s), 0., 0., 0.);
}

pub(super) fn awaiting_activation() -> (SurfaceSortieState, TankJob, PhysicsId) {
    use engine_rapier::rover::RoverSpawnPose;
    let mut s = ready(recipe(1, 1, 1));
    let mut forces = assembly::fill_ground_registry(&mut s);
    let before = physics_counts(&s);
    idle(&mut s, 60);
    waiting(&s, TankWait::Capacity);
    assert_eq!(
        s.player_hud(0).production.as_deref(),
        Some("Tank · world full")
    );
    assert_eq!(s.world.tank_ids().count(), 0);
    assert_eq!(physics_counts(&s), before);
    assert!(s.tank_search(0).is_none());
    accounted(stock(&s), 0., 0., 0.);
    s.unregister_ground_surface_force(forces.pop().unwrap().body.entity);
    idle(&mut s, 1);
    let job = status(&s).occupant().unwrap();
    // A host fixture bypasses the normal reservation by inserting an unrelated
    // live actor directly. The production path must fail closed at activation.
    let p = &mut s.world.physics;
    p.tanks
        .insert(
            &mut p.world,
            RoverSpawnPose {
                wheel_center: Vec2::new(170., 350.),
                up_angle: 0.,
            },
            physics::tank_spec(),
            Allegiance::Player(P1),
        )
        .unwrap();
    let count = physics_counts(&s);
    idle(&mut s, 130);
    assert_eq!(status(&s), TankProduction::Ready { job, owner: P1 });
    assert_eq!(work(&s, job.id), job.recipe.duration);
    assert!(s.world.tank_guard(job.id).is_none());
    assert_eq!(physics_counts(&s), count);
    accounted(stock(&s), 1., 1., 0.);
    (s, job, forces.pop().unwrap().body.entity)
}

#[test]
fn full_capacity_defers_payment_and_a_blocked_activation_keeps_its_receipt() {
    let (mut s, job, free) = awaiting_activation();
    let count = physics_counts(&s);
    s.unregister_ground_surface_force(free);
    let mut bumped = s.clone();
    launch(&mut bumped, job.id, Vec2::X * 24.);
    idle(&mut bumped, 20);
    assert_eq!(
        status(&bumped),
        TankProduction::Paused {
            job,
            owner: Some(P1),
            elapsed: job.recipe.duration,
            reason: AssemblyStatus::OutOfReach
        }
    );
    assert!(bumped.world.tank_guard(job.id).is_none());
    launch(&mut bumped, job.id, -Vec2::X * 24.);
    wait_for(&mut bumped, |s| {
        matches!(status(s), TankProduction::Assigned { .. })
    });
    assert_eq!(status(&bumped).occupant(), Some(job));
    accounted(stock(&bumped), 1., 1., 0.);
    idle(&mut s, 1);
    assert_eq!(
        status(&s),
        TankProduction::Assigned {
            job,
            owner: job.payer
        }
    );
    assert!(s.world.tank_guard(job.id).is_some());
    assert_eq!(physics_counts(&s), count);
    accounted(stock(&s), 1., 1., 0.);
}

#[test]
fn damage_displacement_and_retuning_preserve_the_original_paid_work() {
    use crate::surface_sortie::tests::tank_access_tests::roll_over;
    let mut s = ready(recipe(1, 1, 6));
    idle(&mut s, 130);
    let job = status(&s).occupant().unwrap();
    let id = job.id;
    let bodies = s.world.tank_bodies(id);
    shoot(&mut s, id);
    idle(&mut s, 64);
    let hit = s.tank_snapshot(id).unwrap().health;
    assert!(hit < crate::tanks::TANK_HEALTH);
    let elapsed = work(&s, id);
    launch(&mut s, id, Vec2::X * 24.);
    idle(&mut s, 20);
    assert_eq!(
        status(&s),
        TankProduction::Paused {
            job,
            owner: Some(P1),
            elapsed,
            reason: AssemblyStatus::OutOfReach,
        }
    );
    assert!(s.player_hud(0).production.unwrap().contains("too far"));
    s.enable_tank_production(recipe(3, 2, 1));
    assert_eq!(status(&s).occupant(), Some(job));
    launch(&mut s, id, -Vec2::X * 24.);
    wait_for(&mut s, |s| {
        matches!(status(s), TankProduction::Building { .. })
    });
    let resumed = work(&s, id);
    assert!(resumed >= elapsed && resumed <= elapsed + DT);
    let health = s.tank_snapshot(id).unwrap().health;
    assert!(health < hit);
    let remaining = job.recipe.duration - resumed;
    idle(
        &mut s,
        ((remaining.as_nanos() - 1) / DT.as_nanos()) as usize,
    );
    assert_eq!(status(&s).occupant(), Some(job));
    assert!(work(&s, id) < job.recipe.duration);
    idle(&mut s, 1);
    assert_eq!(
        status(&s),
        TankProduction::Assigned {
            job,
            owner: job.payer
        }
    );
    assert_eq!(s.tank_snapshot(id).unwrap().health, health);
    assert_eq!(s.world.tank_bodies(id), bodies);
    roll_over(&mut s, id);
    idle(&mut s, 60);
    assert_eq!(
        status(&s),
        TankProduction::Assigned {
            job,
            owner: job.payer
        }
    );
    assert_eq!(s.world.tank_ids().collect::<Vec<_>>(), [id]);
    accounted(stock(&s), 1., 1., 0.);
}
