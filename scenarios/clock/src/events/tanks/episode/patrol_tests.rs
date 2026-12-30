use super::*;

fn patrol(seed: u64, right: bool, reverse: bool, driver: TankDriver) -> TankEpisode {
    let case = TankCase::seeded(seed, ClockTankCoursePattern::TankPatrol, right);
    if reverse {
        TankEpisode::new_reverse_patrol(case, driver).unwrap()
    } else {
        TankEpisode::new(case, driver).unwrap()
    }
}

#[test]
fn both_orders_require_two_separate_stops_and_a_fresh_return_approach() {
    for seed in [42, 1067] {
        for right in [false, true] {
            for reverse in [false, true] {
                let mut ep = patrol(seed, right, reverse, TankDriver::Scripted);
                let home = ep.tick_sample().unwrap().position;
                let outbound = ep.active_move_goal().unwrap();
                let sign = if right ^ reverse { -1. } else { 1. };
                let sensor = ep.shared_sensor().unwrap();
                let mut obs = CreatureObservation::default();
                ep.observation_into(&sensor, &mut obs).unwrap();
                assert_eq!(obs.tank_extras[20], sign);
                let mut dwell = 0;
                let mut turned = false;
                while ep.controls_active() {
                    let goal = ep.active_move_goal().unwrap();
                    let p = ep.step(TankControls::default());
                    let sample = ep.tick_sample().unwrap();
                    assert!(!sample.has_fire_target);
                    let stopped = sample.position.distance_to(goal)
                        <= HOLD_FIRE_PATROL_ARRIVAL_RADIUS
                        && sample.velocity.length() <= STOP_SPEED
                        && sample.supported;
                    dwell = if stopped { dwell + 1 } else { 0 };
                    if !turned && ep.patrol_turn_tick().is_some() {
                        assert_eq!(ep.patrol_turn_tick(), Some(p.tick));
                        assert_eq!(goal, outbound);
                        assert_eq!(dwell, STOP_TICKS);
                        assert_eq!(sample.move_goal, Some(home));
                        assert_eq!(p.outcome, None);
                        assert_eq!(
                            (p.crossings, p.crossing_milli, p.gap_reached),
                            (3, 550, false)
                        );
                        ep.observation_into(&sensor, &mut obs).unwrap();
                        assert!(obs.self_goal[0] * sign < 0.);
                        assert!(obs.tank_extras[20] * sign < 0.);
                        turned = true;
                        dwell = 0;
                    } else if p.outcome.is_some() {
                        assert!(turned);
                        assert_eq!(p.outcome, Some(ClockDuckOutcome::Exited));
                        assert_eq!(goal, home);
                        assert_eq!((p.crossings, p.crossing_milli), (6, 1000));
                        assert_eq!(dwell, STOP_TICKS);
                        assert!(p.tick <= VISIT_TICKS);
                    } else {
                        assert!(p.crossings <= if turned { 5 } else { 2 });
                        assert!(dwell < STOP_TICKS);
                    }
                }
                assert_eq!(ep.stats().shots, 0);
            }
        }
    }
}

#[test]
fn constant_world_throttle_never_finishes_or_scores_milestones_from_the_opposing_seat() {
    for seed in [42, 1067] {
        for right in [false, true] {
            for drive_milli in [-1000, 1000] {
                let mut ep = patrol(seed, right, false, TankDriver::External);
                while ep.controls_active() {
                    ep.step(TankControls {
                        drive_milli,
                        ..TankControls::default()
                    });
                }
                let p = ep.progress();
                assert_ne!(p.outcome, Some(ClockDuckOutcome::Exited));
                if right != (drive_milli < 0) {
                    assert_eq!((p.crossings, p.gap_reached), (0, false));
                }
            }
        }
    }
}

#[test]
fn refusing_to_reverse_keeps_only_the_first_stop_and_firing_loses_it() {
    for right in [false, true] {
        for fire in [false, true] {
            let mut ep = patrol(42, right, false, TankDriver::External);
            while ep.patrol_turn_tick().is_none() {
                assert!(ep.controls_active());
                let controls = ep.scripted_controls();
                ep.step(controls);
            }
            assert_eq!(ep.progress().crossings, 3);
            ep.step(TankControls {
                fire,
                ..TankControls::default()
            });
            while ep.controls_active() {
                ep.step(TankControls::default());
            }
            let p = ep.progress();
            assert_eq!(p.outcome, Some(ClockDuckOutcome::TimedOut));
            assert!(!p.gap_reached);
            assert_eq!(p.crossings, if fire { 0 } else { 3 });
            assert_eq!(p.crossing_milli < 100, fire);
        }
    }
}

#[test]
fn fine_goal_uses_world_distance_from_either_seat_and_clears_without_orders() {
    for right in [false, true] {
        let ep = patrol(42, right, false, TankDriver::External);
        let (world, duel) = ep.state.parts().unwrap();
        let body = duel.tank_states(world)[ep.own_slot].body;
        let center = world.center_of_mass(body).unwrap();
        let sensor = ep.shared_sensor().unwrap();
        let mut obs = CreatureObservation::default();
        for (dx, expected) in [(24., 1.), (-6., -0.5), (3., 0.25), (0., 0.)] {
            let orders = TankOrders {
                move_goal: (dx != 0.).then_some(center + Vec2::new(dx, 3.)),
                ..Default::default()
            };
            observe_tank_into(
                world,
                duel,
                ep.own_slot,
                orders,
                25.,
                TankControls::default(),
                300,
                180,
                &sensor,
                &mut obs,
            )
            .unwrap();
            assert!((obs.tank_extras[20] - expected).abs() < 1e-5);
            let height = if dx == 0. { 0. } else { 0.25 };
            assert!((obs.tank_extras[19] - height).abs() < 1e-5);
        }
    }
}

#[test]
fn crossing_home_at_speed_cannot_complete_the_patrol() {
    for right in [false, true] {
        let mut ep = patrol(42, right, false, TankDriver::External);
        let home = ep.tick_sample().unwrap().position;
        while ep.patrol_turn_tick().is_none() {
            assert!(ep.controls_active());
            let controls = ep.scripted_controls();
            ep.step(controls);
        }
        let mut entered = false;
        while ep.controls_active() {
            let p = ep.step(TankControls {
                drive_milli: if right { 1000 } else { -1000 },
                ..TankControls::default()
            });
            let sample = ep.tick_sample().unwrap();
            if sample.position.distance_to(home) <= HOLD_FIRE_PATROL_ARRIVAL_RADIUS {
                assert!(sample.velocity.length() > STOP_SPEED);
                entered = true;
            } else if entered {
                assert_eq!(p.outcome, None);
                assert_eq!(p.crossings, 5);
                break;
            }
        }
        assert!(entered);
        assert!(ep.controls_active());
    }
}
