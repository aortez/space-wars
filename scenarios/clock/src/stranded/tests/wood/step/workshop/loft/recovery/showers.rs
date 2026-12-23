//! Repeated storms while the pilot works on the bank.
//! Watch the hand, the boards and the motor across the drain.
use super::*;

mod debris;
mod visit;

#[test]
fn use_the_panel_under_the_boots_to_save_both_boards() {
    let (mut state, loft) = stock::lining_up_at_the_bank();
    // Set the loose roof a metre beyond the deck, on the side
    // toward the tree. Start rain as the first peg goes in.
    let deck = state
        .arena
        .world()
        .unwrap()
        .motion(loft.deck.timber.body)
        .unwrap();
    loose_at(
        &mut state,
        loft.roof.timber.body,
        deck.position + Vec2::new(-1., 0.03),
    );
    for _ in 0..2 * SECOND {
        advance_clock(&mut state);
        if loft.stock_peg().anchored(state.arena.world().unwrap()) {
            break;
        }
    }
    let world = state.arena.world().unwrap();
    let slab = world.collider_body(loft.ground).unwrap();
    assert!(loft.stock_peg().anchored(world));
    assert!(world.connection(loft.roof.foot).is_none());
    let falls = spaceling(&state).knockdowns;
    start(&mut state, ClockEventKind::Rain);
    wait_for(&mut state, Work::Away, 3);
    let world = state.arena.world().unwrap();
    let panel = world.connection(loft.deck.foot).unwrap().root_body;
    assert_ne!(panel, slab);
    for peg in [loft.deck, loft.roof] {
        let joint = world.connection(peg.foot).unwrap();
        assert_eq!(joint.root_body, panel);
        assert_eq!(joint.body, peg.timber.body);
        assert!(joint.failure.is_none());
        assert!(!peg.anchored(world));
    }
    wait_for(&mut state, Work::Inside, 115);
    assert!(loft.intact(state.arena.world().unwrap()));
    assert_eq!(spaceling(&state).knockdowns, falls);
}

#[test]
fn save_the_deck_during_a_storage_lift_under_a_loose_roof() {
    let mut state = straddling_roof();
    let loft = workshop(&state).loft().unwrap();
    wait_for(&mut state, Work::Building, 12);
    for _ in 0..5 * SECOND {
        advance_clock(&mut state);
        if spaceling(&state)
            .spaceling
            .grip(state.arena.world().unwrap())
            .is_some()
        {
            break;
        }
    }
    let world = state.arena.world().unwrap();
    assert!(!loft.roof.anchored(world));
    assert_eq!(
        spaceling(&state)
            .spaceling
            .grip(world)
            .unwrap()
            .collider
            .entity,
        loft.deck.timber.body.entity
    );
    start(&mut state, ClockEventKind::Rain);
    wait_for(&mut state, Work::Away, 3);
    let world = state.arena.world().unwrap();
    assert!(spaceling(&state).spaceling.grip(world).is_none());
    assert_eq!(
        world.connection(loft.deck.foot).unwrap().body,
        loft.deck.timber.body
    );
    wait_for(&mut state, Work::Inside, 110);
    assert!(loft.intact(state.arena.world().unwrap()));
}

#[test]
fn leave_the_deck_pinned_and_bring_the_roof_back_over_stacked_logs() {
    let (mut state, loft) = crossing::second_drain();
    let falls = spaceling(&state).knockdowns;
    // The loose roof washed well beyond the bank stop. Stack two
    // flood logs between it and the waiting deck before the survey.
    let logs = bank_logs(&state);
    let (base, cap) = (logs[1], logs[2]);
    let world = state.arena.world().unwrap();
    let (lo, hi) = world.body_solid_bounds(base).unwrap();
    loose_at(&mut state, cap, Vec2::new((lo.x + hi.x) * 0.5, hi.y + 0.26));
    wait_for(&mut state, Work::Returning, 6);
    let world = state.arena.world().unwrap();
    let roof = loft.roof.timber.body;
    let deck = loft.deck.timber.body;
    assert!(world.motion(roof).unwrap().position.x - world.motion(deck).unwrap().position.x > 25.);
    let mut high = false;
    let mut recharged = false;
    for _ in 0..50 * SECOND {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        if let Some(grip) = pilot
            .spaceling
            .grip(world)
            .filter(|g| g.collider.entity == roof.entity)
        {
            let x = grip.point.x;
            let (left, right) = world.body_solid_bounds(cap).unwrap();
            if (left.x..right.x).contains(&x) {
                assert!(left.y > pilot.layout.floor_y + 0.45);
                assert!(pilot.feet.y > right.y + 0.5);
                high = true;
            }
            if high
                && pilot
                    .spaceling
                    .snapshot(world)
                    .unwrap()
                    .support
                    .is_some_and(|s| s.collider == loft.ground)
                && pilot.spaceling.energy() > 0.9
            {
                recharged = true;
            }
        }
        if workshop(&state).stage == Work::Inside {
            break;
        }
    }
    assert!(high && recharged);
    assert_eq!(workshop(&state).stage, Work::Inside);
    assert!(loft.intact(state.arena.world().unwrap()));
    assert_eq!(spaceling(&state).knockdowns, falls);
}

// Arrange the closest metre-long logs at the bare end of the mill
// before the first maintenance trip. Leave the motor, both pins and
// the pilot alone. The extra log lies across the path of the pull.
fn blocked_stance(pair: bool) -> ClockState {
    let (mut state, _) = flood_mill(false);
    wait_for(&mut state, Work::Inside, 30);
    let mill = workshop(&state).stand.unwrap();
    let world = state.arena.world().unwrap();
    let block = world.motion(mill.timber.body).unwrap().position;
    let floor = spaceling(&state).layout.floor_y;
    let mut logs = bank_logs(&state);
    logs.sort_by(|&a, &b| {
        let distance = |log| (world.motion(log).unwrap().position.x - block.x).abs();
        distance(a).total_cmp(&distance(b))
    });
    let inner = Vec2::new(block.x + 0.8, floor + 0.26);
    loose_at(&mut state, logs[0], inner);
    if pair {
        loose_at(&mut state, logs[1], inner + Vec2::X * 2.2);
    }
    wait_for(&mut state, Work::Evacuating, 10);
    state
}

// The motor and the pegged block descend together as the panel
// tilts. Find a whole piece of the casing inside the motor's bounds.
fn assert_motor_visible(state: &ClockState, low: Vec2, high: Vec2) {
    let frame = ClockScenario::render_frame(state);
    let mut shapes = frame
        .layers
        .iter()
        .filter(|layer| layer.z == crate::render::CREATURE_LAYER)
        .flat_map(|layer| &layer.primitives);
    assert!(shapes.any(|shape| {
        let engine_common::RenderPrimitive::Polygon(p) = shape else {
            return false;
        };
        p.points.len() >= 3
            && p.points
                .iter()
                .all(|q| (low.x..=high.x).contains(&q.x) && (low.y..=high.y).contains(&q.y))
    }));
}

// The first shower catches the deck as it clears the ground. The
// loose deck and mill both wash up on the bank under the same tree.
fn returning_to_mill() -> (ClockState, Loft) {
    let mut state = outbound(Deck, Climbing(0.3));
    let loft = workshop(&state).loft().unwrap();
    interrupt_flight(&mut state, ClockRainAmount::Light);
    wait_for(&mut state, Work::Returning, 10);
    let rig = workshop(&state);
    let world = state.arena.world().unwrap();
    let mill = rig.stand.unwrap();
    assert!(mill.clamped(world, &rig.jet) && !mill.anchored(world));
    let deck = world.motion(loft.deck.timber.body).unwrap();
    let block = world.motion(mill.timber.body).unwrap();
    assert!(deck.position.distance_to(block.position) < 4.);
    (state, loft)
}

fn protected_mill() -> (ClockState, Loft) {
    let (mut state, loft) = returning_to_mill();
    let mill = workshop(&state).stand.unwrap();
    wait_for(&mut state, Work::Building, 6);
    for _ in 0..2 * SECOND {
        advance_clock(&mut state);
        if mill.anchored(state.arena.world().unwrap()) {
            return (state, loft);
        }
    }
    panic!("did not peg the mill during the stop")
}

// The second flood takes the deck. Repeat the visit with just the
// mill peg pulled after takeoff, too late to put it back by hand.
fn flood_mill(remove_peg: bool) -> (ClockState, Loft) {
    let (mut state, loft) = protected_mill();
    let rig = workshop(&state);
    let stand = rig.stand.unwrap();
    let block = stand.timber.body;
    let foot = stand.foot;
    assert_eq!(foot, crate::evergreen::house_pin(block));
    let world = state.arena.world().unwrap();
    let slab = world.collider_body(loft.ground).unwrap();
    assert!(loft.roof.anchored(world));
    assert!(!loft.stock_peg().anchored(world));
    assert_eq!(world.connection(foot).unwrap().root_body, slab);
    assert!(stand.clamped(world, &rig.jet));
    start(&mut state, ClockEventKind::Rain);
    let floor = spaceling(&state).layout.floor_y;
    for _ in 0..3 * SECOND {
        advance_clock(&mut state);
        if spaceling(&state).feet.y > floor + 5. {
            break;
        }
    }
    assert_eq!(spaceling(&state).phase, Phase::Flying);
    assert!(spaceling(&state).feet.y > floor + 5.);
    let world = state.arena.world_mut().unwrap();
    let peg = world.connection(foot).unwrap();
    assert_eq!(peg.body, block);
    assert_ne!(peg.root_body, slab);
    if remove_peg {
        assert!(world.remove_connection(foot));
    }
    let mut dipped = false;
    for _ in 0..75 * SECOND {
        advance_clock(&mut state);
        if state.active_event.is_none() {
            break;
        }
        if !remove_peg && !dipped {
            let motor = workshop(&state).jet.body();
            let (low, high) = state
                .arena
                .world()
                .unwrap()
                .body_solid_bounds(motor)
                .unwrap();
            if high.y < floor {
                assert_motor_visible(&state, low, high);
                dipped = true;
            }
        }
    }
    assert!(remove_peg || dipped);
    assert!(state.active_event.is_none());
    let world = state.arena.world().unwrap();
    assert!(loft.roof.anchored(world));
    assert!(world.motion(loft.deck.timber.body).is_none());
    let motor = &workshop(&state).jet;
    assert_eq!(world.body_solid_bounds(motor.body()).is_some(), !remove_peg);
    assert_eq!(stand.clamped(world, motor), !remove_peg);
    (state, loft)
}

#[test]
fn save_the_mill_then_drag_it_clear_and_cut_the_lost_deck_again() {
    let (mut state, loft) = flood_mill(false);
    // Set up a blocked nozzle before the pilot surveys the bank.
    // The fallen log must stay put while the whole stand is dragged.
    let log = bank_logs(&state)[0];
    let nozzle = workshop(&state).jet.body();
    let origin = state
        .arena
        .world()
        .unwrap()
        .motion(nozzle)
        .unwrap()
        .position;
    let snag = Vec2::new(origin.x - 0.75, spaceling(&state).layout.floor_y + 0.26);
    loose_at(&mut state, log, snag);
    let rig = workshop(&state);
    let fuel = rig.jet.remaining();
    let falls = spaceling(&state).knockdowns;
    let stand = rig.stand.unwrap();
    let block = stand.timber.body;
    let x = state
        .arena
        .world()
        .unwrap()
        .motion(block)
        .unwrap()
        .position
        .x;
    let mut pulled = false;
    for _ in 0..15 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let rig = workshop(&state);
        assert!(stand.clamped(world, &rig.jet));
        let moved = (world.motion(block).unwrap().position.x - x).abs();
        let grip = spaceling(&state).spaceling.grip(world);
        if grip.is_some_and(|g| g.collider.entity == block.entity) && moved > 1. {
            pulled = true;
        }
        if rig.stage == Work::Milling {
            assert!(grip.is_none());
            let edge = world.body_solid_bounds(log).unwrap().1.x;
            assert!((world.motion(log).unwrap().position.x - snag.x).abs() < 0.05);
            assert!(world.motion(nozzle).unwrap().position.x - edge > 1.5);
            assert!(
                world
                    .connection(crate::evergreen::house_pin(block))
                    .is_none()
            );
            break;
        }
    }
    assert!(pulled);
    assert_eq!(workshop(&state).stage, Work::Milling);
    wait_for(&mut state, Work::Inside, 25);
    let rig = workshop(&state);
    let world = state.arena.world().unwrap();
    let home = rig.loft().unwrap();
    assert_eq!(home.roof.timber.body, loft.roof.timber.body);
    assert_eq!(home.deck.timber.body, block);
    assert!(home.intact(world));
    let remainder = rig.stand.unwrap();
    assert_ne!(remainder.timber.body, block);
    assert!(remainder.clamped(world, &rig.jet));
    assert_eq!(rig.jet.remaining(), fuel);
    assert_eq!(spaceling(&state).knockdowns, falls);
}

#[test]
fn without_the_mill_peg_the_same_flood_takes_the_last_cut() {
    let (mut state, loft) = flood_mill(true);
    wait_for(&mut state, Work::Stopped, 15);
    assert!(!loft.intact(state.arena.world().unwrap()));
}

// The bank changes under a jump command before the suit takes
// off. Keep the grip through the brief loss of contact. Count an
// actual jump, not a pulse from the jetpack above the new panel.
#[test]
fn retry_a_missed_takeoff_with_the_original_board_in_hand() {
    let (mut state, loft) = ready_to_lift();
    for _ in 0..3 * SECOND {
        advance_clock(&mut state);
        if spaceling(&state).control.jump_held {
            break;
        }
    }
    let pilot = spaceling(&state);
    let world = state.arena.world().unwrap();
    let before = pilot.spaceling.snapshot(world).unwrap();
    assert!(before.grounded());
    assert!(pilot.control.jump_held);
    assert!(loft.roof.anchored(world));
    let falls = pilot.knockdowns;
    start(&mut state, ClockEventKind::Rain);
    let mut released = false;
    let mut launched = false;
    for _ in 0..2 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        let suit = pilot.spaceling.snapshot(world).unwrap();
        let grip = pilot.spaceling.grip(world).unwrap();
        assert_eq!(grip.collider.entity, loft.deck.timber.body.entity);
        if suit.jumps > before.jumps {
            assert_eq!(suit.jumps, before.jumps + 1);
            launched = true;
            break;
        }
        if let Some(at) = suit.support
            && !pilot.control.jump_held
            && suit.energy < before.energy
        {
            assert_ne!(at.collider, loft.ground);
            released = true;
        }
    }
    assert!(released && launched);
    wait_for(&mut state, Work::Inside, 15);
    assert_eq!(spaceling(&state).knockdowns, falls);
    assert!(loft.intact(state.arena.world().unwrap()));
}

fn ready_to_lift() -> (ClockState, Loft) {
    let (mut state, loft) = protected_mill();
    wait_for(&mut state, Work::Returning, 4);
    wait_for(&mut state, Work::Building, 4);
    (state, loft)
}

#[test]
fn finish_a_dry_pickup_and_step_into_reach_while_recharging_on_the_branch() {
    let (mut state, loft) = ready_to_lift();
    let world = state.arena.world().unwrap();
    assert!(loft.roof.anchored(world));
    assert!(spaceling(&state).spaceling.grip(world).is_none());
    let falls = spaceling(&state).knockdowns;
    start(&mut state, ClockEventKind::Rain);
    let mut carried = false;
    let mut stepped = false;
    let mut released = false;
    for _ in 0..15 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        let suit = pilot.spaceling.snapshot(world).unwrap();
        let grip = pilot.spaceling.grip(world);
        if !suit.grounded()
            && grip.is_some_and(|g| g.collider.entity == loft.deck.timber.body.entity)
        {
            carried = true;
        }
        if carried && grip.is_none() && !released {
            // A gust shifts the loose plank 0.6 m/s toward the trunk
            // as the hand opens. Follow the correction on the bough.
            let deck = loft.deck.timber.body;
            assert!(!loft.deck.anchored(world));
            let impulse = Vec2::X * (-0.6 * world.body_mass(deck).unwrap());
            assert!(
                state
                    .arena
                    .world_mut()
                    .unwrap()
                    .apply_impulse(deck, impulse, true)
            );
            released = true;
            continue;
        }
        if released
            && suit
                .support
                .is_some_and(|s| s.collider == loft.deck.support)
            && grip.is_none()
            && !loft.deck.anchored(world)
            && pilot.control.walk * loft.side < 0.
        {
            assert!(suit.energy < 0.7);
            stepped = true;
        }
        if workshop(&state).stage == Work::Inside {
            break;
        }
    }
    assert!(stepped);
    assert_eq!(workshop(&state).stage, Work::Inside);
    assert!(state.active_event.is_some());
    assert!(loft.intact(state.arena.world().unwrap()));
    assert_eq!(spaceling(&state).knockdowns, falls);
}

// During the last second of the approach the suit starts braking
// over the bare end. Before that, it can turn straight back to cover.
#[test]
fn postpone_work_before_braking_over_the_mill() {
    let (mut state, _) = returning_to_mill();
    advance_clock(&mut state);
    let pilot = spaceling(&state);
    assert_eq!(workshop(&state).stage, Work::Returning);
    let falls = pilot.knockdowns;
    assert_eq!(pilot.phase, Phase::Flying);
    start(&mut state, ClockEventKind::Rain);
    advance_clock(&mut state);
    assert_eq!(workshop(&state).stage, Work::Away);
    for _ in 0..10 * SECOND {
        let pilot = spaceling(&state);
        assert!(pilot.feet.y > pilot.layout.floor_y + 1.);
        assert_eq!(pilot.knockdowns, falls);
        if pilot.phase == Phase::Sheltering {
            return;
        }
        advance_clock(&mut state);
    }
    panic!("did not turn for cover");
}

#[test]
fn finish_braking_and_peg_the_mill_during_recharge() {
    let (mut state, loft) = returning_to_mill();
    for _ in 0..5 * SECOND {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        if pilot.feet.y < pilot.layout.floor_y + 2. {
            break;
        }
    }
    let pilot = spaceling(&state);
    assert_eq!(workshop(&state).stage, Work::Returning);
    assert_eq!(pilot.phase, Phase::Flying);
    let falls = pilot.knockdowns;
    let block = workshop(&state).stand.unwrap();
    let world = state.arena.world().unwrap();
    assert!(loft.roof.anchored(world));
    assert!(!block.anchored(world));
    start(&mut state, ClockEventKind::Rain);
    wait_for(&mut state, Work::Building, 3);
    let landed = spaceling(&state).spaceling.energy();
    let mut secured = false;
    for _ in 0..10 * SECOND {
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        let suit = pilot.spaceling.snapshot(world).unwrap();
        assert_eq!(pilot.knockdowns, falls);
        assert!(suit.energy > 0.);
        if !secured && block.anchored(world) {
            let ground = suit.support.unwrap().collider;
            assert_eq!(
                world.collider_body(ground),
                Some(world.connection(block.foot).unwrap().root_body),
            );
            assert!(suit.energy > landed);
            secured = true;
        }
        if pilot.phase == Phase::Sheltering {
            assert!(secured && block.anchored(world));
            assert!(block.clamped(world, &workshop(&state).jet));
            return;
        }
        advance_clock(&mut state);
    }
    panic!("did not reach cover after securing the mill");
}
