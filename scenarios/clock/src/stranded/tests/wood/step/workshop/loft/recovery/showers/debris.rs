//! Two fallen logs block the peg after the second flood.
//! Follow both grips, the return to the house and the next drain.
use super::*;

#[test]
fn clear_a_retreat_then_the_peg_and_keep_the_mill_through_the_next_flood() {
    let mut state = blocked_stance(true);
    let falls = spaceling(&state).knockdowns;
    let rig = workshop(&state);
    let mill = rig.stand.unwrap();
    let loft = rig.loft().unwrap();
    let fuel = rig.jet.remaining();
    let world = state.arena.world().unwrap();
    let slab = world.collider_body(mill.support).unwrap();
    let stance = mill
        .mill_stance(&spaceling(&state).spaceling, world, &rig.jet)
        .unwrap();
    let mut logs: Vec<_> = state
        .grove
        .iter()
        .flat_map(|tree| tree.loose_segments(world))
        .filter_map(|log| {
            let (a, b) = world.body_solid_bounds(log)?;
            (b.x > stance.x && a.y < stance.y + 0.1).then_some((log, a.x, b.x))
        })
        .collect();
    logs.sort_by(|a, b| a.1.total_cmp(&b.1));
    let (inner, left, right) = logs[0];
    let (outer, edge, _) = logs[1];
    assert!(left < stance.x && edge > right && edge < right + 2.5);
    assert!(world.body_mass(outer).unwrap() > world.body_mass(inner).unwrap());
    for log in [outer, inner] {
        let weight = world.body_mass(log).unwrap() * engine_rapier::SURFACE_GRAVITY;
        assert!(weight > engine_rapier::spaceling::grip::MAX_FORCE);
    }
    let mut crossed = 0;
    let mut pulled = false;
    let mut pegged = false;
    for _ in 0..20 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let rig = workshop(&state);
        let pilot = spaceling(&state);
        let suit = pilot.spaceling.snapshot(world).unwrap();
        assert!(suit.energy > 0.);
        assert_eq!(pilot.knockdowns, falls);
        assert!(loft.intact(world));
        assert!(mill.clamped(world, &rig.jet));
        assert_eq!(rig.jet.remaining(), fuel);
        let grip = pilot.spaceling.grip(world);
        if crossed < 2 {
            let (log, before) = [(outer, edge), (inner, left)][crossed];
            let (a, b) = world.body_solid_bounds(log).unwrap();
            if let Some(grip) = grip {
                assert_eq!(grip.collider.entity, log.entity);
                assert!(suit.grounded() && pilot.feet.x > b.x);
                pulled |= a.x > before + 0.75;
            } else if pulled
                && !suit.grounded()
                && (a.x..b.x).contains(&pilot.feet.x)
                && pilot.feet.y > b.y
            {
                crossed += 1;
                pulled = false;
            }
        } else {
            assert!(grip.is_none());
        }
        if !pegged && mill.anchored(world) {
            assert_eq!(crossed, 2);
            assert_eq!(suit.support.unwrap().collider, mill.support);
            pegged = true;
        }
        if rig.stage == Work::Inside {
            break;
        }
    }
    assert!(pegged);
    assert_eq!(workshop(&state).stage, Work::Inside);
    start(&mut state, ClockEventKind::Rain);
    advance_clock(&mut state);
    assert!(matches!(state.active_event, Some(ActiveEvent::Rain(_))));
    while let Some(ActiveEvent::Rain(rain)) = &state.active_event {
        let world = state.arena.world().unwrap();
        let rig = workshop(&state);
        let pilot = spaceling(&state);
        let suit = pilot.spaceling.snapshot(world).unwrap();
        assert_eq!(rig.stage, Work::Inside);
        assert_eq!(
            suit.support.unwrap().collider.entity,
            loft.deck.timber.body.entity
        );
        assert!(loft.intact(world));
        assert!(
            WaterWorld::sample_pools(rain.floor_pools(), pilot.feet + Vec2::Y * 0.05).is_none()
        );
        assert!(mill.clamped(world, &rig.jet));
        let joint = world.connection(mill.foot).unwrap();
        assert!(joint.failure.is_none());
        assert_eq!(joint.body, mill.timber.body);
        assert_ne!(joint.root_body, slab);
        advance_clock(&mut state);
    }
}

fn rain_as_the_pilot_leaves(amount: ClockRainAmount) {
    let mut state = blocked_stance(true);
    let loft = workshop(&state).loft().unwrap();
    wait_for(&mut state, Work::Returning, 3);
    let falls = spaceling(&state).knockdowns;
    // The pilot has left the branch but is still close to the house.
    for _ in 0..SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let home = world.motion(loft.deck.timber.body).unwrap().position;
        if spaceling(&state).feet.x > home.x + 4. {
            break;
        }
    }
    assert_eq!(spaceling(&state).phase, Phase::Flying);
    state.config.rain_amount = amount;
    start(&mut state, ClockEventKind::Rain);
    let mut digit = false;
    let mut inside = 0;
    for _ in 0..95 * SECOND {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        let rig = workshop(&state);
        let world = state.arena.world().unwrap();
        let suit = pilot.spaceling.snapshot(world).unwrap();
        assert!(loft.intact(world));
        assert_eq!(pilot.knockdowns, falls);
        assert!(suit.energy > 0.1);
        assert_ne!(pilot.phase, Phase::Swimming);
        if state.active_event.is_some() {
            if let Some(footing) = suit.support {
                assert_ne!(footing.collider, loft.ground);
                assert!(pilot.feet.y > pilot.layout.floor_y + 1.);
            }
            digit |= pilot.phase == Phase::Sheltering;
            if rig.stage == Work::Inside {
                inside += 1;
            }
        } else if rig.stage == Work::Inside {
            assert_eq!(
                suit.support.unwrap().collider.entity,
                loft.deck.timber.body.entity
            );
            if amount == ClockRainAmount::Heavy {
                assert!(digit);
            } else {
                assert!(!digit);
                assert!(inside > 60 * SECOND);
            }
            return;
        }
    }
    panic!("failed to reach cover and return to the original deck");
}

#[test]
fn turn_back_under_the_same_roof_in_light_rain() {
    rain_as_the_pilot_leaves(ClockRainAmount::Light);
}

#[test]
fn turn_up_to_a_digit_before_the_crossing_spends_the_climbing_charge() {
    rain_as_the_pilot_leaves(ClockRainAmount::Heavy);
}

#[test]
fn let_go_of_the_log_and_recharge_before_returning_in_light_rain() {
    let mut state = blocked_stance(true);
    let loft = workshop(&state).loft().unwrap();
    let mill = workshop(&state).stand.unwrap();
    wait_for(&mut state, Work::Building, 8);
    for _ in 0..3 * SECOND {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        if pilot.spaceling.grip(state.arena.world().unwrap()).is_some() && pilot.control.walk > 0. {
            break;
        }
    }
    let world = state.arena.world().unwrap();
    let pilot = spaceling(&state);
    assert!(pilot.spaceling.grip(world).is_some());
    assert!(pilot.spaceling.energy() < 0.8);
    start(&mut state, ClockEventKind::Rain);

    let mut charged = false;
    let mut flew = false;
    for _ in 0..10 * SECOND {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        let suit = pilot.spaceling.snapshot(world).unwrap();
        assert!(pilot.spaceling.grip(world).is_none());
        assert!(loft.intact(world));
        assert!(world.connection(mill.foot).is_none());
        if !suit.grounded() {
            assert!(charged);
            assert!(suit.energy > 0.2);
            flew = true;
        } else if workshop(&state).stage == Work::Inside {
            assert!(flew);
            assert_eq!(
                suit.support.unwrap().collider.entity,
                loft.deck.timber.body.entity
            );
            return;
        } else if !flew {
            charged |= suit.energy >= 0.99;
        }
    }
    panic!("did not return after releasing the log");
}
