//! The second drain leaves the pegged deck close enough to fetch.
//! The roof washes much farther. Follow the grip through both flights.
use super::*;

// The pilot finishes the peg as the second storm arrives. The same
// deck stays close to the tree while the loose roof washes much farther.
pub(super) fn second_drain() -> (ClockState, Loft) {
    let (mut state, loft) = stock::lining_up_at_the_bank();
    let falls = spaceling(&state).knockdowns;
    start(&mut state, ClockEventKind::Rain);
    wait_for(&mut state, Work::Away, 4);
    assert!(loft.stock_peg().anchored(state.arena.world().unwrap()));
    while state.event_kind().is_some() {
        advance_clock(&mut state);
    }
    // Let the wood settle back onto the slab before the next survey.
    for _ in 0..SECOND {
        advance_clock(&mut state);
    }
    let world = state.arena.world().unwrap();
    assert_eq!(workshop(&state).stage, Work::Away);
    assert!(world.contains_body(loft.deck.timber.body));
    assert_eq!(spaceling(&state).knockdowns, falls);
    no_hand_joint(&state);
    (state, loft)
}

pub(super) fn lay_on(state: &mut ClockState, wood: BodyId, base: BodyId, offset: f32) {
    let world = state.arena.world().unwrap();
    let (a, b) = world.body_solid_bounds(base).unwrap();
    let center = Vec2::new((a.x + b.x) * 0.5 + offset, b.y + 0.06);
    loose_at(state, wood, center);
}

pub(super) fn distant_roof() -> (ClockState, Loft) {
    let (mut state, loft) = second_drain();
    wait_for(&mut state, Work::Returning, 6);
    check_distance(&state, loft);
    (state, loft)
}

// Take the same two loose boards after the drain and let the roof
// settle onto a grounded log, with room for the pilot to stand on it.
pub(super) fn on_log(offset: f32) -> (ClockState, Loft) {
    let (mut state, loft) = second_drain();
    let log = bank_logs(&state)[0];
    lay_on(&mut state, loft.roof.timber.body, log, offset);
    wait_for(&mut state, Work::Returning, 6);
    check_distance(&state, loft);
    (state, loft)
}

fn check_distance(state: &ClockState, loft: Loft) {
    let world = state.arena.world().unwrap();
    let roof = world.motion(loft.roof.timber.body).unwrap().position;
    let branch = world
        .motion(world.collider_body(loft.roof.support).unwrap())
        .unwrap();
    assert!((roof.x - branch.position.x).abs() > 40.);
}

fn holds_roof(state: &ClockState, loft: Loft) -> bool {
    spaceling(state)
        .spaceling
        .grip(state.arena.world().unwrap())
        .is_some_and(|g| g.collider.entity == loft.roof.timber.body.entity)
}

#[test]
fn lift_the_roof_from_the_stack_then_return_for_the_original_deck() {
    let (mut state, loft) = second_drain();
    lay_on(&mut state, loft.roof.timber.body, loft.deck.timber.body, 0.);
    wait_for(&mut state, Work::Returning, 6);
    let falls = spaceling(&state).knockdowns;
    let world = state.arena.world().unwrap();
    let deck = loft.deck.timber.body;
    let roof = loft.roof.timber.body;
    let base = world.motion(deck).unwrap().position;
    let solid = ColliderId::new(roof.entity, ColliderRole::PRIMARY, 0);
    assert!(
        world
            .surface_contacts(solid)
            .any(|c| c.collider.entity == deck.entity && c.normal.y > 0.99)
    );
    assert!(matches!(
        loft.inspect(&spaceling(&state).spaceling, world),
        Some(BoardWork::Fetch(_))
    ));
    let mut lifted = false;
    for _ in 0..30 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let pilot = &spaceling(&state).spaceling;
        assert_ne!(workshop(&state).stage, Work::Milling);
        if !loft.roof.anchored(world) {
            assert!(world.motion(deck).unwrap().position.distance_to(base) < 0.02);
        }
        if let Some(grip) = pilot.grip(world) {
            if grip.collider.entity == deck.entity {
                assert!(lifted && loft.roof.anchored(world));
                break;
            }
            assert_eq!(grip.collider.entity, roof.entity);
            if !lifted {
                assert_eq!(
                    pilot.snapshot(world).unwrap().support.unwrap().collider,
                    loft.ground
                );
                lifted = true;
            }
        }
    }
    let world = state.arena.world().unwrap();
    assert_eq!(
        spaceling(&state)
            .spaceling
            .grip(world)
            .unwrap()
            .collider
            .entity,
        deck.entity
    );
    wait_for(&mut state, Work::Inside, 15);
    assert!(loft.intact(state.arena.world().unwrap()));
    assert_eq!(spaceling(&state).knockdowns, falls);
    stay_through_drain(&mut state, loft);
}

#[test]
fn launch_from_a_grounded_log_and_recharge_without_releasing_the_roof() {
    let (mut state, loft) = on_log(-0.2);
    let stock = workshop(&state).stand.unwrap().timber.body;
    let world = state.arena.world().unwrap();
    let pilot = spaceling(&state);
    let Some(BoardWork::FromLog { support, .. }) = loft.inspect(&pilot.spaceling, world) else {
        panic!("the roof should be on a grounded log")
    };
    assert_ne!(loft.ground, support);
    assert!(
        world
            .surface_contacts(support)
            .any(|c| c.collider == loft.ground)
    );
    let falls = pilot.knockdowns;
    let mut lifted = false;
    let mut landed = false;
    let mut charging = 0;
    let mut left_bank = false;
    for _ in 0..30 * SECOND {
        advance_clock(&mut state);
        assert_ne!(workshop(&state).stage, Work::Milling);
        let world = state.arena.world().unwrap();
        let suit = spaceling(&state).spaceling.snapshot(world).unwrap();
        if !lifted && holds_roof(&state, loft) {
            assert_eq!(suit.support.unwrap().collider, support);
            lifted = true;
        }
        if !lifted {
            continue;
        }
        assert!(holds_roof(&state, loft));
        if suit.support.is_some_and(|s| s.collider == loft.ground) {
            if !landed {
                assert!(suit.energy < 0.5);
                landed = true;
            }
            charging += 1;
        } else if landed {
            assert!(!suit.grounded());
            assert!(suit.energy > 0.85);
            left_bank = true;
            break;
        }
    }
    assert!(left_bank && charging > 2 * SECOND);
    wait_for(&mut state, Work::Inside, 35);
    assert_eq!(workshop(&state).stand.unwrap().timber.body, stock);
    assert!(loft.intact(state.arena.world().unwrap()));
    assert_eq!(spaceling(&state).knockdowns, falls);
    stay_through_drain(&mut state, loft);
}

#[test]
fn rain_with_too_little_charge_to_divert_calls_for_an_early_landing() {
    let (mut state, loft) = distant_roof();
    let falls = spaceling(&state).knockdowns;
    for _ in 0..20 * SECOND {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        // Just enough to start a diversion, but a direct climb
        // from here used the last of the charge before touchdown.
        if holds_roof(&state, loft)
            && pilot.feet.y > pilot.layout.floor_y + 1.
            && pilot.spaceling.energy() <= 0.70
        {
            break;
        }
    }
    let pilot = spaceling(&state);
    let from = pilot.feet.x;
    let suit = pilot
        .spaceling
        .snapshot(state.arena.world().unwrap())
        .unwrap();
    assert!(!suit.grounded() && holds_roof(&state, loft));
    assert!((0.68..=0.70).contains(&suit.energy));
    state.config.rain_amount = ClockRainAmount::Heavy;
    start(&mut state, ClockEventKind::Rain);
    let mut down = false;
    let mut sheltered = false;
    while state.active_event.is_some() {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        assert_eq!(pilot.knockdowns, falls);
        assert_eq!(pilot.swim.breath_used, 0);
        if !down && !holds_roof(&state, loft) {
            let world = state.arena.world().unwrap();
            assert!(pilot.spaceling.snapshot(world).unwrap().grounded());
            // The normal recharge stop is more than twenty metres
            // ahead. The pilot brakes just beyond the intervening log.
            assert!((3.0..8.0).contains(&(from - pilot.feet.x)));
            down = true;
        }
        if down {
            assert!(!holds_roof(&state, loft));
        }
        sheltered |= pilot.phase == Phase::Sheltering;
    }
    assert!(down && sheltered);
}

#[test]
fn brake_on_the_new_drain_panel_before_the_flood_catches_the_loaded_flight() {
    let (mut state, loft) = distant_roof();
    let falls = spaceling(&state).knockdowns;
    // A flood replaces the bank with moving panels while the
    // pilot is carrying the roof to a distant recharge stop.
    for _ in 0..20 * SECOND {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        if holds_roof(&state, loft)
            && pilot.feet.y > pilot.layout.floor_y + 1.
            && pilot.spaceling.energy() <= 0.67
        {
            break;
        }
    }
    let world = state.arena.world().unwrap();
    let pilot = spaceling(&state);
    let from = pilot.feet.x;
    assert!(holds_roof(&state, loft));
    assert!(!pilot.spaceling.snapshot(world).unwrap().grounded());
    let slab = world.collider_body(loft.ground).unwrap();
    assert_eq!(world.body_kind(slab), Some(BodyKind::Fixed));

    state.config.rain_amount = ClockRainAmount::Heavy;
    start(&mut state, ClockEventKind::Rain);
    let mut down = false;
    let mut sheltered = false;
    while state.active_event.is_some() {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        assert_eq!(pilot.knockdowns, falls);
        assert_ne!(pilot.phase, Phase::Swimming);
        assert!(pilot.spaceling.energy() > 0.);
        if !down && !holds_roof(&state, loft) {
            let world = state.arena.world().unwrap();
            let suit = pilot.spaceling.snapshot(world).unwrap();
            let support = suit.support.unwrap().collider;
            // Without an anchored board the panel can reuse the
            // slab's ID. Check what now bears the pilot's weight.
            assert!(state.stranded_view().floor_surface(support));
            let panel = world.collider_body(support).unwrap();
            assert_eq!(world.body_kind(panel), Some(BodyKind::KinematicPosition));
            // The first clear panel leaves time for a recharge
            // and an empty climb to the digit.
            assert!((2.0..4.0).contains(&(from - pilot.feet.x)));
            assert!(suit.energy > 0.5);
            down = true;
        }
        sheltered |= pilot.phase == Phase::Sheltering;
    }
    assert!(down && sheltered);
}

fn roof_branch_distance(state: &ClockState, loft: Loft) -> f32 {
    let world = state.arena.world().unwrap();
    let branch = world.collider_body(loft.roof.support).unwrap();
    let centre = world.motion(branch).unwrap().position;
    let (top, _) = world
        .nearest_boundary_point(loft.roof.support, centre + Vec2::Y)
        .unwrap();
    let suit = spaceling(state).spaceling.snapshot(world).unwrap();
    (top.x - suit.motion.position.x).abs()
}

#[test]
fn rain_on_final_approach_leaves_time_to_set_the_roof_down_clear_of_the_boots() {
    let (mut state, loft) = distant_roof();
    let falls = spaceling(&state).knockdowns;
    for _ in 0..30 * SECOND {
        advance_clock(&mut state);
        if holds_roof(&state, loft) && roof_branch_distance(&state, loft) < 1.45 {
            break;
        }
    }
    assert_eq!(spaceling(&state).knockdowns, falls);
    assert!((1.0..1.45).contains(&roof_branch_distance(&state, loft)));
    assert!(spaceling(&state).spaceling.energy() < 0.5);
    land_with_roof(&mut state, loft, ClockRainAmount::Heavy);
}

#[test]
fn one_tick_past_the_straddling_roof_the_pilot_can_lower_it_onto_one_branch() {
    let mut state = outbound(Roof, Approaching(2.2));
    let loft = workshop(&state).loft().unwrap();
    // The suit crosses into the last two metres on the first wet tick.
    for _ in 0..SECOND {
        let world = state.arena.world().unwrap();
        let suit = spaceling(&state).spaceling.snapshot(world).unwrap();
        if roof_branch_distance(&state, loft) <= 2. + suit.motion.linear_velocity.x.abs() * DT {
            break;
        }
        advance_clock(&mut state);
    }
    assert!(roof_branch_distance(&state, loft) > 2.);
    land_with_roof(&mut state, loft, ClockRainAmount::Light);
    // The roof still needs fastening, but no longer needs pulling
    // across from the next branch on the return visit.
    assert!(!loft.roof.anchored(state.arena.world().unwrap()));
    for _ in 0..35 * SECOND {
        advance_clock(&mut state);
        assert!(!holds_roof(&state, loft));
        if workshop(&state).stage == Work::Inside {
            assert!(loft.intact(state.arena.world().unwrap()));
            return;
        }
    }
    panic!("the pilot never finished the house")
}

fn land_with_roof(state: &mut ClockState, loft: Loft, amount: ClockRainAmount) {
    assert!(holds_roof(state, loft));
    let falls = spaceling(state).knockdowns;
    state.config.rain_amount = amount;
    start(state, ClockEventKind::Rain);
    advance_clock(state);
    assert!(holds_roof(state, loft));
    assert!(roof_branch_distance(state, loft) < 2.);
    let mut released = false;
    let mut sheltered = false;
    loop {
        let pilot = spaceling(state);
        assert_eq!(pilot.knockdowns, falls);
        assert_eq!(pilot.swim.breath_used, 0);
        assert!(pilot.spaceling.energy() > 0.);
        if !released && !holds_roof(state, loft) {
            assert!(roof_branch_distance(state, loft) < 0.5);
            released = true;
        }
        if pilot.phase == Phase::Sheltering {
            assert!(released);
            sheltered = true;
        }
        if state.active_event.is_none() {
            break;
        }
        advance_clock(state);
    }
    assert!(sheltered);
}
