use super::*;
use crate::{
    mission_learned_transfer::LearnedTransferHost,
    mission_policy::{MissionBot, MissionPolicy},
};
use engine_common::{DirtMode, Scenario};
use scenario_spacewars::surface_sortie::SurfaceSortieScenario;
use std::time::Duration;

const STEP: Duration = Duration::from_nanos(16_666_667);

#[test]
fn both_flight_policies_visit_their_own_tank_and_return_to_their_ship() {
    for seed in [42, 43] {
        for dirt in [DirtMode::Round, DirtMode::Angular] {
            let scripted = run_trip(seed, dirt, false);
            let learned = run_trip(seed, dirt, true);
            assert_eq!(scripted, learned);
        }
    }
}

fn run_trip(seed: u64, dirt: DirtMode, learned: bool) -> [u64; 2] {
    let mut state = SurfaceSortieScenario::init_tank_control_lab(seed, dirt).unwrap();
    let mut host = learned.then(|| LearnedTransferHost::new(2).unwrap());
    let mut seats = [0, 1].map(|seat| {
        let actor = PlayerId::from_index(seat).unwrap();
        let mut bot = MissionBot::new(
            MissionPolicy::Legacy,
            BrainReset {
                actor,
                episode_seed: seed,
            },
            Default::default(),
        )
        .with_learned_transfer(learned);
        let o = state.mission_observation(seat, None);
        let pilot = &o.local.combat.recovery.flight.pilot;
        let id = o
            .tanks
            .iter()
            .find(|tank| tank.station.is_some())
            .unwrap()
            .id;
        bot.request_tank_trip(id);
        (bot, id, pilot.vehicle, pilot.spaceling)
    });
    let mut drove = [false; 2];
    let mut aimed = [false; 2];
    let mut done = [0; 2];
    for _ in 0..900 {
        let mut actions = Vec::new();
        for (seat, (bot, id, ship, pilot)) in seats.iter_mut().enumerate() {
            if done[seat] != 0 {
                continue;
            }
            let o = state.mission_observation_with_cadence(
                seat,
                bot.sensor_request(),
                Default::default(),
            );
            let p = &o.local.combat.recovery.flight.pilot;
            assert_eq!(p.spaceling, *pilot);
            assert_eq!(p.vehicle, *ship);
            let tank = o.tanks.iter().find(|t| t.id == *id).unwrap();
            let station = tank.station.unwrap();
            if let PilotLocation::InTank(riding) = p.location {
                assert_eq!(riding, *id);
                assert_eq!(tank.lease, TankLease::Crewed(*pilot));
                drove[seat] |= station.speed.abs() > 0.5;
                aimed[seat] |= (station.elevation.to_degrees() - 60.0).abs() < 1.0
                    && (station.power - 34.0).abs() < 0.1;
                assert!(!o.local.combat.laser_available && !o.local.combat.cannon_ready);
            }
            let intent = bot.intent(&o);
            assert_eq!(bot.intent(&o), intent);
            assert!(bot.flight_leg().is_none());
            if p.transfers == 4 {
                assert_eq!(p.location, PilotLocation::Aboard(*ship));
                assert_eq!(tank.lease, TankLease::Ai);
                done[seat] = p.tick;
                continue;
            }
            if let Some(host) = &mut host {
                actions.extend(host.actions(seat, &mut state, bot.flight_leg(), intent));
                assert!(!host.flying(seat));
            } else {
                actions.extend(intent.encode(p.owner));
            }
        }
        if !done.contains(&0) {
            break;
        }
        SurfaceSortieScenario::step(&mut state, &actions, STEP);
    }
    assert!(
        !done.contains(&0),
        "seed={seed} {dirt:?} learned={learned}, drove={drove:?} aimed={aimed:?} done={done:?}"
    );
    assert_eq!(drove, [true; 2]);
    assert_eq!(aimed, [true; 2]);
    done
}

#[test]
fn a_pending_request_a_blocked_exit_and_each_vehicle_loss_use_the_right_controls() {
    let mut state = SurfaceSortieScenario::init_tank_control_lab(42, DirtMode::Round).unwrap();
    let context = BrainReset {
        actor: PlayerId::PLAYER_1,
        episode_seed: 42,
    };
    let mut bot = MissionBot::new(MissionPolicy::Legacy, context, Default::default());
    let initial = state.mission_observation(0, None);
    let id = initial
        .tanks
        .iter()
        .find(|tank| tank.station.is_some())
        .unwrap()
        .id;
    bot.request_tank_trip(id);
    let mut checked_pending = false;
    for _ in 0..600 {
        let mut o =
            state.mission_observation_with_cadence(0, bot.sensor_request(), Default::default());
        let p = &o.local.combat.recovery.flight.pilot;
        if p.location == PilotLocation::OnFoot
            && p.transfer == TransferResult::Ready
            && p.transfer_tank == Some(id)
        {
            let mut pending = o.clone();
            pending
                .tanks
                .iter_mut()
                .find(|tank| tank.id == id)
                .unwrap()
                .lease = TankLease::Boarding(p.spaceling);
            assert_eq!(bot.clone().intent(&pending), CombatIntent::default());
            checked_pending = true;
        }
        if p.location == PilotLocation::InTank(id) && p.controls_armed {
            let mut lost_ship = bot.clone();
            let pilot = &mut o.local.combat.recovery.flight.pilot;
            pilot.ship_available = false;
            pilot.queries_ready = true;
            pilot.transfer = TransferResult::ExitBlocked;
            let blocked = lost_ship.intent(&o);
            assert!(blocked.tank.unwrap().brake);
            assert!(!blocked.flight.controls.interact_held);
            assert!(lost_ship.telemetry().recovery.is_none());
            let pilot = &mut o.local.combat.recovery.flight.pilot;
            pilot.tick += 1;
            pilot.transfer = TransferResult::Ready;
            assert!(lost_ship.intent(&o).flight.controls.interact_held);

            // An ejection cancels the trip immediately. No held controls are
            // carried to the new body, even if it is beside another hatch.
            o.tanks.retain(|t| t.id != id);
            let pilot = &mut o.local.combat.recovery.flight.pilot;
            pilot.location = PilotLocation::OnFoot;
            pilot.controls_armed = false;
            pilot.transfer_tank = None;
            assert_eq!(bot.intent(&o), CombatIntent::default());
            assert!(bot.tank_trip.is_none());
            lost_ship.reset(context);
            assert!(lost_ship.tank_trip.is_none());
            assert!(checked_pending);
            return;
        }
        let intent = bot.intent(&o);
        SurfaceSortieScenario::step(&mut state, &intent.encode(context.actor), STEP);
    }
    panic!("pilot did not board");
}

#[test]
fn boarding_ends_a_ship_pursuit_even_when_the_tank_is_visible() {
    let state = SurfaceSortieScenario::init_tank_control_lab(42, DirtMode::Round).unwrap();
    let mut o = state.mission_observation(0, None);
    let mut bot = MaterialMissionPilot::new(
        BrainReset {
            actor: PlayerId::PLAYER_1,
            episode_seed: 42,
        },
        Default::default(),
    );
    let tank = o.tanks.iter().find(|t| t.hostile).unwrap();
    let target = o.local.combat.target.as_mut().unwrap();
    target.tank = Some(tank.id);
    target.ship_form = None;
    target.motion = tank.motion;
    target.visible = true;
    bot.telemetry.pursuit = Some(MissionPursuit {
        started_tick: 0,
        last_visible_tick: 0,
        reason: "nearby opponent",
    });
    assert!(!bot.pursuit_opportunity(&o, false));
    assert!(bot.telemetry.pursuit.is_none());
    assert_eq!(
        bot.telemetry.events.last().unwrap().reason,
        Some("opponent boarded a tank")
    );
}
