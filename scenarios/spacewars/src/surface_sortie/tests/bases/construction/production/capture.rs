use super::*;

pub(super) fn takeover(s: &mut SurfaceSortieState, owner: PlayerId, other: PlayerId) {
    depart(s, owner);
    stand(s, other, 6.3);
    wait_for(s, |s| {
        s.claim_observation(0, other.index()).unwrap().phase == PlanetClaimPhase::Lowering
    });
}

#[test]
fn only_a_committed_claim_gets_the_damaged_build_and_its_paid_progress() {
    for (owner, other) in [(P1, P2), (P2, P1)] {
        let mut s = ready_for(recipe(1, 1, 7), owner);
        idle(&mut s, 150);
        let job = status(&s).occupant().unwrap();
        let id = job.id;
        let bodies = s.world.tank_bodies(id);
        shoot(&mut s, id);
        idle(&mut s, 45);
        let health = s.tank_snapshot(id).unwrap().health;
        assert!(health < crate::tanks::TANK_HEALTH);
        let mut defended = s.clone();
        service::place(&mut defended, owner, 0., 0., 0.);
        stand(&mut defended, other, 6.3);
        idle(&mut defended, 60);
        let blocked = defended.claim_observation(0, other.index()).unwrap();
        assert_eq!(blocked.status, PlanetClaimStatus::OpposingSurfaceForces);
        assert_eq!(blocked.opposition.pilots, 1);
        assert_eq!(blocked.opposition.ground_units, 0);
        assert_eq!(blocked.owner, Some(owner));
        assert_eq!(status(&defended).occupant(), Some(job));
        assert!(work(&defended, id) > work(&s, id));
        takeover(&mut s, owner, other);
        assert_eq!(
            s.tank_snapshot(id).unwrap().allegiance,
            Allegiance::Player(owner)
        );
        assert_eq!(project(&s).owner, Some(owner));
        assert_eq!(s.surface_forces.opposition(0, other).ground_units, 0);
        wait_for(&mut s, |s| project(s).owner.is_none());
        let elapsed = work(&s, id);
        assert!(elapsed > Duration::ZERO && elapsed < job.recipe.duration);
        let neutral = TankProduction::Paused {
            job,
            owner: None,
            elapsed,
            reason: AssemblyStatus::Neutral,
        };
        assert_eq!(status(&s), neutral);
        let frozen = stock(&s);
        let pose = s.tank_snapshot(id).unwrap().assembly;
        shoot(&mut s, id);
        idle(&mut s, 30);
        let damaged = s.tank_snapshot(id).unwrap();
        assert!(damaged.health < health);
        let armor = (100. * damaged.health / crate::tanks::TANK_HEALTH).ceil();
        assert!(armor < 100.);
        assert_eq!(
            s.player_hud(other.index()).production_detail,
            Some(format!("Neutral · armor {armor:.0}%"))
        );
        assert_ne!(damaged.assembly, pose);
        assert_eq!(damaged.allegiance, Allegiance::Player(owner));
        assert_eq!(status(&s), neutral);
        assert!(
            s.player_hud(other.index())
                .production
                .unwrap()
                .contains("neutral")
        );
        assert_eq!(stock(&s), frozen);
        wait_for(&mut s, |s| {
            s.claim_observation(0, other.index()).unwrap().progress > 0.994
        });
        assert_eq!(status(&s), neutral);
        // Withdrawing the claimant one step early is a control for the
        // chassis motion on the capture step. Neither copy may gain work.
        let mut withdrawn = s.clone();
        depart(&mut withdrawn, other);
        claim_step(&mut withdrawn);
        claim_step(&mut s);
        assert_eq!(status(&withdrawn), neutral);
        assert_eq!(project(&s).owner, Some(other));
        let current = s.tank_snapshot(id).unwrap();
        let control = withdrawn.tank_snapshot(id).unwrap();
        assert_eq!(current.allegiance, Allegiance::Player(other));
        assert_eq!(current.assembly, control.assembly);
        assert_eq!(current.last_damage, control.last_damage);
        assert_eq!(current.health, damaged.health);
        assert_eq!(
            s.player_hud(other.index()).production_detail,
            Some(format!("P{} · armor {armor:.0}%", other.index() + 1))
        );
        assert_eq!(s.world.tank_bodies(id), bodies);
        assert_eq!(
            status(&s),
            TankProduction::Paused {
                job,
                owner: Some(other),
                elapsed,
                reason: AssemblyStatus::Settling
            }
        );
        for seat in 0..2 {
            assert_eq!(
                s.claim_observation(0, seat).unwrap().production,
                Some(status(&s))
            );
        }
        assert_eq!(stock(&s).energy.amount, frozen.energy.amount);
        assert_eq!(stock(&s).minerals.amount, frozen.minerals.amount);
        let transfer_tick = s.tick();
        idle(&mut s, 29);
        assert_eq!(work(&s, id), elapsed);
        idle(&mut s, 2);
        assert!(
            matches!(status(&s), TankProduction::Building { owner, elapsed: next, .. }
            if owner == other && next > elapsed && next <= elapsed + DT * 2)
        );
        assert!(
            s.player_hud(other.index())
                .production
                .unwrap()
                .contains(&format!("now P{}", other.index() + 1))
        );
        let _ = due_in(&mut s, 1);
        idle(&mut s, 1);
        assert_eq!(status(&s), TankProduction::Assigned { job, owner: other });
        assert_eq!(s.tank_snapshot(id).unwrap().health, damaged.health);
        assert_eq!(s.world.tank_bodies(id), bodies);
        assert_eq!(s.world.tank_ids().collect::<Vec<_>>(), [id]);
        assert_eq!(s.surface_forces.opposition(0, owner).ground_units, 1);
        assert_eq!(s.surface_forces.opposition(0, other).ground_units, 0);
        accounted(stock(&s), 1., 1., 0.);
        eprintln!(
            "transferred {id:?} on {transfer_tick}, {elapsed:?} paid, {} health, active on {}",
            damaged.health,
            s.tick()
        );
    }
}

#[test]
fn a_finished_defender_must_actually_depart_before_the_outpost_can_change_hands() {
    let mut s = ready(recipe(1, 1, 1));
    let job = due_in(&mut s, 1);
    idle(&mut s, 1);
    let assigned = TankProduction::Assigned { job, owner: P1 };
    assert_eq!(status(&s), assigned);
    let bodies = s.world.tank_bodies(job.id);
    depart(&mut s, P1);
    stand(&mut s, P2, 6.3);
    wait_for(&mut s, |s| {
        s.claim_observation(0, 1).unwrap().status == PlanetClaimStatus::OpposingSurfaceForces
    });
    assert_eq!(s.surface_forces.opposition(0, P2).ground_units, 1);
    assert_eq!(project(&s).owner, Some(P1));
    launch(&mut s, job.id, Vec2::X * 70.);
    idle(&mut s, 1);
    assert_eq!(s.surface_forces.opposition(0, P2).ground_units, 1);
    wait_for(&mut s, |s| project(s).owner.is_none());
    assert_eq!(s.surface_forces.opposition(0, P2).ground_units, 0);
    assert_eq!(status(&s), assigned);
    wait_for(&mut s, |s| project(s).operational_for(P2));
    idle(&mut s, 90);
    assert_eq!(s.world.tank_bodies(job.id), bodies);
    assert_eq!(
        s.tank_snapshot(job.id).unwrap().allegiance,
        Allegiance::Player(P1)
    );
    assert_eq!(status(&s), assigned);
    assert!(stock(&s).minerals.amount >= 1.);
    accounted(stock(&s), 1., 1., 0.);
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
    let next = status(&s).occupant().unwrap();
    assert_eq!(next.payer, P2);
    assert_ne!(next.id, job.id);
    assert_eq!(work(&s, next.id), Duration::ZERO);
    accounted(stock(&s), 2., 2., 0.);
}
