//! A roof that is already pegged gives an airborne pilot a way
//! to finish the job during rain. Follow the load all the way in.
use super::*;
use storage::{assert_carrying_deck, loose_on_ledge};

#[test]
fn keep_the_uphill_end_of_the_deck_under_the_roof_after_a_long_flight() {
    // After a long crossing, drops landing on the uphill edge
    // of the deck can run downhill into the boots.
    let (mut state, loft) = crossing::distant_roof();
    wait_for(&mut state, Work::Inside, 60);
    assert_eq!(workshop(&state).stage, Work::Inside);
    let world = state.arena.world().unwrap();
    let deck = world.motion(loft.deck.timber.body).unwrap().position;
    let roof = world.motion(loft.roof.timber.body).unwrap().position;
    assert!(deck.x > roof.x);
    check_dry_shower(&mut state, loft);
}

#[test]
fn keep_aiming_under_the_roof_when_rain_catches_the_last_metre() {
    let (mut state, loft) = stock::lifting_deck();
    follow_load(&mut state, loft, Deck, Approaching(0.9));
    assert_carrying_deck(&state, loft);
    let world = state.arena.world().unwrap();
    let roof = world.motion(loft.roof.timber.body).unwrap().position;
    assert!((roof.x - spaceling(&state).feet.x).abs() < 1.);
    let falls = spaceling(&state).knockdowns;
    start(&mut state, ClockEventKind::Rain);
    wait_for(&mut state, Work::Inside, 3);
    assert_eq!(spaceling(&state).knockdowns, falls);
    let before = spaceling(&state).feet;
    check_dry_deck(&mut state, loft, before);
}

#[test]
fn come_home_when_a_log_washes_over_the_last_takeoff_spot() {
    let mut state = home();
    let loft = workshop(&state).loft().unwrap();
    let old = workshop(&state).house_exit().unwrap();
    let falls = spaceling(&state).knockdowns;

    leave_until_the_bank_drains(&mut state, ClockRainAmount::Medium);
    let floor = spaceling(&state).layout.floor_y;
    let log = bank_logs(&state)[0];
    loose_at(&mut state, log, Vec2::new(old, floor + 0.26));
    wait_for(&mut state, Work::Returning, 10);
    let pilot = spaceling(&state);
    let world = state.arena.world().unwrap();
    assert!(loft.intact(world));
    assert!(pilot.ground(world, state.stranded_view(), old).is_none());
    let logs = state.grove.iter().flat_map(|g| g.loose_segments(world));
    assert!(
        logs.filter_map(|log| world.body_solid_bounds(log))
            .any(|(lo, hi)| {
                (lo.x..=hi.x).contains(&old)
                    && lo.y < pilot.layout.floor_y + 0.05
                    && hi.y > pilot.layout.floor_y + 0.05
            })
    );

    let detour = touch_down_and_climb_home(&mut state, loft);
    assert!((detour - old).abs() > 1.);
    assert_eq!(spaceling(&state).knockdowns, falls);

    // The next flood clears the old spot. Check that the temporary
    // landing did not replace it in memory.
    assert_eq!(workshop(&state).house_exit(), Some(old));
    leave_until_the_bank_drains(&mut state, ClockRainAmount::Heavy);
    wait_for(&mut state, Work::Returning, 10);
    let direct = touch_down_and_climb_home(&mut state, loft);
    assert!((direct - old).abs() < 0.1);
    assert_eq!(spaceling(&state).knockdowns, falls);
}

fn leave_until_the_bank_drains(state: &mut ClockState, amount: ClockRainAmount) {
    assert_eq!(workshop(state).stage, Work::Inside);
    state.config.rain_amount = amount;
    start(state, ClockEventKind::Rain);
    wait_for(state, Work::Away, 10);
    while state.active_event.is_some() {
        advance_clock(state);
    }
    for _ in 0..SECOND {
        advance_clock(state);
    }
    assert_eq!(workshop(state).stage, Work::Away);
}

fn touch_down_and_climb_home(state: &mut ClockState, loft: Loft) -> f32 {
    let Place::Floor(target) = spaceling(state).place else {
        panic!("expected a landing on the bank");
    };
    let mut landed = false;
    for _ in 0..15 * SECOND {
        advance_clock(state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(state);
        assert!(loft.intact(world));
        let suit = pilot.spaceling.snapshot(world).unwrap();
        if let Some(footing) = suit.support
            && state.stranded_view().floor_surface(footing.collider)
        {
            assert!((pilot.feet.x - target.x).abs() < 0.1);
            landed = true;
        }
        if workshop(state).stage == Work::Inside {
            assert!(landed);
            assert_eq!(
                suit.support.unwrap().collider.entity,
                loft.deck.timber.body.entity
            );
            return target.x;
        }
    }
    panic!("the pilot did not return to its deck");
}

#[test]
fn carry_the_original_deck_onto_the_short_landing_and_stay_for_the_first_rain() {
    let mut state = outbound(Deck, Approaching(3.8));
    let loft = workshop(&state).loft().unwrap();
    assert_carrying_deck(&state, loft);
    let pilot = spaceling(&state);
    let world = state.arena.world().unwrap();
    assert!(loft.roof.anchored(world));
    let roof = world.motion(loft.roof.timber.body).unwrap().position;
    assert!((roof.x - pilot.feet.x).abs() < 4.);
    state.config.rain_amount = ClockRainAmount::Light;
    finish_in_rain(&mut state, loft);
}

#[test]
fn a_low_charge_crossing_can_end_at_home_under_the_pegged_roof() {
    // The first flood sweeps both boards down the bank. Catch the
    // second crossing while the load is still far from the tree.
    let (mut state, loft) = stock::lifting_deck();
    for _ in 0..5 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let roof = world.motion(loft.roof.timber.body).unwrap().position;
        if (roof.x - spaceling(&state).feet.x).abs() < 21.5 {
            break;
        }
    }
    assert_carrying_deck(&state, loft);
    let pilot = spaceling(&state);
    let world = state.arena.world().unwrap();
    let roof = world.motion(loft.roof.timber.body).unwrap().position;
    assert!(loft.roof.anchored(world));
    assert!((roof.x - pilot.feet.x).abs() > 20.);
    assert!(pilot.spaceling.energy() < 0.75);
    finish_in_rain(&mut state, loft);
}

#[test]
fn move_in_with_the_last_spare_before_the_rain_stops() {
    let (mut state, plan) = carrying_the_last_spare();
    let remainder = workshop(&state).stand.unwrap().timber.body;
    finish_in_rain(&mut state, plan);
    assert_eq!(workshop(&state).stand.unwrap().timber.body, remainder);
}

#[test]
fn rain_halfway_through_the_last_press_does_not_cost_the_pilot_its_progress() {
    let mut state = straddling_roof();
    let loft = workshop(&state).loft().unwrap();
    let mut pressing = 0;
    for _ in 0..35 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        let suit = pilot.spaceling.snapshot(world).unwrap();
        if pilot.hand().is_some()
            && pilot.spaceling.grip(world).is_none()
            && suit
                .support
                .is_some_and(|s| s.collider == loft.deck.support)
            && loft.roof.anchored(world)
        {
            pressing += 1;
            if pressing == SECOND / 2 {
                break;
            }
        } else {
            pressing = 0;
        }
    }
    assert_eq!(pressing, SECOND / 2);
    assert!(loose_on_ledge(state.arena.world().unwrap(), loft));
    start(&mut state, ClockEventKind::Rain);
    for tick in 1..=SECOND / 2 {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        assert!(pilot.spaceling.grip(world).is_none());
        assert_eq!(loft.intact(world), tick == SECOND / 2);
        let suit = pilot.spaceling.snapshot(world).unwrap();
        assert_eq!(suit.support.unwrap().collider, loft.deck.support);
    }
    wait_for(&mut state, Work::Inside, 2);
    assert!(matches!(state.active_event, Some(ActiveEvent::Rain(_))));
}

fn rising_with_deck() -> (ClockState, Loft) {
    take_off(3.)
}

fn take_off(rise: f32) -> (ClockState, Loft) {
    let (mut state, loft) = stock::lifting_deck();
    let bank = spaceling(&state).feet.y;
    for _ in 0..2 * SECOND {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        if pilot.feet.y > bank + rise {
            assert_carrying_deck(&state, loft);
            assert!(pilot.spaceling.energy() > 0.75);
            return (state, loft);
        }
    }
    panic!("did not take off with the deck")
}

#[test]
fn caught_in_the_first_swing_of_a_long_crossing_fly_straight_home() {
    let (mut state, loft) = rising_with_deck();
    finish_in_rain(&mut state, loft);
}

fn arrive(state: &mut ClockState, loft: Loft) {
    let falls = spaceling(state).knockdowns;
    start(state, ClockEventKind::Rain);
    let mut released = false;
    let mut settled = false;
    let mut pinned = false;
    for t in 0..7 * SECOND {
        advance_clock(state);
        let pilot = spaceling(state);
        let world = state.arena.world().unwrap();
        let suit = pilot.spaceling.snapshot(world).unwrap();
        assert_eq!(pilot.knockdowns, falls);
        assert_eq!(pilot.swim.breath_used, 0);
        assert!(loft.roof.anchored(world));
        assert_ne!(pilot.phase, Phase::BeamedUp);
        if let Some(grip) = pilot.spaceling.grip(world) {
            assert!(!released);
            assert_eq!(grip.collider.entity, loft.deck.timber.body.entity);
            assert_eq!(workshop(state).stage, Work::Evacuating);
        } else {
            assert!(t > SECOND);
            released = true;
        }
        if loft.deck.anchored(world) {
            assert!(released && settled);
            if !pinned {
                assert_eq!(suit.support.unwrap().collider, loft.deck.support);
                pinned = true;
            }
        } else {
            assert!(!pinned);
            settled |= loose_on_ledge(world, loft);
        }
        if workshop(state).stage == Work::Inside {
            assert!(pinned && loft.intact(world));
            assert_eq!(
                suit.support.unwrap().collider.entity,
                loft.deck.timber.body.entity
            );
            return;
        }
    }
    panic!("did not get inside during the shower")
}

pub(super) fn finish_in_rain(state: &mut ClockState, loft: Loft) {
    let falls = spaceling(state).knockdowns;
    arrive(state, loft);
    while state.active_event.is_some() {
        advance_clock(state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(state);
        assert_eq!(workshop(state).stage, Work::Inside);
        assert_eq!(pilot.knockdowns, falls);
        assert_eq!(pilot.swim.breath_used, 0);
        assert!(loft.intact(world));
        assert_eq!(
            pilot
                .spaceling
                .snapshot(world)
                .unwrap()
                .support
                .unwrap()
                .collider
                .entity,
            loft.deck.timber.body.entity
        );
    }
    stay_through_drain(state, loft);
}

#[test]
fn wait_under_the_low_beam_instead_of_walking_into_the_surge_on_a_full_charge() {
    let (state, loft) = take_off(4.4);
    leave_and_return(state, loft, true);
}

#[test]
fn leave_before_full_charge_if_the_water_is_already_at_the_exit() {
    let (state, loft) = take_off(0.05);
    leave_and_return(state, loft, false);
}

fn leave_and_return(mut state: ClockState, loft: Loft, full_charge: bool) {
    let falls = spaceling(&state).knockdowns;
    state.config.rain_amount = ClockRainAmount::Heavy;
    arrive(&mut state, loft);
    assert!(spaceling(&state).spaceling.energy() < 0.9);
    let mut leaving = false;
    let mut covered = false;
    let mut charged_inside = false;
    let mut wet_boots = 0;
    while state.active_event.is_some() {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        assert!(loft.intact(world));
        assert_eq!(pilot.knockdowns, falls);
        assert_eq!(pilot.swim.breath_used, 0);
        assert_ne!(pilot.phase, Phase::BeamedUp);
        if workshop(&state).stage == Work::Inside {
            charged_inside |= pilot.spaceling.energy() >= 0.99;
        }
        if !leaving && workshop(&state).stage == Work::Evacuating {
            let suit = pilot.spaceling.snapshot(world).unwrap();
            assert_eq!(charged_inside, full_charge);
            assert!(!pilot.control.jump_held);
            assert_eq!(
                suit.support.unwrap().collider.entity,
                loft.deck.timber.body.entity
            );
            leaving = true;
        }
        if workshop(&state).stage == Work::Evacuating {
            let Some(ActiveEvent::Rain(rain)) = &state.active_event else {
                panic!("lost the storm before leaving the deck")
            };
            if WaterWorld::sample_pools(rain.floor_pools(), pilot.feet + Vec2::Y * 0.05).is_some() {
                wet_boots += 1;
            }
        }
        if !covered && pilot.phase == Phase::Sheltering {
            assert!(leaving && pilot.spaceling.energy() > 0.1);
        }
        covered |= pilot.phase == Phase::Sheltering;
    }
    // Let the leading edge skim the boots. A tap would hit the
    // branch above the helmet, spending charge needed for flight.
    assert!(wet_boots <= SECOND / 10);
    assert!(leaving && covered);
    wait_for(&mut state, Work::Inside, 30);
    assert_eq!(spaceling(&state).knockdowns, falls);
    state.config.rain_amount = ClockRainAmount::Light;
    stay_through_drain(&mut state, loft);
}
