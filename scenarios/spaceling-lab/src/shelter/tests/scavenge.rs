use super::*;
use builder::Stage;
use engine_rapier::navigation::NavigationSample;
use engine_rapier::spaceling::{fetch::FetchStep, grip::GripMotion};

fn search_button() -> SpacelingLabAction {
    SpacelingLabAction {
        scavenge_held: true,
        ..Default::default()
    }
}

fn visible(state: &SpacelingLabState) -> Vec<u64> {
    state
        .spaceling
        .visible_material(&state.physics, |id| {
            id.entity != PLANET_ID && id.entity != TIMBER[0].body.entity
        })
        .into_iter()
        .map(|(id, _)| id)
        .collect()
}

fn check_roof(state: &SpacelingLabState) {
    let bank = trial(state);
    assert_eq!(state.builder.unwrap().stage, Stage::Dry);
    counterweight::at_foot(state);
    assert!(state.grip().is_none());
    assert_eq!(state.slips, 0);
    let [roof, trunk, log] = SCATTERED.map(|wood| wood.body);
    assert!(state.physics.motion(roof).unwrap().position.x > 0.);
    assert!(bank.support_of(&state.physics, log).is_some());
    assert!(bank.support_of(&state.physics, trunk).is_none());
    let [under, open] = bank.catches();
    assert!(under == 0 && open > 0);
    assert_eq!(bank.contact_ticks, 0);
}

#[test]
fn a_precise_approach_uses_the_visible_log_and_leaves_the_grip_to_the_builder() {
    let mut state = SpacelingLabScenario::init(Default::default(), 0);
    hold(&mut state, search_button(), 25);
    let log = SCATTERED[2].body.entity;
    let mut approach = None;
    while state.tick < 3 * CYCLE {
        if let Some(goal) = state.builder_goal() {
            assert_eq!(*approach.get_or_insert(goal.id), goal.id);
            assert!(visible(&state).contains(&log.value()));
            assert!(state.grip().is_none());
            let suit = state.spaceling_snapshot();
            let sample = suit.navigation_sample(state.facing);
            if goal.qualifies(sample) {
                for wrong in [
                    suit.navigation_sample(-state.facing),
                    NavigationSample {
                        grounded: false,
                        ..sample
                    },
                    NavigationSample {
                        balanced: false,
                        ..sample
                    },
                    NavigationSample {
                        velocity: goal.velocity + Vec2::X,
                        ..sample
                    },
                ] {
                    assert!(!goal.qualifies(wrong));
                }
                // C3 sees the point and its velocity. The planner checks arrival.
                let sensor = state.creature_sensor_shared().unwrap();
                let observe = |goal| {
                    let mut obs = CreatureObservation::default();
                    state
                        .creature_observation_into(&sensor, goal, Default::default(), &mut obs)
                        .unwrap();
                    obs.values().map(f32::to_bits).collect::<Vec<_>>()
                };
                let plain = NavigationGoal {
                    deadline_ticks: Some(300),
                    ..NavigationGoal::target(0, goal.position, goal.velocity)
                };
                assert_eq!(observe(goal), observe(plain));
                assert_eq!(state.target().unwrap().0.entity, log);
                walk(&mut state, 0., 1);
                assert_eq!(state.builder.unwrap().stage, Stage::Load);
                assert_eq!(state.grip().unwrap().collider.entity, log);
                assert!(state.builder_goal().is_none());
                return;
            }
        }
        walk(&mut state, 0., 1);
    }
    panic!("the builder never reached the log");
}

#[test]
fn after_a_real_stall_the_builder_returns_to_the_log_it_saw_earlier() {
    let mut state = SpacelingLabScenario::init(Default::default(), 0);
    hold(&mut state, search_button(), 25);
    let [_, trunk, log] = SCATTERED.map(|piece| piece.body.entity.value());
    assert_eq!(trial(&state).layout, Layout::Scavenge);
    assert!(state.target().is_none());
    assert_eq!(visible(&state), [trunk, log]);
    let mut holds = vec![];
    let mut stalled = false;
    let mut remembered = false;
    while state.tick < 3 * CYCLE {
        let was_holding = state.grip().is_some();
        walk(&mut state, 0., 1);
        if let Some(grip) = state.grip() {
            let object = grip.collider.entity.value();
            if !was_holding {
                holds.push(object);
            }
            if object == trunk && grip.motion == GripMotion::Stalled {
                stalled = true;
                assert!(!visible(&state).contains(&log));
            }
        }
        let b = state.builder.unwrap();
        if let Some(job) = b.fetch() {
            if job.sightings().any(|s| s.rejected) {
                assert!(stalled);
            }
            if job.step() == FetchStep::Approach && job.target() == Some(log) {
                remembered |= !visible(&state).contains(&log) && state.control.walk > 0.;
            }
        }
        if state.control.jump_held {
            assert!(state.grip().is_none());
            assert!(trial(&state).log_support(&state.physics).is_some());
        }
    }
    assert!(stalled && remembered);
    assert_eq!(holds, [trunk, log, log]);
    for cycle in 3..=5 {
        wait_until(&mut state, cycle * CYCLE);
        check_roof(&state);
    }
}

#[test]
fn the_second_search_finds_unseen_wood_and_pulls_it_back_before_jumping_behind_it() {
    let mut state = SpacelingLabScenario::init(Default::default(), 0);
    hold(&mut state, search_button(), 15);
    walk(&mut state, 0., 1);
    hold(&mut state, search_button(), 15);
    assert_eq!(state.tick, 15);
    assert_eq!(trial(&state).layout, Layout::OutOfSight);
    assert!(visible(&state).is_empty() && state.target().is_none());
    let log = DISTANT[2].body;
    let mut searched = false;
    let mut pulled = false;
    let mut crossed = false;
    let mut pushed = false;
    while state.tick < 3 * CYCLE {
        walk(&mut state, 0., 1);
        let b = state.builder.unwrap();
        searched |= b
            .fetch()
            .is_some_and(|job| job.sightings().count() == 0 && state.control.walk < 0.);
        if let Some(grip) = state.grip() {
            assert_eq!(grip.collider.entity, log.entity);
            pulled |= grip.side < 0. && state.control.walk > 0.;
            pushed |= crossed && grip.side > 0. && state.control.walk > 0.;
        }
        if b.stage == Stage::Cross {
            assert!(searched && pulled && state.grip().is_none());
            assert!(state.physics.motion(log).unwrap().position.x - DISTANT[2].along_surface > 1.8);
            crossed = true;
        }
    }
    assert!(pushed);
    assert_eq!(state.spaceling_snapshot().jumps, 2);
    check_roof(&state);
}

#[test]
fn replaying_the_same_walk_and_jumps_without_the_grip_leaves_the_suit_wet() {
    for layout in [Layout::Scavenge, Layout::OutOfSight] {
        let mut state = SpacelingLabState::new(Default::default(), Some(layout));
        let mut manual = SpacelingLabState::new(Default::default(), Some(layout));
        let mut empty_handed = SpacelingLabState::new(Default::default(), Some(layout));
        for tick in 0..4 * CYCLE {
            hold(
                &mut state,
                SpacelingLabAction {
                    builder_held: tick == 213,
                    ..Default::default()
                },
                1,
            );
            let action = SpacelingLabAction {
                walk: state.control.walk,
                jump_held: state.control.jump_held,
                grip_held: state.grip_held,
                ..Default::default()
            };
            hold(&mut manual, action, 1);
            hold(
                &mut empty_handed,
                SpacelingLabAction {
                    grip_held: false,
                    ..action
                },
                1,
            );
            assert_eq!(manual.spaceling_snapshot(), state.spaceling_snapshot());
            assert_eq!(manual.grip(), state.grip());
            for piece in layout.wood() {
                assert_eq!(
                    manual.physics.motion(piece.body),
                    state.physics.motion(piece.body)
                );
            }
        }
        check_roof(&state);
        assert_eq!(trial(&manual).contact_ticks, 0);
        let bank = trial(&empty_handed);
        assert!(bank.contact_ticks > 0 && bank.catches()[0] > 0);
        // In the first arrangement even a body check can load the branch.
        // It falls short of shelter. In the second there's nothing near
        // the roof to push, and the branch falls into the standing space.
        if layout == Layout::Scavenge {
            assert!(bank.log_support(&empty_handed.physics).is_some());
            assert!(bank.clear(&empty_handed.physics));
        } else {
            assert!(bank.log_support(&empty_handed.physics).is_none());
            assert!(!bank.clear(&empty_handed.physics));
        }
    }
}

#[test]
fn taking_over_and_resuming_a_pull_keeps_the_actual_log() {
    let mut state = SpacelingLabState::new(Default::default(), Some(Layout::OutOfSight));
    hold(&mut state, builder_button(), 1);
    while state.tick < CYCLE && state.grip().is_none() {
        walk(&mut state, 0., 1);
    }
    let load = state.grip().unwrap().collider;
    walk(&mut state, 0.1, 5);
    assert!(state.builder.is_none());
    assert_eq!(state.grip().unwrap().collider, load);
    hold(&mut state, builder_button(), 1);
    wait_until(&mut state, 3 * CYCLE);
    check_roof(&state);
}
