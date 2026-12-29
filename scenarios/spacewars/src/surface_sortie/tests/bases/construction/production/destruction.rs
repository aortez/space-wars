use super::*;
use crate::tanks::{TankDamage, TankDamageCause};

#[test]
fn loss_at_partial_work_retires_a_moving_build_once_and_rebuilds_from_zero() {
    for speed in [24., 70.] {
        let mut s = ready(recipe(2, 1, 3));
        idle(&mut s, 210);
        let job = status(&s).occupant().unwrap();
        let elapsed = work(&s, job.id);
        assert!(elapsed > Duration::ZERO && elapsed < job.recipe.duration);
        let bodies = s.world.tank_bodies(job.id).unwrap();
        launch(&mut s, job.id, Vec2::X * speed);
        idle(&mut s, 20);
        assert!(matches!(
            status(&s),
            TankProduction::Paused {
                reason: AssemblyStatus::OutOfReach,
                ..
            }
        ));
        damage::shot(&mut s, 300., false);
        idle(&mut s, 2);
        let last = stock(&s);
        let motion = s.tank_snapshot(job.id).unwrap().assembly.chassis;
        idle(&mut s, 1);
        let [base] = *s.base_losses() else {
            panic!("missing loss")
        };
        assert_eq!(base.last_hit.id, job.base);
        assert_eq!(base.lost.minerals.amount, last.minerals.amount);
        assert_eq!(base.lost.energy.amount, last.energy.amount);
        accounted(base.lost, 1., 2., 0.);
        assert_eq!(project(&s).phase, BasePhase::Destroyed);
        let [tank] = *s.tank_losses() else {
            panic!("missing tank loss")
        };
        assert_eq!(tank.id, job.id);
        assert_eq!(tank.damage.tick, s.tick());
        assert_eq!(tank.damage.cause, TankDamageCause::BaseDestroyed);
        assert!(matches!(tank.phase, TankPhase::Assembling(b) if b.elapsed == elapsed));
        let end = tank.chassis.unwrap();
        assert!(end.position.x > motion.position.x);
        assert!(end.linear_velocity.x > 10.);
        let pieces: Vec<_> = s
            .world
            .debris
            .iter()
            .filter(|piece| {
                piece.kind == DebrisKind::Fragment && piece.position.distance_to(end.position) < 3.
            })
            .collect();
        assert_eq!(pieces.len(), 6);
        assert!(
            pieces
                .iter()
                .all(|p| p.owner_id.is_none() && p.velocity.x > 10.)
        );
        assert_eq!(s.world.physics.bases.wreck_count(), base.pieces + 6);
        for body in bodies {
            assert!(s.world.physics.world.motion(body).is_none());
        }
        let lost = TankProduction::Lost {
            job,
            reason: TankLossReason::BaseDestroyed,
        };
        assert_eq!(status(&s), lost);
        assert!(
            s.player_hud(0)
                .production
                .unwrap()
                .contains("lost with base")
        );
        assert_eq!(s.world.tank_ids().count(), 0);
        s.update_construction(DT);
        s.update_tank_production();
        SurfaceSortieScenario::step(&mut s, &[], Duration::ZERO);
        assert_eq!(status(&s), lost);
        assert_eq!(s.tank_losses(), [tank]);
        assert_eq!(s.base_losses(), [base]);
        wait_for(&mut s, |s| project(s).operational_for(P1));
        let replacement = project(&s).id.unwrap();
        assert_ne!(replacement, job.base);
        assert_eq!(stock(&s).energy.credited, 0.);
        assert_eq!(stock(&s).minerals.credited, 0.);
        assert!(s.tank_losses().is_empty() && s.base_losses().is_empty());
        assert_eq!(s.world.tank_ids().count(), 0);
        idle(&mut s, 119);
        assert!(status(&s).occupant().is_none());
        accounted(stock(&s), 0., 0., 0.);
        wait_for(&mut s, |s| status(s).occupant().is_some());
        let next = status(&s).occupant().unwrap();
        assert_eq!(next.base, replacement);
        assert_ne!(next.id, job.id);
        assert_eq!(next.recipe, job.recipe);
        assert_eq!(work(&s, next.id), Duration::ZERO);
        accounted(stock(&s), 1., 2., 0.);
        let paid = stock(&s);
        for _ in 0..2 {
            s.world.physics.bases.losses = vec![base];
            s.world.tank_losses = vec![tank];
            s.update_tank_production();
            s.world
                .physics
                .bases
                .charge(job.base, s.tick(), base.last_hit.source, f32::MAX);
            assert!(!s.world.remove_tank(job.id));
            assert_eq!(project(&s).id, Some(replacement));
            assert_eq!(status(&s).occupant(), Some(next));
            assert_eq!(stock(&s), paid);
        }
        if speed == 24. {
            // These pieces fall back onto the replacement. A tilted base
            // cannot finish the second tank or cancel it for a third.
            wait_for(&mut s, |s| project(s).phase == BasePhase::Unsupported);
            let saved = work(&s, next.id);
            idle(&mut s, 30);
            assert_eq!(work(&s, next.id), saved);
            assert_eq!(status(&s).occupant(), Some(next));
            accounted(stock(&s), 1., 2., 0.);
            continue;
        }
        idle(&mut s, 179);
        assert!(matches!(
            s.tank_snapshot(next.id).unwrap().phase,
            TankPhase::Assembling(_)
        ));
        wait_for(&mut s, |s| {
            matches!(status(s), TankProduction::Assigned { .. })
        });
        assert_eq!(
            status(&s),
            TankProduction::Assigned {
                job: next,
                owner: P1
            }
        );
        accounted(stock(&s), 1., 2., 0.);
        eprintln!(
            "lost on {}, replacement paid on {}, completed on {}",
            tank.damage.tick,
            next.started,
            s.tick()
        );
    }
}

#[test]
fn simultaneous_lethal_hits_win_over_the_last_work_step_and_break_up_only_once() {
    for owner in [P1, P2] {
        let mut s = ready_for(recipe(1, 1, 2), owner);
        let job = due_in(&mut s, 3);
        let mut survives = s.clone();
        damage::shot(&mut s, 300., false);
        idle(&mut s, 2);
        idle(&mut survives, 2);
        assert_eq!(status(&s), status(&survives));
        let mut both = s.clone();
        let mut direct = survives.clone();
        for state in [&mut both, &mut direct] {
            state.world.physics.tanks.damage(
                job.id,
                TankDamage {
                    amount: crate::tanks::TANK_HEALTH,
                    tick: state.tick() + 1,
                    cause: TankDamageCause::Laser,
                    source: None,
                },
            );
        }
        idle(&mut survives, 1);
        assert_eq!(status(&survives), TankProduction::Assigned { job, owner });
        for (state, factory, cause) in [
            (&mut s, true, TankDamageCause::BaseDestroyed),
            (&mut both, true, TankDamageCause::Laser),
            (&mut direct, false, TankDamageCause::Laser),
        ] {
            idle(state, 1);
            assert_eq!(state.base_losses().len(), usize::from(factory));
            let [loss] = state.tank_losses() else {
                panic!("wrong loss count")
            };
            assert_eq!(loss.id, job.id);
            assert_eq!(loss.damage.cause, cause);
            assert!(
                matches!(loss.phase, TankPhase::Assembling(b) if b.elapsed < b.required && b.elapsed + DT >= b.required)
            );
            assert_eq!(
                state.world.physics.bases.wreck_count(),
                6 + state.base_losses().first().map_or(0, |b| b.pieces)
            );
            assert!(status(state).occupant().is_none());
            assert!(state.world.tank_guard(job.id).is_none());
            assert_eq!(state.world.tank_ids().count(), 0);
            idle(state, 1);
            assert!(state.base_losses().is_empty() && state.tank_losses().is_empty());
        }
    }
}

#[test]
fn a_lost_factory_drops_only_its_own_build_on_both_material_shapes() {
    use engine_common::DirtMode;
    for mode in [DirtMode::Round, DirtMode::Angular] {
        let mut s = SurfaceSortieScenario::init_material_match(17);
        s.enable_dirt_mode(mode);
        // Let each base buy soon enough for the local impact to interrupt
        // assembly. Otherwise use the ordinary work duration and match.
        s.enable_tank_production(recipe(1, 1, 20));
        let mut exited = false;
        let mut lost = None;
        for _ in 0..5400 {
            let exit = !exited && (0..2).all(|seat| s.vehicle_settled(seat));
            exited |= exit;
            let actions = [P1, P2].map(|p| {
                let seat = p.index();
                let home = [0, 2][seat];
                SurfaceSortieAction {
                    interact_held: exit,
                    claim_held: !exit
                        && s.location(seat) == PilotLocation::OnFoot
                        && s.pilots[seat].controls_armed
                        && s.world.planets[home].owner_id != Some(seat),
                    ..Default::default()
                }
                .encode(p)
            });
            SurfaceSortieScenario::step(&mut s, &actions, DT);
            if let Some(TankProduction::Lost { job, reason }) = s.tank_production(2) {
                assert_eq!(reason, TankLossReason::BaseDestroyed);
                assert!(lost.replace(job).is_none());
                let loss = s.base_losses().iter().find(|l| l.home == 2).unwrap();
                assert_eq!(loss.last_hit.id, job.base);
                assert!(s.tank_snapshot(job.id).is_none());
                assert_eq!(loss.lost.expenses.tank_energy, 1.);
                assert_eq!(loss.lost.expenses.tank_minerals, 1.);
                eprintln!("{mode:?} site 2 lost {job:?} at {}", s.tick());
            }
        }
        let old = lost.unwrap();
        let rebuilt = s.base_project(2).unwrap();
        assert_ne!(rebuilt.id.unwrap(), old.base);
        assert_eq!(rebuilt.phase, BasePhase::Building);
        let empty = rebuilt.stores.unwrap();
        assert_eq!(empty.minerals.credited, 0.);
        assert_eq!(empty.energy.credited, 0.);
        assert!(matches!(
            s.tank_production(2),
            Some(TankProduction::Waiting {
                reason: TankWait::Base,
                ..
            })
        ));
        assert!(matches!(
            status(&s),
            TankProduction::Assigned { owner: P1, .. }
        ));
        assert_eq!(stock(&s).expenses.tank_minerals, 1.);
    }
}
