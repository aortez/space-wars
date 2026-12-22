use super::*;

#[test]
fn direct_loss_of_a_finished_tank_requires_a_second_full_purchase_and_build() {
    let mut s = ready(TankRecipe::default());
    idle(&mut s, 6000);
    let old = status(&s).occupant().unwrap();
    assert_eq!(
        status(&s),
        TankProduction::Assigned {
            job: old,
            owner: P1
        }
    );
    assert!(stock(&s).minerals.amount >= 50.);
    assembly::destroy(&mut s, old.id);
    let loss = s.tank_losses()[0];
    assert_eq!(loss.id, old.id);
    assert!(loss.phase.operational());
    assert_eq!(
        status(&s),
        TankProduction::Lost {
            job: old,
            reason: TankLossReason::TankDestroyed
        }
    );
    assert!(status(&s).occupant().is_none());
    let lost_tick = s.tick();
    let before = stock(&s);
    accounted(before, 25., 50., 0.);
    s.update_tank_production();
    s.update_construction(DT);
    assert_eq!(stock(&s), before);
    assert_eq!(s.world.tank_ids().count(), 0);
    assert_eq!(s.tank_search(0).unwrap().tick, old.started);
    wait_for(&mut s, |s| status(s).occupant().is_some());
    let new = status(&s).occupant().unwrap();
    assert_ne!(old.id, new.id);
    assert!(new.started > lost_tick);
    assert_eq!(new.base, old.base);
    assert_eq!(new.recipe, old.recipe);
    assert_eq!(work(&s, new.id), Duration::ZERO);
    accounted(stock(&s), 50., 100., 0.);

    // Redeliver the old terminal report and both an old work and activation
    // notification after the replacement already owns the slot.
    let paid = stock(&s);
    s.world.tank_losses = vec![loss];
    s.update_tank_production();
    s.world
        .advance_tank_assembly(old.id, s.base(0), Some(P1), DT);
    assert!(!s.world.activate_tank_assembly(old.id));
    assert!(!s.world.remove_tank(old.id));
    assert_eq!(status(&s).occupant(), Some(new));
    assert_eq!(stock(&s), paid);
    assert_eq!(work(&s, new.id), Duration::ZERO);
    let bodies = s.world.tank_bodies(new.id);
    // Wreckage can interrupt the replacement. Account for each eligible
    // interval and require the full recipe before the guard may start.
    let mut elapsed = Duration::ZERO;
    let mut prior = None;
    for _ in 0..2400 {
        idle(&mut s, 1);
        assert_eq!(status(&s).occupant(), Some(new));
        match status(&s) {
            TankProduction::Paused {
                elapsed: next,
                reason,
                ..
            } => {
                if prior != Some(reason) {
                    eprintln!(
                        "replacement step {} {next:?} {reason:?} base {:?} support {:?}",
                        s.tick() - new.started,
                        project(&s).phase,
                        project(&s).support
                    );
                }
                prior = Some(reason);
                assert_eq!(next, elapsed);
            }
            TankProduction::Building { elapsed: next, .. } => {
                assert!(next >= elapsed && next <= elapsed + DT);
                elapsed = next;
                prior = None;
            }
            TankProduction::Assigned { .. } => {
                assert!(elapsed < new.recipe.duration && elapsed + DT >= new.recipe.duration);
                eprintln!(
                    "replacement active at step {} after {elapsed:?} work",
                    s.tick() - new.started
                );
                break;
            }
            other => panic!("unexpected replacement: {other:?}"),
        }
        assert!(s.world.tank_guard(new.id).is_none());
    }
    assert_eq!(
        status(&s),
        TankProduction::Assigned {
            job: new,
            owner: P1
        }
    );
    assert_eq!(s.world.tank_ids().collect::<Vec<_>>(), [new.id]);
    assert_eq!(s.world.tank_bodies(new.id), bodies);
    assert!(s.world.tank_guard(new.id).is_some());
    accounted(stock(&s), 50., 100., 0.);
}

#[test]
fn destroyed_work_is_spent_and_only_new_starts_use_new_tuning() {
    let mut s = ready(recipe(1, 1, 10));
    idle(&mut s, 135);
    let old = status(&s).occupant().unwrap();
    let next = recipe(3, 2, 2);
    s.enable_tank_production(next);
    assembly::destroy(&mut s, old.id);
    let lost_at = s.tick();
    let lost = format!("T{} destroyed", old.id.number());
    assert_eq!(s.player_hud(0).production.as_ref(), Some(&lost));
    assert!(!s.tank_losses()[0].phase.operational());
    assert_eq!(
        status(&s),
        TankProduction::Lost {
            job: old,
            reason: TankLossReason::TankDestroyed
        }
    );
    accounted(stock(&s), 1., 1., 0.);
    idle(&mut s, 1);
    waiting(&s, TankWait::Resources(Shortage::Minerals));
    assert_eq!(s.player_hud(0).production_detail.as_ref(), Some(&lost));
    wait_for(&mut s, |s| status(s).occupant().is_some());
    let job = status(&s).occupant().unwrap();
    assert_ne!(job.id, old.id);
    assert_eq!(job.recipe, next);
    // A loss remains visible beside the new purchase for two seconds,
    // without retaining the old actor or replaying its loss event.
    assert_eq!(s.player_hud(0).production_detail.as_ref(), Some(&lost));
    let mut continued = s.clone();
    wait_for(&mut continued, |s| s.tick() == lost_at + 119);
    assert_eq!(
        continued.player_hud(0).production_detail.as_ref(),
        Some(&lost)
    );
    SurfaceSortieScenario::step(&mut continued, &[], Duration::ZERO);
    idle(&mut continued, 1);
    assert_eq!(
        continued.player_hud(0).production_detail.as_deref(),
        Some("P1 · armor 100%")
    );
    assert_eq!(status(&continued).occupant(), Some(job));
    assert!(continued.tank_losses().is_empty());
    accounted(stock(&s), 3., 4., 0.);
    assert_eq!(work(&s, job.id), Duration::ZERO);
    // Host retirement has no damage event. Removing the canonical actor
    // still ends the assignment once and never credits the price.
    assert!(s.world.remove_tank(job.id));
    idle(&mut s, 1);
    assert!(s.tank_losses().is_empty());
    assert_eq!(
        status(&s),
        TankProduction::Lost {
            job,
            reason: TankLossReason::Retired
        }
    );
    idle(&mut s, 1);
    assert!(status(&s).occupant().is_none());
    accounted(stock(&s), 3., 4., 0.);
}

#[test]
fn a_base_loss_reports_only_the_stock_left_after_payment_and_care() {
    let mut s = ready(recipe(2, 1, 20));
    idle(&mut s, 180);
    service::place(&mut s, P1, 0., 0., 0.);
    s.pilots[0].vitals.as_mut().unwrap().health = 99.;
    idle(&mut s, 30);
    accounted(stock(&s), 1., 2., 1.);
    damage::shot(&mut s, 300., false);
    idle(&mut s, 2);
    let before = stock(&s);
    idle(&mut s, 1);
    let loss = s.base_losses()[0];
    assert_eq!(loss.lost.energy.amount, before.energy.amount);
    assert_eq!(loss.lost.minerals.amount, before.minerals.amount);
    accounted(loss.lost, 1., 2., 1.);
    assert_eq!(project(&s).stores, None);
}
