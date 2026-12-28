//! The pilot asks to fly. The same suit pays for the trip, collides and lands.
use super::*;
use engine_rapier::spaceling::jetpack::RISE_SPEED;

#[test]
fn the_handoff_keeps_the_incoming_velocity_and_partial_charge() {
    let mut state = ready_with(5. / 3., 42, [12, 34, 5], false);
    let layout = Layout::new(state.aspect_ratio());
    let around = Surroundings {
        surfaces: &state.published,
        ..state.stranded_view()
    };
    let world = state.arena.claim_resident(Owner::Stranded, layout);
    let strand = Strand {
        motion: BodyMotion {
            position: Vec2::new(30., layout.floor_y + 4.),
            angle: 0.1,
            linear_velocity: Vec2::new(1.25, -0.9),
            angular_velocity: -0.15,
        },
        facing: 1.,
        slot: 1,
        fall: -world.gravity().y,
        scale: 1.,
        energy: 0.74,
        pod: None,
        seed: 42,
    };
    let pilot = Stranded::new(world, layout, strand, 1, around);
    let suit = pilot.spaceling.snapshot(world).unwrap();
    assert_eq!(suit.motion.linear_velocity, strand.motion.linear_velocity);
    assert_eq!(suit.motion.angular_velocity, strand.motion.angular_velocity);
    assert_eq!(suit.energy, strand.energy);
    assert_eq!(pilot.spaceling.jetpack().unwrap().charge, strand.energy);
    assert_eq!(pilot.diagnostics().energy_milli, 740);
    assert!(!pilot.diagnostics().jetpack_active);
}

#[test]
fn the_pilot_recharges_on_its_old_perch_and_lands_with_the_same_pack() {
    let mut state = stranded(5. / 3., 42);
    until_phase(&mut state, Phase::Standing, 10 * SECOND);
    let pilot = spaceling_mut(&mut state);
    let old = pilot.perch.unwrap();
    let start = pilot.spaceling.jetpack().unwrap();
    assert!(start.burn_seconds > 0.);
    assert!(pilot.spaceling.set_energy(0.05));
    pilot.fly(Place::Floor(Vec2::new(pilot.feet.x, pilot.layout.floor_y)));
    for _ in 0..SECOND {
        tick(&mut state);
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        let suit = pilot.spaceling.snapshot(world).unwrap();
        assert_eq!(pilot.perch, Some(old));
        assert_eq!(suit.support.unwrap().collider.entity, perch());
        assert_eq!(
            pilot.spaceling.jetpack().unwrap().burn_seconds,
            start.burn_seconds
        );
        assert!(!pilot.diagnostics().jetpack_active);
    }
    let charged = spaceling(&state).spaceling.energy();
    assert!((0.28..0.31).contains(&charged));
    let mut lifted = false;
    let mut coasted = false;
    let mut previous = spaceling(&state).feet;
    for _ in 0..flight::TRIP_TICKS {
        tick(&mut state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        let suit = pilot.spaceling.snapshot(world).unwrap();
        let pack = pilot.spaceling.jetpack().unwrap();
        assert_eq!(world.body_kind(body()), Some(BodyKind::Dynamic));
        assert_eq!(pack.active, pilot.diagnostics().jetpack_active);
        assert_eq!(pack.active, pilot.jet().is_some());
        assert!(pilot.feet.distance_to(previous) < 0.6);
        previous = pilot.feet;
        if pilot.phase == Phase::Standing {
            assert!(lifted && coasted);
            assert!(suit.grounded());
            assert!(suit.energy < charged);
            assert!(pack.burn_seconds > start.burn_seconds);
            assert!(pilot.perch.is_none());
            return;
        }
        if !suit.grounded() {
            lifted |= pack.active;
            coasted |= !pack.active && suit.motion.linear_velocity.y < -RISE_SPEED;
        }
    }
    panic!("the pilot never landed");
}

#[test]
fn a_new_digit_can_catch_the_same_descent_without_a_diversion() {
    let mut state = stranded(5. / 3., 42);
    until_phase(&mut state, Phase::Standing, 10 * SECOND);
    read(&mut state, [12, 35, 59]);
    // The 5 and 6 share this top cell. Change the minute as the suit brakes.
    let old = blocks_of(&state)
        .into_iter()
        .find(|b| b.key == [3, 4, 8])
        .unwrap();
    spaceling_mut(&mut state).fly(Place::Block(old));
    for _ in 0..flight::TRIP_TICKS {
        tick(&mut state);
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        let distance = pilot.feet - old.feet;
        if (0.1..0.4).contains(&distance.y)
            && distance.x.abs() < 0.5
            && world.motion(body()).unwrap().linear_velocity.y < 0.
        {
            break;
        }
    }
    // A new flight is too expensive even to this same point.
    let pilot = spaceling_mut(&mut state);
    assert!(pilot.feet.distance_to(old.feet) < flight::CLEARANCE);
    assert_eq!(pilot.phase, Phase::Flying);
    assert_eq!(pilot.perch, Some(old));
    let flights = pilot.flights;
    assert!(pilot.spaceling.set_energy(0.13));
    assert!(!spaceling(&state).reachable(state.arena.world().unwrap(), old.feet));
    read(&mut state, [12, 36, 0]);
    let new = spaceling(&state).place.block().expect("finish the landing");
    assert_ne!(new.surface, old.surface);
    assert_eq!(new.feet, old.feet);
    assert!(blocks_of(&state).contains(&new));
    for _ in 0..SECOND {
        tick(&mut state);
        let pilot = spaceling(&state);
        if pilot.phase != Phase::Flying {
            assert!(matches!(pilot.phase, Phase::Standing | Phase::Planting));
            assert_eq!(pilot.flights, flights);
            assert_eq!(pilot.perch, Some(new));
            let suit = pilot
                .spaceling
                .snapshot(state.arena.world().unwrap())
                .unwrap();
            assert_eq!(suit.support.unwrap().collider.entity, perch());
            assert!(suit.energy > 0.);
            return;
        }
    }
    panic!("still flying");
}

#[test]
fn a_solid_ceiling_stops_the_pack_and_removing_it_allows_the_climb() {
    let mut state = stranded(5. / 3., 42);
    until_phase(&mut state, Phase::Standing, 10 * SECOND);
    let nowhere = Surroundings {
        surfaces: &[],
        floor: false,
        ..state.stranded_view()
    };
    let mut flag = None;
    let world = state.arena.held_mut(Owner::Stranded).unwrap();
    let pilot = state.stranded.spaceling.as_mut().unwrap();
    let ceiling = PhysicsId::new(canonical::TEST_OBSTACLES.start);
    let bottom = pilot.feet.y + 2.;
    assert!(world.insert_body(
        BodyId::new(ceiling, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            position: Vec2::new(pilot.feet.x, bottom + 0.1),
            ..Default::default()
        },
        &[ColliderSpec::cuboid(
            ColliderId::new(ceiling, ColliderRole::PRIMARY, 0),
            3.,
            0.1
        )],
    ));
    pilot.synchronize(world, nowhere);
    // A second publication before physics advances still allows one
    // push off the ledge, even as the last digit vanishes.
    pilot.synchronize(world, nowhere);
    assert!(pilot.perch.is_some());
    let goal = pilot.place.feet();
    assert!(goal.y > bottom);
    let mut touched = false;
    let before = pilot.spaceling.energy();
    for _ in 0..SECOND / 2 {
        pilot.drive(world, nowhere);
        world.step(DT);
        assert_eq!(pilot.step(world, nowhere, &mut flag, None), None);
        let suit = pilot.spaceling.snapshot(world).unwrap();
        assert_eq!(world.body_kind(body()), Some(BodyKind::Dynamic));
        // Contact is resolved on the following step. Even at maximum
        // climb speed the helmet cannot cross the slab in one step.
        let head = suit.motion.position.y + pilot.spaceling.spec().half_height();
        assert!(head <= bottom + RISE_SPEED * DT);
        touched |= world
            .surface_contacts(pilot.spaceling.collider())
            .any(|c| c.collider.entity == ceiling);
    }
    assert!(touched && pilot.spaceling.energy() < before);
    assert!(world.remove_entity(ceiling));
    for _ in 0..2 * SECOND {
        pilot.drive(world, nowhere);
        world.step(DT);
        assert_eq!(pilot.step(world, nowhere, &mut flag, None), None);
        if pilot.phase == Phase::Hovering {
            assert!(pilot.feet.distance_to(goal) < 0.2);
            return;
        }
    }
    panic!("did not clear the opening");
}

#[test]
fn losing_a_departure_ledge_stops_the_recharge_even_if_the_landing_is_still_there() {
    let mut state = stranded(5. / 3., 42);
    until_phase(&mut state, Phase::Standing, 10 * SECOND);
    let pilot = spaceling_mut(&mut state);
    assert!(pilot.spaceling.set_energy(0.05));
    let floor = Place::Floor(Vec2::new(pilot.feet.x, pilot.layout.floor_y));
    pilot.fly(floor);
    tick(&mut state);
    let changed = Surroundings {
        surfaces: &[],
        ..state.stranded_view()
    };
    let world = state.arena.held_mut(Owner::Stranded).unwrap();
    let pilot = state.stranded.spaceling.as_mut().unwrap();
    assert!(pilot.perch.is_some());
    let energy = pilot.spaceling.energy();
    pilot.synchronize(world, changed);
    assert_eq!(pilot.place, floor);
    assert!(pilot.perch.is_none());
    for _ in 0..3 {
        pilot.drive(world, changed);
        world.step(DT);
        assert_eq!(pilot.step(world, changed, &mut None, None), None);
        assert!(!pilot.spaceling.snapshot(world).unwrap().grounded());
    }
    assert!(pilot.spaceling.energy() < energy);
}

#[test]
fn out_of_reach_digits_leave_the_pilot_exploring_the_floor() {
    let mut state = stranded(9. / 16., 42);
    until_phase(&mut state, Phase::Walking, 25 * SECOND);
    let flights = spaceling(&state).flights;
    let mut min = spaceling(&state).feet.x;
    let mut max = min;
    for _ in 0..60 * SECOND {
        tick(&mut state);
        let pilot = spaceling(&state);
        assert_eq!(pilot.flights, flights);
        assert!(matches!(pilot.place, Place::Floor(_)));
        assert!(pilot.leaving.is_none());
        min = min.min(pilot.feet.x);
        max = max.max(pilot.feet.x);
    }
    assert!(max - min > 4.);
}

#[test]
fn a_reachable_digit_still_beats_waiting_on_the_snow_panels() {
    let mut state = stranded(4. / 3., 42);
    until_phase(&mut state, Phase::Standing, 10 * SECOND);
    send_to_floor(&mut state);
    act(&mut state, ClockAction::preview_event(ClockEventKind::Snow));
    assert!(state.stranded_view().snow_panels);
    let pilot = spaceling(&state);
    assert!(pilot.place.block().is_some());
    assert_eq!(pilot.phase, Phase::Flying);
}

#[test]
fn below_the_digits_the_pilot_lands_recharges_and_rides_the_snow_panel_down() {
    let mut state = stranded_at(9. / 16., 9715, [10, 0, 50], false);
    let pilot = spaceling(&state);
    assert!(matches!(pilot.place, Place::Floor(_)));
    let charge = pilot.spaceling.energy();
    let flights = pilot.flights;
    act(
        &mut state,
        ClockAction::preview_event(ClockEventKind::Evergreen),
    );
    assert_eq!(state.event_kind(), Some(ClockEventKind::Evergreen));
    let mut drop = 0_f32;
    while state.event_kind().is_some() {
        tick(&mut state);
        let pilot = spaceling(&state);
        assert!(pilot.leaving.is_none() && pilot.trip.is_none());
        assert_eq!(pilot.flights, flights);
        let suit = pilot
            .spaceling
            .snapshot(state.arena.world().unwrap())
            .unwrap();
        if let Some(support) = suit.support
            && canonical::RESPONSIVE_PANELS.contains(&support.collider.entity.value())
        {
            drop = drop.max(pilot.layout.floor_y - support.position.y);
        }
    }
    let pilot = spaceling(&state);
    let suit = pilot
        .spaceling
        .snapshot(state.arena.world().unwrap())
        .unwrap();
    assert!(drop > 1., "{drop}");
    assert!(suit.energy > charge && pilot.jet().is_none());
    assert_eq!(pilot.phase, Phase::Standing);
}

fn diving_toward_the_floor() -> ClockState {
    let mut state = stranded(5. / 3., 42);
    until_phase(&mut state, Phase::Standing, 10 * SECOND);
    let pilot = spaceling_mut(&mut state);
    assert!(pilot.spaceling.set_energy(0.72));
    pilot.fly(Place::Floor(Vec2::new(pilot.feet.x, pilot.layout.floor_y)));
    for _ in 0..flight::TRIP_TICKS {
        tick(&mut state);
        let world = state.arena.world().unwrap();
        let suit = spaceling(&state).spaceling.snapshot(world).unwrap();
        if suit.motion.linear_velocity.y < -20. {
            return state;
        }
    }
    panic!("the suit never coasted down to the floor");
}

#[test]
fn turning_back_up_from_a_dive_needs_more_charge_than_the_climb_alone() {
    let state = diving_toward_the_floor();
    let pilot = spaceling(&state);
    let world = state.arena.world().unwrap();
    let climb = Vec2::Y * 20.;
    // From rest the pilot could afford the climb even with a takeoff jump.
    assert!(pilot.departure_energy(climb) < pilot.spaceling.energy());
    assert!(!pilot.reachable(world, pilot.feet + climb));
    assert!(pilot.reachable(world, pilot.place.feet()));
}

#[test]
fn diverting_to_a_lower_ledge_needs_braking_room_and_charge() {
    let mut state = diving_toward_the_floor();
    let pilot = spaceling(&state);
    let world = state.arena.world().unwrap();
    // The boots will cross this height before the pack can stop the
    // fall. Only the farther ledge leaves room to climb up beside it.
    let below = pilot.feet - Vec2::Y * 3.;
    assert!(!pilot.reachable(world, below));
    assert!(!pilot.reachable(world, below + Vec2::X * 2.));
    let ledge = below + Vec2::X * 6.;
    assert!(pilot.reachable(world, ledge));

    // A deeper drop needs no climb. With 40% charge the pilot still
    // cannot brake from this speed and keep its landing reserve.
    let deep = pilot.feet - Vec2::Y * 24.;
    assert!(pilot.reachable(world, deep));
    assert!(pilot.departure_energy(ledge - pilot.feet) < 0.4);
    assert!(spaceling_mut(&mut state).spaceling.set_energy(0.4));
    let pilot = spaceling(&state);
    let world = state.arena.world().unwrap();
    assert!(!pilot.reachable(world, ledge));
    assert!(!pilot.reachable(world, deep));
}

#[test]
fn a_vanishing_digit_cannot_hold_up_a_knocked_down_pilot() {
    let mut state = stranded(5. / 3., 42);
    until_phase(&mut state, Phase::Standing, 10 * SECOND);
    let world = state.arena.held_mut(Owner::Stranded).unwrap();
    assert!(world.set_velocity(body(), Vec2::new(-6., 2.), 18., true));
    until_phase(&mut state, Phase::GettingUp, SECOND);
    let changed = Surroundings {
        surfaces: &[],
        ..state.stranded_view()
    };
    let world = state.arena.held_mut(Owner::Stranded).unwrap();
    let pilot = state.stranded.spaceling.as_mut().unwrap();
    assert!(pilot.perch.is_some());
    pilot.synchronize(world, changed);
    pilot.drive(world, changed);
    assert!(pilot.perch.is_none());
    assert!(!world.contains_body(BodyId::new(perch(), BodyRole::PRIMARY)));
}

#[test]
fn rain_on_final_approach_lets_the_pilot_land_and_recharge_for_shelter() {
    let mut state = stranded_at(4. / 3., 6889, [7, 21, 50], false);
    state.config.rain_amount = engine_common::ClockRainAmount::Light;
    until_phase(&mut state, Phase::Standing, 12 * SECOND);
    // The long descent from a digit spends about half of a full charge.
    assert!(spaceling_mut(&mut state).spaceling.set_energy(1.));
    let floor = spaceling(&state).layout.floor_y;
    let landing = Place::Floor(Vec2::new(-1., floor));
    spaceling_mut(&mut state).fly(landing);
    for _ in 0..flight::TRIP_TICKS {
        tick(&mut state);
        if spaceling(&state).feet.y < floor + 0.3 {
            break;
        }
    }
    let pilot = spaceling(&state);
    let world = state.arena.world().unwrap();
    let incoming = pilot.spaceling.snapshot(world).unwrap();
    assert!(!incoming.grounded());
    assert!(pilot.reachable(world, landing.feet()));
    assert!(
        blocks_of(&state)
            .iter()
            .all(|b| !pilot.reachable(world, b.feet))
    );

    act(&mut state, ClockAction::preview_event(ClockEventKind::Rain));
    let around = state.stranded_view();
    assert!(around.rain_panels);
    let pilot = spaceling(&state);
    assert_eq!(pilot.place, landing);
    // Without reachable shelter even after charging, the beam must
    // remain an option.
    assert!(!pilot.can_land_for_charge(state.arena.world().unwrap(), &[], around));
    let mut recharged = false;
    for _ in 0..flight::TRIP_TICKS {
        tick(&mut state);
        let pilot = spaceling(&state);
        let suit = pilot
            .spaceling
            .snapshot(state.arena.world().unwrap())
            .unwrap();
        if suit
            .support
            .is_some_and(|s| state.stranded_view().floor_surface(s.collider))
        {
            recharged |= suit.energy > incoming.energy + 0.1;
        }
        if pilot.phase == Phase::Sheltering {
            assert!(recharged);
            assert!(pilot.perch.unwrap().covered);
            return;
        }
    }
    panic!("never reached shelter after landing on the panel");
}
