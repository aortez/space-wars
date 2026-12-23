//! Follow a temporary peg from the bank onto a moving drain panel.
//! Removing just this peg before the first wet tick loses the deck.
use super::*;

#[test]
fn losing_the_deck_on_a_second_diversion_rules_out_a_stranded_roof_trip() {
    let mut state = interrupt_recovered_roof(0.65);
    let loft = workshop(&state).loft().unwrap();
    let world = state.arena.world_mut().unwrap();
    assert!(loft.stock_peg().anchored(world));
    assert!(world.remove_connection(loft.deck.foot));
    let falls = spaceling(&state).knockdowns;
    wait_for(&mut state, Work::Away, 12);
    wait_for(&mut state, Work::Stopped, 75);
    let world = state.arena.world().unwrap();
    assert!(world.contains_body(loft.roof.timber.body));
    assert!(!loft.roof.anchored(world));
    assert!(!world.contains_body(loft.deck.timber.body));
    assert_eq!(spaceling(&state).knockdowns, falls);
}

#[test]
fn the_moving_panel_keeps_the_deck_until_the_drain_closes() {
    let mut state = interrupt_recovered_roof(0.65);
    let loft = workshop(&state).loft().unwrap();
    let world = state.arena.world().unwrap();
    assert!(loft.stock_peg().anchored(world));
    let bank = world.collider_body(loft.ground).unwrap();
    let deck = loft.deck.timber.body;
    let at = world.motion(deck).unwrap().position;
    let falls = spaceling(&state).knockdowns;
    let mut moved = false;
    loop {
        advance_clock(&mut state);
        if state.active_event.is_none() {
            break;
        }
        let world = state.arena.world().unwrap();
        let joint = world
            .connection(loft.deck.foot)
            .expect("lost the peg before the drain closed");
        assert!(joint.failure.is_none());
        assert!(canonical::ARENA_FLOOR.contains(&joint.root_body.entity.value()));
        moved |=
            joint.root_body != bank && world.motion(deck).unwrap().position.distance_to(at) > 0.5;
        assert_eq!(spaceling(&state).knockdowns, falls);
        assert_eq!(spaceling(&state).swim.breath_used, 0);
    }
    assert!(moved);
    let world = state.arena.world().unwrap();
    assert!(world.connection(loft.deck.foot).is_none());
    assert!(world.contains_body(deck));
    wait_for(&mut state, Work::Inside, 40);
    assert!(loft.intact(state.arena.world().unwrap()));
    assert_eq!(spaceling(&state).knockdowns, falls);
    stay_through_drain(&mut state, loft);
}

fn just_unpinned() -> (ClockState, Loft) {
    let (mut state, _) = before_first_pickup();
    start(&mut state, ClockEventKind::Rain);
    withdraw_on_return(state)
}

pub(super) fn withdraw_on_return(mut state: ClockState) -> (ClockState, Loft) {
    let loft = workshop(&state).loft().unwrap();
    wait_for(&mut state, Work::Returning, 80);
    let mut secured = false;
    for _ in 0..35 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        if loft.stock_peg().anchored(world) {
            secured = true;
        } else if secured {
            assert!(loft.roof.anchored(world));
            assert!(world.connection(loft.deck.foot).is_none());
            return (state, loft);
        }
    }
    panic!("never withdrew the stock peg")
}

#[test]
fn a_storm_on_the_first_tick_after_unpinning_leaves_time_to_repeg() {
    let (state, loft) = just_unpinned();
    assert!(spaceling(&state).spaceling.energy() >= 0.95);
    put_it_back(state, loft, Release::Immediately);
}

pub(super) fn lifting_deck() -> (ClockState, Loft) {
    let (mut state, loft) = just_unpinned();
    for _ in 0..2 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        let deck = loft.deck.timber.body;
        if pilot
            .spaceling
            .grip(world)
            .is_some_and(|g| g.collider.entity == deck.entity)
            && world.motion(deck).unwrap().position.y > pilot.feet.y + 0.25
        {
            assert!(loft.roof.anchored(world));
            assert!(!loft.stock_peg().anchored(world));
            assert!(pilot.spaceling.snapshot(world).unwrap().grounded());
            return (state, loft);
        }
    }
    panic!("never lifted the deck off the bank")
}

#[test]
fn set_the_deck_back_down_and_repeg_it_if_the_bank_is_still_dry() {
    let (state, loft) = lifting_deck();
    put_it_back(state, loft, Release::Immediately);
}

#[test]
fn a_cancelled_jump_can_still_tip_an_upright_board_flat() {
    let (mut state, loft) = lifting_deck();
    for _ in 0..SECOND {
        if spaceling(&state).control.jump_held {
            let world = state.arena.world().unwrap();
            let board = world.motion(loft.deck.timber.body).unwrap();
            assert!(Vec2::Y.rotate_radians(board.angle).x.abs() < 0.1);
            assert!(
                spaceling(&state)
                    .spaceling
                    .snapshot(world)
                    .unwrap()
                    .grounded()
            );
            put_it_back(state, loft, Release::Tip);
            return;
        }
        advance_clock(&mut state);
    }
    panic!("never tried to leave the bank")
}

#[test]
fn let_the_first_swing_slow_before_putting_the_deck_back_down() {
    let (mut state, loft) = just_unpinned();
    for _ in 0..SECOND {
        advance_clock(&mut state);
        if spaceling(&state)
            .spaceling
            .grip(state.arena.world().unwrap())
            .is_some()
        {
            put_it_back(state, loft, Release::Wait);
            return;
        }
    }
    panic!("never gripped the board")
}

enum Release {
    Immediately,
    Wait,
    Tip,
}

fn put_it_back(mut state: ClockState, loft: Loft, release: Release) {
    let falls = spaceling(&state).knockdowns;
    start(&mut state, ClockEventKind::Rain);
    let mut secured = false;
    let mut released = false;
    for t in 0..12 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        if let Some(grip) = pilot.spaceling.grip(world) {
            assert!(!released && t < SECOND / 5);
            assert_eq!(grip.collider.entity, loft.deck.timber.body.entity);
            assert!(!pilot.control.jump_held);
            match release {
                Release::Immediately => panic!("kept hold of the board"),
                Release::Wait => assert_eq!(pilot.control.walk, 0.),
                Release::Tip => assert!(pilot.control.walk * grip.side < 0.),
            }
        } else {
            if !released && !matches!(release, Release::Immediately) {
                assert!(t > 0);
            }
            released = true;
        }
        assert!(loft.roof.anchored(world));
        assert_eq!(pilot.knockdowns, falls);
        assert_eq!(pilot.swim.breath_used, 0);
        if !secured && loft.stock_peg().anchored(world) {
            assert!(released && t < 2 * SECOND);
            let Some(ActiveEvent::Rain(rain)) = &state.active_event else {
                panic!("expected the second storm")
            };
            assert!(WaterWorld::sample_pools(rain.floor_pools(), pilot.feet).is_none());
            assert!(pilot.spaceling.snapshot(world).unwrap().grounded());
            secured = true;
        }
        if pilot.phase == Phase::Sheltering {
            break;
        }
    }
    assert!(secured);
    assert_eq!(spaceling(&state).phase, Phase::Sheltering);
    wait_for(&mut state, Work::Inside, 95);
    assert!(loft.intact(state.arena.world().unwrap()));
    assert_eq!(spaceling(&state).knockdowns, falls);
    stay_through_drain(&mut state, loft);
}

#[test]
fn abandon_the_pickup_immediately_if_water_reaches_the_boots() {
    let (state, loft) = lifting_deck();
    check_wet_exit(state, loft);
}

pub(super) fn lining_up_at_the_bank() -> (ClockState, Loft) {
    let mut state = outbound(Roof, Climbing(5.));
    interrupt_flight(&mut state, ClockRainAmount::Light);
    let loft = workshop(&state).loft().unwrap();
    wait_for(&mut state, Work::Building, 12);
    let world = state.arena.world().unwrap();
    let pilot = spaceling(&state);
    let suit = pilot.spaceling.snapshot(world).unwrap();
    assert_eq!(workshop(&state).stage, Work::Building);
    assert_eq!(suit.support.unwrap().collider, loft.ground);
    assert!(suit.energy < 0.7);
    assert!(!loft.stock_peg().anchored(world));
    (state, loft)
}

#[test]
fn finish_the_first_peg_while_recharging_on_a_dry_bank() {
    let (mut state, loft) = lining_up_at_the_bank();
    let falls = spaceling(&state).knockdowns;
    start(&mut state, ClockEventKind::Rain);
    let mut secured = false;
    let mut sheltered = false;
    for tick in 0..12 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        let suit = pilot.spaceling.snapshot(world).unwrap();
        assert!(pilot.spaceling.grip(world).is_none());
        assert!(suit.energy > flight::RESERVE);
        if !secured {
            assert!(tick < 2 * SECOND);
            assert_eq!(suit.support.unwrap().collider, loft.ground);
            assert_eq!(workshop(&state).stage, Work::Evacuating);
            secured = loft.stock_peg().anchored(world);
        }
        if pilot.phase == Phase::Sheltering {
            sheltered = true;
            break;
        }
    }
    assert!(secured && sheltered);
    wait_for(&mut state, Work::Inside, 110);
    assert!(loft.intact(state.arena.world().unwrap()));
    assert_eq!(spaceling(&state).knockdowns, falls);
    stay_through_drain(&mut state, loft);
}

#[test]
fn abandon_the_first_peg_if_water_reaches_the_boots() {
    let (state, loft) = lining_up_at_the_bank();
    check_wet_exit(state, loft);
}

fn check_wet_exit(mut state: ClockState, loft: Loft) {
    use engine_water::{Boundary, PoolSpec};
    let at = spaceling(&state).feet;
    let mut water = WaterWorld::new(
        Default::default(),
        vec![PoolSpec {
            left: f64::from(at.x) - 2.,
            column_width: 1.,
            bed: vec![f64::from(at.y); 4],
            boundaries: [Boundary::Closed; 2],
        }],
    )
    .unwrap();
    for i in 0..4 {
        water
            .add_to_pool(0, f64::from(at.x) - 1.5 + f64::from(i), 0.06)
            .unwrap();
    }
    let view = Surroundings {
        event: Some(ClockEventKind::Rain),
        grove: &state.grove,
        pools: water.pools(),
        ..state.stranded_view()
    };
    let world = state.arena.world_mut().unwrap();
    let pilot = state.stranded.spaceling.as_mut().unwrap();
    let suit = pilot.spaceling.snapshot(world).unwrap();
    assert!(pilot.tend_workshop(world, suit, view));
    assert!(pilot.spaceling.grip(world).is_none());
    assert!(!loft.stock_peg().anchored(world));
    assert_eq!(workshop(&state).stage, Work::Away);
}
