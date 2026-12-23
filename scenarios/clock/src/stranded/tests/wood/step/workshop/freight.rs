//! Two openings reach the same job with different tank landings. Keep
//! the duel, the fall, the operator, the material and the running face.
use super::*;
use engine_common::{ClockPlankDelivery, ClockPlankRoute as Route};

mod floor;

fn tested_at(seed: u64, reading: [u8; 3], delay: u64) -> Option<ClockState> {
    let mut state = first_shower_after(4. / 3., seed, reading, advance_clock, delay);
    drop_tree(&mut state, advance_clock);
    for _ in 0..60 * SECOND {
        advance_clock(&mut state);
        let pilot = state.stranded.spaceling.as_ref()?;
        if pilot
            .workshop
            .as_ref()
            .is_some_and(|s| s.stage == Work::Tested)
        {
            return Some(state);
        }
    }
    None
}

fn proven_at(seed: u64, reading: [u8; 3], first_delay: u64) -> ClockState {
    [first_delay, 0]
        .into_iter()
        .find_map(|delay| tested_at(seed, reading, delay))
        .expect("neither opening supplied a test stand")
}

pub(super) fn proven(first_delay: u64) -> ClockState {
    proven_at(41362, [12, 27, 45], first_delay)
}

fn planned() -> ClockState {
    let mut state = proven(0);
    wait_for(&mut state, Work::Sawing, 15);
    state
}

pub(super) fn wait_for(state: &mut ClockState, stage: Work, seconds: u64) {
    for _ in 0..seconds * SECOND {
        if workshop(state).stage == stage {
            return;
        }
        advance_clock(state);
    }
    panic!("wanted {stage:?}, got {:?}", spaceling(state).diagnostics())
}

fn target(state: &ClockState) -> ClockPlankDelivery {
    spaceling(state)
        .diagnostics()
        .workshop
        .unwrap()
        .delivery
        .unwrap()
}

// Both routes start from the same tested rig. Use the opening with
// the peg next to the motor, so the pilot need not jump across the gate.
fn gate(state: &mut ClockState) -> ColliderId {
    let shop = workshop(state);
    let bench = shop.stand.unwrap();
    let world = state.arena.world().unwrap();
    let start = world.motion(bench.timber.body).unwrap().position;
    let side = (start.x - world.motion(shop.jet.body()).unwrap().position.x).signum();
    // A 60 cm opening admits the 50 cm sled. The operator is 90 cm tall.
    let floor = spaceling(state).layout.floor_y;
    let id = PhysicsId::new(canonical::TEST_OBSTACLES.start + 1);
    let gate = ColliderId::new(id, ColliderRole::PRIMARY, 0);
    let world = state.arena.held_mut(Owner::Stranded).unwrap();
    assert!(world.insert_body(
        BodyId::new(id, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            position: Vec2::new(start.x + side * 0.35, floor + 1.),
            ..Default::default()
        },
        &[ColliderSpec::cuboid(gate, 0.05, 0.4)]
    ));
    gate
}

pub(super) fn with_gate() -> (ClockState, ColliderId) {
    let mut state = proven(60);
    let shop = workshop(&state);
    let bench = shop.stand.unwrap();
    let world = state.arena.world().unwrap();
    let x = world.motion(bench.timber.body).unwrap().position.x;
    let side = (x - world.motion(shop.jet.body()).unwrap().position.x).signum();
    assert!((bench.peg_head(world).unwrap().x - x) * side < 0.);
    let gate = gate(&mut state);
    (state, gate)
}

#[test]
fn send_the_sled_under_a_low_gate_and_fly_back_over_it_for_the_plank() {
    let (mut state, gate) = with_gate();
    let original = workshop(&state).stand.unwrap().timber;
    let world = state.arena.world().unwrap();
    let start = world.motion(original.body).unwrap().position.x;
    wait_for(&mut state, Work::Driving, 20);
    let job = target(&state);
    assert_eq!(job.route, Route::Sled);
    let side = (job.pickup_mm - job.target_mm).signum() as f32;
    let sled = workshop(&state).stand.unwrap();
    let mut through = false;
    let mut lifted = false;
    for _ in 0..130 * SECOND {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        assert!(world.surface_contacts(gate).next().is_none());
        let shop = workshop(&state);
        assert!(sled.clamped(world, &shop.jet));
        let x = world.motion(original.body).unwrap().position.x;
        if shop.stage == Work::AwaitingPickup {
            // Even the trailing edge of the original timber is through.
            assert!((x - start) * side > 0.40 + original.half.x);
            assert!((x * 1000. - job.target_mm as f32).abs() <= 70.);
            through = true;
        }
        if shop.stage == Work::Parked {
            if let Some(grip) = pilot.spaceling.grip(world) {
                assert_eq!(grip.collider.entity, original.body.entity);
                lifted |= pilot.feet.y > pilot.layout.floor_y + 10.;
            }
            let trip = pilot.diagnostics().wood_trip.unwrap();
            if trip.stage == Stage::Delivered && trip.step_on == Some(job.site) {
                assert!(through && lifted);
                let suit = pilot.spaceling.snapshot(world).unwrap();
                assert_eq!(suit.support.unwrap().collider.entity, original.body.entity);
                return;
            }
        }
    }
    panic!("never stood on the plank beyond the gate")
}

fn deliver() -> (ClockState, BodyId) {
    let mut state = proven_at(12249, [12, 28, 10], 0);
    wait_for(&mut state, Work::Sawing, 15);
    let job = target(&state);
    let original = workshop(&state).stand.unwrap();
    let plank = original.timber.body;
    assert_eq!(plank.entity.value(), job.plank);
    assert_eq!(job.error_mm, None);
    assert_eq!(job.pickup_mm.abs_diff(job.target_mm), 650);
    assert!(!original.anchored(state.arena.world().unwrap()));
    assert_eq!(job.route, Route::Direct);
    wait_for(&mut state, Work::Clearing, 10);
    let rig = workshop(&state).stand.unwrap();
    let deck = rig.timber.body;
    assert_ne!(plank, deck);
    let world = state.arena.world().unwrap();
    assert!((world.body_mass(deck).unwrap() - 0.045).abs() < 1e-5);
    assert!((world.body_mass(plank).unwrap() - 0.030).abs() < 1e-5);
    assert!(state.grove.iter().any(|tree| {
        [deck, plank]
            .iter()
            .all(|id| tree.offcuts().iter().any(|w| w.body == *id))
    }));
    let initial = world.motion(plank).unwrap().position.x;
    wait_for(&mut state, Work::AwaitingPickup, 6);
    let pilot = spaceling(&state);
    let info = pilot.diagnostics().workshop.unwrap();
    let world = state.arena.world().unwrap();
    assert!(rig.clamped(world, &workshop(&state).jet));
    let cargo = ColliderId::new(plank.entity, ColliderRole::PRIMARY, 0);
    assert!(
        world
            .surface_contacts(cargo)
            .any(|c| c.collider.entity == deck.entity && c.normal.y > 0.99)
    );
    assert!(pilot.spaceling.grip(world).is_none());
    let x = world.motion(plank).unwrap().position.x;
    assert!((x - initial).abs() < 0.01);
    assert!((x * 1000. - job.target_mm as f32).abs() <= 70.);
    assert_eq!(info.travel_mm, None);
    assert_eq!(info.remaining_ms, 500);
    assert_eq!(workshop(&state).fired, SECOND / 2);
    assert_eq!(target(&state).target_mm, job.target_mm);
    assert!(target(&state).error_mm.unwrap().abs() <= 70);

    // The old roof vanishes while the wood waits on the floor.
    let old = blocks_of(&state)
        .into_iter()
        .find(|b| b.key == job.site)
        .unwrap();
    let mut gone = false;
    let mut gripped = false;
    let mut standing_at_pickup = false;
    for _ in 0..115 * SECOND {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        let diag = pilot.diagnostics();
        let trip = diag.wood_trip.unwrap();
        let suit = pilot.spaceling.snapshot(world).unwrap();
        assert_eq!(trip.entity, job.plank);
        assert_eq!(diag.workshop.unwrap().remaining_ms, info.remaining_ms);
        if pilot.digits[3] == Some(1) && !gone {
            assert_eq!(workshop(&state).stage, Work::AwaitingPickup);
            assert!(!blocks_of(&state).contains(&old));
            gone = true;
        }
        if workshop(&state).stage == Work::Unloading
            && (pilot.feet.x * 1000. - job.pickup_mm as f32).abs() < 10.
            && pilot.phase == Phase::Standing
        {
            standing_at_pickup = true;
        }
        if trip.stage == Stage::Carrying {
            assert!(gone && standing_at_pickup);
            assert_eq!(
                pilot.spaceling.grip(world).unwrap().collider.entity,
                plank.entity
            );
            gripped |= pilot.feet.y > pilot.layout.floor_y + 10.;
        }
        if trip.stage == Stage::Delivered && trip.step_on.is_some() {
            assert!(gripped);
            assert_eq!(trip.step_on, Some(job.site));
            assert_ne!(pilot.perch.unwrap().surface, old.surface);
            assert_eq!(workshop(&state).stage, Work::Parked);
            assert_eq!(suit.support.unwrap().collider.entity, plank.entity);
            assert!(pilot.spaceling.grip(world).is_none());
            assert!(rig.clamped(world, &workshop(&state).jet));
            return (state, plank);
        }
    }
    panic!(
        "never stood on the plank: {:?}",
        spaceling(&state).diagnostics()
    )
}

#[test]
fn a_direct_lift_saves_the_motor_and_keeps_boots_dry_on_a_later_digit() {
    let mut first = None;
    for keep in [true, false] {
        let (mut state, plank) = deliver();
        for _ in 0..SECOND {
            advance_clock(&mut state);
        }
        let mark = (
            state.simulation_tick(),
            spaceling(&state).feet,
            target(&state),
        );
        assert_eq!(*first.get_or_insert(mark), mark);
        if !keep {
            // Give the same storm the same pilot on bare stone.
            let floor = spaceling(&state).layout.floor_y;
            let world = state.arena.world_mut().unwrap();
            let angle = world.motion(plank).unwrap().angle;
            assert!(world.set_pose(plank, Vec2::new(1., floor + 1.), angle, true));
        }
        start(&mut state, ClockEventKind::Rain);
        let mut wet = 0;
        for _ in 0..20 * SECOND {
            advance_clock(&mut state);
            let Some(ActiveEvent::Rain(rain)) = &state.active_event else {
                panic!("short shower");
            };
            let pilot = spaceling(&state);
            let ledge = pilot.perch.unwrap();
            if keep {
                let suit = pilot
                    .spaceling
                    .snapshot(state.arena.world().unwrap())
                    .unwrap();
                assert_eq!(suit.support.unwrap().collider.entity, plank.entity);
            }
            if ledge.wet_boot(rain, pilot.feet, pilot.angle) {
                wet += 1;
            }
        }
        if keep {
            assert_eq!(wet, 0);
        } else {
            assert!(wet > 5 * SECOND);
        }
    }
}

fn waiting_sled() -> ClockState {
    let (mut state, _) = with_gate();
    wait_for(&mut state, Work::Sawing, 15);
    assert_eq!(target(&state).route, Route::Sled);
    wait_for(&mut state, Work::Clearing, 10);
    read(&mut state, [12, 31, 0]);
    wait_for(&mut state, Work::AwaitingLedge, 5);
    state
}

#[test]
fn a_digit_change_before_ignition_saves_the_charge_for_a_fresh_ledge() {
    let mut state = waiting_sled();
    for _ in 0..5 * SECOND {
        advance_clock(&mut state);
        assert_eq!(workshop(&state).stage, Work::AwaitingLedge);
    }
    assert_eq!(
        spaceling(&state)
            .diagnostics()
            .workshop
            .unwrap()
            .remaining_ms,
        500
    );
    no_hand_joint(&state);
    let goal = target(&state);
    read(&mut state, [12, 32, 0]);
    wait_for(&mut state, Work::Driving, 30);
    assert_eq!(target(&state), goal);
    wait_for(&mut state, Work::AwaitingPickup, 2);
    assert!(target(&state).error_mm.unwrap().abs() <= 70);
}

#[test]
fn an_obstruction_while_the_sled_waits_prevents_a_restart() {
    check_obstruction(1.55);
    // Beyond the pilot's touchdown, still in the sled's braking lane.
    check_obstruction(2.23);
}

fn check_obstruction(distance: f32) {
    let mut state = waiting_sled();
    sled::block_at(&mut state, distance);
    read(&mut state, [12, 32, 0]);
    assert_eq!(spaceling(&state).phase, Phase::Standing);
    for _ in 0..10 * SECOND {
        advance_clock(&mut state);
        let info = spaceling(&state).diagnostics().workshop.unwrap();
        assert_eq!(info.stage, Work::AwaitingLedge);
        assert_eq!(info.remaining_ms, 500);
        assert_eq!(info.travel_mm, None);
    }
    let world = state.arena.world_mut().unwrap();
    assert!(world.remove_entity(PhysicsId::new(canonical::TEST_OBSTACLES.start)));
    wait_for(&mut state, Work::Driving, 35);
    wait_for(&mut state, Work::AwaitingPickup, 2);
    assert!(target(&state).error_mm.unwrap().abs() <= 70);
}

#[test]
fn a_blocked_braking_lane_keeps_the_peg_in_until_clear() {
    let (mut state, _) = with_gate();
    wait_for(&mut state, Work::Unpinning, 15);
    let stand = workshop(&state).stand.unwrap();
    sled::block_at(&mut state, 2.23);
    for _ in 0..2 * SECOND {
        advance_clock(&mut state);
        assert!(stand.anchored(state.arena.world().unwrap()));
        assert_eq!(workshop(&state).stage, Work::Unpinning);
    }
    let world = state.arena.world_mut().unwrap();
    assert!(world.remove_entity(PhysicsId::new(canonical::TEST_OBSTACLES.start)));
    wait_for(&mut state, Work::Driving, 15);
}

#[test]
fn a_direct_lift_restarts_its_dwell_after_losing_footing() {
    let mut state = planned();
    wait_for(&mut state, Work::Clearing, 10);
    assert_eq!(target(&state).route, Route::Direct);
    for _ in 0..5 * SECOND {
        advance_clock(&mut state);
        if target(&state).error_mm.is_some() {
            break;
        }
    }
    assert!(target(&state).error_mm.is_some());
    assert_eq!(workshop(&state).stage, Work::Clearing);
    spaceling_mut(&mut state).still = STAND_TICKS - 2;
    for _ in 0..SECOND + SECOND / 4 - 1 {
        advance_clock(&mut state);
        assert_eq!(workshop(&state).stage, Work::Clearing);
    }
    wait_for(&mut state, Work::AwaitingPickup, 1);
    assert_eq!(workshop(&state).fired, SECOND / 2);
}

#[test]
fn only_a_powered_pickup_needs_half_a_second_left_to_burn() {
    for powered in [false, true] {
        let mut state = proven(60);
        wait_for(&mut state, Work::Unclamping, 10);
        let deadline = spaceling(&state).age + scavenging::LIMIT;
        wait_for(&mut state, Work::Clearing, 15);
        assert_eq!(target(&state).route, Route::Direct);
        if powered {
            gate(&mut state);
        }
        // Hold the operator short of steady, then allow time to settle,
        // watch for a second and finish a 15-tick dwell, but not a burn.
        let left = u64::from(STAND_TICKS) + SECOND + 24;
        while spaceling(&state).age + left < deadline {
            spaceling_mut(&mut state).still = 0;
            tick(&mut state);
        }
        assert_eq!(workshop(&state).stage, Work::Clearing);
        while spaceling(&state).age <= deadline && workshop(&state).stage == Work::Clearing {
            tick(&mut state);
        }
        assert_eq!(workshop(&state).fired, SECOND / 2);
        if powered {
            assert_eq!(workshop(&state).stage, Work::Stopped);
        } else {
            assert_eq!(workshop(&state).stage, Work::AwaitingPickup);
            assert!(spaceling(&state).age <= deadline);
        }
    }
}

#[test]
fn the_digit_can_turn_during_coasting_and_again_before_pickup() {
    let (mut state, _) = with_gate();
    wait_for(&mut state, Work::Coasting, 20);
    let goal = target(&state);
    let charge = workshop(&state).jet.remaining();
    read(&mut state, [12, 31, 0]);
    wait_for(&mut state, Work::AwaitingPickup, 2);
    read(&mut state, [12, 32, 0]);
    wait_for(&mut state, Work::Unloading, 30);
    read(&mut state, [12, 31, 0]);
    wait_for(&mut state, Work::AwaitingPickup, 10);
    no_hand_joint(&state);
    read(&mut state, [12, 32, 0]);
    wait_for(&mut state, Work::Parked, 35);
    assert_eq!(target(&state).plank, goal.plank);
    assert_eq!(target(&state).target_mm, goal.target_mm);
    assert_eq!(workshop(&state).jet.remaining(), charge);
}

#[test]
fn a_load_knocked_off_during_the_return_cannot_be_collected() {
    let mut state = planned();
    wait_for(&mut state, Work::Unloading, 110);
    let plank = BodyId::new(PhysicsId::new(target(&state).plank), BodyRole::PRIMARY);
    let world = state.arena.world_mut().unwrap();
    assert!(world.set_velocity(plank, Vec2::new(3., 5.), 0., true));
    wait_for(&mut state, Work::Stopped, 10);
    no_hand_joint(&state);
    assert_eq!(
        spaceling(&state).diagnostics().wood_trip.unwrap().step_on,
        None
    );
}

#[test]
fn the_saw_needs_a_full_second_of_contact_after_a_bump() {
    let mut state = planned();
    let halfway = (0..6 * SECOND).any(|_| {
        advance_clock(&mut state);
        workshop(&state)
            .saw_progress()
            .is_some_and(|(_, p)| p >= 0.5)
    });
    assert!(halfway);
    let block = workshop(&state).stand.unwrap().timber.body;
    let world = state.arena.world_mut().unwrap();
    assert!(world.set_velocity(body(), Vec2::Y, 0., true));

    let mut airborne = false;
    let mut cutting = 0;
    for _ in 0..6 * SECOND {
        advance_clock(&mut state);
        let shop = workshop(&state);
        if shop.stage == Work::Clearing {
            assert!(airborne);
            // The last tick separates the pieces and puts away the saw.
            assert_eq!(cutting + 1, SECOND);
            assert_ne!(shop.stand.unwrap().timber.body, block);
            return;
        }
        assert_eq!(shop.stage, Work::Sawing);
        let world = state.arena.world().unwrap();
        let suit = spaceling(&state).spaceling.snapshot(world).unwrap();
        let saw = shop.saw_progress();
        if !suit.grounded() {
            airborne = true;
            assert_eq!(saw, None);
        }
        cutting = if saw.is_some() { cutting + 1 } else { 0 };
    }
    panic!("the pilot never finished sawing after landing");
}

#[test]
fn a_shift_during_the_retreat_cannot_move_the_starting_mark() {
    let mut state = proven(60);
    wait_for(&mut state, Work::Clearing, 20);
    let job = target(&state);
    assert_eq!(job.route, Route::Direct);
    let shop = workshop(&state);
    let bench = shop.stand.unwrap();
    let plank = BodyId::new(PhysicsId::new(job.plank), BodyRole::PRIMARY);
    let motor = shop.jet.body();
    let side = (job.pickup_mm - job.target_mm).signum() as f32;
    // Move all three together. The mount and the plank still fit when
    // the pilot first inspects the load, but at the wrong location.
    let world = state.arena.world_mut().unwrap();
    for part in [plank, bench.timber.body, motor] {
        let pose = world.motion(part).unwrap();
        assert!(world.set_pose(
            part,
            pose.position + Vec2::X * (side * 0.12),
            pose.angle,
            true
        ));
    }
    wait_for(&mut state, Work::Stopped, 5);
    let shop = workshop(&state);
    assert_eq!(target(&state).target_mm, job.target_mm);
    assert_eq!(shop.fired, SECOND / 2);
    let world = state.arena.world().unwrap();
    let pilot = spaceling(&state);
    let wood = pilot.trip.unwrap().floor_board(&state.grove).unwrap();
    assert_eq!(wood.body, plank);
    assert!(
        bench
            .staged(&pilot.spaceling, world, &shop.jet, wood)
            .is_some()
    );
    no_hand_joint(&state);
}

#[test]
fn a_blocked_runway_still_allows_a_direct_pickup() {
    let mut state = proven(60);
    sled::block_lane(&mut state);
    wait_for(&mut state, Work::AwaitingPickup, 20);
    let shop = workshop(&state);
    assert_eq!(target(&state).route, Route::Direct);
    assert_eq!(shop.fired, SECOND / 2);
    assert_eq!(
        spaceling(&state).diagnostics().workshop.unwrap().travel_mm,
        None
    );
}

#[test]
fn reconsider_the_route_when_the_gate_changes_after_the_cut() {
    for add in [true, false] {
        let mut state = proven(60);
        let before = (!add).then(|| gate(&mut state));
        wait_for(&mut state, Work::Clearing, 20);
        let first = target(&state);
        assert_eq!(first.route == Route::Direct, add);
        if let Some(obstacle) = before {
            assert!(
                state
                    .arena
                    .world_mut()
                    .unwrap()
                    .remove_entity(obstacle.entity)
            );
        } else {
            gate(&mut state);
        }
        wait_for(&mut state, Work::AwaitingPickup, 8);
        let final_job = target(&state);
        assert_eq!(first.plank, final_job.plank);
        assert_eq!(first.site, final_job.site);
        assert_eq!(final_job.route == Route::Sled, add);
        assert_eq!(workshop(&state).fired > SECOND / 2, add);
        assert!(final_job.error_mm.unwrap().abs() <= 70);
    }
}

#[test]
fn finish_the_cut_but_wait_if_the_roof_disappears_while_pulling_the_pin() {
    let mut state = proven(60);
    wait_for(&mut state, Work::Unpinning, 10);
    let order = target(&state);
    read(&mut state, [12, 31, 0]);
    wait_for(&mut state, Work::AwaitingLedge, 10);
    let shop = workshop(&state);
    assert_ne!(shop.stand.unwrap().timber.body.entity.value(), order.plank);
    assert_eq!(shop.fired, SECOND / 2);
    read(&mut state, [12, 32, 0]);
    wait_for(&mut state, Work::AwaitingPickup, 35);
    let job = target(&state);
    assert_eq!(job.plank, order.plank);
    assert_eq!(job.route, Route::Direct);
    assert_eq!(workshop(&state).fired, SECOND / 2);
}

#[test]
fn choose_which_way_to_tip_an_upright_jet_before_hauling_it_home() {
    let mut state = first_shower_after(4. / 3., 41362, [12, 27, 45], advance_clock, 0);
    drop_tree(&mut state, advance_clock);
    wait_for(&mut state, Work::Fetching, 70);
    let plan = target(&state);
    let way = (plan.pickup_mm - plan.target_mm).signum() as f32;
    let floor = spaceling(&state).layout.floor_y;
    let approach = spaceling(&state).place.feet().x;
    let jet = workshop(&state).jet.body();
    let block = workshop(&state).stand.unwrap().timber.body;
    let world = state.arena.held_mut(Owner::Stranded).unwrap();
    let x = world.motion(jet).unwrap().position.x;
    let at = world.motion(block).unwrap().position.x;
    let side = (x - approach).signum();
    // Pulling from the first landing would leave the motor facing
    // the blocked side. Only the planned side has a clear climb.
    assert!(world.set_pose(
        jet,
        Vec2::new(x, floor + thruster::HALF.x),
        side * way * std::f32::consts::FRAC_PI_2,
        true,
    ));
    assert!(world.set_velocity(jet, Vec2::ZERO, 0., true));
    let id = PhysicsId::new(canonical::TEST_OBSTACLES.start);
    assert!(world.insert_body(
        BodyId::new(id, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            position: Vec2::new(at - way, floor + 6.),
            ..Default::default()
        },
        &[ColliderSpec::cuboid(
            ColliderId::new(id, ColliderRole::PRIMARY, 0),
            0.6,
            0.1
        )]
    ));

    wait_for(&mut state, Work::Tipping, 12);
    let world = state.arena.world().unwrap();
    let pilot = spaceling(&state);
    assert_eq!(pilot.spaceling.grip(world).unwrap().side, -side);
    assert!((pilot.feet.x - x) * side > 0.);
    wait_for(&mut state, Work::Sawing, 25);
    let end = target(&state);
    assert_eq!(end.plank, plan.plank);
    assert_eq!(end.site, plan.site);
    assert_eq!(end.route, Route::Direct);
    let world = state.arena.world().unwrap();
    assert!((at - world.motion(jet).unwrap().position.x) * way > 0.);
}
