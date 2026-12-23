//! A single stored workshop plank, its own log tip and a running face.
use super::*;
use crate::evergreen::Cut;

mod riser;

struct Build {
    state: ClockState,
    plank: BodyId,
    block: BodyId,
    site: Block,
}

// The light shower leaves a plank and its donor on the bank. Arrange
// those same two bodies before the walk back. Two obstructions close
// the high shelves so that the only dry storage is within reach of
// another loaded flight from the floor.
fn bank_stock() -> (ClockState, BodyId, [PhysicsId; 2]) {
    let (mut state, plank) = late_shower();
    for _ in 0..12 * SECOND {
        advance_clock(&mut state);
    }
    let trip = job(&state);
    assert_eq!(trip.stage, Stage::Abandoned);
    no_hand_joint(&state);
    let log = BodyId::new(PhysicsId::new(trip.cut_from.unwrap()), BodyRole::PRIMARY);
    let pilot = spaceling(&state);
    let floor = pilot.layout.floor_y;
    let cells = blocks_of(&state);
    let ledge = |key| cells.iter().find(|b| b.key == key).unwrap().feet;
    let middle = ledge([2, 2, 0]).x;
    assert!((pilot.feet.x - middle).abs() > 10.);
    let world = state.arena.held_mut(Owner::Stranded).unwrap();
    use std::f32::consts::FRAC_PI_2;
    for (wood, x, height, angle) in [
        (log, middle - 5.5, 0.25, FRAC_PI_2),
        (plank, middle + 2.5, 0.1, -FRAC_PI_2),
    ] {
        assert!(world.set_pose(wood, Vec2::new(x, floor + height), angle, true));
        assert!(world.set_velocity(wood, Vec2::ZERO, 0., true));
    }
    let barriers = [(1, [2, 2, 4], 8.), (2, [2, 5, 3], 0.6)].map(|(offset, key, half)| {
        let id = PhysicsId::new(canonical::TEST_OBSTACLES.start + offset);
        assert!(world.insert_body(
            BodyId::new(id, BodyRole::PRIMARY),
            BodySpec {
                kind: BodyKind::Fixed,
                position: ledge(key) + Vec2::Y * 0.6,
                ..Default::default()
            },
            &[ColliderSpec::cuboid(
                ColliderId::new(id, ColliderRole::PRIMARY, 0),
                half,
                0.25
            )]
        ));
        id
    });
    (state, plank, barriers)
}

fn pulling() -> Build {
    let (mut state, plank, barriers) = bank_stock();
    let first = job(&state);
    let log = BodyId::new(PhysicsId::new(first.cut_from.unwrap()), BodyRole::PRIMARY);
    let deck = workshop(&state).stand.unwrap().timber.body;
    let mut stored = None;
    let mut stock = None;
    for _ in 0..150 * SECOND {
        advance_clock(&mut state);
        let trip = job(&state);
        if stored.is_none() && trip.stage == Stage::Delivered && trip.entity == first.entity {
            let pilot = spaceling(&state);
            let site = pilot.perch.unwrap();
            assert_ne!(site.key[0], first.step_on.unwrap()[0]);
            assert_eq!(site.key[2], 0);
            assert_eq!(pilot.shelter.steps().len(), 1);
            stored = Some((site, state.simulation_tick()));
            // No obstacle contributes to the construction or the storm.
            for id in barriers {
                assert!(state.arena.world_mut().unwrap().remove_entity(id));
            }
        }
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        if trip.stage == Stage::Cutting {
            assert_eq!(trip.entity, log.entity.value());
            stock = world.body_mass(log);
        }
        if trip.stage == Stage::Pulling {
            let (site, placed) = stored.unwrap();
            assert!(state.simulation_tick() >= placed + 75 * SECOND);
            assert!(ledges::supports(world, site.ledge(), plank));
            assert!(!site.braced(world, plank));
            let block = BodyId::new(PhysicsId::new(trip.entity), BodyRole::PRIMARY);
            assert!(![plank, deck, log].contains(&block));
            assert_eq!(trip.cut_from, first.cut_from);
            let mass = world.body_mass(block).unwrap();
            assert!((mass - 0.01875).abs() < 1e-6);
            assert!((stock.unwrap() - world.body_mass(log).unwrap() - mass).abs() < 1e-6);
            assert_eq!(
                pilot.spaceling.grip(world).unwrap().collider.entity,
                block.entity
            );
            return Build {
                state,
                plank,
                block,
                site,
            };
        }
    }
    panic!("no haul from the stored plank")
}

fn secured() -> Build {
    let mut build = pulling();
    let Build {
        ref mut state,
        block,
        plank,
        site,
    } = build;
    let from = state.arena.world().unwrap().motion(block).unwrap().position;
    let mut flew = false;
    let mut fitted = false;
    for _ in 0..30 * SECOND {
        advance_clock(state);
        let trip = job(state);
        let pilot = spaceling(state);
        let world = state.arena.world().unwrap();
        if matches!(trip.stage, Stage::Pulling | Stage::Carrying) {
            assert_eq!(
                pilot.spaceling.grip(world).unwrap().collider.entity,
                block.entity
            );
            let at = world.motion(block).unwrap().position;
            if trip.stage == Stage::Carrying && !flew {
                assert_eq!(pilot.phase, Phase::Flying);
                assert!((at.x - from.x).abs() > 1.);
                assert!(at.y < from.y + 0.5);
                flew = true;
            }
        }
        if trip.stage == Stage::Fitting {
            let suit = pilot.spaceling.snapshot(world).unwrap();
            assert_eq!(suit.support.unwrap().collider.entity, block.entity);
            assert!(!site.braced(world, plank));
            fitted = true;
        }
        if fitted && trip.stage == Stage::Delivered && trip.entity == plank.entity.value() {
            break;
        }
    }
    assert!(flew && fitted);
    no_hand_joint(state);
    let world = state.arena.world().unwrap();
    assert!(site.braced(world, plank));
    assert_eq!(world.connection(site.anchor()).unwrap().body, block);
    assert_eq!(job(state).entity, plank.entity.value());
    assert_eq!(job(state).stage, Stage::Delivered);
    build
}

#[test]
fn return_to_the_stored_plank_in_time_for_the_next_storm() {
    let Build {
        mut state,
        plank,
        site,
        ..
    } = secured();
    // The lower step keeps its footing through the drain but still
    // takes some runoff. This is why a higher tread is worthwhile.
    let wet = shower(&mut state, plank, Medium);
    assert!(
        wet > 0 && wet * 5 < crate::rain::RAIN_TICKS,
        "{wet} wet ticks"
    );
    assert!(site.braced(state.arena.world().unwrap(), plank));
}

#[test]
fn only_the_fastened_plank_stays_after_the_builder_beams_up() {
    for attached in [true, false] {
        let Build {
            mut state,
            plank,
            site,
            ..
        } = secured();
        spaceling_mut(&mut state).skip(STAY_TICKS + GRACE_TICKS);
        for _ in 0..=3 * SECOND {
            advance_clock(&mut state);
        }
        assert!(state.stranded.spaceling.is_none());
        let world = state.arena.world_mut().unwrap();
        let start_at = world.motion(plank).unwrap().position;
        if !attached {
            assert!(world.remove_connection(site.anchor()));
            assert!(world.remove_connection(ledges::seam(plank)));
        }
        state.config.rain_amount = Medium;
        start(&mut state, ClockEventKind::Rain);
        let mut loaded = false;
        while state.event_kind().is_some() {
            advance_clock(&mut state);
            if attached {
                let world = state.arena.world().unwrap();
                assert!(site.braced(world, plank));
                let load = |id| world.connection(id).unwrap().load.utilization;
                loaded |= load(site.anchor()) > 0.05 && load(ledges::seam(plank)) > 0.05;
                assert!(world.motion(plank).unwrap().position.distance_to(start_at) < 0.05);
            }
        }
        assert_eq!(loaded, attached);
        assert_eq!(state.arena.world().unwrap().contains_body(plank), attached);
    }
}

#[test]
fn rain_during_the_haul_releases_the_block_without_authorizing_a_second_cut() {
    let Build {
        mut state,
        plank,
        block,
        site,
    } = pulling();
    let log = BodyId::new(
        PhysicsId::new(job(&state).cut_from.unwrap()),
        BodyRole::PRIMARY,
    );
    start(&mut state, ClockEventKind::Rain);
    advance_clock(&mut state);
    no_hand_joint(&state);
    let world = state.arena.world().unwrap();
    assert!(spaceling(&state).spaceling.grip(world).is_none());
    assert!(world.contains_body(plank) && world.contains_body(block));
    assert!(!site.braced(world, plank));
    // Free the cleat slot. The shortened tip is still spent.
    assert!(state.arena.world_mut().unwrap().remove_entity(block.entity));
    let world = state.arena.world().unwrap();
    assert!(
        state
            .grove
            .iter()
            .all(|tree| tree.offcut(world, log, Cut::Cleat(plank)).is_none())
    );
}
