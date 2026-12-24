//! Follow the two original boards through another interruption. The
//! deck stays loose until the pilot comes back to drive its peg.
use super::*;

pub(super) fn loose_on_ledge(world: &PhysicsWorld, loft: Loft) -> bool {
    let deck = loft.deck.timber.body;
    let solid = ColliderId::new(deck.entity, ColliderRole::PRIMARY, 0);
    world.joints_on(deck).next().is_none()
        && world
            .surface_contacts(solid)
            .any(|c| c.collider == loft.deck.support && c.normal.y > 0.99)
}

fn storing(at: Waypoint) -> (ClockState, Loft) {
    let mut state = straddling_roof();
    let loft = workshop(&state).loft().unwrap();
    follow_load(&mut state, loft, Deck, at);
    assert!(!loft.roof.anchored(state.arena.world().unwrap()));
    (state, loft)
}

pub(super) fn assert_carrying_deck(state: &ClockState, loft: Loft) {
    let pilot = spaceling(state);
    let world = state.arena.world().unwrap();
    assert!(!pilot.spaceling.snapshot(world).unwrap().grounded());
    assert_eq!(
        pilot.spaceling.grip(world).unwrap().collider.entity,
        loft.deck.timber.body.entity
    );
}

// Both flights start with the same loose roof and the same load.
// The first rain sample finishes on the next tick.
fn rain_during_takeoff(amount: ClockRainAmount) -> (ClockState, Loft) {
    let (mut state, loft) = storing(Climbing(0.3));
    let falls = spaceling(&state).knockdowns;
    assert!(spaceling(&state).spaceling.energy() > 0.75);
    assert_carrying_deck(&state, loft);
    state.config.rain_amount = amount;
    start(&mut state, ClockEventKind::Rain);
    for _ in 1..SECOND / 2 {
        advance_clock(&mut state);
        assert_carrying_deck(&state, loft);
        assert_eq!(spaceling(&state).knockdowns, falls);
    }
    (state, loft)
}

#[test]
fn take_the_deck_to_the_lower_branch_when_light_rain_catches_takeoff() {
    let (mut state, loft) = rain_during_takeoff(ClockRainAmount::Light);
    weather_and_finish(&mut state, loft);
}

#[test]
fn drop_the_deck_and_fly_straight_to_cover_when_the_same_lift_meets_a_flood() {
    let (mut state, loft) = rain_during_takeoff(ClockRainAmount::Heavy);
    assert!(!stop_on_branch_empty_handed(&mut state, loft, 10 * SECOND));
}

#[test]
fn drop_the_board_if_carrying_it_would_spend_the_landing_reserve() {
    let (mut state, loft) = storing(Approaching(22.));
    // Same position and load as the successful diversion below.
    // With half a charge left the pilot can still land alone.
    assert!(spaceling_mut(&mut state).spaceling.set_energy(0.5));
    start(&mut state, ClockEventKind::Rain);
    assert!(stop_on_branch_empty_handed(&mut state, loft, 15 * SECOND));
}

fn stop_on_branch_empty_handed(state: &mut ClockState, loft: Loft, limit: u64) -> bool {
    assert_carrying_deck(state, loft);
    let falls = spaceling(state).knockdowns;
    let mut landed = false;
    for _ in 0..limit {
        advance_clock(state);
        let pilot = spaceling(state);
        let world = state.arena.world().unwrap();
        assert!(pilot.spaceling.grip(world).is_none());
        assert_eq!(pilot.knockdowns, falls);
        assert_eq!(pilot.swim.breath_used, 0);
        let suit = pilot.spaceling.snapshot(world).unwrap();
        landed |= suit
            .support
            .is_some_and(|s| s.collider == loft.deck.support);
        if pilot.phase == Phase::Sheltering {
            return landed;
        }
    }
    panic!("did not reach cover");
}

#[test]
fn a_diversion_to_recharge_finishes_lowering_the_load_before_taking_cover() {
    let (mut state, loft) = storing(Approaching(22.));
    assert_carrying_deck(&state, loft);
    assert!(spaceling(&state).spaceling.energy() < 0.75);
    start(&mut state, ClockEventKind::Rain);
    weather_and_finish(&mut state, loft);
}

#[test]
fn recharge_on_the_dry_branch_when_the_flood_exceeds_the_previous_high_water() {
    let (mut state, loft) = storing(Approaching(22.));
    let falls = spaceling(&state).knockdowns;
    state.config.rain_amount = ClockRainAmount::Heavy;
    start(&mut state, ClockEventKind::Rain);
    let mut landed_low = false;
    let mut recharged = false;
    for _ in 0..13 * SECOND {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        let suit = pilot.spaceling.snapshot(world).unwrap();
        assert_eq!(pilot.knockdowns, falls);
        assert_eq!(pilot.swim.breath_used, 0);
        assert_ne!(pilot.phase, Phase::BeamedUp);
        if suit
            .support
            .is_some_and(|s| s.collider == loft.deck.support)
        {
            let Some(ActiveEvent::Rain(rain)) = &state.active_event else {
                panic!("expected rising water");
            };
            assert!(WaterWorld::sample_pools(rain.floor_pools(), pilot.feet).is_none());
            landed_low |= suit.energy < 0.4;
            recharged |= landed_low && suit.energy > 0.75;
        }
        if pilot.phase == Phase::Flying {
            assert!(recharged, "left the branch with too little charge");
        }
        if pilot.phase == Phase::Sheltering {
            assert!(recharged && suit.grounded());
            return;
        }
    }
    panic!("did not reach cover");
}

#[test]
fn hop_over_the_unpinned_roof_then_come_back_to_fasten_both_boards() {
    // Wait for the hand to let go after pulling the overhang
    // inwards, before either peg has been driven.
    let mut state = straddling_roof();
    let loft = workshop(&state).loft().unwrap();
    let mut pulled = false;
    for _ in 0..30 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let grip = spaceling(&state).spaceling.grip(world);
        if grip.is_some_and(|g| g.collider.entity == loft.roof.timber.body.entity) {
            pulled = true;
        } else if pulled && grip.is_none() {
            break;
        }
    }
    assert!(pulled);
    let pilot = spaceling(&state);
    let world = state.arena.world().unwrap();
    assert!(pilot.spaceling.grip(world).is_none());
    assert!(loose_on_ledge(world, loft));
    let suit = pilot.spaceling.snapshot(world).unwrap();
    assert_eq!(suit.support.unwrap().collider, loft.roof.support);
    assert!(pilot.feet.x < world.motion(loft.roof.timber.body).unwrap().position.x);
    start(&mut state, ClockEventKind::Rain);
    let clearance = weather_and_finish(&mut state, loft);
    assert!(
        (0.35..0.7).contains(&clearance),
        "boot clearance {clearance}"
    );
}

fn weather_and_finish(state: &mut ClockState, loft: Loft) -> f32 {
    let deck = loft.deck.timber.body;
    let roof = loft.roof.timber.body;
    let pilot = spaceling(state);
    let falls = pilot.knockdowns;
    let height = pilot.feet.y;
    let carrying = pilot.spaceling.grip(state.arena.world().unwrap()).is_some();
    assert!(!loft.roof.anchored(state.arena.world().unwrap()));
    let mut settled = !carrying;
    let mut covered = false;
    let mut clearance = 0_f32;
    for t in 0.. {
        advance_clock(state);
        let pilot = spaceling(state);
        let world = state.arena.world().unwrap();
        assert_eq!(pilot.knockdowns, falls);
        assert_eq!(pilot.swim.breath_used, 0);
        assert!(world.joints_on(roof).next().is_none());
        if let Some(grip) = pilot.spaceling.grip(world) {
            assert!(!settled);
            assert_eq!(grip.collider.entity, deck.entity);
            assert_eq!(workshop(state).stage, Work::Evacuating);
        } else {
            assert!(!carrying || t > SECOND);
        }
        if settled {
            assert!(loose_on_ledge(world, loft));
        } else {
            settled = loose_on_ledge(world, loft);
            assert!(settled || t < 5 * SECOND);
        }
        if t < SECOND {
            clearance = clearance.max(pilot.feet.y - height);
        }
        covered |= pilot.phase == Phase::Sheltering;
        assert!(covered || t < crate::rain::RAINING_TICKS);
        if state.active_event.is_none() {
            break;
        }
    }
    assert!(settled && covered);
    assert_eq!(workshop(state).stage, Work::Away);
    let mut pegged_roof = false;
    for _ in 0..30 * SECOND {
        advance_clock(state);
        let world = state.arena.world().unwrap();
        assert_eq!(spaceling(state).knockdowns, falls);
        if loft.deck.anchored(world) {
            assert!(pegged_roof);
        } else {
            pegged_roof |= loft.roof.anchored(world);
        }
        if workshop(state).stage == Work::Inside {
            break;
        }
    }
    assert_eq!(workshop(state).stage, Work::Inside);
    assert!(loft.intact(state.arena.world().unwrap()));
    stay_through_drain(state, loft);
    clearance
}
