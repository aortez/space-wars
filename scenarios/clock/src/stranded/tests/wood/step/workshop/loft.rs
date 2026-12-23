//! Build from combat and from a controlled landing. Let the pilot
//! survey the live trees and choose both branches in each visit.
use super::*;
use engine_rapier::spaceling::shelter::loft::Loft;
use freight::wait_for;

mod recovery;

fn yard() -> ClockState {
    Bank::West.timber()
}

fn home() -> ClockState {
    let mut state = yard();
    wait_for(&mut state, Work::Inside, 140);
    state
}

fn from_combat() -> ClockState {
    let mut state = first_shower_after(4. / 3., 41660, [12, 21, 6], advance_clock, 9 * SECOND);
    drop_tree(&mut state, advance_clock);
    state
}

#[test]
fn two_sawn_boards_make_two_loaded_flights_to_real_boughs() {
    let mut state = from_combat();
    wait_for(&mut state, Work::Tested, 65);
    let rig = workshop(&state);
    let fuel = rig.jet.remaining();
    let log = rig.stand.unwrap().timber.body;
    let mass = state.arena.world().unwrap().body_mass(log).unwrap();
    let falls = spaceling(&state).knockdowns;
    wait_for(&mut state, Work::Building, 25);
    let rig = workshop(&state);
    let loft = rig.loft().unwrap();
    let world = state.arena.world().unwrap();
    let deck = loft.deck.timber.body;
    let roof = loft.roof.timber.body;
    let rest = rig.stand.unwrap();
    assert!(rest.clamped(world, &rig.jet));
    assert_ne!(loft.roof.support, loft.deck.support);
    let left = world.body_mass(rest.timber.body).unwrap();
    assert!((left - 0.0525).abs() < 1e-6);
    assert!(
        (left + world.body_mass(roof).unwrap() + world.body_mass(deck).unwrap() - mass).abs()
            < 1e-6
    );
    let mut flights = Vec::new();
    let mut pins = Vec::new();
    for _ in 0..30 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        let suit = pilot.spaceling.snapshot(world).unwrap();
        if pilot.spaceling.jetpack().unwrap().active
            && let Some(g) = pilot.spaceling.grip(world)
            && flights.last() != Some(&g.collider.entity)
        {
            flights.push(g.collider.entity);
        }
        for peg in [loft.roof, loft.deck] {
            if peg.anchored(world) && !pins.contains(&peg.foot) {
                assert_eq!(suit.support.unwrap().collider, peg.support);
                assert!(
                    state
                        .grove
                        .iter()
                        .any(|tree| tree.bears(world, peg.support))
                );
                assert!(pilot.spaceling.grip(world).is_none());
                pins.push(peg.foot);
            }
        }
        assert_eq!(pilot.knockdowns, falls);
        if workshop(&state).stage == Work::Inside {
            assert_eq!(suit.support.unwrap().collider.entity, deck.entity);
            let high = pilot
                .shelter
                .bank
                .level(pilot.feet.x, pilot.layout.pitch)
                .unwrap();
            assert!(high > pilot.spaceling.spec().half_height());
            assert!(
                pilot.feet.y
                    > pilot.layout.floor_y + high + 2. * pilot.spaceling.spec().half_height()
            );
            break;
        }
    }
    assert_eq!(workshop(&state).stage, Work::Inside);
    assert_eq!(flights, [roof.entity, deck.entity]);
    assert_eq!(pins, [loft.roof.foot, loft.deck.foot]);
    assert_eq!(workshop(&state).jet.remaining(), fuel);
    check_dry_shower(&mut state, loft);
}

#[test]
fn dry_on_the_same_moving_deck_through_two_light_showers_and_drains() {
    let mut state = home();
    let base = state.simulation_tick();
    let loft = workshop(&state).loft().unwrap();
    for storm in 0..2 {
        while state.simulation_tick() < base + storm * 110 * SECOND {
            advance_clock(&mut state);
        }
        check_dry_shower(&mut state, loft);
    }
}

fn check_dry_shower(state: &mut ClockState, loft: Loft) {
    let before = spaceling(state).feet;
    start(state, ClockEventKind::Rain);
    advance_clock(state);
    check_dry_deck(state, loft, before);
}

fn check_dry_deck(state: &mut ClockState, loft: Loft, before: Vec2) {
    assert_eq!(watch_deck(state, loft, before), 0);
}

// Count ticks with droplets at boot level. Any higher splash, flooded
// footing, fall or loss of either peg fails every visit.
fn watch_deck(state: &mut ClockState, loft: Loft, before: Vec2) -> u64 {
    let Some(ActiveEvent::Rain(rain)) = &state.active_event else {
        panic!("expected rain above the treehouse");
    };
    let entered = rain.tick;
    assert!(entered < crate::rain::RAINING_TICKS);
    let mut splashes = 0;
    let mut seen = 0;
    let mut travel = 0f32;
    while let Some(ActiveEvent::Rain(rain)) = &state.active_event {
        let world = state.arena.world().unwrap();
        let pilot = spaceling(state);
        let suit = pilot.spaceling.snapshot(world).unwrap();
        let spec = pilot.spaceling.spec();
        assert_eq!(workshop(state).stage, Work::Inside);
        assert_eq!(
            suit.support.unwrap().collider.entity,
            loft.deck.timber.body.entity
        );
        assert_eq!(suit.balance, SpacelingBalance::Balanced);
        assert!(loft.intact(world));
        assert!(
            WaterWorld::sample_pools(rain.floor_pools(), pilot.feet + Vec2::Y * 0.05).is_none()
        );
        let p = suit.motion.position;
        let axis = Vec2::Y.rotate_radians(suit.motion.angle) * spec.half_segment;
        let mut splashed = false;
        for drop in rain.water.parcels() {
            let q = Vec2::closest_point_on_segment(drop.position, p - axis, p + axis);
            if q.distance_to(drop.position) <= spec.radius {
                assert!(drop.position.y <= pilot.feet.y + 0.05);
                splashed = true;
            }
        }
        splashes += u64::from(splashed);
        // The roof has a longer chain of hinges to the ground than
        // the water solver has slots for pieces of loose wood.
        let roof = world.motion(loft.roof.timber.body).unwrap().position;
        if rain
            .water
            .solid_boxes()
            .iter()
            .any(|b| b.planes().iter().all(|&(n, h)| n.dot(roof) <= h))
        {
            seen += 1;
        }
        travel = travel.max(pilot.feet.distance_to(before));
        advance_clock(state);
    }
    assert!(seen >= crate::rain::RAINING_TICKS - entered);
    assert!(travel > 0.1);
    splashes
}

#[test]
fn leave_before_the_water_reaches_the_deck_and_find_the_takeoff_spot_again() {
    // A loose log crowds the board's old footprint after this storm.
    let mut state = home();
    let loft = workshop(&state).loft().unwrap();
    let pilot = spaceling(&state);
    let falls = pilot.knockdowns;
    let x = pilot.feet.x;
    let pitch = pilot.layout.pitch;
    let initial = pilot.shelter.bank.level(x, pitch).unwrap();
    state.config.rain_amount = ClockRainAmount::Medium;
    start(&mut state, ClockEventKind::Rain);
    let mut walked_out = false;
    let mut sheltered = false;
    let mut flooded = false;
    advance_clock(&mut state);
    while let Some(ActiveEvent::Rain(rain)) = &state.active_event {
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        let deck = world.motion(loft.deck.timber.body).unwrap().position;
        assert_eq!(pilot.knockdowns, falls);
        assert_eq!(pilot.swim.breath_used, 0);
        // The house remembers its design height. The next survey
        // must wait for a complete reading of this new storm.
        if (1..crate::rain::RAINING_TICKS).contains(&rain.tick) {
            assert!(pilot.shelter.bank.level(x, pitch).is_none());
        }
        let wet = WaterWorld::sample_pools(rain.floor_pools(), deck).is_some();
        if wet {
            assert_eq!(workshop(&state).stage, Work::Away);
        }
        flooded |= wet;
        if workshop(&state).stage == Work::Evacuating && pilot.phase == Phase::Walking {
            walked_out |= (pilot.feet.x - deck.x) * loft.side > 0.3;
        }
        if pilot.phase == Phase::Flying {
            assert!(walked_out);
        }
        sheltered |= pilot.phase == Phase::Sheltering;
        advance_clock(&mut state);
    }
    assert!(walked_out && sheltered && flooded);
    assert!(spaceling(&state).shelter.bank.level(x, pitch).unwrap() > initial);
    wait_for(&mut state, Work::Returning, 10);
    wait_for(&mut state, Work::Inside, 15);
    let world = state.arena.world().unwrap();
    assert!(loft.intact(world));
    assert_eq!(
        spaceling(&state)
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

#[test]
fn rain_on_the_first_delivery_drops_the_load_without_pinning_it() {
    let mut state = yard();
    wait_for(&mut state, Work::Building, 95);
    let loft = workshop(&state).loft().unwrap();
    for _ in 0..10 * SECOND {
        let world = state.arena.world().unwrap();
        let suit = &spaceling(&state).spaceling;
        if suit.grip(world).is_some() && suit.jetpack().unwrap().active {
            start(&mut state, ClockEventKind::Rain);
            advance_clock(&mut state);
            let world = state.arena.world().unwrap();
            assert!(spaceling(&state).spaceling.grip(world).is_none());
            assert_eq!(workshop(&state).stage, Work::Away);
            assert!(!loft.roof.anchored(world));
            assert!(world.contains_body(loft.roof.timber.body));
            return;
        }
        advance_clock(&mut state);
    }
    panic!("never flew the roof");
}

fn leave_only_landing_charge(state: &mut ClockState) {
    let suit = &mut spaceling_mut(state).spaceling;
    assert!(suit.energy() > 0.15);
    assert!(suit.set_energy(0.15));
}

#[test]
fn a_low_charge_diversion_uses_the_footing_it_actually_finds() {
    let mut state = yard();
    wait_for(&mut state, Work::Building, 95);
    let loft = workshop(&state).loft().unwrap();
    // Rain begins near the end of the first crossing. The released
    // plank can skid through the landing and the next limb can take
    // the weight. Neither requires an extra perch under the boots.
    for _ in 0..8 * SECOND {
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        let at = world
            .motion(world.collider_body(loft.roof.support).unwrap())
            .unwrap()
            .position;
        if (pilot.feet.x - at.x).abs() < 2.05 {
            break;
        }
        advance_clock(&mut state);
    }
    let world = state.arena.world().unwrap();
    let pilot = spaceling(&state);
    assert!(pilot.spaceling.grip(world).is_some());
    assert!(pilot.spaceling.energy() < 0.55);
    let falls = pilot.knockdowns;
    leave_only_landing_charge(&mut state);
    start(&mut state, ClockEventKind::Rain);
    let mut rested = false;
    for _ in 0..12 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        assert!(pilot.spaceling.grip(world).is_none());
        assert!(!loft.roof.anchored(world));
        assert_eq!(pilot.knockdowns, falls);
        let suit = pilot.spaceling.snapshot(world).unwrap();
        assert!(suit.energy > 0.);
        rested |= suit.grounded() && suit.energy > 0.8 && pilot.perch.is_none();
        if pilot.phase == Phase::Sheltering {
            assert!(rested);
            assert_eq!(workshop(&state).stage, Work::Away);
            return;
        }
    }
    panic!("failed to reach a digit after the diversion");
}

#[test]
fn a_severed_bough_invalidates_a_house_even_with_both_boards_still_pegged() {
    let mut state = home();
    let loft = workshop(&state).loft().unwrap();
    let world = state.arena.held_mut(Owner::Stranded).unwrap();
    let bough = world.collider_body(loft.roof.support).unwrap();
    let hinge = world
        .joints_on(bough)
        .find(|&id| world.connection(id).is_some_and(|j| j.body == bough))
        .unwrap();
    assert!(world.remove_connection(hinge));
    assert!(loft.intact(world));
    advance_clock(&mut state);
    assert_eq!(workshop(&state).stage, Work::Evacuating);
    wait_for(&mut state, Work::Stopped, 3);
}
