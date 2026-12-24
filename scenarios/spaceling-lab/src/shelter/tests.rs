use super::*;

mod construction;
mod counterweight;
mod loft;
mod scavenge;

// Drive the same held controls as the client. Never set a pose or a grip.
fn hold(state: &mut SpacelingLabState, action: SpacelingLabAction, ticks: u64) {
    let actions = [action.encode()];
    for _ in 0..ticks {
        SpacelingLabScenario::step(state, &actions, Duration::from_secs_f64(STEP));
    }
}

fn walk(state: &mut SpacelingLabState, walk: f32, ticks: u64) {
    hold(
        state,
        SpacelingLabAction {
            walk,
            ..Default::default()
        },
        ticks,
    );
}

fn wait_until(state: &mut SpacelingLabState, tick: u64) {
    walk(state, 0., tick - state.tick);
}

fn grip(state: &mut SpacelingLabState) {
    hold(
        state,
        SpacelingLabAction {
            grip_held: true,
            ..Default::default()
        },
        6,
    );
}

fn switch(state: &mut SpacelingLabState) {
    hold(
        state,
        SpacelingLabAction {
            switch_held: true,
            ..Default::default()
        },
        8,
    );
}

fn bank() -> SpacelingLabState {
    let mut state = SpacelingLabScenario::init(Default::default(), 0);
    switch(&mut state);
    wait_until(&mut state, 40);
    state
}

fn trial(state: &SpacelingLabState) -> &Trial {
    let Ground::Bank(trial) = &state.ground else {
        panic!("expected the rock bank")
    };
    trial
}

fn push(state: &mut SpacelingLabState, ticks: u64) {
    grip(state);
    wait_until(state, 100);
    assert_eq!(state.grip().unwrap().collider.entity, BOUGH[0].body.entity);
    walk(state, 1., ticks);
    wait_until(state, 180);
    grip(state);
    wait_until(state, 240);
    assert!(state.grip().is_none());
}

// Jump over the wood, walk back to the foot of the bank and stand there
// through the entire next shower. Ignore water from the approach.
fn enter(state: &mut SpacelingLabState) {
    wait_until(state, 240);
    hold(
        state,
        SpacelingLabAction {
            jump_held: true,
            ..Default::default()
        },
        10,
    );
    hold(
        state,
        SpacelingLabAction {
            walk: 1.,
            jump_held: true,
            ..Default::default()
        },
        20,
    );
    walk(state, 1., 42);
    walk(state, 0., 58);
    walk(state, -1., 80);
    wait_until(state, 2 * CYCLE);
}

fn assert_standing_at_bank(state: &SpacelingLabState) {
    let suit = state.spaceling_snapshot();
    assert!(suit.grounded() && !suit.needs_get_up());
    assert!((0.0..WIDTH).contains(&suit.motion.position.x));
    assert!((suit.motion.position.y - state.spaceling_spec.half_height()).abs() < 0.01);
    assert!(trial(state).clear(&state.physics));
}

#[test]
fn released_bough_shelters_a_standing_spaceling_across_showers() {
    let mut bare = bank();
    enter(&mut bare);
    assert_standing_at_bank(&bare);
    let [bank_drops, open] = trial(&bare).catches();
    assert!(bank_drops > open && open > 0);
    assert!(trial(&bare).contact_ticks > 0);
    for piece in BOUGH {
        assert!((bare.physics.body_mass(piece.body).unwrap() - 0.15).abs() < 1e-5);
    }

    for ticks in [25, 30, 35] {
        let mut covered = bank();
        push(&mut covered, ticks);
        enter(&mut covered);
        for cycle in 2..=4 {
            wait_until(&mut covered, cycle * CYCLE);
            assert_standing_at_bank(&covered);
            assert!(covered.physics.contains_joint(HINGE));
            assert!(covered.grip().is_none());
            assert_eq!(trial(&covered).catches(), [0, open]);
            assert_eq!(trial(&covered).contact_ticks, 0);
        }
        // A dry pocket must still have a way out.
        walk(&mut covered, 1., u64::from(FIXED_HZ));
        assert!(covered.spaceling_snapshot().motion.position.x > 1.2);
    }
}

#[test]
fn sliding_the_same_bough_back_restores_the_runoff() {
    let mut control = bank();
    wait_until(&mut control, CYCLE);
    let bare = trial(&control).catches();
    let mut state = bank();
    push(&mut state, 35);
    wait_until(&mut state, 2 * CYCLE);
    assert_eq!(trial(&state).catches(), [0, bare[1]]);
    grip(&mut state);
    walk(&mut state, -0.12, 180);
    assert!(state.grip().is_some());
    grip(&mut state);
    wait_until(&mut state, 4 * CYCLE);
    assert!(state.grip().is_none());
    assert_eq!(trial(&state).catches(), bare);
}

#[test]
fn a_toppled_bough_can_block_the_gauge_without_providing_shelter() {
    let mut state = bank();
    push(&mut state, 50);
    enter(&mut state);
    let trial = trial(&state);
    assert_eq!(trial.catches()[0], 0);
    assert!(!trial.clear(&state.physics));
    assert!(trial.contact_ticks > 0);
}

#[test]
fn a_new_shower_empties_the_trays_and_resets_suit_contact_without_moving_the_pilot() {
    let mut state = bank();
    enter(&mut state);
    let before = state.spaceling_snapshot().motion.position;
    let stats = trial(&state).water.stats();
    assert!(stats.pooled > 0. && stats.reclaimed > 0.);
    assert!((stats.injected - 2. * TOTAL as f64 * VOLUME).abs() < 1e-10);
    assert!(
        (stats.injected - stats.pooled - stats.in_flight - stats.drained - stats.reclaimed).abs()
            < 1e-10
    );
    assert_eq!(stats.capacity_limited_ticks, 0);
    assert!(trial(&state).contact_ticks > 0);
    walk(&mut state, 0., 1);
    assert_eq!(trial(&state).catches(), [0, 0]);
    assert_eq!(trial(&state).contact_ticks, 0);
    assert_eq!(trial(&state).water.parcels().len(), DROPS as usize);
    assert!(
        state
            .spaceling_snapshot()
            .motion
            .position
            .distance_to(before)
            < 0.001
    );
}

#[test]
fn holding_switch_changes_world_once_and_reentering_replays_the_rain() {
    let mut state = bank();
    assert_eq!(state.gravity, GRAVITY);
    push(&mut state, 30);
    let frame = SpacelingLabScenario::render_frame(&state);
    let observation = SpacelingLabScenario::observe(&state);
    grip(&mut state);
    assert!(state.grip().is_some());
    switch(&mut state);
    assert!(matches!(state.ground, Ground::Planet(_)));
    assert_eq!(state.tick, 8);
    assert!(state.grip().is_none());
    assert!(!state.physics.contains_joint(HINGE));
    walk(&mut state, 0., 1);
    switch(&mut state);
    wait_until(&mut state, 40);
    push(&mut state, 30);
    assert_eq!(SpacelingLabScenario::render_frame(&state), frame);
    assert_eq!(
        SpacelingLabScenario::observe(&state).payload,
        observation.payload
    );
}

#[test]
fn test_shoves_stay_inside_the_bank_and_in_view() {
    for pushes in [1, 4] {
        let mut state = bank();
        let mut peak = 0.0_f32;
        for tick in 0..300 {
            let jump = tick == 0;
            let shove = tick % 10 == 1 && tick < pushes * 10;
            hold(
                &mut state,
                SpacelingLabAction {
                    walk: if tick < 100 { -1. } else { 0. },
                    jump_held: jump,
                    shove_held: shove,
                    ..Default::default()
                },
                1,
            );
            let position = state.spaceling_snapshot().motion.position;
            peak = peak.max(position.y);
            assert!(
                position.x.abs() <= WALL && position.y > 0.,
                "{tick}: {position:?}"
            );
            if tick % 5 == 0 {
                let camera = SpacelingLabScenario::render_frame(&state).camera;
                assert!(position.y - camera.center.y < 3.0, "{tick}: {position:?}");
            }
        }
        assert!(peak > 6.);
        assert!(state.spaceling_snapshot().grounded());
    }
}

fn builder_button() -> SpacelingLabAction {
    SpacelingLabAction {
        builder_held: true,
        ..Default::default()
    }
}

#[test]
fn the_builder_can_be_replayed_entirely_with_manual_inputs() {
    use builder::Stage;
    let mut state = bank();
    let mut manual = bank();
    let mut wet = false;
    let mut crossed = false;
    let mut gripped = false;
    while state.tick < 3 * CYCLE {
        // One press, then let the scenario drive even without further actions.
        if state.builder.is_none() {
            hold(&mut state, builder_button(), 1);
        } else {
            SpacelingLabScenario::step(&mut state, &[], Duration::from_secs_f64(STEP));
        }
        hold(
            &mut manual,
            SpacelingLabAction {
                walk: state.control.walk,
                jump_held: state.control.jump_held,
                grip_held: state.grip_held,
                ..Default::default()
            },
            1,
        );
        let suit = state.spaceling_snapshot();
        assert_eq!(manual.spaceling_snapshot(), suit);
        assert_eq!(manual.grip(), state.grip());
        for piece in BOUGH {
            assert_eq!(
                manual.physics.motion(piece.body),
                state.physics.motion(piece.body)
            );
        }
        assert_eq!(trial(&manual).contact_ticks, trial(&state).contact_ticks);
        match state.bank_builder().unwrap().stage {
            Stage::Test => wet |= trial(&state).hit,
            Stage::Climb => {
                assert!(wet);
                crossed |= suit.support.is_some_and(|support| {
                    BOUGH
                        .iter()
                        .any(|piece| piece.body.entity == support.collider.entity)
                });
            }
            Stage::Push => {
                assert!(crossed);
                assert_eq!(state.grip().unwrap().collider.entity, BOUGH[0].body.entity);
                gripped = true;
            }
            Stage::Stopped => panic!("builder gave up at tick {}", state.tick),
            _ => {}
        }
    }
    assert!(gripped);
    assert_eq!(state.bank_builder().unwrap().stage, Stage::Dry);
    assert_standing_at_bank(&state);
    assert!(state.physics.contains_joint(HINGE));
    assert!(state.grip().is_none());
    let [bank, open] = trial(&state).catches();
    assert!(bank == 0 && open > 0);
    assert_eq!(trial(&state).contact_ticks, 0);
    walk(&mut state, 1., FIXED_HZ.into());
    assert!(state.builder.is_none());
    assert!(state.spaceling_snapshot().motion.position.x > 1.2);
}

#[test]
fn a_wet_walk_to_an_existing_roof_does_not_trigger_construction() {
    use builder::Stage;
    let mut state = bank();
    push(&mut state, 30);
    hold(&mut state, builder_button(), 1);
    wait_until(&mut state, CYCLE);
    assert_standing_at_bank(&state);
    assert!(trial(&state).contact_ticks > 0);
    assert_eq!(state.bank_builder().unwrap().stage, Stage::Test);
    while state.tick < 2 * CYCLE {
        walk(&mut state, 0., 1);
        assert!(state.grip().is_none());
    }
    assert_eq!(state.bank_builder().unwrap().stage, Stage::Dry);
    assert_eq!(trial(&state).contact_ticks, 0);
}

#[test]
fn only_rain_on_the_stationary_suit_prompts_a_repair() {
    use builder::Stage;
    for (ticks, leaks) in [(16, true), (20, false)] {
        let mut state = bank();
        push(&mut state, ticks);
        enter(&mut state);
        assert_standing_at_bank(&state);
        assert!(trial(&state).catches()[0] > 0);
        assert_eq!(trial(&state).contact_ticks > 0, leaks);
        let original = state.physics.motion(BOUGH[1].body).unwrap().position;
        // Start during runoff. A quiet spell alone cannot certify a roof.
        wait_until(&mut state, 2 * CYCLE + SHOWER + 60);
        hold(&mut state, builder_button(), 20);
        wait_until(&mut state, 3 * CYCLE);
        assert_eq!(state.bank_builder().unwrap().stage, Stage::Test);
        wait_until(&mut state, 7 * CYCLE);
        assert_standing_at_bank(&state);
        assert_eq!(state.bank_builder().unwrap().stage, Stage::Dry);
        assert_eq!(trial(&state).contact_ticks, 0);
        let moved = state.physics.motion(BOUGH[1].body).unwrap().position.x - original.x;
        if leaks {
            assert!(moved > 0.1);
            assert_eq!(trial(&state).catches()[0], 0);
        } else {
            assert!(moved.abs() < 0.001);
            assert!(trial(&state).catches()[0] > 0);
        }
    }
}

#[test]
fn builder_refuses_a_blocked_bank_even_with_a_dry_gauge() {
    let mut state = bank();
    push(&mut state, 50);
    enter(&mut state);
    assert_eq!(trial(&state).catches()[0], 0);
    hold(&mut state, builder_button(), 1);
    walk(&mut state, 0., CYCLE);
    assert_eq!(state.bank_builder().unwrap().stage, builder::Stage::Stopped);
    assert_eq!(state.control, SpacelingControl::default());
    assert!(state.grip().is_none());
}

#[test]
fn manual_input_takes_over_the_actual_grip_and_switching_resets_the_builder() {
    let mut state = bank();
    hold(&mut state, builder_button(), 1);
    while state.grip().is_none() && state.tick < CYCLE {
        walk(&mut state, 0., 1);
    }
    assert!(state.grip().is_some());
    walk(&mut state, -0.1, 1);
    assert!(state.builder.is_none());
    assert!(state.grip().is_some());
    grip(&mut state);
    assert!(state.grip().is_none());
    hold(&mut state, builder_button(), 1);
    assert!(state.builder.is_some());
    switch(&mut state);
    hold(&mut state, builder_button(), 5);
    assert!(state.builder.is_none());
    // A key held on the planet is not a new press when entering the bank.
    hold(
        &mut state,
        SpacelingLabAction {
            switch_held: true,
            ..builder_button()
        },
        5,
    );
    assert!(matches!(state.ground, Ground::Bank(_)));
    assert!(state.builder.is_none());
}

#[test]
fn a_roof_that_slides_back_after_a_dry_shower_gets_repaired() {
    use builder::Stage;
    let mut state = bank();
    hold(&mut state, builder_button(), 1);
    wait_until(&mut state, 3 * CYCLE);
    assert_eq!(state.bank_builder().unwrap().stage, Stage::Dry);
    assert_standing_at_bank(&state);

    // An outside disturbance sends both halves sliding back along the ledge.
    // The builder gets no notification. It must feel the rain again.
    for piece in BOUGH {
        state
            .physics
            .apply_velocity_delta(piece.body, Vec2::new(-2.5, 0.), true);
    }
    let mut detected = false;
    let mut gripped = false;
    while state.tick < 6 * CYCLE {
        walk(&mut state, 0., 1);
        if state.bank_builder().unwrap().stage == Stage::StepOut {
            assert!(trial(&state).contact_ticks > 0);
            detected = true;
        }
        if state.grip().is_some() {
            assert!(detected);
            gripped = true;
        }
    }
    assert!(gripped);
    assert_eq!(state.bank_builder().unwrap().stage, Stage::Dry);
    assert_standing_at_bank(&state);
    assert!(state.grip().is_none());
    assert_eq!(trial(&state).contact_ticks, 0);
}
