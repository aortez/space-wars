//! Arrange a loose board before the pilot returns to inspect it.
//! Use the standing tree, the sawn boards and the fallen logs.
use super::*;

#[test]
fn a_deck_that_topples_across_a_second_branch_needs_another_grip() {
    let mut state = caught_deck(0., Rest::Upright);
    let loft = workshop(&state).loft().unwrap();
    let floor = loft.deck;
    let world = state.arena.world().unwrap();
    let falls = spaceling(&state).knockdowns;
    // This lower bearing caught the board on end.
    let (low, high) = world.body_solid_bounds(floor.timber.body).unwrap();
    assert!(high.y - low.y > 0.45 && high.x - low.x < 0.10);
    let solid = ColliderId::new(floor.timber.body.entity, ColliderRole::PRIMARY, 0);
    let mut across = false;
    let mut recovered = false;
    for _ in 0..25 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        assert!(loft.roof.anchored(world));
        assert_eq!(pilot.knockdowns, falls);
        let mut here = false;
        let mut next = false;
        for c in world.surface_contacts(solid).filter(|c| c.normal.y > 0.99) {
            here |= c.collider == floor.support;
            next |= c.collider != floor.support
                && state.grove.iter().any(|tree| tree.bears(world, c.collider));
        }
        if here && next {
            assert!(!floor.anchored(world));
            across = true;
        }
        if across
            && pilot
                .spaceling
                .grip(world)
                .is_some_and(|g| g.collider.entity == solid.entity)
        {
            recovered = true;
        }
        if recovered && !floor.anchored(world) {
            let ceiling = world.collider_body(loft.roof.support).unwrap();
            let (bottom, _) = world.body_solid_bounds(ceiling).unwrap();
            assert!(pilot.feet.y + 2. * pilot.spaceling.spec().half_height() < bottom.y);
        }
        if workshop(&state).stage == Work::Inside {
            break;
        }
    }
    assert!(across && recovered);
    assert_eq!(workshop(&state).stage, Work::Inside);
    assert!(loft.intact(state.arena.world().unwrap()));
    stay_through_drain(&mut state, loft);
}

#[test]
fn the_lower_branch_catches_the_roof_so_the_boards_can_trade_jobs() {
    let mut state = straddling_roof();
    let before = workshop(&state).loft().unwrap();
    caught_on(
        &mut state,
        before.roof.timber.body,
        before.deck.support,
        0.,
        Rest::Flat,
    );
    for _ in 0..SECOND / 2 {
        advance_clock(&mut state);
    }
    let stock = workshop(&state).stand.unwrap().timber.body;
    let falls = spaceling(&state).knockdowns;
    let world = state.arena.world().unwrap();
    let loose = ColliderId::new(before.roof.timber.body.entity, ColliderRole::PRIMARY, 0);
    assert!(
        world
            .surface_contacts(loose)
            .any(|c| c.collider == before.deck.support)
    );
    assert!(!before.roof.anchored(world));
    assert!(!before.deck.anchored(world));

    wait_for(&mut state, Work::Returning, 10);
    let plan = workshop(&state).loft().unwrap();
    assert_eq!(plan.deck.support, before.deck.support);
    assert_eq!(plan.roof.support, before.roof.support);
    assert_eq!(plan.deck.timber.body, before.roof.timber.body);
    assert_eq!(plan.roof.timber.body, before.deck.timber.body);
    let mut carried = false;
    let mut descended = false;
    for _ in 0..30 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        assert_eq!(pilot.knockdowns, falls);
        assert_ne!(workshop(&state).stage, Work::Milling);
        if pilot.spaceling.jetpack().unwrap().active
            && let Some(hand) = pilot.spaceling.grip(world)
        {
            assert_eq!(hand.collider.entity, plan.roof.timber.body.entity);
            carried = true;
        }
        if plan.roof.anchored(world)
            && !plan.deck.anchored(world)
            && let Some(support) = pilot.spaceling.snapshot(world).unwrap().support
        {
            assert_ne!(support.collider, plan.ground);
            descended |= support.collider == plan.deck.support;
        }
        if workshop(&state).stage == Work::Inside {
            break;
        }
    }
    assert!(carried && descended);
    assert_eq!(workshop(&state).stand.unwrap().timber.body, stock);
    assert_eq!(workshop(&state).stage, Work::Inside);
    assert!(plan.intact(state.arena.world().unwrap()));
    stay_through_drain(&mut state, plan);
}

#[test]
fn a_log_that_bears_both_ends_and_the_boots_can_be_a_takeoff_spot() {
    let (mut state, _) = crossing::on_log(-0.2);
    let rig = workshop(&state);
    let plan = rig.loft().unwrap();
    let stock = rig.stand.unwrap().timber.body;
    let world = state.arena.world().unwrap();
    let pilot = spaceling(&state);
    let falls = pilot.knockdowns;
    let Some(BoardWork::FromLog { support, .. }) = plan.inspect(&pilot.spaceling, world) else {
        panic!("could not find the roof on the grounded log");
    };
    assert_ne!(plan.ground, support);
    assert!(
        world
            .surface_contacts(support)
            .any(|c| c.collider == plan.ground)
    );
    let mut lifted = false;
    for _ in 0..45 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        assert_eq!(pilot.knockdowns, falls);
        assert_ne!(workshop(&state).stage, Work::Milling);
        if !lifted && let Some(load) = pilot.spaceling.grip(world) {
            assert_eq!(load.collider.entity, plan.roof.timber.body.entity);
            let suit = pilot.spaceling.snapshot(world).unwrap();
            assert_eq!(suit.support.unwrap().collider, support);
            lifted = true;
        }
        if workshop(&state).stage == Work::Inside {
            break;
        }
    }
    assert!(lifted);
    assert_eq!(workshop(&state).stage, Work::Inside);
    assert_eq!(workshop(&state).stand.unwrap().timber.body, stock);
    assert!(plan.intact(state.arena.world().unwrap()));
}

// Let the flood carry the loose deck to the bank. Set down a
// metre of wood at either end while the pilot is still away.
pub(super) fn trapped_deck() -> ClockState {
    let mut state = outbound(Deck, Climbing(0.3));
    interrupt_flight(&mut state, ClockRainAmount::Light);
    for _ in 0..SECOND {
        advance_clock(&mut state);
    }
    let deck = workshop(&state).loft().unwrap().deck.timber.body;
    let world = state.arena.world().unwrap();
    let (left, right) = world.body_solid_bounds(deck).unwrap();
    let floor = spaceling(&state).layout.floor_y;
    let logs = bank_logs(&state);
    for (log, x) in [(logs[0], left.x - 0.5), (logs[1], right.x + 0.5)] {
        loose_at(&mut state, log, Vec2::new(x, floor + 0.26));
    }
    state
}

#[test]
fn timber_on_both_sides_of_the_deck_rules_out_a_launch() {
    let mut state = trapped_deck();
    wait_for(&mut state, Work::Returning, 10);
    let plan = workshop(&state).loft().unwrap();
    let world = state.arena.world().unwrap();
    let piece = ColliderId::new(plan.deck.timber.body.entity, ColliderRole::PRIMARY, 0);
    for sign in [-1., 1.] {
        assert!(
            world
                .surface_contacts(piece)
                .any(|c| c.normal.x * sign > 0.99)
        );
    }
    assert_eq!(
        plan.inspect(&spaceling(&state).spaceling, world),
        Some(BoardWork::Replace)
    );
    wait_for(&mut state, Work::Milling, 15);
    wait_for(&mut state, Work::Inside, 40);
    let world = state.arena.world().unwrap();
    let home = workshop(&state).loft().unwrap();
    assert_ne!(home.deck.timber.body, plan.deck.timber.body);
    assert_eq!(home.roof.timber.body, plan.roof.timber.body);
    assert!(world.contains_body(plan.deck.timber.body));
    assert!(home.intact(world));
}
