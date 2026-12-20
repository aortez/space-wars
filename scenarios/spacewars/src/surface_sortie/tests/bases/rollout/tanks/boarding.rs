//! Pilots and guards in the ordinary match. Run both outposts from the
//! opening landings, with the normal price, build clock and guard policy.
use super::*;
use crate::tanks::{TANK_HEALTH, TankDamage, TankDamageCause};

fn at_hatches() -> (SurfaceSortieState, [TankJob; 2]) {
    let mut s = SurfaceSortieScenario::init_material_match(7);
    s.enable_dirt_mode(DirtMode::Round);
    let mut exited = false;
    for _ in 0..7200 {
        let input = controls(&s, &mut exited);
        SurfaceSortieScenario::step(&mut s, &input, DT);
        if HOMES
            .iter()
            .all(|&h| matches!(s.tank_production(h), Some(TankProduction::Assigned { .. })))
        {
            break;
        }
    }
    let jobs = HOMES.map(|home| s.tank_production(home).unwrap().occupant().unwrap());
    for _ in 0..8 {
        let actions = PLAYERS.map(|p| {
            let seat = p.index();
            let walk = if s.transfer_target(seat) == (Some(jobs[seat].id), TransferResult::Ready) {
                SurfaceSortieAction::default()
            } else {
                SurfaceSortieAction {
                    horizontal: 1.,
                    ..Default::default()
                }
            };
            walk.encode(p)
        });
        SurfaceSortieScenario::step(&mut s, &actions, DT);
    }
    let wait = PLAYERS.map(|p| SurfaceSortieAction::default().encode(p));
    for _ in 0..40 {
        SurfaceSortieScenario::step(&mut s, &wait, DT);
    }
    for (seat, job) in jobs.iter().enumerate() {
        assert_eq!(
            s.transfer_target(seat),
            (Some(job.id), TransferResult::Ready)
        );
    }
    (s, jobs)
}

fn driving(control: SurfaceTankAction) -> [Action; 4] {
    let pilot = SurfaceSortieAction {
        horizontal: control.drive,
        brake_held: control.brake,
        ..Default::default()
    };
    let [first, second] = PLAYERS;
    [
        pilot.encode(first),
        pilot.encode(second),
        control.encode(first),
        control.encode(second),
    ]
}

fn board(s: &mut SurfaceSortieState, jobs: [TankJob; 2]) {
    let press = SurfaceSortieAction {
        interact_held: true,
        ..Default::default()
    };
    SurfaceSortieScenario::step(s, &PLAYERS.map(|p| press.encode(p)), DT);
    SurfaceSortieScenario::step(s, &driving(SurfaceTankAction::default()), DT);
    assert!(s.pilots.iter().all(|p| p.controls_armed));
    for (seat, job) in jobs.iter().enumerate() {
        assert_eq!(s.location(seat), PilotLocation::InTank(job.id));
        let opposition = s.claim_observation(job.home, 1 - seat).unwrap().opposition;
        assert_eq!(
            (opposition.pilots, opposition.ships, opposition.ground_units),
            (0, 1, 1)
        );
        let view = s.mission_observation(seat, None);
        assert_eq!(view.tanks.len(), 3);
        for actor in view.tanks {
            if actor.id == job.id {
                assert_eq!(actor.lease, TankLease::Crewed(s.pilots[seat].id));
                assert!(actor.station.is_some());
            } else {
                assert!(actor.hostile && actor.station.is_none());
            }
        }
    }
}

#[test]
fn losing_the_occupied_tank_and_the_other_parked_ship_in_one_step() {
    let (mut s, jobs) = at_hatches();
    let [lost, kept] = jobs;
    let pilots = [0, 1].map(|i| s.pilots[i].id);
    let bodies = |s: &SurfaceSortieState, seat| {
        s.world
            .physics
            .world
            .entity_bodies(pilot_physics_id(PLAYERS[seat]))
            .len()
    };
    for (i, job) in jobs.iter().enumerate() {
        let opposition = s.claim_observation(job.home, 1 - i).unwrap().opposition;
        assert_eq!(
            (opposition.pilots, opposition.ships, opposition.ground_units),
            (1, 1, 1)
        );
        assert_eq!(bodies(&s, i), 1);
    }
    board(&mut s, jobs);
    let plans = s.world.tank_guard(kept.id).unwrap().plans;
    let stopped = driving(SurfaceTankAction {
        brake: true,
        ..Default::default()
    });
    for _ in 0..15 {
        SurfaceSortieScenario::step(&mut s, &stopped, DT);
    }
    // Inject only the two losses and distinct health values. Resolve them
    // together through the same damage, claim and recovery step as play.
    s.pilots[0].vitals.as_mut().unwrap().health = 73.;
    s.pilots[1].vitals.as_mut().unwrap().health = 64.;
    s.world.physics.tanks.damage(
        lost.id,
        TankDamage {
            tick: s.tick() + 1,
            cause: TankDamageCause::Round,
            amount: TANK_HEALTH,
            source: None,
        },
    );
    let ship = &mut s.world.ships[1];
    ship.translate_life_with_impulse(-ship.life_max, Vec2::ZERO);
    SurfaceSortieScenario::step(&mut s, &stopped, DT);
    assert_eq!(s.match_outcome(), None);
    let ejected = s.observation(0);
    assert_eq!(ejected.spaceling, pilots[0]);
    assert_eq!(ejected.location, PilotLocation::OnFoot);
    assert_eq!(bodies(&s, 0), 1);
    assert!(ejected.ship_available);
    let vitals = ejected.pilot_vitals.unwrap();
    assert_eq!(vitals.health, 73.);
    assert_eq!(
        vitals.protected_until_tick,
        s.tick() + match_rules::EJECTION_PROTECTION_TICKS
    );
    assert_eq!(
        s.tank_production(lost.home),
        Some(TankProduction::Lost {
            job: lost,
            reason: TankLossReason::TankDestroyed
        })
    );
    assert_eq!(s.tank_losses().len(), 1);
    let remaining = s.observation(1);
    assert!(remaining.controls_armed);
    assert!(!remaining.ship_available);
    assert_eq!(remaining.recovery.unwrap().pod_ejections, 0);
    assert_eq!(remaining.spaceling, pilots[1]);
    assert_eq!(remaining.location, PilotLocation::InTank(kept.id));
    assert_eq!(bodies(&s, 1), 0);
    assert_eq!(remaining.pilot_vitals.unwrap().health, 64.);
    assert_eq!(remaining.pilot_vitals.unwrap().protected_until_tick, 0);
    let prompt = s.player_hud(1).prompt.unwrap();
    assert_eq!(prompt.title, "Parked ship lost");
    assert!(prompt.detail.contains("Num 2"));

    // Neither the release nor a later poll may open a capture window,
    // refresh protection, or evict the other outpost's occupied tank.
    s.release_lost_tank_crews();
    for i in 0..=180 {
        let foot = s.claim_observation(lost.home, 1).unwrap().opposition;
        let driver = s.claim_observation(kept.home, 0).unwrap().opposition;
        assert_eq!((foot.pilots, foot.ground_units), (1, 0), "{i}");
        assert_eq!(
            (driver.pilots, driver.ships, driver.ground_units),
            (0, 0, 1),
            "{i}"
        );
        assert_eq!(bodies(&s, 0), 1);
        assert_eq!(
            s.pilots[0].vitals.unwrap().protected_until_tick,
            vitals.protected_until_tick
        );
        assert_eq!(s.tank_production(kept.home).unwrap().occupant(), Some(kept));
        if i > 0 {
            assert!(s.tank_losses().is_empty());
            assert_ne!(s.tank_production(lost.home).unwrap().occupant(), Some(lost));
        }
        let action = SurfaceTankAction {
            drive: f32::from(i < 48),
            brake: i >= 48,
            ..Default::default()
        };
        SurfaceSortieScenario::step(&mut s, &[action.encode(PLAYERS[1])], DT);
        if i == 40 {
            assert_eq!(s.tank_snapshot(kept.id).unwrap().command.drive, 1.);
        }
    }
    assert_eq!(s.world.tank_guard(kept.id).unwrap().plans, plans);
    assert_eq!(s.transfer_readiness(1), TransferResult::Ready);
    let press = SurfaceSortieAction {
        interact_held: true,
        ..Default::default()
    };
    SurfaceSortieScenario::step(
        &mut s,
        &[
            press.encode(PLAYERS[1]),
            SurfaceTankAction::default().encode(PLAYERS[1]),
        ],
        DT,
    );
    assert_eq!(s.location(1), PilotLocation::OnFoot);
    assert_eq!(bodies(&s, 1), 1);
    assert_eq!(s.tank_snapshot(kept.id).unwrap().lease, TankLease::Ai);
    let neutral = PLAYERS.map(|p| SurfaceSortieAction::default().encode(p));
    for _ in 0..30 {
        SurfaceSortieScenario::step(&mut s, &neutral, DT);
    }
    let resumed = s.world.tank_guard(kept.id).unwrap();
    assert!(resumed.plans > plans && resumed.from_post.abs() < 1.);
    let opponent = s.claim_observation(kept.home, 0).unwrap().opposition;
    assert_eq!((opponent.pilots, opponent.ground_units), (1, 1));
    assert_eq!(s.match_observation().unwrap().owned_planets, [1, 1]);
}

#[test]
#[ignore = "paired headless cost of two guards versus two human drivers"]
fn paired_boarding_cost() {
    let (start, jobs) = at_hatches();
    let mut games = [start.clone(), start];
    let still = PLAYERS.map(|p| SurfaceSortieAction::default().encode(p));
    board(&mut games[1], jobs);
    for _ in 0..2 {
        SurfaceSortieScenario::step(&mut games[0], &still, DT);
    }
    assert_eq!(games[0].tick(), games[1].tick());

    let mut samples = Vec::with_capacity(600);
    let brake = driving(SurfaceTankAction {
        brake: true,
        ..Default::default()
    });
    for tick in 0..60 {
        measure_inputs(&mut games, tick, [&still, &brake]);
    }
    for active in [false, true] {
        let mut peaks = Peaks::default();
        let mut shots = 0;
        for tick in 0..600 {
            let control = match (active, tick) {
                (true, 0..48) => SurfaceTankAction {
                    drive: 1.,
                    ..Default::default()
                },
                (true, 93..132) => SurfaceTankAction {
                    aim: 1.,
                    power: -1.,
                    ..Default::default()
                },
                (true, 154) => SurfaceTankAction {
                    fire: true,
                    ..Default::default()
                },
                _ => SurfaceTankAction {
                    brake: true,
                    ..Default::default()
                },
            };
            let manual = driving(control);
            samples.push(measure_inputs(&mut games, tick, [&still, &manual]));
            peaks.sample(&games[1]);
            let work = games[1].tank_work();
            shots += work.barrel_casts;
            assert_eq!(work.spatial_exhaustions, 0);
            assert!(work.queries <= 6 * peaks.tanks);
            assert!(work.contact_traversal <= WHEEL_BUDGET * peaks.tanks);
        }
        assert_eq!(shots, if active { 2 } else { 0 });
        for (i, job) in jobs.iter().enumerate() {
            assert_eq!(games[0].location(i), PilotLocation::OnFoot);
            assert_eq!(games[1].location(i), PilotLocation::InTank(job.id));
        }
        eprintln!("active {active}, shots {shots}, {peaks:?}");
        report(&games, &mut samples);
    }
}
