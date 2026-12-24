//! Vary when the shower catches the flight. The flood moves the
//! mill and the loose wood. Keep the running clock and its drain.
use super::*;
use engine_rapier::spaceling::{JUMP_TAKEOFF_ENERGY, shelter::loft::BoardWork};

mod arrival;
mod clearance;
mod crossing;
mod footwork;
mod landings;
mod log;
mod milling;
mod showers;
mod stock;
mod storage;

// Catch the real load in the air. The pilot can take as long as it
// needs to survey, saw, grip, recharge and launch. Both gaps use the
// same marker, the branch chosen for the floor of the treehouse.
#[derive(Clone, Copy, Debug)]
enum Cargo {
    Roof,
    Deck,
}

#[derive(Clone, Copy, Debug)]
enum Waypoint {
    Climbing(f32),
    Approaching(f32),
}

use Cargo::{Deck, Roof};
use Waypoint::{Approaching, Climbing};

fn outbound(cargo: Cargo, at: Waypoint) -> ClockState {
    let (mut state, loft) = before_first_pickup();
    follow_load(&mut state, loft, cargo, at);
    let world = state.arena.world().unwrap();
    assert_eq!(loft.roof.anchored(world), matches!(cargo, Deck));
    state
}

fn follow_load(state: &mut ClockState, loft: Loft, cargo: Cargo, at: Waypoint) {
    let board = match cargo {
        Roof => loft.roof,
        Deck => loft.deck,
    };
    for _ in 0..25 * SECOND {
        advance_clock(state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(state);
        if !pilot
            .spaceling
            .grip(world)
            .is_some_and(|g| g.collider.entity == board.timber.body.entity)
            || pilot.spaceling.snapshot(world).unwrap().grounded()
        {
            continue;
        }
        let there = match at {
            Climbing(height) => pilot.feet.y >= pilot.layout.floor_y + height,
            Approaching(gap) => {
                let branch = world.collider_body(loft.deck.support).unwrap();
                let x = world.motion(branch).unwrap().position.x;
                (x - pilot.feet.x).abs() <= gap
            }
        };
        if there {
            assert_eq!(workshop(state).stage, Work::Building);
            assert!(!loft.deck.anchored(world));
            return;
        }
    }
    panic!("missed the {cargo:?} flight at {at:?}")
}

fn flooded_takeoff() -> ClockState {
    let mut state = outbound(Roof, Climbing(0.3));
    interrupt_flight(&mut state, ClockRainAmount::Light);
    state
}

fn dropped_deck() -> ClockState {
    let mut state = outbound(Deck, Approaching(1.85));
    leave_only_landing_charge(&mut state);
    interrupt_flight(&mut state, ClockRainAmount::Light);
    state
}

// A metre of real detached timber on the bank. Leave the tree,
// saw cuts, clamped block and any jointed piece alone.
fn bank_logs(state: &ClockState) -> Vec<BodyId> {
    let world = state.arena.world().unwrap();
    let floor = spaceling(state).layout.floor_y;
    let mut logs: Vec<_> = state
        .grove
        .iter()
        .flat_map(|tree| tree.loose_segments(world))
        .filter(|&id| {
            let Some((lo, hi)) = world.body_solid_bounds(id) else {
                return false;
            };
            lo.y < floor + 0.08
                && hi.y < floor + 0.6
                && (hi.x - lo.x - 1.).abs() < 0.07
                && world.joints_on(id).next().is_none()
        })
        .collect();
    logs.sort_by(|&a, &b| {
        world
            .motion(b)
            .unwrap()
            .position
            .x
            .total_cmp(&world.motion(a).unwrap().position.x)
    });
    logs
}

fn loose_at(state: &mut ClockState, wood: BodyId, center: Vec2) {
    rest_at(state, wood, center, std::f32::consts::FRAC_PI_2);
}

fn rest_at(state: &mut ClockState, wood: BodyId, center: Vec2, angle: f32) {
    let world = state.arena.world_mut().unwrap();
    assert!(world.joints_on(wood).next().is_none());
    assert!(world.set_pose(wood, center, angle, true));
    assert!(world.set_velocity(wood, Vec2::ZERO, 0., true));
}

fn interrupt_flight(state: &mut ClockState, amount: ClockRainAmount) {
    let pilot = spaceling(state);
    let falls = pilot.knockdowns;
    let world = state.arena.world().unwrap();
    let loft = workshop(state).loft().unwrap();
    assert_eq!(workshop(state).stage, Work::Building);
    let held = pilot.spaceling.grip(world).unwrap();
    assert_eq!(
        held.collider.entity,
        loft.next_board(world).timber.body.entity
    );
    assert!(!pilot.spaceling.snapshot(world).unwrap().grounded());
    state.config.rain_amount = amount;
    start(state, ClockEventKind::Rain);
    let mut sheltered = false;
    loop {
        advance_clock(state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(state);
        assert!(pilot.spaceling.grip(world).is_none());
        assert!(pilot.spaceling.energy() > 0.);
        assert_eq!(pilot.knockdowns, falls);
        assert_eq!(pilot.swim.breath_used, 0);
        assert!(!loft.intact(world));
        sheltered |= pilot.phase == Phase::Sheltering;
        if state.active_event.is_none() {
            break;
        }
    }
    assert!(sheltered);
    assert_eq!(workshop(state).stage, Work::Away);
}

#[test]
fn free_the_flooded_roof_board_change_ends_and_fly_both_originals_home() {
    let mut state = flooded_takeoff();
    wait_for(&mut state, Work::Returning, 10);
    let rig = workshop(&state);
    let loft = rig.loft().unwrap();
    let roof = loft.roof.timber.body;
    let deck = loft.deck.timber.body;
    let world = state.arena.world().unwrap();
    let pilot = spaceling(&state);
    let falls = pilot.knockdowns;
    let fuel = rig.jet.remaining();
    assert!(matches!(
        loft.inspect(&pilot.spaceling, world),
        Some(BoardWork::PullFree(_))
    ));
    let stock = loft.stock_peg();
    let mut secured = false;
    let mut freed = false;
    let mut hands = Vec::new();
    let mut flights = Vec::new();
    for _ in 0..45 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        assert_eq!(pilot.knockdowns, falls);
        if stock.anchored(world) {
            assert!(!freed);
            secured = true;
        } else if secured && !freed {
            assert!(loft.roof.anchored(world));
            assert!(pilot.spaceling.snapshot(world).unwrap().grounded());
            assert!(pilot.spaceling.grip(world).is_none());
            assert!(world.connection(loft.deck.foot).is_none());
            freed = true;
        }
        if let Some(grip) = pilot.spaceling.grip(world) {
            let id = grip.collider.entity;
            assert!(if id == deck.entity {
                freed
            } else {
                stock.anchored(world)
            });
            if id == roof.entity && hands.last() != Some(&grip.side) {
                hands.push(grip.side);
            }
            if pilot.spaceling.jetpack().unwrap().active && flights.last() != Some(&id) {
                flights.push(id);
            }
        }
        if workshop(&state).stage == Work::Inside {
            break;
        }
    }
    assert!(secured && freed);
    assert_eq!(hands, [loft.side, -loft.side]);
    assert_eq!(flights, [roof.entity, deck.entity]);
    assert!(loft.intact(state.arena.world().unwrap()));
    assert_eq!(workshop(&state).jet.remaining(), fuel);
    assert_eq!(workshop(&state).stage, Work::Inside);
    check_dry_shower(&mut state, loft);
}

#[test]
fn a_spare_deck_comes_from_the_remainder_without_disturbing_the_roof() {
    let mut state = dropped_deck();
    wait_for(&mut state, Work::Returning, 10);
    let rig = workshop(&state);
    let loft = rig.loft().unwrap();
    let lost = loft.deck.timber.body;
    let pilot = spaceling(&state);
    let falls = pilot.knockdowns;
    let world = state.arena.world().unwrap();
    assert!(loft.roof.anchored(world));
    assert_eq!(
        loft.inspect(&pilot.spaceling, world),
        Some(BoardWork::Replace)
    );
    let stock = rig.stand.unwrap().timber.body;
    let mass = world.body_mass(stock).unwrap();
    assert!(
        state
            .grove
            .iter()
            .any(|tree| tree.can_saw_floor(world, stock))
    );
    let mut sawing = 0;
    let mut load = None;
    for _ in 0..35 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        assert!(loft.roof.anchored(world));
        assert!(world.contains_body(lost));
        assert!(!loft.deck.anchored(world));
        assert_eq!(pilot.knockdowns, falls);
        if pilot.spaceling.jetpack().unwrap().active
            && let Some(g) = pilot.spaceling.grip(world)
        {
            load = Some(g.collider.entity);
        }
        let stage = workshop(&state).stage;
        sawing += u64::from(stage == Work::Milling);
        if stage == Work::Inside {
            break;
        }
    }
    assert!(sawing >= SECOND);
    let rig = workshop(&state);
    assert_eq!(rig.stage, Work::Inside);
    let repair = rig.loft().unwrap();
    let board = repair.deck.timber.body;
    assert_ne!(board, lost);
    assert_eq!(load, Some(board.entity));
    assert_eq!(repair.deck.support, loft.deck.support);
    let rest = rig.stand.unwrap();
    let world = state.arena.world().unwrap();
    assert!(rest.clamped(world, &rig.jet));
    let cut = world.body_mass(board).unwrap();
    assert_eq!(board, stock);
    assert!((cut - 0.01125).abs() < 1e-6);
    assert!((cut - world.body_mass(lost).unwrap()).abs() < 1e-6);
    assert!((world.body_mass(rest.timber.body).unwrap() + cut - mass).abs() < 1e-6);
    assert!(state.grove.iter().any(|tree| {
        [lost, board, loft.roof.timber.body, rest.timber.body]
            .into_iter()
            .all(|id| tree.offcuts().iter().any(|piece| piece.body == id))
    }));
    assert!(
        state
            .grove
            .iter()
            .all(|tree| !tree.can_saw_floor(world, rest.timber.body))
    );
    assert!(repair.intact(world));
}

fn carrying_the_last_spare() -> (ClockState, Loft) {
    let mut state = dropped_deck();
    let original = workshop(&state).loft().unwrap();
    let falls = spaceling(&state).knockdowns;
    wait_for(&mut state, Work::Milling, 15);
    wait_for(&mut state, Work::Building, 10);
    let plan = workshop(&state).loft().unwrap();
    assert_ne!(plan.deck.timber.body, original.deck.timber.body);
    assert_eq!(plan.roof.timber.body, original.roof.timber.body);
    // Catch the long return flight a few seconds before touchdown.
    for _ in 0..10 * SECOND {
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        let branch = world.collider_body(plan.deck.support).unwrap();
        if (world.motion(branch).unwrap().position.x - pilot.feet.x).abs() < 10.3 {
            assert_eq!(pilot.knockdowns, falls);
            assert_eq!(
                pilot.spaceling.grip(world).unwrap().collider.entity,
                plan.deck.timber.body.entity
            );
            assert!(plan.roof.anchored(world));
            return (state, plan);
        }
        advance_clock(&mut state);
    }
    panic!("never brought the spare within reach of the tree")
}

#[test]
fn a_second_storm_can_drop_the_last_spare_and_the_pilot_can_still_recover_it() {
    let (mut state, plan) = carrying_the_last_spare();
    let falls = spaceling(&state).knockdowns;
    let spare = plan.deck.timber.body;
    let remainder = workshop(&state).stand.unwrap().timber.body;
    // The ordinary flight can now finish the delivery. With less
    // charge, only the empty-handed diversion is affordable.
    assert!(spaceling_mut(&mut state).spaceling.set_energy(0.35));
    interrupt_flight(&mut state, ClockRainAmount::Light);
    let mut lifted = false;
    for _ in 0..30 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        let rig = workshop(&state);
        assert_ne!(rig.stage, Work::Milling);
        assert!(plan.roof.anchored(world));
        assert_eq!(pilot.knockdowns, falls);
        if pilot.spaceling.jetpack().unwrap().active
            && let Some(load) = pilot.spaceling.grip(world)
        {
            assert_eq!(load.collider.entity, spare.entity);
            lifted = true;
        }
        if rig.stage == Work::Inside {
            break;
        }
    }
    assert!(lifted);
    assert_eq!(workshop(&state).stage, Work::Inside);
    assert_eq!(workshop(&state).stand.unwrap().timber.body, remainder);
    stay_through_drain(&mut state, plan);
}

#[test]
fn a_spare_roof_goes_up_first_then_the_original_deck() {
    let mut state = outbound(Roof, Approaching(2.9));
    interrupt_flight(&mut state, ClockRainAmount::Light);
    let before = workshop(&state).loft().unwrap();
    assert_eq!(
        before.inspect(&spaceling(&state).spaceling, state.arena.world().unwrap()),
        Some(BoardWork::Replace)
    );
    wait_for(&mut state, Work::Milling, 15);
    assert!(before.stock_peg().anchored(state.arena.world().unwrap()));
    wait_for(&mut state, Work::Building, 10);
    let plan = workshop(&state).loft().unwrap();
    assert_eq!(plan.roof.support, before.roof.support);
    assert_eq!(plan.deck.timber.body, before.deck.timber.body);
    assert_ne!(plan.roof.timber.body, before.roof.timber.body);
    let mut flights = Vec::new();
    for _ in 0..35 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let suit = &spaceling(&state).spaceling;
        assert!(world.contains_body(before.roof.timber.body));
        if let Some(g) = suit.grip(world)
            && suit.jetpack().unwrap().active
            && flights.last() != Some(&g.collider.entity)
        {
            assert_eq!(plan.roof.anchored(world), !flights.is_empty());
            flights.push(g.collider.entity);
        }
        if workshop(&state).stage == Work::Inside {
            break;
        }
    }
    assert_eq!(
        flights,
        [plan.roof.timber.body.entity, before.deck.timber.body.entity]
    );
    assert_eq!(workshop(&state).stage, Work::Inside);
    assert!(plan.intact(state.arena.world().unwrap()));
}

#[test]
fn an_open_drain_can_take_both_the_deck_and_the_mill() {
    let mut state = outbound(Deck, Approaching(3.15));
    leave_only_landing_charge(&mut state);
    interrupt_flight(&mut state, ClockRainAmount::Heavy);
    let rig = workshop(&state);
    let loft = rig.loft().unwrap();
    let world = state.arena.world().unwrap();
    assert!(!world.contains_body(loft.deck.timber.body));
    assert!(!rig.stand.unwrap().clamped(world, &rig.jet));
    let motor = rig.jet.body();
    let retired = world.motion(motor).unwrap();
    assert!(retired.position.y < spaceling(&state).layout.debris_cutoff());
    assert!(world.body_solid_bounds(motor).is_none());
    assert!(loft.roof.anchored(world));
    wait_for(&mut state, Work::Stopped, 10);
    for _ in 0..10 * SECOND {
        advance_clock(&mut state);
        assert_eq!(workshop(&state).stage, Work::Stopped);
        let world = state.arena.world().unwrap();
        assert_eq!(world.motion(motor), Some(retired));
        assert!(!loft.intact(world));
    }
    spaceling_mut(&mut state).skip(STAY_TICKS + GRACE_TICKS);
    for _ in 0..=3 * SECOND {
        advance_clock(&mut state);
    }
    assert!(state.stranded.spaceling.is_none());
    assert!(!state.arena.world().unwrap().contains_entity(motor.entity));
}

// Close enough to fall across two branches. The deck is still
// on the bank and the roof is out of reach from the ground.
fn straddling_roof() -> ClockState {
    let mut state = outbound(Roof, Approaching(2.05));
    interrupt_flight(&mut state, ClockRainAmount::Light);
    state
}

#[test]
fn a_roof_straddling_two_branches_is_straightened_by_hand() {
    let mut state = straddling_roof();
    wait_for(&mut state, Work::Returning, 10);
    let loft = workshop(&state).loft().unwrap();
    let roof = loft.roof;
    let world = state.arena.world().unwrap();
    let Some(BoardWork::StoreDeck(at)) = loft.inspect(&spaceling(&state).spaceling, world) else {
        panic!("expected to save the exposed deck before straightening the roof");
    };
    assert!(at.distance_to(world.motion(loft.deck.timber.body).unwrap().position) < 0.5);
    assert!(at.distance_to(world.motion(roof.timber.body).unwrap().position) > 20.);
    // The centre starts on the next branch along.
    let distance = |world: &PhysicsWorld| {
        let bearing = world
            .motion(world.collider_body(roof.support).unwrap())
            .unwrap();
        (world.motion(roof.timber.body).unwrap().position.x - bearing.position.x).abs()
    };
    assert!(distance(world) > 0.5);
    let mut gripped = false;
    for _ in 0..40 * SECOND {
        advance_clock(&mut state);
        let suit = &spaceling(&state).spaceling;
        let world = state.arena.world().unwrap();
        if suit
            .grip(world)
            .is_some_and(|g| g.collider.entity == roof.timber.body.entity)
        {
            assert_eq!(
                suit.snapshot(world).unwrap().support.unwrap().collider,
                roof.support
            );
            assert!(!roof.anchored(world));
            assert!(storage::loose_on_ledge(world, loft));
            gripped = true;
        }
        if workshop(&state).stage == Work::Inside {
            break;
        }
    }
    assert!(gripped);
    let world = state.arena.world().unwrap();
    assert!(loft.intact(world));
    assert!(distance(world) < 0.12);
    assert_eq!(workshop(&state).stage, Work::Inside);
}

fn before_first_pickup() -> (ClockState, Loft) {
    let mut state = yard();
    wait_for(&mut state, Work::Building, 95);
    no_hand_joint(&state);
    let loft = workshop(&state).loft().unwrap();
    (state, loft)
}

fn interrupt_recovered_roof(distance: f32) -> ClockState {
    let (mut state, loft) = before_first_pickup();
    let falls = spaceling(&state).knockdowns;
    start(&mut state, ClockEventKind::Rain);
    wait_for(&mut state, Work::Returning, 80);
    wait_for(&mut state, Work::Building, 10);
    for _ in 0..20 * SECOND {
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        let lip = world
            .motion(world.collider_body(loft.roof.support).unwrap())
            .unwrap()
            .position;
        if (lip.x - pilot.feet.x).abs() < distance && pilot.spaceling.grip(world).is_some() {
            assert_eq!(pilot.knockdowns, falls);
            start(&mut state, ClockEventKind::Rain);
            return state;
        }
        advance_clock(&mut state);
    }
    panic!("never carried the recovered roof to the branch")
}

#[test]
fn an_interrupted_long_carry_finishes_the_crossing_empty_to_recharge() {
    let mut state = interrupt_recovered_roof(4.8);
    let loft = workshop(&state).loft().unwrap();
    let falls = spaceling(&state).knockdowns;
    assert!(spaceling(&state).spaceling.energy() < 0.5);
    let mut recharged = false;
    for _ in 0..15 * SECOND {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        assert_eq!(pilot.knockdowns, falls);
        assert!(pilot.spaceling.grip(world).is_none());
        let suit = pilot.spaceling.snapshot(world).unwrap();
        if suit
            .support
            .is_some_and(|s| s.collider == loft.roof.support)
        {
            recharged |= suit.energy > 0.9;
        }
        if pilot.phase == Phase::Sheltering {
            assert!(recharged);
            assert!(suit.energy > 0.);
            return;
        }
    }
    panic!("never reached shelter under the pilot's own power")
}

#[test]
fn the_faster_empty_return_can_divert_to_a_digit_before_reaching_the_peg() {
    let state = interrupt_empty_return(12.);
    assert!(spaceling(&state).spaceling.energy() > 0.77);
    assert!(recharge_before_cover(state).is_none());
}

#[test]
fn brake_before_the_peg_to_keep_charge_for_the_last_move_onto_the_digit() {
    let state = interrupt_empty_return(8.);
    assert!(spaceling(&state).spaceling.energy() > 0.7);
    let stop = recharge_before_cover(state).expect("recharge on the way down");
    assert!(stop.from_deck > 1.5);
    assert!(stop.gained > JUMP_TAKEOFF_ENERGY);
}

#[test]
fn a_nearly_level_return_needs_a_recharge_even_with_most_of_the_pack_left() {
    let state = interrupt_empty_return(6.);
    let suit = spaceling(&state)
        .spaceling
        .snapshot(state.arena.world().unwrap())
        .unwrap();
    assert!((2. / 3. ..0.75).contains(&suit.energy));
    assert!(suit.motion.linear_velocity.y.abs() < 0.5);
    // Braking early leaves more in the pack on touchdown. Recover
    // enough to pay for the next jump before leaving the panel.
    let stop = recharge_before_cover(state).unwrap();
    assert!(stop.from_deck > 1.);
    assert!(stop.gained > JUMP_TAKEOFF_ENERGY);
}

#[test]
fn rain_on_the_way_down_to_distant_stock_leaves_time_to_land_and_charge() {
    let state = interrupt_empty_return(1.15);
    let suit = spaceling(&state)
        .spaceling
        .snapshot(state.arena.world().unwrap())
        .unwrap();
    assert!(suit.motion.linear_velocity.y < -2.);
    let stop = recharge_before_cover(state).unwrap();
    assert!(stop.from_deck < 1.);
    assert!(stop.gained > JUMP_TAKEOFF_ENERGY);
}

fn interrupt_empty_return(distance: f32) -> ClockState {
    empty_return(distance, ClockRainAmount::Light)
}

fn empty_return(distance: f32, amount: ClockRainAmount) -> ClockState {
    let mut state = flooded_takeoff();
    let falls = spaceling(&state).knockdowns;
    let loft = workshop(&state).loft().unwrap();
    for _ in 0..30 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        assert_eq!(pilot.knockdowns, falls);
        let suit = pilot.spaceling.snapshot(world).unwrap();
        let deck = world.motion(loft.deck.timber.body).unwrap();
        if loft.roof.anchored(world)
            && !suit.grounded()
            && pilot.feet.distance_to(deck.position) < distance
        {
            assert!(loft.stock_peg().anchored(world));
            assert!(pilot.spaceling.grip(world).is_none());
            state.config.rain_amount = amount;
            start(&mut state, ClockEventKind::Rain);
            return state;
        }
    }
    panic!("never flew back for the pegged deck")
}

struct BankStop {
    from_deck: f32,
    gained: f32,
}

/// Record the first landing and charge recovered before reaching the digit.
fn recharge_before_cover(mut state: ClockState) -> Option<BankStop> {
    let loft = workshop(&state).loft().unwrap();
    let falls = spaceling(&state).knockdowns;
    let mut landed_at = None;
    let mut recovered = 0.0_f32;
    for _ in 0..15 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        assert_eq!(pilot.knockdowns, falls);
        assert_eq!(pilot.swim.breath_used, 0);
        assert!(pilot.spaceling.grip(world).is_none());
        assert!(loft.roof.anchored(world));
        let suit = pilot.spaceling.snapshot(world).unwrap();
        assert!(suit.energy > 0.);
        if suit
            .support
            .is_some_and(|s| canonical::ARENA_FLOOR.contains(&s.collider.entity.value()))
        {
            let (first, _) = landed_at.get_or_insert_with(|| {
                let deck = world.motion(loft.deck.timber.body).unwrap().position;
                (suit.energy, (deck.x - pilot.feet.x).abs())
            });
            recovered = recovered.max(suit.energy - *first);
        }
        if pilot.phase == Phase::Sheltering {
            assert_eq!(workshop(&state).stage, Work::Away);
            assert!(suit.energy > 0.01);
            return landed_at.map(|(_, from_deck)| BankStop {
                from_deck,
                gained: recovered,
            });
        }
    }
    panic!("never reached shelter after the empty return")
}

#[derive(Clone, Copy)]
enum Rest {
    Flat,
    Upright,
}

// Set up a catch on the chosen bough. Wait until the panel is
// closed and the pilot is away, then let the loose board drop
// the last few centimetres and settle before the next survey.
fn caught_on(state: &mut ClockState, board: BodyId, branch: ColliderId, dx: f32, rest: Rest) {
    for _ in 0..SECOND {
        advance_clock(state);
    }
    assert_eq!(workshop(state).stage, Work::Away);
    no_hand_joint(state);
    let world = state.arena.world().unwrap();
    let at = world
        .motion(world.collider_body(branch).unwrap())
        .unwrap()
        .position;
    let top = world
        .nearest_boundary_point(branch, at + Vec2::Y)
        .unwrap()
        .0;
    match rest {
        Rest::Flat => loose_at(state, board, top + Vec2::new(dx, 0.06)),
        Rest::Upright => rest_at(state, board, top + Vec2::new(dx, 0.28), 0.),
    }
}

fn caught_deck(dx: f32, rest: Rest) -> ClockState {
    catch_on_return(outbound(Deck, Approaching(0.8)), dx, rest)
}

fn catch_on_return(mut state: ClockState, dx: f32, rest: Rest) -> ClockState {
    leave_only_landing_charge(&mut state);
    interrupt_flight(&mut state, ClockRainAmount::Light);
    let loft = workshop(&state).loft().unwrap();
    caught_on(
        &mut state,
        loft.deck.timber.body,
        loft.deck.support,
        dx,
        rest,
    );
    wait_for(&mut state, Work::Returning, 10);
    let world = state.arena.world().unwrap();
    assert!(loft.roof.anchored(world) && storage::loose_on_ledge(world, loft));
    state
}

fn stay_through_drain(state: &mut ClockState, loft: Loft) {
    // The branches can move apart as the bank springs back after
    // the event ends. Keep watching the pilot through that motion.
    let falls = spaceling(state).knockdowns;
    start(state, ClockEventKind::Rain);
    let mut after = 0;
    while after < 3 * SECOND {
        advance_clock(state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(state);
        assert_eq!(workshop(state).stage, Work::Inside);
        assert!(loft.intact(world));
        assert_eq!(pilot.knockdowns, falls);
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
        after += u64::from(state.active_event.is_none());
    }
}
