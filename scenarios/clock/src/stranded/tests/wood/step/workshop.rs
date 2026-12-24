//! Follow full visits from combat and exercise individual jobs from
//! a controlled landing. Both use the running clock and its real wood.
use super::*;
use crate::stranded::workshop::{Stage as Work, Workshop};
use engine_rapier::{spaceling::joinery::TestStand, thruster};

use bank::Bank;

mod bank;
mod freight;
mod house;
mod loft;
mod memory;
mod pickup;
mod sled;

fn visit() -> ClockState {
    let mut state = first_shower_after(4. / 3., 12775, [12, 28, 6], advance_clock, 9 * SECOND);
    drop_tree(&mut state, advance_clock);
    state
}

fn workshop(state: &ClockState) -> &Workshop {
    spaceling(state)
        .workshop
        .as_ref()
        .expect("a released pod jet")
}

fn until(stage: Work) -> ClockState {
    let mut state = visit();
    for _ in 0..70 * SECOND {
        if workshop(&state).stage == stage {
            return state;
        }
        advance_clock(&mut state);
    }
    panic!("wanted {stage:?}, got {:?}", workshop(&state).stage)
}

#[test]
fn the_pilot_tests_its_pod_jet_on_the_block_it_cut_and_delivered() {
    let mut state = until(Work::Pinning);
    let shop = workshop(&state);
    let jet = shop.jet.body();
    let stand = shop.stand.unwrap();
    let wood = stand.timber.body;
    let trip = spaceling(&state).diagnostics().wood_trip.unwrap();
    assert_eq!(trip.stage, Stage::Delivered);
    assert_eq!(trip.step_on, None);
    assert!(trip.cut_from.is_some());
    assert_eq!(trip.entity, wood.entity.value());
    let world = state.arena.world().unwrap();
    assert!((world.body_mass(wood).unwrap() - 0.075).abs() < 1e-5);
    assert!((world.body_mass(jet).unwrap() - thruster::MASS).abs() < 1e-5);
    assert!(!stand.anchored(world));
    let start = world.motion(jet).unwrap();
    let goal = world.motion(wood).unwrap().position.x;
    assert!((goal - start.position.x).abs() > 15.);
    // Runoff can roll the engine over. Keep the nozzle end in the hand,
    // even if that means lifting the engine over the block on the way back.
    let side = Vec2::from_radians(start.angle).x.signum();
    let mut lifted = false;
    let mut carried = 0;
    let mut pulses = 0;
    let mut shear = 0.;
    for _ in 0..30 * SECOND {
        advance_clock(&mut state);
        let shop = workshop(&state);
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        let pose = world.motion(jet).unwrap();
        let grip = pilot.spaceling.grip(world);
        let info = pilot.diagnostics().workshop.unwrap();
        assert_eq!(info.engine, jet.entity.value());
        assert_eq!(info.timber, Some(trip.entity));
        if info.firing {
            assert!(stand.secured(world, &shop.jet));
            assert!(grip.is_none());
            assert!(pilot.feet.distance_to(pose.position) > 2.);
            assert!(Vec2::from_radians(pose.angle).y < -0.98);
            shear += world.connection(stand.clamp).unwrap().load.shear.abs();
            pulses += 1;
        }
        match shop.stage {
            Work::Pinning => assert!(grip.is_none()),
            Work::Fetching => assert!(stand.anchored(world)),
            Work::Carrying => {
                let hand = grip.unwrap();
                assert_eq!(hand.collider, shop.jet.collider());
                assert_eq!(hand.side, side);
                assert!(world.connection(stand.clamp).is_none());
                carried += 1;
                lifted |= pilot.feet.y > pilot.layout.floor_y + 0.5;
            }
            Work::Retreating | Work::Firing => {
                assert!(stand.secured(world, &shop.jet));
                assert!(grip.is_none());
                assert!(side * (goal - pose.position.x) > 0.);
            }
            Work::Tested => break,
            other => panic!("work interrupted at {other:?}"),
        }
    }
    assert_eq!(workshop(&state).stage, Work::Tested);
    assert!(carried > 4 * SECOND);
    assert_eq!(lifted, side * (goal - start.position.x) < 0.);
    assert_eq!(pulses, SECOND / 2);
    assert_eq!(
        spaceling(&state)
            .diagnostics()
            .workshop
            .unwrap()
            .remaining_ms,
        500
    );
    assert!(shear / pulses as f32 > 1.);
    for _ in 0..3 * SECOND {
        advance_clock(&mut state);
    }
    let shop = workshop(&state);
    assert!((shop.jet.remaining() - 0.5).abs() < 1e-5);
    assert!(stand.secured(state.arena.world().unwrap(), &shop.jet));

    // The floor and wood belong to other owners. The pilot takes
    // the fastenings with the engine, leaving the timber in the world.
    state.clear_stranded();
    let world = state.arena.world().unwrap();
    assert!(!world.contains_body(jet));
    assert!(world.connection(stand.clamp).is_none());
    assert!(world.connection(stand.foot).is_none());
    assert!(world.contains_body(wood));
}

#[test]
fn the_pilot_returns_for_the_bare_block_after_delivering_the_leafy_tip() {
    // Which pod opens depends on the duel. Select on a released engine
    // before growing a tree, then require every trip in that same visit.
    let mut state = [(12775, 9), (19549, 9)]
        .into_iter()
        .map(|(seed, delay)| {
            first_shower_after(4. / 3., seed, [12, 28, 6], advance_clock, delay * SECOND)
        })
        .find(|s| {
            s.stranded
                .spaceling
                .as_ref()
                .is_some_and(|p| p.workshop.is_some())
        })
        .expect("a pilot with a loose engine");
    let engine = workshop(&state).jet.body();
    drop_tree(&mut state, advance_clock);

    let first = (0..32 * SECOND)
        .find_map(|_| {
            advance_clock(&mut state);
            spaceling(&state)
                .diagnostics()
                .wood_trip
                .filter(|t| t.stage == Stage::Delivered)
        })
        .expect("dragged the shortened tip home");
    let body = |id| BodyId::new(PhysicsId::new(id), BodyRole::PRIMARY);
    let tip = body(first.entity);
    let block = body(first.offcut.expect("bare half left at the cut"));
    let world = state.arena.world().unwrap();
    assert!((world.body_mass(tip).unwrap() - 0.245).abs() < 1e-5);
    assert!((world.body_mass(block).unwrap() - 0.075).abs() < 1e-5);
    let start = world.motion(block).unwrap().position.x;
    let home = world.motion(tip).unwrap().position.x;
    assert!((start - home).abs() > 3.);
    assert_eq!(workshop(&state).stage, Work::Loose);

    let mut over_tip = false;
    for _ in 0..35 * SECOND {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        let trip = pilot.diagnostics().wood_trip.unwrap();
        if trip.stage == Stage::Carrying {
            assert_eq!(trip.cut_from, Some(first.entity));
            assert_eq!(trip.entity, block.entity.value());
            assert_eq!(
                pilot.spaceling.grip(world).unwrap().collider.entity,
                block.entity
            );
            let pos = world.motion(block).unwrap().position;
            over_tip |= (pos.x - home).abs() < 0.25 && pos.y > pilot.layout.floor_y + 0.8;
        }
        if workshop(&state).stage == Work::Tested {
            break;
        }
    }
    let shop = workshop(&state);
    let world = state.arena.world().unwrap();
    assert!(over_tip);
    assert_eq!(shop.stage, Work::Tested);
    assert_eq!(shop.jet.body(), engine);
    assert_eq!(shop.fired, SECOND / 2);
    let stand = shop.stand.unwrap();
    assert_eq!(stand.timber.body, block);
    assert!(stand.secured(world, &shop.jet));
    assert!((world.motion(tip).unwrap().position.x - home).abs() < 0.1);
    let end = world.motion(block).unwrap().position.x;
    assert!((home - start) * (end - home) > 0.);
    assert!((end - home).abs() > 3.);
}

#[test]
fn a_shower_interrupts_the_return_without_spending_the_charge() {
    let mut state = until(Work::Carrying);
    let stand = workshop(&state).stand.unwrap();
    start(&mut state, ClockEventKind::Rain);
    let shop = workshop(&state);
    let world = state.arena.world().unwrap();
    assert_eq!(shop.stage, Work::Stopped);
    assert!(spaceling(&state).spaceling.grip(world).is_none());
    assert!(!stand.anchored(world));
    assert_eq!(shop.jet.remaining(), thruster::BURN_SECONDS);
    assert!(world.contains_body(shop.jet.body()));
}

#[test]
fn an_automatic_event_shuts_the_valve_before_its_first_step() {
    let mut state = until(Work::Firing);
    advance_clock(&mut state);
    let charge = workshop(&state).jet.remaining();
    assert_eq!(workshop(&state).fired, 1);
    // Leave the floor and clamp intact. Unlike a preview, the scheduler
    // starts the event inside the same tick that would fire the motor.
    state.config.event_profile = ClockEventProfile::Demo;
    state.config.events = ClockEvents {
        color_cycle: true,
        digit_slide: false,
        ..DIGIT_SLIDE_ONLY
    };
    state.sync_event_schedule();
    state.schedule.next_event_tick = Some(state.simulation_tick() + 1);
    advance_clock(&mut state);
    assert_eq!(state.event_kind(), Some(ClockEventKind::ColorCycle));
    assert_eq!(workshop(&state).stage, Work::Stopped);
    assert_eq!(workshop(&state).jet.remaining(), charge);
    assert_eq!(workshop(&state).fired, 1);
    assert!(!spaceling(&state).diagnostics().workshop.unwrap().firing);
}

#[test]
fn losing_the_foot_in_mid_burn_shuts_the_valve_before_the_next_step() {
    let mut state = until(Work::Firing);
    for _ in 0..5 {
        advance_clock(&mut state);
    }
    let shop = workshop(&state);
    let charge = shop.jet.remaining();
    assert_eq!(shop.fired, 5);
    let stand = shop.stand.unwrap();
    assert!(
        state
            .arena
            .held_mut(Owner::Stranded)
            .unwrap()
            .remove_connection(stand.foot)
    );
    for _ in 0..SECOND {
        advance_clock(&mut state);
    }
    let shop = workshop(&state);
    assert_eq!(shop.stage, Work::Stopped);
    assert_eq!(shop.jet.remaining(), charge);
}

fn distant_engine(gap: f32, up: f32) -> (ClockState, TestStand, Vec2) {
    let mut state = until(Work::Pinning);
    let pilot = state.stranded.spaceling.as_mut().unwrap();
    let prior = pilot.workshop.take().unwrap();
    let stand = prior.stand.unwrap();
    let jet = prior.jet.body();
    let floor = pilot.layout.floor_y;
    let world = state.arena.held_mut(Owner::Stranded).unwrap();
    assert!(!stand.anchored(world));
    // Reproduce a long gap like visit 102911. Leave the original
    // delivery alone and put the same loose engine on either end.
    let site = world.motion(stand.timber.body).unwrap().position.x;
    let at = site - gap;
    let near = Vec2::new(at + 1., floor);
    assert!(pilot.departure_energy(near - pilot.feet) > 1.);
    assert!(world.set_pose(
        jet,
        Vec2::new(at, floor + thruster::HALF.x),
        up * std::f32::consts::FRAC_PI_2,
        true
    ));
    assert!(world.set_velocity(jet, Vec2::ZERO, 0., true));
    pilot.workshop = Some(Workshop::new(prior.jet, world));

    (state, stand, near)
}

#[test]
fn a_possible_flight_is_not_enough_if_the_walk_back_would_take_too_long() {
    let (mut state, stand, near) = distant_engine(75., 1.);
    let world = state.arena.world().unwrap();
    let pilot = spaceling(&state);
    let view = state.stranded_view();
    let site = world.motion(stand.timber.body).unwrap().position.x;
    let stop = pilot.pickup_stop(world, view, site, near).unwrap();
    assert!(pilot.reachable(world, stop));
    assert!(!workshop(&state).can_retrieve(pilot, world, view, stand.timber.body, site));
    for _ in 0..2 * SECOND {
        advance_clock(&mut state);
        assert!(!stand.anchored(state.arena.world().unwrap()));
        assert_eq!(workshop(&state).stage, Work::Loose);
    }
}

#[test]
fn a_pickup_beyond_one_charge_uses_a_floor_stop_and_a_brisk_return() {
    long_pickup(1.);
    long_pickup(-1.);
}

fn long_pickup(side: f32) {
    let (mut state, stand, near) = distant_engine(60., side);
    let jet = workshop(&state).jet.body();
    let world = state.arena.world().unwrap();
    let site = world.motion(stand.timber.body).unwrap().position.x;
    let pilot = spaceling(&state);
    let midway = (pilot.feet + near) * 0.5;
    let clear = state.stranded_view();
    let blocked = around(&state, one_crow(Some(midway), None));
    let shop = workshop(&state);
    assert!(shop.can_retrieve(pilot, world, clear, stand.timber.body, site));
    assert!(!shop.can_retrieve(pilot, world, blocked, stand.timber.body, site));

    let mut arrival = None;
    let mut charged = false;
    let mut brisk = false;
    let mut flew_over = false;
    let mut eased_off = false;
    let mut tested = false;
    for tick in 1..=60 * SECOND {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        let shop = workshop(&state);
        let world = state.arena.world().unwrap();
        let suit = pilot.spaceling.snapshot(world).unwrap();
        assert_eq!(shop.jet.body(), jet);
        match shop.stage {
            Work::Fetching if (pilot.feet.x - midway.x).abs() < 0.5 && suit.grounded() => {
                let initial = *arrival.get_or_insert(suit.energy);
                charged |= suit.energy > initial + 0.1;
                assert!(stand.anchored(world));
            }
            Work::Tipping => assert!(charged && pilot.feet.x > near.x - 1.),
            Work::Carrying => {
                assert!(charged);
                let grip = pilot.spaceling.grip(world).unwrap();
                assert_eq!(grip.collider, shop.jet.collider());
                assert_eq!(grip.side, side);
                flew_over |= pilot.feet.y > pilot.layout.floor_y + 0.5;
                if site - pilot.feet.x > 10. {
                    brisk |= suit.relative_speed > 4.;
                } else if site - pilot.feet.x < 1.5 {
                    eased_off |= suit.relative_speed.abs() < 3.;
                }
            }
            Work::Tested => {
                assert!(brisk && eased_off);
                assert_eq!(flew_over, side < 0.);
                if !tested {
                    assert!(tick <= scavenging::LIMIT);
                    tested = true;
                }
            }
            Work::AwaitingPickup | Work::AwaitingLedge | Work::Building | Work::Stopped => break,
            _ => {}
        }
    }
    assert!(tested);
    if side < 0. {
        // Coming over the top leaves room to use this stand as a mill.
        // Follow the original timber all the way into the roof.
        let site = workshop(&state)
            .site()
            .expect("a bank house after the pickup");
        assert!(site.roof.pieces().any(|p| p.body == stand.timber.body));
        freight::wait_for(&mut state, Work::Inside, 60);
        assert!(site.intact(state.arena.world().unwrap()));
    } else {
        assert!(matches!(
            workshop(&state).stage,
            Work::Tested | Work::AwaitingLedge | Work::AwaitingPickup
        ));
    }
    let shop = workshop(&state);
    assert_eq!(shop.fired, SECOND / 2);
    assert!((shop.jet.remaining() - 0.5).abs() < 1e-5);
    assert!(
        shop.stand
            .unwrap()
            .clamped(state.arena.world().unwrap(), &shop.jet)
    );
}

#[test]
fn when_the_pilot_reaches_safety_too_late_it_saves_the_charge() {
    let mut state = until(Work::Pinning);
    let deadline = spaceling(&state).age + scavenging::LIMIT;
    let mut watching = 0;
    for _ in 0..=scavenging::LIMIT {
        // Pause the walk after clamping. The normal retreat takes
        // just over two seconds, leaving less than half a second.
        let pilot = state.stranded.spaceling.as_mut().unwrap();
        if pilot.workshop.as_ref().unwrap().stage == Work::Retreating
            && pilot.age + 5 * SECOND / 2 < deadline
        {
            pilot.control.walk = 0.;
        }
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        let shop = workshop(&state);
        assert_eq!(shop.jet.remaining(), thruster::BURN_SECONDS);
        let world = state.arena.world().unwrap();
        let motor = world.motion(shop.jet.body()).unwrap().position;
        if shop.stage == Work::Retreating
            && (pilot.feet.x - motor.x).abs() >= 2.
            && pilot.still >= STAND_TICKS
        {
            watching += 1;
        }
    }
    assert!(watching >= SECOND);
    let shop = workshop(&state);
    assert_eq!(shop.stage, Work::Stopped);
    assert!(
        shop.stand
            .unwrap()
            .secured(state.arena.world().unwrap(), &shop.jet)
    );
}
