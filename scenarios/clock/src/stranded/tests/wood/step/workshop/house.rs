//! Give the saw a second loose log. Let the pilot decide whether to
//! build, where to set the wall, and what to do about the snag.
use super::*;
use freight::wait_for;
use std::f32::consts::FRAC_PI_2;

fn dry_bank() -> ClockState {
    let mut state = Bank::West.timber();
    // Exercise the bank plan when the high-water mark is unknown. The
    // treehouse tests keep this observation.
    spaceling_mut(&mut state).shelter.bank = Default::default();
    wait_for(&mut state, Work::Tested, 65);
    state
}

// Set up the pile before the survey. These are detached limbs from
// Falling, with their original mass, foliage and cutting allowance.
// As when a hinge breaks, the two still-overlapping pieces share a
// collision group until the first time they physically separate.
fn yard() -> ClockState {
    use crate::evergreen::Cut;
    use engine_rapier::tree::Crosscut;

    let mut state = dry_bank();
    let pilot = spaceling(&state);
    let stump = pilot.trip.unwrap().stump().unwrap();
    let floor = pilot.layout.floor_y;
    let world = state.arena.world_mut().unwrap();
    let mut wood: Vec<_> = state
        .grove
        .iter()
        .flat_map(|tree| tree.loose_segments(world).filter(move |&id| id != stump))
        .filter(|&id| {
            state.grove.iter().any(|tree| {
                tree.offcut(world, id, Cut::Log(Crosscut::Half))
                    .is_some_and(|shape| shape.width == 0.5 && shape.length == 0.5)
            })
        })
        .collect();
    wood.sort_by(|a, b| {
        world
            .motion(*a)
            .unwrap()
            .position
            .y
            .total_cmp(&world.motion(*b).unwrap().position.y)
    });
    let [log, snag, ..] = wood[..] else {
        panic!("expected a pair of fallen limbs")
    };
    // Leave the three-quarter tip just beyond the two-metre sight
    // radius on landing. Set the offcut aside beyond the mill.
    let spare = state
        .grove
        .iter_mut()
        .find_map(|tree| tree.split_log(world, snag, Cut::Log(Crosscut::Quarter)))
        .unwrap();
    let post = world.motion(stump).unwrap().position;
    let at = |offset| Vec2::new(post.x + offset, floor + 0.25);
    for (id, point, angle) in [
        (log, at(-5.05), FRAC_PI_2),
        (snag, at(-5.32), FRAC_PI_2),
        (spare.body, at(11.), 0.),
    ] {
        assert!(world.set_pose(id, point, angle, true));
        assert!(world.set_velocity(id, Vec2::ZERO, 0., true));
    }
    assert!(world.join_piece(snag.entity, log.entity.value()));
    state
}

#[test]
fn from_a_tested_motor_to_a_door_the_pilot_can_walk_through() {
    let mut state = yard();
    let rig = workshop(&state);
    let stock = rig.stand.unwrap().timber.body;
    let jet = rig.jet.body();
    let fuel = rig.jet.remaining();
    let pilot = spaceling(&state);
    let post = pilot.trip.unwrap().stump().unwrap();
    let falls = pilot.knockdowns;
    let world = state.arena.world().unwrap();
    let start = world.motion(post).unwrap().position;
    let mass = world.body_mass(stock).unwrap();
    assert!((mass - 0.075).abs() < 1e-6);
    assert!(world.body_mass(post).unwrap() > 3. * mass);

    wait_for(&mut state, Work::Milling, 15);
    wait_for(&mut state, Work::Gathering, 15);
    let rig = workshop(&state);
    let world = state.arena.world().unwrap();
    let stand = rig.stand.unwrap();
    assert!(stand.clamped(world, &rig.jet));
    assert!((world.body_mass(stand.timber.body).unwrap() - 0.04125).abs() < 1e-6);

    // The second block comes from a different log, cut and pulled
    // toward the post before the pilot changes grips for the lift.
    let mut pulled = None;
    for _ in 0..15 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        if let Some(grip) = spaceling(&state).spaceling.grip(world) {
            assert_eq!(
                *pulled.get_or_insert(grip.collider.entity),
                grip.collider.entity
            );
        }
        if workshop(&state).stage == Work::Building {
            break;
        }
    }
    let site = workshop(&state).site().unwrap();
    assert_eq!(site.base.timber.body, post);
    assert_eq!(pulled, Some(site.block.body.entity));
    let world = state.arena.world().unwrap();
    assert!(site.base.anchored(world));
    assert!(!site.wall_up(world));
    assert!(world.motion(post).unwrap().position.distance_to(start) > 0.2);
    let mut total = world.body_mass(stand.timber.body).unwrap();
    assert_eq!(site.roof.pieces().count(), 3);
    assert!(site.roof.pieces().any(|p| p.body == stock));
    for plank in site.roof.pieces() {
        let m = world.body_mass(plank.body).unwrap();
        assert!((m - 0.01125).abs() < 1e-6);
        total += m;
    }
    assert!((total - mass).abs() < 1e-6);

    let mut lifted = [false; 2];
    let mut outside = false;
    let mut snag = None;
    for _ in 0..45 * SECOND {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        assert_eq!(pilot.knockdowns, falls);
        let suit = pilot.spaceling.snapshot(world).unwrap();
        if workshop(&state).stage == Work::Securing
            && let Some(grip) = pilot.spaceling.grip(world)
        {
            let id = grip.collider.entity;
            if snag.is_none() {
                assert_ne!(world.piece_of(id), Some(id.value()));
                snag = Some(id);
            }
            assert_eq!(snag, Some(id));
        }
        if let Some(grip) = pilot.spaceling.grip(world)
            && !suit.grounded()
        {
            lifted[0] |= grip.collider.entity == site.block.body.entity;
            lifted[1] |= grip.collider.entity == site.roof.handle().body.entity;
        }
        if site.intact(world) && suit.grounded() {
            let radius = pilot.spaceling.spec().radius;
            let (left, right) = site
                .roof
                .pieces()
                .map(|piece| world.body_solid_bounds(piece.body).unwrap())
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(x, y), (a, b)| {
                    (x.min(a.x), y.max(b.x))
                });
            outside |= pilot.feet.x + radius < left || pilot.feet.x - radius > right;
            if workshop(&state).stage == Work::Inside {
                assert!(outside);
                assert!((left + radius..right - radius).contains(&pilot.feet.x));
                assert_eq!(lifted, [true, true]);
                let id = snag.expect("pulled the snag free of the donor");
                assert_eq!(world.piece_of(id), Some(id.value()));
                let stop = BodyId::new(id, BodyRole::PRIMARY);
                let pin = crate::evergreen::house_pin(stop);
                assert_eq!(world.connection(pin).unwrap().body, stop);
                assert_eq!(
                    world.connection(pin).unwrap().root_body,
                    world.collider_body(stand.support).unwrap()
                );
                assert_eq!(
                    site.pins()
                        .filter(|&p| world.connection_pose(p).is_some())
                        .count(),
                    5
                );
                let rig = workshop(&state);
                assert_eq!(rig.jet.body(), jet);
                assert_eq!(rig.jet.remaining(), fuel);
                assert!(stand.clamped(world, &rig.jet));
                return;
            }
        }
    }
    panic!(
        "did not occupy the house: {:?}",
        spaceling(&state).diagnostics()
    );
}

#[test]
fn the_pilot_checks_a_branch_seen_on_the_haul_but_out_of_sight_on_landing() {
    let mut state = yard();
    wait_for(&mut state, Work::Gathering, 85);
    let visible = |state: &ClockState| {
        let world = state.arena.world().unwrap();
        spaceling(state)
            .spaceling
            .visible_material(world, |c| canonical::EVERGREEN.contains(&c.entity.value()))
            .into_iter()
            .map(|(id, _)| id)
            .collect::<Vec<_>>()
    };
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..15 * SECOND {
        let world = state.arena.world().unwrap();
        if spaceling(&state).spaceling.grip(world).is_some() {
            seen.extend(visible(&state));
        }
        if workshop(&state).stage == Work::Building {
            break;
        }
        advance_clock(&mut state);
    }
    wait_for(&mut state, Work::Securing, 10);
    let landing = visible(&state);
    let mut branch = None;
    for _ in 0..7 * SECOND {
        let world = state.arena.world().unwrap();
        if let Some(grip) = spaceling(&state).spaceling.grip(world) {
            let id = grip.collider.entity;
            assert!(seen.contains(&id.value()));
            assert!(!landing.contains(&id.value()));
            assert!(visible(&state).contains(&id.value()));
            branch = Some(BodyId::new(id, BodyRole::PRIMARY));
            break;
        }
        advance_clock(&mut state);
    }
    let branch = branch.expect("found the loose end again");
    wait_for(&mut state, Work::Building, 6);
    let pin = crate::evergreen::house_pin(branch);
    let world = state.arena.world().unwrap();
    assert_eq!(world.connection(pin).unwrap().body, branch);
    wait_for(&mut state, Work::Inside, 45);
}

#[test]
fn leave_the_tested_stand_alone_without_a_suitable_second_log() {
    let mut state = dry_bank();
    let bench = workshop(&state).stand.unwrap();
    for _ in 0..35 * SECOND {
        advance_clock(&mut state);
        assert_eq!(workshop(&state).stage, Work::Tested);
    }
    assert!(bench.secured(state.arena.world().unwrap(), &workshop(&state).jet));
}

#[test]
fn a_shower_during_a_lift_releases_the_wood_and_aborts_the_build() {
    let mut state = yard();
    wait_for(&mut state, Work::Building, 95);
    let site = workshop(&state).site().unwrap();
    for _ in 0..35 * SECOND {
        let world = state.arena.world().unwrap();
        let suit = &spaceling(&state).spaceling;
        if suit
            .grip(world)
            .is_some_and(|g| g.collider.entity == site.roof.handle().body.entity)
            && !suit.snapshot(world).unwrap().grounded()
        {
            assert!(site.wall_up(world));
            assert!(!site.intact(world));
            start(&mut state, ClockEventKind::Rain);
            advance_clock(&mut state);
            let world = state.arena.world().unwrap();
            assert!(spaceling(&state).spaceling.grip(world).is_none());
            assert_eq!(workshop(&state).stage, Work::Stopped);
            assert!(world.connection(site.roof_joint).is_none());
            assert!(site.roof.intact(world));
            return;
        }
        advance_clock(&mut state);
    }
    panic!("never picked up the roof");
}

#[test]
fn ride_the_drain_walk_out_then_peg_the_same_wall_on_our_return() {
    let mut state = yard();
    wait_for(&mut state, Work::Inside, 95);
    let start_tick = state.simulation_tick();
    let site = workshop(&state).site().unwrap();
    let pilot = spaceling(&state);
    let falls = pilot.knockdowns;
    let old = pilot.feet;
    let floor = site.base.support;
    state.config.rain_amount = ClockRainAmount::Light;
    start(&mut state, ClockEventKind::Rain);
    advance_clock(&mut state);
    let mut covered = 0;
    let mut walked_out = false;
    let mut sheltered = false;
    while let Some(ActiveEvent::Rain(rain)) = &state.active_event {
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        assert_eq!(pilot.knockdowns, falls);
        assert_eq!(pilot.swim.breath_used, 0);
        assert!(!matches!(pilot.phase, Phase::Swimming | Phase::GettingUp));
        assert!(
            WaterWorld::sample_pools(rain.floor_pools(), pilot.feet + Vec2::Y * 0.05).is_none()
        );
        assert!(
            pilot
                .perch
                .is_none_or(|b| !b.wet_boot(rain, pilot.feet, pilot.angle))
        );
        if rain.water.solid_boxes().len() == 5 && workshop(&state).stage == Work::Inside {
            let on_panel = workshop(&state).site().unwrap();
            assert_ne!(on_panel.base.support, floor);
            assert!(on_panel.intact(world));
            covered += 1;
        }
        if workshop(&state).stage == Work::Evacuating && pilot.phase == Phase::Walking {
            walked_out |= (pilot.feet.x - old.x).abs() > 0.75;
        }
        if pilot.phase == Phase::Flying {
            assert!(walked_out, "lit the pack under the roof");
        }
        sheltered |= pilot.phase == Phase::Sheltering;
        advance_clock(&mut state);
    }
    assert!(covered >= SECOND && walked_out && sheltered);
    assert_eq!(workshop(&state).stage, Work::Away);
    // The slab is higher than the spent panels. No anchor springs
    // back into existence when the supporting surface disappears.
    let world = state.arena.world().unwrap();
    assert!(world.connection(site.base.foot).is_none());
    assert!(site.roof.intact(world));
    wait_for(&mut state, Work::Returning, 10);
    let mut driving = 0;
    for _ in 0..15 * SECOND {
        advance_clock(&mut state);
        let shop = workshop(&state);
        let world = state.arena.world().unwrap();
        if shop.hand.is_some() {
            assert_eq!(
                spaceling(&state)
                    .spaceling
                    .snapshot(world)
                    .unwrap()
                    .support
                    .unwrap()
                    .collider,
                floor
            );
            driving += 1;
        }
        if shop.stage == Work::Inside {
            assert!(driving >= SECOND - 1);
            assert!(site.intact(world));
            assert_eq!(spaceling(&state).knockdowns, falls);
            break;
        }
    }
    assert_eq!(workshop(&state).stage, Work::Inside);

    // The chock stops the second storm driving the donor through
    // the back of the roof. Return to the same five pieces a third time.
    while state.simulation_tick() < start_tick + 110 * SECOND {
        advance_clock(&mut state);
    }
    start(&mut state, ClockEventKind::Rain);
    wait_for(&mut state, Work::Away, 10);
    wait_for(&mut state, Work::Returning, 75);
    wait_for(&mut state, Work::Inside, 15);
    assert!(site.intact(state.arena.world().unwrap()));
    assert_eq!(spaceling(&state).knockdowns, falls);
}

#[test]
fn a_new_shower_during_the_door_check_still_allows_a_walk_out() {
    let mut state = yard();
    wait_for(&mut state, Work::Building, 95);
    let site = workshop(&state).site().unwrap();
    for _ in 0..45 * SECOND {
        if site.intact(state.arena.world().unwrap()) {
            break;
        }
        advance_clock(&mut state);
    }
    assert!(site.intact(state.arena.world().unwrap()));
    assert_eq!(workshop(&state).stage, Work::Building);
    let falls = spaceling(&state).knockdowns;
    start(&mut state, ClockEventKind::Rain);
    wait_for(&mut state, Work::Evacuating, 5);
    wait_for(&mut state, Work::Away, 5);
    assert_eq!(spaceling(&state).knockdowns, falls);
}

// Stop halfway through the press. The roof is already overhead even
// when one of the five structural joints is missing.
fn interrupt_peg(state: &mut ClockState, stage: Work) {
    let site = workshop(state).site().unwrap();
    let repair = stage == Work::Returning;
    let missing = if repair {
        site.base.foot
    } else {
        site.roof_joint
    };
    let mut press = 0;
    for _ in 0..45 * SECOND {
        let world = state.arena.world().unwrap();
        let job = workshop(state);
        if job.stage == stage
            && job.hand.is_some()
            && site.roof.intact(world)
            && world.connection(missing).is_none()
        {
            press += 1;
            if press == SECOND / 2 {
                break;
            }
        } else {
            press = 0;
        }
        advance_clock(state);
    }
    assert_eq!(press, SECOND / 2);
    let clear = |state: &ClockState| {
        let world = state.arena.world().unwrap();
        let pilot = spaceling(state);
        let r = pilot.spaceling.spec().radius;
        site.roof.pieces().all(|plank| {
            let (left, right) = world.body_solid_bounds(plank.body).unwrap();
            pilot.feet.x + r < left.x || pilot.feet.x - r > right.x
        })
    };
    assert!(!clear(state));
    let falls = spaceling(state).knockdowns;
    start(state, ClockEventKind::Rain);
    wait_for(state, Work::Evacuating, 2);
    assert!(workshop(state).hand.is_none());
    for _ in 0..5 * SECOND {
        let pilot = spaceling(state);
        let world = state.arena.world().unwrap();
        assert_eq!(pilot.knockdowns, falls);
        assert!(world.connection(missing).is_none());
        assert!(site.roof.intact(world));
        if repair {
            assert!(site.standing_roof(world));
        }
        if pilot.phase == Phase::Flying {
            assert!(clear(state));
            return;
        }
        advance_clock(state);
    }
    panic!("never cleared the unfinished house");
}

#[test]
fn walk_out_if_it_rains_before_the_roof_pin_is_in() {
    let mut state = yard();
    wait_for(&mut state, Work::Building, 95);
    interrupt_peg(&mut state, Work::Building);
}

#[test]
fn walk_out_if_the_floor_changes_while_replacing_the_ground_peg() {
    let mut state = yard();
    wait_for(&mut state, Work::Inside, 140);
    start(&mut state, ClockEventKind::Rain);
    wait_for(&mut state, Work::Returning, 90);
    interrupt_peg(&mut state, Work::Returning);
}

#[test]
fn a_wall_that_gives_way_during_a_dry_repair_ends_the_attempt() {
    let mut state = yard();
    wait_for(&mut state, Work::Inside, 95);
    let site = workshop(&state).site().unwrap();
    state.config.rain_amount = ClockRainAmount::Medium;
    start(&mut state, ClockEventKind::Rain);
    wait_for(&mut state, Work::Returning, 80);
    wait_for(&mut state, Work::Evacuating, 10);
    let world = state.arena.world().unwrap();
    assert!(state.active_event.is_none());
    assert!(site.standing_roof(world));
    assert!(world.connection(site.base.foot).is_none());
    wait_for(&mut state, Work::Stopped, 3);
    for _ in 0..10 * SECOND {
        advance_clock(&mut state);
        assert_eq!(workshop(&state).stage, Work::Stopped);
    }
}

#[test]
fn a_missing_roof_joint_is_not_a_ground_peg_repair() {
    let mut state = yard();
    wait_for(&mut state, Work::Inside, 140);
    start(&mut state, ClockEventKind::Rain);
    wait_for(&mut state, Work::Returning, 90);
    let site = workshop(&state).site().unwrap();
    let world = state.arena.held_mut(Owner::Stranded).unwrap();
    assert!(world.connection(site.base.foot).is_none());
    assert!(world.remove_connection(site.roof_joint));
    wait_for(&mut state, Work::Stopped, 12);
    let world = state.arena.world().unwrap();
    assert!(world.connection(site.roof_joint).is_none());
    assert!(world.connection(site.base.foot).is_none());
}
