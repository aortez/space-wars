//! Start the next shower at the house or on either leg of a trip to the mill.
//! Keep both floods, the real replacement cut and the flight with it.
use super::*;

/// Follow the pilot until it takes off again from the repaired mill.
fn leaving_the_mill() -> (ClockState, Loft) {
    let (mut state, old) = flood_mill(false);
    wait_for(&mut state, Work::Inside, 30);
    let rig = workshop(&state);
    let mill = rig.stand.unwrap();
    let loft = rig.loft().unwrap();
    let world = state.arena.world().unwrap();
    let fuel = rig.jet.remaining();
    let falls = spaceling(&state).knockdowns;
    assert_eq!(loft.roof.foot, old.roof.foot);
    assert_ne!(loft.deck.foot, old.deck.foot);
    assert!(!mill.anchored(world));
    assert!(mill.clamped(world, &rig.jet));
    assert!(
        !state
            .grove
            .iter()
            .any(|tree| tree.can_saw_floor(world, mill.timber.body))
    );
    wait_for(&mut state, Work::Evacuating, 12);
    let mut landed = false;
    let mut fastened = false;
    let mut used_hand = false;
    for _ in 0..10 * SECOND {
        advance_clock(&mut state);
        let rig = workshop(&state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        let suit = pilot.spaceling.snapshot(world).unwrap();
        assert!(loft.intact(world));
        assert_eq!(pilot.knockdowns, falls);
        assert!(suit.energy > 0.);
        assert!(mill.clamped(world, &rig.jet));
        assert_eq!(rig.jet.remaining(), fuel);
        if suit.support.is_some_and(|s| s.collider == mill.support) {
            landed = true;
            used_hand |= rig.hand.is_some();
            if !fastened && mill.anchored(world) {
                assert!(used_hand);
                assert!(suit.energy < 0.95);
                fastened = true;
            }
        } else if landed && !suit.grounded() {
            assert!(fastened && mill.anchored(world));
            assert!(pilot.spaceling.grip(world).is_none());
            assert_eq!(rig.stage, Work::Returning);
            return (state, loft);
        }
    }
    panic!("did not refasten the mill and fly home");
}

#[test]
fn protect_the_spent_mill_and_fly_straight_back_to_the_same_deck() {
    let (mut state, loft) = leaving_the_mill();
    let mill = workshop(&state).stand.unwrap();
    let mut arrived = false;
    for _ in 0..6 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let suit = spaceling(&state).spaceling.snapshot(world).unwrap();
        assert!(suit.energy > 0.25);
        if let Some(support) = suit.support {
            assert_eq!(support.collider.entity, loft.deck.timber.body.entity);
            arrived = true;
        }
        if workshop(&state).stage == Work::Inside {
            break;
        }
    }
    assert!(arrived && workshop(&state).stage == Work::Inside);
    for _ in 0..20 * SECOND {
        advance_clock(&mut state);
    }
    assert!(mill.anchored(state.arena.world().unwrap()));
    // The replacement deck can catch a brief trickle along its top.
    // Bound the contact and check the suit above the boots throughout.
    let before = spaceling(&state).feet;
    start(&mut state, ClockEventKind::Rain);
    advance_clock(&mut state);
    let splashes = watch_deck(&mut state, loft, before);
    assert!(splashes < SECOND / 4, "{splashes} ticks of runoff");
    let world = state.arena.world().unwrap();
    assert!(mill.clamped(world, &workshop(&state).jet));
    assert!(world.body_solid_bounds(mill.timber.body).is_some());
}

fn storm_on_the_way_out(distance: f32) -> bool {
    let (mut state, _) = flood_mill(false);
    wait_for(&mut state, Work::Inside, 30);
    let rig = workshop(&state);
    let mill = rig.stand.unwrap();
    let loft = rig.loft().unwrap();
    let falls = spaceling(&state).knockdowns;
    wait_for(&mut state, Work::Evacuating, 10);
    for _ in 0..6 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let x = world.motion(mill.timber.body).unwrap().position.x;
        if (spaceling(&state).feet.x - x).abs() < distance {
            break;
        }
    }
    assert_eq!(workshop(&state).stage, Work::Returning);
    assert_eq!(spaceling(&state).phase, Phase::Flying);
    assert!(!mill.anchored(state.arena.world().unwrap()));
    state.config.rain_amount = ClockRainAmount::Heavy;
    start(&mut state, ClockEventKind::Rain);
    let mut secured = false;
    let mut sheltered = false;
    for _ in 0..120 * SECOND {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        let rig = workshop(&state);
        let world = state.arena.world().unwrap();
        let suit = pilot.spaceling.snapshot(world).unwrap();
        assert_eq!(pilot.knockdowns, falls);
        assert_ne!(pilot.phase, Phase::Swimming);
        assert!(suit.energy > 0.);
        assert!(loft.intact(world));
        secured |= mill.anchored(world);
        sheltered |= pilot.phase == Phase::Sheltering && rig.stage == Work::Away;
        if state.active_event.is_none() && rig.stage == Work::Inside {
            assert!(sheltered);
            assert_eq!(
                suit.support.unwrap().collider.entity,
                loft.deck.timber.body.entity
            );
            assert_eq!(mill.clamped(world, &rig.jet), secured);
            return secured;
        }
    }
    panic!("did not make it home from a storm on the way to the mill");
}

#[test]
fn leave_for_a_digit_before_water_covers_the_distant_peg_stance() {
    assert!(!storm_on_the_way_out(23.));
}

#[test]
fn finish_a_short_dry_approach_and_secure_the_mill_before_leaving() {
    assert!(storm_on_the_way_out(3.5));
}

fn storm_on_the_way_home(distance: f32, via_deck: bool) {
    let (mut state, loft) = leaving_the_mill();
    let mill = workshop(&state).stand.unwrap();
    let falls = spaceling(&state).knockdowns;
    for _ in 0..5 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let x = world.motion(loft.deck.timber.body).unwrap().position.x;
        if (spaceling(&state).feet.x - x).abs() < distance {
            break;
        }
    }
    assert_eq!(workshop(&state).stage, Work::Returning);
    state.config.rain_amount = ClockRainAmount::Heavy;
    start(&mut state, ClockEventKind::Rain);
    let mut stopped = false;
    let mut sheltered = false;
    for _ in 0..90 * SECOND {
        advance_clock(&mut state);
        let rig = workshop(&state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        assert_eq!(pilot.knockdowns, falls);
        assert!(pilot.spaceling.energy() > 0.);
        assert_ne!(pilot.phase, Phase::Swimming);
        assert!(loft.intact(world));
        assert!(mill.clamped(world, &rig.jet));
        if rig.stage == Work::Inside && state.active_event.is_none() {
            assert!(sheltered);
            assert_eq!(stopped, via_deck);
            return;
        }
        stopped |= rig.stage == Work::Inside;
        sheltered |= pilot.phase == Phase::Sheltering && rig.stage == Work::Away;
    }
    panic!("did not get home after the interrupted return");
}

#[test]
fn divert_from_the_mill_while_the_digit_is_still_in_reach() {
    storm_on_the_way_home(29., false);
}

#[test]
fn land_on_the_deck_then_leave_as_soon_as_the_digit_is_in_reach() {
    storm_on_the_way_home(12., true);
}

#[test]
fn drag_a_fallen_log_off_the_peg_stance_and_jump_back_over_it() {
    let mut state = blocked_stance(false);
    let rig = workshop(&state);
    let mill = rig.stand.unwrap();
    let fuel = rig.jet.remaining();
    let loft = rig.loft().unwrap();
    let world = state.arena.world().unwrap();
    assert!(!mill.anchored(world));
    let stance = mill
        .mill_stance(&spaceling(&state).spaceling, world, &workshop(&state).jet)
        .unwrap();
    let log = state
        .grove
        .iter()
        .flat_map(|tree| tree.loose_segments(world))
        .find(|&id| {
            world
                .body_solid_bounds(id)
                .is_some_and(|(a, b)| a.x < stance.x && b.x > stance.x)
        })
        .unwrap();
    let weight = world.body_mass(log).unwrap() * engine_rapier::SURFACE_GRAVITY;
    assert!(weight > engine_rapier::spaceling::grip::MAX_FORCE);
    let before = world.motion(log).unwrap().position.x;
    let falls = spaceling(&state).knockdowns;
    let mut pulled = false;
    let mut crossed = false;
    let mut fastened = false;
    let mut press = 0;
    let mut raining = false;
    for _ in 0..18 * SECOND {
        // Start another shower late in the press. The panel shifts
        // slightly but the hand stays in reach on the same bearing.
        if press == SECOND - 4 && !raining {
            start(&mut state, ClockEventKind::Rain);
            raining = true;
        }
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let rig = workshop(&state);
        let pilot = spaceling(&state);
        let suit = pilot.spaceling.snapshot(world).unwrap();
        assert_eq!(pilot.knockdowns, falls);
        assert!(suit.energy > 0.);
        assert!(loft.intact(world));
        assert!(mill.clamped(world, &rig.jet));
        assert_eq!(rig.jet.remaining(), fuel);
        let (left, right) = world.body_solid_bounds(log).unwrap();
        if let Some(grip) = pilot.spaceling.grip(world) {
            assert_eq!(grip.collider.entity, log.entity);
            assert!(pilot.feet.x > right.x);
            pulled |= left.x > stance.x + pilot.spaceling.spec().radius
                && world.motion(log).unwrap().position.x > before + 0.75;
        } else if pulled && !suit.grounded() && (left.x..right.x).contains(&pilot.feet.x) {
            crossed |= pilot.feet.y > right.y;
        }
        if crossed && rig.hand.is_some() {
            press += 1;
        }
        if !fastened && mill.anchored(world) {
            assert!(raining && crossed && pilot.feet.x < left.x);
            assert!(press <= SECOND);
            assert_eq!(suit.support.unwrap().collider, mill.support);
            fastened = true;
        }
        if rig.stage == Work::Inside {
            assert!(fastened);
            assert_eq!(
                suit.support.unwrap().collider.entity,
                loft.deck.timber.body.entity
            );
            return;
        }
    }
    panic!("did not return to the same deck after clearing the mill");
}

#[test]
fn watch_the_takeoff_lane_when_the_surge_arrives_there_before_the_tree() {
    // Same raised column in two light showers. Move it from beyond
    // the launch to the launch itself. The deck is dry in both.
    for (offset, expected) in [(4.5, Work::Inside), (2.5, Work::Evacuating)] {
        let mut state = home();
        let loft = workshop(&state).loft().unwrap();
        start(&mut state, ClockEventKind::Rain);
        for _ in 0..SECOND {
            advance_clock(&mut state);
        }
        let pilot = spaceling(&state);
        let floor = pilot.layout.floor_y;
        let falls = pilot.knockdowns;
        let world = state.arena.world().unwrap();
        let branch = world
            .motion(world.collider_body(loft.deck.support).unwrap())
            .unwrap()
            .position;
        assert_eq!(workshop(&state).stage, Work::Inside);
        let x = f64::from(branch.x + offset * loft.side);
        let Some(ActiveEvent::Rain(rain)) = &mut state.active_event else {
            panic!("missing shower")
        };
        let (index, col) = rain
            .floor_pools()
            .iter()
            .enumerate()
            .find_map(|(i, p)| {
                p.columns()
                    .find(|c| c.left <= x && x < c.left + c.width)
                    .map(|c| (i, c))
            })
            .unwrap();
        rain.water.add_to_pool(index, x, 2.5 * col.width).unwrap();
        advance_clock(&mut state);
        let Some(ActiveEvent::Rain(rain)) = &state.active_event else {
            panic!("missing surge")
        };
        let wet = |dx, height| {
            WaterWorld::sample_pools(
                rain.floor_pools(),
                Vec2::new(branch.x + loft.side * dx, floor + height),
            )
            .is_some()
        };
        assert!(wet(offset, 2.));
        assert!(!wet(0., 0.5) && !wet(1.5, 0.5));
        assert_eq!(wet(2.5, 2.), expected == Work::Evacuating);
        assert_eq!(workshop(&state).stage, expected);
        let mut sheltered = false;
        for _ in 0..100 * SECOND {
            advance_clock(&mut state);
            let pilot = spaceling(&state);
            let world = state.arena.world().unwrap();
            assert!(loft.intact(world));
            assert_eq!(pilot.knockdowns, falls);
            assert_ne!(pilot.phase, Phase::Swimming);
            sheltered |= pilot.phase == Phase::Sheltering;
            if state.active_event.is_none() && workshop(&state).stage == Work::Inside {
                break;
            }
        }
        assert!(state.active_event.is_none());
        assert_eq!(sheltered, expected == Work::Evacuating);
        assert_eq!(workshop(&state).stage, Work::Inside);
    }
}

#[test]
fn finish_the_interrupted_build_from_combat_and_keep_the_same_home_through_six_storms() {
    use ClockRainAmount::{Heavy, Light};
    let mut state = from_combat();
    wait_for(&mut state, Work::Building, 95);
    let loft = workshop(&state).loft().unwrap();
    // The survivor has hung the roof. Catch the original deck on its
    // first flight, then keep the same boards and motor in view.
    follow_load(&mut state, loft, Deck, Climbing(0.95));
    let mill = workshop(&state).stand.unwrap();
    let falls = spaceling(&state).knockdowns;
    for (i, amount) in [Light, Light, Light, Heavy, Light, Heavy]
        .into_iter()
        .enumerate()
    {
        state.config.rain_amount = amount;
        if i > 0 && amount == Light {
            // With both boards up, watch the boots and suit throughout.
            check_dry_shower(&mut state, loft);
        } else {
            start(&mut state, ClockEventKind::Rain);
            let mut sheltered = false;
            for _ in 0..75 * SECOND {
                advance_clock(&mut state);
                let pilot = spaceling(&state);
                let world = state.arena.world().unwrap();
                assert!(loft.roof.anchored(world));
                if i > 0 {
                    assert!(loft.intact(world));
                }
                assert!(mill.clamped(world, &workshop(&state).jet));
                assert_eq!(pilot.knockdowns, falls);
                assert_eq!(pilot.swim.breath_used, 0);
                assert_ne!(pilot.phase, Phase::Swimming);
                sheltered |= pilot.phase == Phase::Sheltering;
                if state.active_event.is_none() {
                    break;
                }
            }
            assert!(sheltered && state.active_event.is_none(), "storm {}", i + 1);
        }
        // The tick that ended the event was the first dry tick.
        for _ in 1..87 * SECOND {
            advance_clock(&mut state);
        }
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        assert!(loft.intact(world));
        assert!(mill.anchored(world) && mill.clamped(world, &workshop(&state).jet));
        assert_eq!(pilot.knockdowns, falls);
        assert_eq!(workshop(&state).stage, Work::Inside);
        let suit = pilot.spaceling.snapshot(world).unwrap();
        assert_eq!(
            suit.support.unwrap().collider.entity,
            loft.deck.timber.body.entity
        );
    }
}

#[test]
fn brake_for_the_bank_if_a_peg_fails_while_leaving_the_tree() {
    let (mut state, _) = flood_mill(false);
    wait_for(&mut state, Work::Inside, 30);
    let loft = workshop(&state).loft().unwrap();
    let falls = spaceling(&state).knockdowns;
    wait_for(&mut state, Work::Evacuating, 10);
    let mut airborne = false;
    for _ in 0..SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        if !spaceling(&state)
            .spaceling
            .snapshot(world)
            .unwrap()
            .grounded()
        {
            airborne = true;
            break;
        }
    }
    assert!(airborne && workshop(&state).stage == Work::Evacuating);
    assert!(
        state
            .arena
            .world_mut()
            .unwrap()
            .remove_connection(loft.roof.foot)
    );

    let mut braking = false;
    for _ in 0..5 * SECOND {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        let suit = pilot
            .spaceling
            .snapshot(state.arena.world().unwrap())
            .unwrap();
        braking |= pilot.phase == Phase::Flying;
        if suit.support.is_some_and(|s| s.collider == loft.ground) {
            // A knockdown registers after the first contact.
            for _ in 0..SECOND {
                advance_clock(&mut state);
            }
            assert_eq!(spaceling(&state).knockdowns, falls);
            assert!(braking && workshop(&state).stage == Work::Stopped);
            return;
        }
    }
    panic!("did not land after the peg came out");
}
