//! The same pull can leave a clear landing, a board propped on
//! a boot or a plank trapped underfoot. Follow the pilot across
//! the actual contacts, through fastening and one more shower.
use super::*;

enum Condition {
    Calm,
    LowBeam,
    Gust(f32),
}

#[derive(Default, Debug)]
struct Landing {
    pulls: usize,
    hops: u64,
    rise: f32,
    sideways: f32,
    on_board: bool,
    opposite: bool,
    next_bough: bool,
    back_on_board: bool,
}

fn leaning() -> ClockState {
    caught_deck(0.17, Rest::Upright)
}

// Use the taller tree from combat as a second site. The pilot
// has already pegged its own roof when the shower dislodges the deck.
fn taller_tree(dx: f32, rest: Rest) -> ClockState {
    let mut state = from_combat();
    wait_for(&mut state, Work::Building, 95);
    let loft = workshop(&state).loft().unwrap();
    follow_load(&mut state, loft, Deck, Approaching(1.94));
    catch_on_return(state, dx, rest)
}

// A low beam occupies the space a short jump would need above
// the helmet. Introduce it only after the pilot has landed.
fn low_beam(state: &mut ClockState, at: Vec2) {
    let obstacle = PhysicsId::new(canonical::TEST_OBSTACLES.start);
    assert!(state.arena.world_mut().unwrap().insert_body(
        BodyId::new(obstacle, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            position: at + Vec2::Y * 1.25,
            ..Default::default()
        },
        &[ColliderSpec::cuboid(
            ColliderId::new(obstacle, ColliderRole::PRIMARY, 0),
            0.6,
            0.04
        )],
    ));
}

fn follow(mut state: ClockState, condition: Condition) -> Landing {
    let loft = workshop(&state).loft().unwrap();
    let deck = loft.deck.timber.body;
    let falls = spaceling(&state).knockdowns;
    let mut result = Landing::default();
    let mut stance = None;
    let mut holding = false;
    let mut branch_after_board = false;
    let mut blew = false;
    for _ in 0..30 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        let suit = pilot.spaceling.snapshot(world).unwrap();
        assert_eq!(pilot.knockdowns, falls);
        assert!(loft.roof.anchored(world));
        let feet = suit.support.map(|s| s.collider);
        let held = pilot
            .spaceling
            .grip(world)
            .is_some_and(|g| g.collider.entity == deck.entity);
        let board = world.motion(deck).unwrap().position;
        let side = (pilot.feet.x - board.x).signum();
        if held {
            assert_eq!(feet, Some(loft.deck.support));
            assert!(!loft.deck.anchored(world));
            if !holding {
                result.pulls += 1;
            }
        }
        holding = held;
        if held && result.pulls == 1 {
            stance = Some((pilot.feet, side, suit.jumps));
        }
        let Some((start, initial, jumps)) = stance else {
            continue;
        };
        if loft.deck.anchored(world) {
            if workshop(&state).stage == Work::Inside {
                assert_eq!(feet.unwrap().entity, deck.entity);
                assert!(loft.intact(world));
                break;
            }
            continue;
        }
        result.rise = result.rise.max(pilot.feet.y - start.y);
        result.sideways = result.sideways.max((pilot.feet.x - start.x).abs());
        let ceiling = world.collider_body(loft.roof.support).unwrap();
        let (bottom, _) = world.body_solid_bounds(ceiling).unwrap();
        assert!(pilot.feet.y + 2. * pilot.spaceling.spec().half_height() < bottom.y);
        result.hops = suit.jumps - jumps;
        if result.hops == 0 {
            assert_eq!(result.pulls, 1, "regripped before leaving the board");
        }
        if result.hops == 1 {
            if let Some(at) = feet {
                if at.entity == deck.entity {
                    result.back_on_board |= branch_after_board;
                    result.on_board = true;
                } else if at == loft.deck.support {
                    branch_after_board |= result.on_board;
                    result.opposite |= result.on_board && held && side != initial;
                } else if !result.on_board {
                    assert!(state.grove.iter().any(|tree| tree.bears(world, at)));
                    result.next_bough = true;
                }
            }
            // Once the boot is clear, give the loose board a
            // sideways impulse. No load, pilot or peg is repositioned.
            if let Condition::Gust(speed) = condition
                && !blew
                && !suit.grounded()
            {
                let branch = world.collider_body(loft.deck.support).unwrap();
                if pilot.feet.y > world.motion(branch).unwrap().position.y + 0.58 {
                    assert!(!held && world.joints_on(deck).next().is_none());
                    let impulse = Vec2::X * (speed * world.body_mass(deck).unwrap());
                    assert!(
                        state
                            .arena
                            .world_mut()
                            .unwrap()
                            .apply_impulse(deck, impulse, true)
                    );
                    blew = true;
                }
            }
        }
    }
    assert!(result.pulls > 0);
    assert_eq!(blew, matches!(condition, Condition::Gust(_)));
    assert_eq!(workshop(&state).stage, Work::Inside, "{result:?}");
    if matches!(condition, Condition::LowBeam) {
        assert!(
            state
                .arena
                .world_mut()
                .unwrap()
                .remove_entity(PhysicsId::new(canonical::TEST_OBSTACLES.start))
        );
    }
    stay_through_drain(&mut state, loft);
    result
}

fn hopped(state: ClockState, speed: f32) -> Landing {
    let result = follow(
        state,
        if speed == 0. {
            Condition::Calm
        } else {
            Condition::Gust(speed)
        },
    );
    assert_eq!(result.hops, 1, "{result:?}");
    assert!((0.35..0.65).contains(&result.rise), "{result:?}");
    result
}

#[test]
fn a_short_hop_frees_a_leaning_deck_without_hitting_the_roof() {
    let mut state = outbound(Deck, Approaching(0.8));
    leave_only_landing_charge(&mut state);
    interrupt_flight(&mut state, ClockRainAmount::Light);
    assert_eq!(hopped(state, 0.).pulls, 1);
}

#[test]
fn landing_on_the_loose_end_can_require_another_pull_after_the_hop() {
    let landing = hopped(leaning(), 0.25);
    assert!(landing.on_board && !landing.opposite);
    assert_eq!(landing.pulls, 2);
}

#[test]
fn a_low_ceiling_calls_for_a_step_sideways_instead_of_a_hop() {
    let mut state = leaning();
    let loft = workshop(&state).loft().unwrap();
    for _ in 0..15 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        if pilot
            .spaceling
            .grip(world)
            .is_some_and(|g| g.collider.entity == loft.deck.timber.body.entity)
        {
            let at = pilot.feet;
            low_beam(&mut state, at);
            let landing = follow(state, Condition::LowBeam);
            assert_eq!(landing.hops, 0);
            assert!(landing.rise < 0.1 && landing.sideways > 0.06, "{landing:?}");
            assert_eq!(landing.pulls, 1);
            return;
        }
    }
    panic!("never reached the leaning deck");
}

#[test]
fn let_the_deck_tip_flat_when_it_is_already_falling_away_from_the_boot() {
    let landing = follow(taller_tree(-0.15, Rest::Flat), Condition::Calm);
    assert_eq!(landing.hops, 0);
    assert!(landing.rise < 0.1, "{landing:?}");
    assert_eq!(landing.pulls, 1);
}

#[test]
fn step_down_if_the_boot_already_clears_the_end_of_the_board() {
    let landing = hopped(leaning(), 0.);
    assert!(landing.on_board && !landing.opposite);
    assert_eq!(landing.pulls, 1);
}

#[test]
fn hop_off_the_trapped_deck_and_pull_it_from_the_other_side() {
    let landing = hopped(leaning(), 1.4);
    assert!(landing.opposite);
    assert_eq!(landing.pulls, 2);
}

#[test]
fn step_from_the_next_bough_onto_the_end_of_the_board_after_the_hop() {
    let landing = hopped(caught_deck(0.29, Rest::Flat), -1.1);
    assert!(landing.next_bough && landing.opposite, "{landing:?}");
}

#[test]
fn keep_crossing_the_deck_when_the_boot_touches_the_branch_mid_step() {
    let landing = hopped(taller_tree(0.17, Rest::Upright), 0.85);
    assert!(landing.back_on_board && landing.opposite, "{landing:?}");
}

#[test]
fn pull_the_deck_from_under_a_boot_when_the_hop_does_not_free_it() {
    let landing = hopped(taller_tree(0.35, Rest::Flat), -0.6);
    assert!(landing.on_board && landing.pulls == 2, "{landing:?}");
}

#[test]
fn pull_a_flat_board_back_under_the_roof_after_it_swings_too_far() {
    let landing = hopped(caught_deck(-0.15, Rest::Flat), 0.2);
    assert!(landing.pulls >= 2, "{landing:?}");
}

#[test]
fn a_flat_deck_can_still_need_moving_to_allow_the_branches_to_sway() {
    let mut state = caught_deck(-0.12, Rest::Flat);
    let loft = workshop(&state).loft().unwrap();
    let world = state.arena.world().unwrap();
    let deck = loft.deck.timber.body;
    let gap = |w: &PhysicsWorld| {
        (w.motion(deck).unwrap().position.x - w.motion(loft.roof.timber.body).unwrap().position.x)
            .abs()
    };
    assert!((0.14..0.16).contains(&gap(world)));
    let mut narrow = false;
    for _ in 0..20 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        if pilot
            .spaceling
            .grip(world)
            .is_some_and(|g| g.collider.entity == deck.entity)
        {
            assert!(narrow);
            assert_eq!(
                pilot
                    .spaceling
                    .snapshot(world)
                    .unwrap()
                    .support
                    .unwrap()
                    .collider,
                loft.deck.support
            );
            break;
        }
        assert!(!loft.deck.anchored(world));
        narrow |= loft
            .deck
            .floor_point(&pilot.spaceling, world, pilot.facing)
            .is_some()
            && gap(world) > 0.14;
    }
    assert!(
        spaceling(&state)
            .spaceling
            .grip(state.arena.world().unwrap())
            .is_some()
    );
    wait_for(&mut state, Work::Inside, 15);
    assert!(gap(state.arena.world().unwrap()) < 0.14);
    stay_through_drain(&mut state, loft);
}

#[test]
fn rain_during_the_hop_can_leave_a_good_fit_away_from_the_branch_centre() {
    let mut state = caught_deck(0.17, Rest::Upright);
    let loft = workshop(&state).loft().unwrap();
    let falls = spaceling(&state).knockdowns;
    let mut footing = None;
    for _ in 0..30 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        if pilot
            .spaceling
            .grip(world)
            .is_some_and(|grip| grip.collider.entity == loft.deck.timber.body.entity)
        {
            footing.get_or_insert(pilot.feet.y);
        }
        if footing.is_some_and(|y| pilot.feet.y > y + 0.40) {
            start(&mut state, ClockEventKind::Rain);
            break;
        }
    }
    assert!(matches!(state.active_event, Some(ActiveEvent::Rain(_))));
    wait_for(&mut state, Work::Away, 12);
    wait_for(&mut state, Work::Returning, 85);
    let world = state.arena.world().unwrap();
    assert!(loft.roof.anchored(world));
    assert!(!loft.deck.anchored(world));
    let bearing = world
        .motion(world.collider_body(loft.deck.support).unwrap())
        .unwrap();
    let board = world.motion(loft.deck.timber.body).unwrap();
    assert!((board.position.x - bearing.position.x).abs() > 0.10);
    // The board still fits under the roof. Pulling it back towards
    // the middle would trap the pilot against the next branch.
    for _ in 0..20 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        assert!(pilot.spaceling.grip(world).is_none());
        assert_eq!(pilot.knockdowns, falls);
        if workshop(&state).stage == Work::Inside {
            break;
        }
    }
    assert_eq!(workshop(&state).stage, Work::Inside);
    assert!(loft.intact(state.arena.world().unwrap()));
    stay_through_drain(&mut state, loft);
}
