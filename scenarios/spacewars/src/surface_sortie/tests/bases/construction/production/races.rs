//! Run each boundary with the players swapped and the presence samples reversed.
use super::*;

fn last_lowering_step(recipe: TankRecipe, owner: PlayerId, other: PlayerId) -> SurfaceSortieState {
    let mut s = ready_for(recipe, owner);
    idle(&mut s, 150);
    capture::takeover(&mut s, owner, other);
    wait_for(&mut s, |s| {
        s.claim_observation(0, other.index()).unwrap().progress > 0.994
    });
    assert_eq!(project(&s).owner, Some(owner));
    s
}

#[test]
fn a_tank_finishing_on_the_last_lowering_step_blocks_the_takeover() {
    for (owner, other) in [(P1, P2), (P2, P1)] {
        // Measure the eligible time before the last lowering step. Repeat
        // with a recipe that finishes precisely on that step.
        let mut control = last_lowering_step(recipe(1, 1, 8), owner, other);
        let original = status(&control).occupant().unwrap();
        let duration = work(&control, original.id) + DT;
        let mut s = last_lowering_step(
            TankRecipe {
                duration,
                ..original.recipe
            },
            owner,
            other,
        );
        let job = status(&s).occupant().unwrap();
        assert_eq!(s.tick(), control.tick());
        let lowering = s.claim_observation(0, other.index()).unwrap();
        assert_eq!(lowering.phase, PlanetClaimPhase::Lowering);
        assert!(lowering.opposition.is_empty());
        assert_eq!(
            s.tank_snapshot(job.id).unwrap().assembly,
            control.tank_snapshot(original.id).unwrap().assembly
        );
        claim_step(&mut control);
        claim_step(&mut s);
        assert_eq!(project(&control).owner, None);
        assert_eq!(
            status(&control),
            TankProduction::Paused {
                job: original,
                owner: None,
                elapsed: duration,
                reason: AssemblyStatus::Neutral
            }
        );
        assert_eq!(status(&s), TankProduction::Assigned { job, owner });
        let blocked = s.claim_observation(0, other.index()).unwrap();
        assert_eq!(blocked.status, PlanetClaimStatus::OpposingSurfaceForces);
        assert_eq!(blocked.opposition.ground_units, 1);
        assert_eq!(blocked.progress, lowering.progress);
        assert_eq!(blocked.owner, Some(owner));
        assert_eq!(blocked.neutralizations, 0);
        assert!(s.world.tank_guard(job.id).is_some());
        accounted(stock(&s), 1., 1., 0.);
        eprintln!(
            "tank at {duration:?} completed on {} with {:.4} lowering held",
            s.tick(),
            blocked.progress
        );
    }
}

#[test]
fn flag_footing_base_support_and_wheel_contact_each_gate_the_last_step() {
    for (owner, other) in [(P1, P2), (P2, P1)] {
        let mut s = ready_for(recipe(1, 1, 2), owner);
        let job = due_in(&mut s, 1);
        let saved = work(&s, job.id);
        let mut flag = s.clone();
        let mut pads = s.clone();
        let mut wheels = s.clone();
        remove_strip(&mut flag, 6., 7.);
        remove_strip(&mut pads, 8., 16.);
        assembly::trench(&mut wheels, 3., 10.);
        idle(&mut s, 1);
        assert_eq!(status(&s), TankProduction::Assigned { job, owner });
        for (state, reason) in [
            (&mut flag, AssemblyStatus::Neutral),
            (&mut pads, AssemblyStatus::BaseUnavailable),
            (&mut wheels, AssemblyStatus::Unsupported),
        ] {
            idle(state, 1);
            assert_eq!(
                status(state),
                TankProduction::Paused {
                    job,
                    owner: (reason != AssemblyStatus::Neutral).then_some(owner),
                    elapsed: saved,
                    reason
                }
            );
            assert!(state.world.tank_guard(job.id).is_none());
            assert_eq!(state.surface_forces.opposition(0, other).ground_units, 0);
            accounted(stock(state), 1., 1., 0.);
        }
        assert!(project(&flag).owner.is_none());
        assert_eq!(project(&pads).phase, BasePhase::Unsupported);
        assert!(project(&wheels).operational_for(owner));
        wait_for(&mut pads, |s| {
            matches!(status(s), TankProduction::Assigned { .. })
        });
        assert_eq!(status(&pads), TankProduction::Assigned { job, owner });
        assert!(pads.tick() >= s.tick() + 30);
    }
}

#[test]
fn healing_on_the_activation_step_spends_only_the_heal() {
    for owner in [P1, P2] {
        let mut s = ready_for(recipe(1, 1, 2), owner);
        idle(&mut s, 130);
        service::place(&mut s, owner, 0., 0., 0.);
        let job = due_in(&mut s, 1);
        s.pilots[owner.index()].vitals.as_mut().unwrap().health = 99.9375;
        idle(&mut s, 1);
        assert_eq!(service::care(&s, owner).status, CareStatus::FullHealth);
        assert_eq!(status(&s), TankProduction::Assigned { job, owner });
        assert_eq!(s.pilots[owner.index()].vitals.unwrap().health, 100.);
        accounted(stock(&s), 1., 1., 0.0625);
    }
}

#[test]
fn a_full_job_waiting_for_a_guard_slot_must_survive_neutrality_and_resettle() {
    let (mut s, job, free) = admission::awaiting_activation();
    capture::takeover(&mut s, P1, P2);
    wait_for(&mut s, |s| project(s).owner.is_none());
    s.unregister_ground_surface_force(free);
    for _ in 0..179 {
        claim_step(&mut s);
    }
    assert_eq!(
        status(&s),
        TankProduction::Paused {
            job,
            owner: None,
            elapsed: job.recipe.duration,
            reason: AssemblyStatus::Neutral
        }
    );
    claim_step(&mut s);
    assert_eq!(project(&s).owner, Some(P2));
    assert_eq!(
        status(&s),
        TankProduction::Paused {
            job,
            owner: Some(P2),
            elapsed: job.recipe.duration,
            reason: AssemblyStatus::Settling
        }
    );
    idle(&mut s, 29);
    assert!(s.world.tank_guard(job.id).is_none());
    idle(&mut s, 1);
    assert_eq!(status(&s), TankProduction::Assigned { job, owner: P2 });
    assert!(s.world.tank_guard(job.id).is_some());
    accounted(stock(&s), 1., 1., 0.);
}

#[test]
fn a_lethal_pilot_impact_still_ends_play_before_activation_or_income() {
    let mut s = ready(recipe(1, 1, 2));
    let job = due_in(&mut s, 1);
    let before = status(&s);
    let paid = stock(&s);
    let mut alive = s.clone();
    service::land_inside(&mut s, 1.);
    assert_eq!(
        s.match_outcome(),
        Some(match_rules::MatchOutcome::Winner(P2))
    );
    assert_eq!(status(&s), before);
    assert_eq!(stock(&s).minerals.credited, paid.minerals.credited);
    assert_eq!(stock(&s).energy.amount, paid.energy.amount);
    assert!(s.world.tank_guard(job.id).is_none());
    let ended = s.tick();
    idle(&mut s, 2);
    assert_eq!(s.tick(), ended);
    assert_eq!(status(&s), before);
    service::land_inside(&mut alive, 80.);
    assert_eq!(alive.match_outcome(), None);
    assert_eq!(status(&alive), TankProduction::Assigned { job, owner: P1 });
}

#[test]
fn a_registered_tank_frees_capacity_on_the_step_it_dies() {
    use crate::tanks::{TANK_HEALTH, TankDamage, TankDamageCause};
    for reverse in [false, true] {
        let (mut s, job, _) = admission::awaiting_activation();
        s.surface_forces.reverse_samples = reverse;
        capture::takeover(&mut s, P1, P2);
        wait_for(&mut s, |s| {
            s.claim_observation(0, 1).unwrap().progress > 0.994
        });
        assert_eq!(status(&s), TankProduction::Ready { job, owner: P1 });
        // The host actor that filled the registry dies on the very step
        // that would otherwise lower the flag. Its slot is available now.
        let other = s.world.tank_ids().find(|&id| id != job.id).unwrap();
        s.world.physics.tanks.damage(
            other,
            TankDamage {
                amount: TANK_HEALTH,
                tick: s.tick() + 1,
                cause: TankDamageCause::Laser,
                source: None,
            },
        );
        claim_step(&mut s);
        assert_eq!(s.tank_losses()[0].id, other);
        assert_eq!(status(&s), TankProduction::Assigned { job, owner: P1 });
        let claim = s.claim_observation(0, 1).unwrap();
        assert_eq!(claim.owner, Some(P1));
        assert_eq!(claim.opposition.ground_units, 1);
        assert_eq!(claim.status, PlanetClaimStatus::OpposingSurfaceForces);
    }
}
