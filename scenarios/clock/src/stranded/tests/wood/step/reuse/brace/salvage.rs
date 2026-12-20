//! The same two boards, on a different surface. The pilot has to
//! choose and finish both trips.
use super::*;

pub(super) fn boards(state: &ClockState) -> Vec<(BodyId, Vec2, f32)> {
    let world = state.arena.world().unwrap();
    state
        .grove
        .iter()
        .flat_map(|tree| tree.offcuts())
        .map(|piece| (piece.body, piece.half, world.body_mass(piece.body).unwrap()))
        .collect()
}

pub(super) fn rebuild(
    state: &mut ClockState,
    home: Block,
    step: BodyId,
    cleat: BodyId,
    upper: BodyId,
    advance: fn(&mut ClockState),
) -> Block {
    let seam = ledges::seam(step);
    let inventory = boards(state);
    assert_eq!(inventory.len(), 3);
    assert_eq!(fittings(state), 1);
    let mut last = Stage::Delivered;
    let mut lifts = Vec::new();
    let mut opening = 0;
    let mut fitting = 0;
    let mut shelf = None;
    let mut sighted = false;
    for _ in 0..60 * SECOND {
        advance(state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(state);
        let job = trip(state);
        let foot = pilot
            .spaceling
            .snapshot(world)
            .unwrap()
            .support
            .map(|s| s.collider.entity);
        if opening == 0
            && job.stage == Stage::Approaching
            && foot.is_some_and(|id| canonical::ARENA_FLOOR.contains(&id.value()))
        {
            sighted |= !pilot
                .spaceling
                .visible_material(world, |id| id.entity == step.entity)
                .is_empty();
        }
        match job.stage {
            Stage::Dismantling => {
                assert!(sighted);
                assert_eq!(foot, Some(cleat.entity));
                assert!(pilot.hand().is_some());
                no_hand_joint(state);
                assert!(world.contains_joint(seam));
                assert!(!world.contains_joint(home.anchor()));
                assert!(!pilot.shelter.knows_step(step, home));
                opening += 1;
            }
            Stage::Carrying => {
                assert_eq!(opening, SECOND);
                if last != job.stage {
                    lifts.push(job.entity);
                }
                let grip = pilot.spaceling.grip(world).unwrap();
                assert_eq!(grip.collider.entity.value(), job.entity);
                assert!(world.connection(seam).is_none());
                assert!(!world.contains_joint(home.anchor()));
            }
            Stage::Delivered if job.stage != last => {
                if lifts.len() == 1 {
                    assert_eq!(job.entity, step.entity.value());
                    let site = standing_on(state, step);
                    assert_eq!(site.key, home.key);
                    assert_ne!(home.surface, site.surface);
                    assert_eq!(
                        pilot.shelter.protection(site, Some(step)),
                        Protection::Untested
                    );
                    assert!(pilot.shelter.knows_step(step, site));
                    assert_eq!(fittings(state), 0);
                    assert!(world.motion(cleat).unwrap().position.y < site.feet.y - 5.);
                    shelf = Some(site);
                } else {
                    assert_eq!(lifts, [step.entity.value(), cleat.entity.value()]);
                    assert_eq!(fitting, SECOND);
                    let site = shelf.unwrap();
                    assert_eq!(standing_on(state, cleat), site);
                    assert_eq!(boards(state), inventory);
                    assert!(site.braced(world, step));
                    assert_eq!(world.connection(site.anchor()).unwrap().body, cleat);
                    assert_eq!(fittings(state), 2);
                    assert!(pilot.shelter.steps().any(|(id, _)| id == upper));
                    assert_eq!(pilot.shelter.steps().len(), 2);
                    return site;
                }
            }
            Stage::Fitting => {
                assert!(pilot.hand().is_some());
                assert_eq!(foot, Some(cleat.entity));
                assert_eq!(fittings(state), 0);
                fitting += 1;
            }
            Stage::Abandoned | Stage::Cutting | Stage::Pulling => panic!("{job:?}"),
            _ => {}
        }
        last = job.stage;
    }
    panic!(
        "unfinished recovery with lifts {lifts:?}, {:?}",
        trip(state)
    )
}

#[test]
fn a_descent_to_the_fallen_pair_clears_the_other_step() {
    let Build {
        mut state,
        home,
        step,
        upper,
        cleat,
        ..
    } = braced_at(4085);
    let shelf = standing_on(&state, upper);
    shower(&mut state, upper, ClockRainAmount::Heavy);
    for _ in 0..65 * SECOND {
        tick(&mut state);
    }
    read(&mut state, [12, 33, 50]);
    assert_eq!(
        until_trip(&mut state, Stage::Approaching, 10 * SECOND).entity,
        step.entity.value()
    );
    let pilot = spaceling(&state);
    assert!(pilot.feet.x < shelf.feet.x && pilot.feet.y > shelf.feet.y);
    let edge = CELL_HALF * pilot.layout.pitch;
    let mut crossed = false;
    for _ in 0..10 * SECOND {
        tick(&mut state);
        let pilot = spaceling(&state);
        if (pilot.feet.x - shelf.feet.x).abs() <= edge {
            let world = state.arena.world().unwrap();
            let top = world.body_solid_bounds(upper).unwrap().1;
            assert!(pilot.feet.y > top.y);
            crossed = true;
        }
        if pilot.feet.x > shelf.feet.x + edge {
            break;
        }
    }
    assert!(crossed);
    rebuild(&mut state, home, step, cleat, upper, tick);
}

#[test]
fn a_pilot_that_notices_the_fall_can_rebuild_before_the_next_shower() {
    let Build {
        mut state,
        step,
        cleat,
        home,
        upper,
        ..
    } = braced_at(4133);
    shower(&mut state, upper, ClockRainAmount::Light);
    // Catch the builder on a fresh perch with a long wait still ahead.
    for _ in 0..5300 {
        tick(&mut state);
    }
    let pilot = spaceling(&state);
    assert_eq!(pilot.phase, Phase::Standing);
    assert!(pilot.until > pilot.age + 10 * SECOND);
    read(&mut state, [12, 33, 50]);
    let change = state.simulation_tick();
    let job = until_trip(&mut state, Stage::Approaching, 3 * SECOND);
    assert_eq!(job.entity, step.entity.value());
    rebuild(&mut state, home, step, cleat, upper, tick);
    assert!(state.simulation_tick() < change + 33 * SECOND);
}

#[test]
fn the_pilot_can_climb_out_of_the_fallen_tree_after_an_interrupted_rebuild() {
    use ClockRainAmount::{Heavy, Light, Medium};

    let Build {
        mut state,
        upper,
        cleat,
        ..
    } = braced_at(5507);
    shower(&mut state, upper, Medium);
    for _ in 0..2096 {
        tick(&mut state);
    }
    read(&mut state, [12, 33, 50]);
    // The downpour catches the return trip just off the ground.
    for _ in 0..1770 {
        tick(&mut state);
    }
    assert_eq!(trip(&state).stage, Stage::Carrying);
    assert_eq!(trip(&state).entity, cleat.entity.value());
    for amount in [Heavy, Light] {
        state.config.rain_amount = amount;
        start(&mut state, ClockEventKind::Rain);
        while state.event_kind().is_some() {
            tick(&mut state);
        }
        for _ in 0..3400 {
            tick(&mut state);
        }
    }
    let pilot = spaceling(&state);
    assert!(matches!(pilot.place, Place::Floor(_)));
    assert_eq!(trip(&state).stage, Stage::Abandoned);
    // A diagonal takeoff here would catch the helmet under a branch.
    state.config.rain_amount = Medium;
    start(&mut state, ClockEventKind::Rain);
    for _ in 0..8 * SECOND {
        tick(&mut state);
        if spaceling(&state).phase == Phase::Sheltering {
            break;
        }
    }
    let pilot = spaceling(&state);
    assert_eq!(pilot.phase, Phase::Sheltering);
    assert!(pilot.perch.unwrap().covered);
    assert!(pilot.spaceling.energy() > 0.);
}

fn remove_support(build: &mut Build, minute: u8, delay: u64) {
    let state = &mut build.state;
    shower(state, build.upper, ClockRainAmount::Heavy);
    for _ in 0..delay {
        tick(state);
    }
    read(state, [12, minute, 50]);
    assert_eq!(fittings(state), 1);
    assert!(!spaceling(state).shelter.knows_step(build.step, build.home));
}

#[test]
fn rain_on_the_last_tick_of_dismantling_preserves_the_pair() {
    let mut build = braced();
    remove_support(&mut build, 33, 400);
    let Build {
        mut state,
        step,
        cleat,
        ..
    } = build;
    until_trip(&mut state, Stage::Dismantling, 25 * SECOND);
    for _ in 1..SECOND {
        tick(&mut state);
    }
    assert_eq!(trip(&state).stage, Stage::Dismantling);
    assert!(spaceling(&state).hand().is_some());
    start(&mut state, ClockEventKind::Rain);
    tick(&mut state);
    assert_eq!(trip(&state).stage, Stage::Abandoned);
    assert!(spaceling(&state).hand().is_none());
    no_hand_joint(&state);
    let world = state.arena.world().unwrap();
    assert!(world.contains_joint(ledges::seam(step)));
    assert_eq!(
        world.connection(ledges::seam(step)).unwrap().root_body,
        cleat
    );
}

fn rebuild_after_change(build: &mut Build, minute: u8) {
    remove_support(build, minute, 400);
    let state = &mut build.state;
    // Start the downpour while the pilot is back on the spare step.
    let flood_at = state.simulation_tick() + 3485;
    build.home = rebuild(
        state,
        build.home,
        build.step,
        build.cleat,
        build.upper,
        tick,
    );
    assert!(state.simulation_tick() < flood_at);
    while state.simulation_tick() < flood_at {
        tick(state);
    }
    standing_on(state, build.upper);
}

fn after_flood(build: Build, release: bool) -> (u64, u64) {
    let Build {
        mut state,
        home: restored,
        step,
        upper,
        ..
    } = build;
    let high = standing_on(&state, upper);
    if release {
        let world = state.arena.world_mut().unwrap();
        assert!(world.remove_connection(restored.anchor()));
        assert!(world.remove_connection(ledges::seam(step)));
    }
    shower(&mut state, upper, ClockRainAmount::Heavy);
    assert_eq!(standing_on(&state, upper), high);
    assert_eq!(
        restored.braced(state.arena.world().unwrap(), step),
        !release
    );
    for _ in 0..57 * SECOND {
        tick(&mut state);
    }
    // Remove the refuge, leaving the latest work site lit.
    let minute = state.reading().unwrap().minute();
    read(&mut state, [12, minute + 10, 50]);
    for _ in 0..3 * SECOND {
        tick(&mut state);
    }
    assert!(!spaceling(&state).shelter.knows_step(upper, high));
    state.config.rain_amount = ClockRainAmount::Light;
    start(&mut state, ClockEventKind::Rain);
    let (mut aboard, mut wet) = (0, 0);
    while let Some(ActiveEvent::Rain(rain)) = &state.active_event {
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        let foot = pilot.spaceling.snapshot(world).unwrap().support;
        if foot.is_some_and(|s| s.collider.entity == step.entity) {
            assert_eq!(pilot.perch, Some(restored));
            aboard += 1;
        }
        wet += u64::from(
            pilot
                .perch
                .is_some_and(|site| site.wet_boot(rain, pilot.feet, pilot.angle)),
        );
        tick(&mut state);
    }
    if !release {
        assert_eq!(standing_on(&state, step), restored);
    }
    (aboard, wet)
}

#[test]
fn rebuilding_both_joints_gives_the_pilot_a_way_back_after_a_flood() {
    let run = |release| {
        let mut build = braced();
        for _ in 0..4 * SECOND {
            tick(&mut build.state);
        }
        rebuild_after_change(&mut build, 33);
        after_flood(build, release)
    };
    let (aboard, wet) = run(false);
    let (loose, exposed) = run(true);
    assert!(aboard > 55 * SECOND && wet < SECOND);
    assert_eq!(loose, 0);
    assert!(exposed > wet + 9 * SECOND);
}

#[test]
fn the_same_two_boards_can_serve_through_repeated_rebuilds() {
    let mut build = braced();
    let inventory = boards(&build.state);
    let block_on_right = |build: &Build| {
        let world = build.state.arena.world().unwrap();
        world.motion(build.cleat).unwrap().position.x > world.motion(build.step).unwrap().position.x
    };
    for minute in [33, 35, 36] {
        rebuild_after_change(&mut build, minute);
        assert!(block_on_right(&build));
    }

    // Soil from the tree now occupies the usual landing on the left.
    // Lift past the bank, pick up the block from the right instead
    // and swing it onto the other end of the step.
    rebuild_after_change(&mut build, 38);
    assert!(!block_on_right(&build));
    assert_eq!(boards(&build.state), inventory);
    let (aboard, wet) = after_flood(build, false);
    assert!(aboard > 55 * SECOND && wet < SECOND);
}

// Start rain at three points on the same approach to the block.
// Under the bank the pilot can still get to the step it just delivered.
enum Takeoff {
    LowCharge,
    BankTooClose,
    ClimbFirst,
    TurnUnderLedge,
}

fn interrupt_pickup(before: u64, takeoff: Takeoff) -> (ClockState, BodyId, Block) {
    let Build {
        mut state,
        start: delivered,
        upper,
        step,
        cleat,
        ..
    } = braced();
    while state.simulation_tick() < delivered + 6430 {
        tick(&mut state);
    }
    for amount in [ClockRainAmount::Medium, ClockRainAmount::Light] {
        shower(&mut state, upper, amount);
    }
    assert_eq!(shower(&mut state, upper, ClockRainAmount::Light), 0);
    let high = standing_on(&state, upper);
    for _ in 0..4400 {
        tick(&mut state);
    }
    read(&mut state, [12, 33, 50]);
    for _ in 0..before {
        tick(&mut state);
    }

    // First it lands and charges, then it walks under the ledge.
    let job = trip(&state);
    assert_eq!(job.stage, Stage::Approaching);
    assert_eq!(job.entity, cleat.entity.value());
    let pilot = spaceling(&state);
    let world = state.arena.world().unwrap();
    let suit = pilot.spaceling.snapshot(world).unwrap();
    assert!(canonical::ARENA_FLOOR.contains(&suit.support.unwrap().collider.entity.value()));
    assert_eq!(
        pilot.shelter.protection(high, Some(upper)),
        Protection::Proven
    );
    assert!(pilot.shelter.steps().any(|(id, _)| id == step));
    let (lo, hi) = world.body_solid_bounds(upper).unwrap();
    let offset = Vec2::new((lo.x + hi.x) / 2., hi.y) - pilot.feet;
    let charged = suit.energy >= pilot.departure_energy(offset);
    let clear = pilot.clear_step_launch(world, offset);
    let vertical = pilot.clear_crossing(world, pilot.feet + Vec2::Y * offset.y);
    let expected = match takeoff {
        Takeoff::LowCharge => {
            assert!(!charged && clear);
            step
        }
        Takeoff::BankTooClose => {
            assert!(charged && !vertical && !clear);
            step
        }
        Takeoff::ClimbFirst => {
            assert!(charged && vertical && clear);
            upper
        }
        Takeoff::TurnUnderLedge => {
            assert!(charged && !vertical && clear);
            upper
        }
    };

    state.config.rain_amount = ClockRainAmount::Heavy;
    start(&mut state, ClockEventKind::Rain);
    assert_eq!(trip(&state).stage, Stage::Abandoned);
    no_hand_joint(&state);
    let target = spaceling(&state).flight.and_then(|f| f.step);
    assert_eq!(target.map(|c| c.entity), Some(expected.entity));
    (state, upper, high)
}

#[test]
fn the_step_is_a_stop_when_the_pack_is_low_or_there_is_no_room_to_brake() {
    interrupt_pickup(1364, Takeoff::LowCharge);
    interrupt_pickup(1405, Takeoff::BankTooClose);
}

#[test]
fn enough_charge_on_the_floor_can_save_a_proven_step_before_it_floats() {
    save_upper_step(1367, Takeoff::ClimbFirst);
}

#[test]
fn room_to_brake_lets_the_pilot_turn_under_a_ledge_and_save_the_upper_step() {
    // A few more steps along the bank leave room to turn while
    // the ledge still blocks a vertical launch.
    save_upper_step(1410, Takeoff::TurnUnderLedge);
}

fn save_upper_step(before: u64, takeoff: Takeoff) {
    let (mut state, upper, high) = interrupt_pickup(before, takeoff);
    for _ in 0..5 * SECOND {
        tick(&mut state);
    }
    assert_eq!(supported_by(&state, upper), high);
    while state.event_kind().is_some() {
        tick(&mut state);
    }
    assert_eq!(supported_by(&state, upper), high);
}

#[test]
fn a_recharge_stop_leaves_room_to_divert_if_the_higher_step_floats_away() {
    use ClockRainAmount::{Heavy, Light};

    let Build {
        mut state,
        home,
        step,
        cleat,
        upper,
        start: delivered,
    } = braced();
    // Let the pilot leave the upper step to explore before the rain.
    while state.simulation_tick() < delivered + 9000 {
        tick(&mut state);
    }
    let gap = 6500;
    let before = 2605;
    shower(&mut state, upper, Light);
    for _ in 0..gap - before {
        tick(&mut state);
    }
    read(&mut state, [12, 33, 50]);
    let rain_at = state.simulation_tick() + before;
    let restored = rebuild(&mut state, home, step, cleat, upper, tick);
    assert!(state.simulation_tick() < rain_at);
    while state.simulation_tick() < rain_at {
        tick(&mut state);
    }
    shower(&mut state, upper, Light);
    for _ in 0..322 * SECOND {
        tick(&mut state);
    }

    // The pilot is on the far side of the clock. The upper board
    // starts moving during the climb from the intermediate stop.
    state.config.rain_amount = Heavy;
    start(&mut state, ClockEventKind::Rain);
    let mut charge = 0_f32;
    let mut climbing = false;
    let mut diverted = false;
    while state.event_kind().is_some() {
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        let suit = pilot.spaceling.snapshot(world).unwrap();
        let target = pilot.flight.and_then(|f| f.step).map(|c| c.entity);
        if target == Some(upper.entity) {
            if suit.support.is_some_and(|s| s.collider.entity == perch()) {
                charge = charge.max(suit.energy);
            } else if !suit.grounded() {
                climbing = true;
            }
        }
        if climbing && !suit.grounded() && target == Some(step.entity) {
            assert!(restored.braced(world, step));
            diverted = true;
        }
        tick(&mut state);
    }
    assert!(charge > 0.7 && diverted);
    assert!(spaceling(&state).leaving.is_none());
    assert_eq!(spaceling(&state).phase, Phase::Standing);
}

#[test]
fn the_pair_can_be_opened_on_a_low_bank_even_when_the_step_lands_on_end() {
    let mut build = braced();
    let inventory = boards(&build.state);
    for minute in [33, 35, 36, 38] {
        rebuild_after_change(&mut build, minute);
    }
    remove_support(&mut build, 39, 8 * SECOND);
    // Give the falling pair a little drift toward the low bank.
    // Equal changes in velocity leave the seam and rotation alone.
    let world = build.state.arena.world_mut().unwrap();
    for wood in [build.step, build.cleat] {
        let mass = world.body_mass(wood).unwrap();
        assert!(world.apply_impulse(wood, Vec2::X * (mass * 0.10), true));
    }
    let Build {
        mut state,
        step,
        cleat,
        ..
    } = build;
    let flood = state.simulation_tick() + 3500;
    until_trip(&mut state, Stage::Dismantling, 25 * SECOND);
    let world = state.arena.world().unwrap();
    let floor = spaceling(&state).layout.floor_y;
    let bank = world
        .surface_contacts(ColliderId::new(cleat.entity, ColliderRole::PRIMARY, 0))
        .find(|s| s.normal.y > 0.98 && s.position.y > floor + 0.4)
        .expect("the block rests on the bank");
    assert!(
        world
            .surface_contacts(ColliderId::new(step.entity, ColliderRole::PRIMARY, 0))
            .any(|s| s.collider == bank.collider && s.normal.y > 0.98)
    );
    let pilot = spaceling(&state);
    assert_eq!(
        pilot
            .spaceling
            .snapshot(world)
            .unwrap()
            .support
            .unwrap()
            .collider
            .entity,
        cleat.entity
    );
    until_trip(&mut state, Stage::Delivered, 15 * SECOND);
    let site = standing_on(&state, step);
    let world = state.arena.world().unwrap();
    let (lo, hi) = world.body_solid_bounds(step).unwrap();
    assert!(hi.y - lo.y > hi.x - lo.x);
    assert_eq!(boards(&state), inventory);

    // A tall, narrow end is a poor place to land with a second
    // piece. Stay aboard as ballast until the downpour passes.
    assert!(state.simulation_tick() < flood);
    while state.simulation_tick() < flood {
        tick(&mut state);
    }
    assert_eq!(fittings(&state), 0);
    shower(&mut state, step, ClockRainAmount::Heavy);
    for _ in 0..57 * SECOND {
        tick(&mut state);
    }
    read(&mut state, [12, 49, 50]);
    for _ in 0..3 * SECOND {
        tick(&mut state);
    }
    assert_eq!(shower(&mut state, step, ClockRainAmount::Light), 0);
    assert_eq!(standing_on(&state, step), site);
    // The empty upper step can wash out of the room. Both pieces
    // from the fallen pair must still be here, unchanged.
    let remaining = boards(&state);
    assert!(remaining.iter().all(|piece| inventory.contains(piece)));
    for id in [step, cleat] {
        assert!(remaining.iter().any(|piece| piece.0 == id));
    }
}

fn aligned_before_downpour() -> Build {
    let mut build = braced_at(3505);
    let Build {
        ref mut state,
        upper,
        step,
        cleat,
        ..
    } = build;
    let shelf = standing_on(state, upper);
    shower(state, upper, ClockRainAmount::Medium);
    for _ in 0..2365 {
        tick(state);
    }
    read(state, [12, 33, 50]);
    until_trip(state, Stage::Fitting, 33 * SECOND);
    tick(state);

    // Interrupt the fit as it starts. The pilot has to come back
    // after the rain, this time with a gap between the pieces.
    let lower = supported_by(state, cleat);
    assert_eq!(trip(state).stage, Stage::Fitting);
    state.config.rain_amount = ClockRainAmount::Light;
    start(state, ClockEventKind::Rain);
    assert_eq!(trip(state).stage, Stage::Abandoned);
    while state.event_kind().is_some() {
        tick(state);
    }
    assert_eq!(fittings(state), 0);
    let mut returned = false;
    for _ in 0..4000 {
        tick(state);
        returned |= trip(state).stage == Stage::Aligning;
    }
    assert!(returned);
    assert!(lower.braced(state.arena.world().unwrap(), step));
    shower(state, upper, ClockRainAmount::Medium);

    // A single wet shower makes the untried lower step look better.
    // It can hold without ballast. Guard the loose one in the flood.
    for _ in 0..4000 {
        tick(state);
    }
    let memory = &spaceling(state).shelter;
    assert_eq!(memory.protection(shelf, Some(upper)), Protection::Exposed);
    assert_eq!(memory.protection(lower, Some(step)), Protection::Untested);
    assert!(memory.compare_steps(step, upper).is_gt());

    build.home = lower;
    build
}

#[test]
fn the_pilot_can_back_out_past_the_landing_and_ride_out_touchdown() {
    let mut build = aligned_before_downpour();
    for _ in 0..3 * SECOND {
        tick(&mut build.state);
    }
    // The second fall carries the step past its landing mark, with
    // the pilot still needing to pick it up from the right.
    rebuild_after_change(&mut build, 35);

    // The next landing rocks the braced step under the pilot. It
    // must settle on the wood instead of diverting on first contact.
    let (aboard, wet) = after_flood(build, false);
    assert!(aboard > 50 * SECOND && wet < SECOND);
}

#[test]
fn keeping_the_loose_step_above_a_repaired_one_leaves_both_available() {
    let Build {
        mut state,
        home: lower,
        step,
        upper,
        ..
    } = aligned_before_downpour();
    shower(&mut state, upper, ClockRainAmount::Heavy);
    assert!(lower.braced(state.arena.world().unwrap(), step));

    // The upper digit changes shortly before the next rain.
    for _ in 0..27 * SECOND {
        tick(&mut state);
    }
    read(&mut state, [12, 43, 50]);
    for _ in 0..3 * SECOND {
        tick(&mut state);
    }
    assert!(shower(&mut state, step, ClockRainAmount::Light) < SECOND);
    assert_eq!(standing_on(&state, step), lower);
}
