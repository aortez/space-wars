//! Follow a real pickup from a log and an interrupted replacement cut.
//! Check both the grip and the identity of the recovered timber.
use super::*;

// The loose deck has lodged too low on the tree to use. Catch
// the pilot pulling the last cut free. That cut goes down the drain.
fn abandon_cut() -> (ClockState, Loft) {
    let mut state = dropped_deck();
    let original = workshop(&state).loft().unwrap();
    let falls = spaceling(&state).knockdowns;
    wait_for(&mut state, Work::Milling, 15);
    let spare = (0..6 * SECOND)
        .find_map(|_| {
            advance_clock(&mut state);
            let world = state.arena.world().unwrap();
            let load = spaceling(&state).spaceling.grip(world)?;
            world.collider_body(load.collider)
        })
        .expect("the pilot must have lifted the spare");
    assert_ne!(spare, original.deck.timber.body);
    assert_ne!(spare, original.roof.timber.body);
    assert_eq!(workshop(&state).stage, Work::Milling);
    start(&mut state, ClockEventKind::Rain);
    while state.active_event.is_some() {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        assert!(pilot.spaceling.grip(state.arena.world().unwrap()).is_none());
        assert_eq!(pilot.knockdowns, falls);
        assert_eq!(pilot.swim.breath_used, 0);
    }
    for _ in 0..SECOND {
        advance_clock(&mut state);
    }
    let world = state.arena.world().unwrap();
    assert_eq!(workshop(&state).stage, Work::Away);
    assert!(!world.contains_body(spare));
    assert!(world.contains_body(original.deck.timber.body));
    assert!(original.roof.anchored(world));
    (state, original)
}

#[test]
fn stop_when_the_spare_is_gone_and_the_original_is_still_stuck() {
    let (mut state, loft) = abandon_cut();
    wait_for(&mut state, Work::Stopped, 10);
    let world = state.arena.world().unwrap();
    assert!(loft.roof.anchored(world));
    assert!(!loft.deck.anchored(world));
    no_hand_joint(&state);
}

fn leaving_for_log() -> (ClockState, Loft) {
    let (mut state, loft) = log::log_pickup();
    let falls = spaceling(&state).knockdowns;
    wait_for(&mut state, Work::Returning, 10);
    // Land beside the deck and secure it before the trip to the roof.
    let stock = loft.stock_peg();
    assert!(!stock.anchored(state.arena.world().unwrap()));
    wait_for(&mut state, Work::Building, 5);
    let world = state.arena.world().unwrap();
    let suit = spaceling(&state).spaceling.snapshot(world).unwrap();
    assert_eq!(suit.support.unwrap().collider, loft.ground);
    wait_for(&mut state, Work::Returning, 3);
    assert!(stock.anchored(state.arena.world().unwrap()));
    assert!(workshop(&state).landing_log().is_some());
    assert_eq!(spaceling(&state).knockdowns, falls);
    (state, loft)
}

#[test]
fn step_back_off_a_log_with_the_original_roof_and_grip_the_other_end() {
    let (mut state, loft) = leaving_for_log();
    let pilot = spaceling(&state);
    let falls = pilot.knockdowns;
    let Some(BoardWork::FromLog {
        support,
        pull: true,
        ..
    }) = loft.inspect(&pilot.spaceling, state.arena.world().unwrap())
    else {
        panic!("only the near end of the log has room for the pilot")
    };
    let mut lifted = false;
    let mut down = false;
    let mut released = false;
    let mut regripped = false;
    for tick in 0..50 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        assert_ne!(workshop(&state).stage, Work::Milling);
        assert_eq!(pilot.knockdowns, falls);
        let footing = pilot
            .spaceling
            .snapshot(world)
            .unwrap()
            .support
            .map(|s| s.collider);
        if let Some(grip) = pilot.spaceling.grip(world)
            && grip.collider.entity == loft.roof.timber.body.entity
        {
            if !lifted {
                assert!(tick < 3 * SECOND);
                assert!(loft.stock_peg().anchored(world));
                assert_eq!(footing, Some(support));
                lifted = true;
            }
            if !released {
                assert_eq!(grip.side, loft.side);
                down |= footing == Some(loft.ground);
            } else {
                assert_eq!(grip.side, -loft.side);
                regripped = true;
            }
        } else if lifted && !released {
            assert!(down);
            released = true;
        }
        if workshop(&state).stage == Work::Inside {
            break;
        }
    }
    assert!(regripped && loft.intact(state.arena.world().unwrap()));
    stay_through_drain(&mut state, loft);
}

#[test]
fn fly_back_to_the_peg_in_time_to_lift_the_deck_before_rain() {
    let (mut state, loft) = leaving_for_log();
    for _ in 0..25 * SECOND {
        advance_clock(&mut state);
        if loft.roof.anchored(state.arena.world().unwrap()) {
            break;
        }
    }
    assert!(loft.roof.anchored(state.arena.world().unwrap()));
    // Give the pilot eight seconds before the next shower. It
    // must get back down, pull the peg and launch on a full charge.
    let mut landed = false;
    for _ in 0..8 * SECOND {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        let suit = pilot.spaceling.snapshot(world).unwrap();
        if !landed && suit.support.is_some_and(|s| s.collider == loft.ground) {
            assert!(loft.stock_peg().anchored(world));
            assert!(suit.energy > 0.5);
            landed = true;
        }
        if landed && pilot.feet.y > pilot.layout.floor_y + 1. {
            assert!(!loft.stock_peg().anchored(world));
            storage::assert_carrying_deck(&state, loft);
            arrival::finish_in_rain(&mut state, loft);
            return;
        }
    }
    panic!("still waiting for the deck when rain arrived")
}

#[test]
fn leave_the_spare_mid_pull_and_fly_the_original_deck_home() {
    let (mut state, loft) = abandon_cut();
    // Same loss, but the loose original has washed ashore across
    // the bank. Leave the pilot to find it and plan a loaded stop.
    let floor = spaceling(&state).layout.floor_y;
    loose_at(
        &mut state,
        loft.deck.timber.body,
        Vec2::new(-8., floor + 0.07),
    );
    wait_for(&mut state, Work::Returning, 10);
    let plan = workshop(&state).loft().unwrap();
    assert_eq!(plan.roof.timber.body, loft.roof.timber.body);
    assert_eq!(plan.deck.timber.body, loft.deck.timber.body);
    let falls = spaceling(&state).knockdowns;
    let mut airborne = false;
    let mut stopped = false;
    for _ in 0..35 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        assert!(loft.roof.anchored(world));
        assert_ne!(workshop(&state).stage, Work::Milling);
        assert_eq!(pilot.knockdowns, falls);
        if let Some(grip) = pilot.spaceling.grip(world) {
            assert_eq!(grip.collider.entity, loft.deck.timber.body.entity);
            let suit = pilot.spaceling.snapshot(world).unwrap();
            airborne |= !suit.grounded();
            stopped |= airborne && suit.support.is_some_and(|s| s.collider == loft.ground);
        }
        if workshop(&state).stage == Work::Inside {
            break;
        }
    }
    assert!(stopped && loft.intact(state.arena.world().unwrap()));
    stay_through_drain(&mut state, loft);
}

#[test]
fn rain_on_the_way_to_the_log_leaves_a_dry_landing_to_recharge() {
    rain_on_the_way_down(false);
}

#[test]
fn rain_while_stepping_off_the_log_leaves_time_to_land_without_the_load() {
    rain_on_the_way_down(true);
}

fn rain_on_the_way_down(stepping_off: bool) {
    let (mut state, loft) = leaving_for_log();
    let log = workshop(&state).landing_log().unwrap();
    let falls = spaceling(&state).knockdowns;
    let mut descending = false;
    for _ in 0..10 * SECOND {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        let suit = pilot.spaceling.snapshot(world).unwrap();
        let height = pilot.feet.y - pilot.layout.floor_y;
        let on_trip = if stepping_off {
            pilot
                .spaceling
                .grip(world)
                .is_some_and(|g| g.collider.entity == loft.roof.timber.body.entity)
        } else {
            workshop(&state).stage == Work::Returning
        };
        if on_trip && !suit.grounded() && suit.motion.linear_velocity.y < 0. && height < 1.3 {
            descending = true;
            break;
        }
    }
    assert!(descending);
    state.config.rain_amount = ClockRainAmount::Heavy;
    start(&mut state, ClockEventKind::Rain);
    let mut landed = false;
    let mut sheltered = false;
    while state.active_event.is_some() {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        let suit = pilot.spaceling.snapshot(world).unwrap();
        assert!(pilot.spaceling.grip(world).is_none());
        assert_eq!(pilot.knockdowns, falls);
        assert_eq!(pilot.swim.breath_used, 0);
        assert!(suit.energy > 0.);
        if !landed && let Some(contact) = suit.support {
            if stepping_off {
                // Rain can replace the slab with a moving drain panel.
                assert!(state.stranded_view().floor_surface(contact.collider));
                assert!(pilot.feet.y < pilot.layout.floor_y + 0.05);
            } else {
                assert_eq!(contact.collider, log);
            }
            landed = true;
        }
        sheltered |= pilot.phase == Phase::Sheltering;
    }
    assert!(landed && sheltered);
}

#[test]
fn a_fast_dive_to_the_bank_leaves_only_the_lower_digits_in_reach() {
    let (mut state, _) = log::log_pickup();
    wait_for(&mut state, Work::Returning, 10);
    let falls = spaceling(&state).knockdowns;
    // While the bank is still a long way below, the pilot has room
    // to turn back up. Most of the pack is still charged.
    for _ in 0..10 * SECOND {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        let suit = pilot.spaceling.snapshot(world).unwrap();
        if suit.motion.linear_velocity.y < -25. {
            assert!(suit.energy > 0.8 && pilot.feet.y > pilot.layout.floor_y + 20.);
            assert_eq!(workshop(&state).stage, Work::Returning);
            state.config.rain_amount = ClockRainAmount::Heavy;
            start(&mut state, ClockEventKind::Rain);
            break;
        }
    }
    assert!(state.active_event.is_some());
    for _ in 0..10 * SECOND {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        assert_eq!(pilot.knockdowns, falls);
        assert!(pilot.spaceling.energy() > flight::RESERVE);
        if pilot.phase == Phase::Sheltering {
            return;
        }
    }
    panic!("the pilot never reached a sheltered digit");
}

#[test]
fn another_flood_during_the_climb_spares_the_deck_and_both_boards_come_home() {
    let (mut state, loft) = leaving_for_log();
    let falls = spaceling(&state).knockdowns;
    for _ in 0..20 * SECOND {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        if pilot.feet.y > pilot.layout.floor_y + 7.
            && let Some(grip) = pilot.spaceling.grip(world)
        {
            assert_eq!(grip.collider.entity, loft.roof.timber.body.entity);
            assert!(loft.stock_peg().anchored(world));
            start(&mut state, ClockEventKind::Rain);
            break;
        }
    }
    assert!(state.active_event.is_some());
    while state.active_event.is_some() {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        assert!(pilot.spaceling.grip(world).is_none());
        assert!(pilot.spaceling.energy() > 0.);
        assert_eq!(pilot.swim.breath_used, 0);
        assert!(world.contains_body(loft.deck.timber.body));
    }
    wait_for(&mut state, Work::Inside, 50);
    assert_eq!(spaceling(&state).knockdowns, falls);
    assert!(loft.intact(state.arena.world().unwrap()));
    stay_through_drain(&mut state, loft);
}

#[test]
fn brake_for_the_panel_before_the_empty_return_uses_the_last_of_the_pack() {
    // This time a heavy flood catches the empty return flight.
    let state = empty_return(8.8, ClockRainAmount::Heavy);
    let stop = recharge_before_cover(state).expect("a short stop on a drain panel");
    assert!(
        stop.from_deck > 3.,
        "braked {} m from the deck",
        stop.from_deck
    );
    assert!(stop.gained > JUMP_TAKEOFF_ENERGY);
}
