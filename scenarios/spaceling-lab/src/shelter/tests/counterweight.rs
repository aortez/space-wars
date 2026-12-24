use super::*;

// All construction and dismantling here goes through the player's controls.
fn start() -> SpacelingLabState {
    let mut state = SpacelingLabScenario::init(Default::default(), 0);
    hold(
        &mut state,
        SpacelingLabAction {
            counterweight_held: true,
            ..Default::default()
        },
        15,
    );
    wait_until(&mut state, 60);
    assert_eq!(trial(&state).layout, Layout::Counterweight);
    state
}

fn load(state: &mut SpacelingLabState, ticks: u64) {
    grip(state);
    wait_until(state, 120);
    assert_eq!(state.grip().unwrap().collider.entity, TIMBER[1].body.entity);
    walk(state, 1., ticks);
    walk(state, 0., 60);
    grip(state);
    walk(state, 0., 84);
    assert!(state.grip().is_none());
    assert!(!state.physics.contains_joint(HINGE));
}

fn cross(state: &mut SpacelingLabState) {
    hold(
        state,
        SpacelingLabAction {
            walk: 1.,
            jump_held: true,
            ..Default::default()
        },
        60,
    );
    walk(state, 0., 60);
    walk(state, -1., 105);
}

pub(super) fn at_foot(state: &SpacelingLabState) {
    let pilot = state.spaceling_snapshot();
    assert!(pilot.grounded() && !pilot.needs_get_up());
    assert!((pilot.motion.position.x - TOE - state.spaceling_spec.radius).abs() < 0.01);
    assert!((pilot.motion.position.y - state.spaceling_spec.half_height()).abs() < 0.01);
    assert!(trial(state).clear(&state.physics));
}

#[test]
fn the_half_log_holds_the_branch_past_its_balance_point() {
    let mut bare = start();
    cross(&mut bare);
    wait_until(&mut bare, 2 * CYCLE);
    at_foot(&bare);
    let [runoff, open] = trial(&bare).catches();
    assert!(runoff > open && open > 0);
    assert!(trial(&bare).contact_ticks > 0);
    for n in [30, 31, 32] {
        let mut state = start();
        let [branch, block] = TIMBER.map(|piece| piece.body);
        let [a, b] = [branch, block].map(|body| state.physics.body_mass(body).unwrap());
        assert!((a - 0.06).abs() < 1e-5 && (b - 0.075).abs() < 1e-5);
        load(&mut state, n);
        cross(&mut state);
        for cycle in 2..=4 {
            wait_until(&mut state, cycle * CYCLE);
            at_foot(&state);
            let roof = state.physics.motion(branch).unwrap();
            let weight = state.physics.motion(block).unwrap();
            assert!(roof.angle.abs() < 0.01 && roof.position.x > 0.1);
            assert!(weight.position.y > roof.position.y);
            let center = (a * roof.position.x + b * weight.position.x) / (a + b);
            assert!(center < 0.);
            assert_eq!(
                trial(&state).log_support(&state.physics),
                Some(LogSupport::Branch {
                    combined_center: center
                }),
            );
            assert_eq!(trial(&state).contact_ticks, 0);
            assert_eq!(trial(&state).catches()[1], open);
        }
        walk(&mut state, 1., 60);
        assert!(state.spaceling_snapshot().motion.position.x > 1.8);
    }
}

#[test]
fn pulling_the_weight_back_tips_the_roof_and_blocks_the_dry_tray() {
    let mut state = start();
    load(&mut state, 32);
    assert!(trial(&state).clear(&state.physics));
    assert!(state.physics.motion(TIMBER[0].body).unwrap().position.x > 0.1);
    grip(&mut state);
    walk(&mut state, 0., 54);
    assert_eq!(state.grip().unwrap().collider.entity, TIMBER[1].body.entity);
    walk(&mut state, -1., 29);
    walk(&mut state, 0., 60);
    grip(&mut state);
    wait_until(&mut state, 2 * CYCLE);
    assert!(state.grip().is_none());
    let [branch, block] = TIMBER.map(|piece| state.physics.motion(piece.body).unwrap());
    assert!(block.position.x < SHELF && block.position.y > HEIGHT + RISE);
    assert!(trial(&state).log_support(&state.physics).is_none());
    assert!(branch.position.y < HEIGHT && branch.angle.abs() > 0.4);
    assert!(!trial(&state).clear(&state.physics));
    assert_eq!(trial(&state).catches()[0], 0);
}

#[test]
fn builder_uses_a_loose_weight_and_checks_balance_before_crossing() {
    use builder::Stage;
    for delay in [0, 210, 435] {
        let mut state = start();
        walk(&mut state, 0., delay);
        assert!(trial(&state).log_support(&state.physics).is_none());
        hold(&mut state, builder_button(), 1);
        let mut gripped = false;
        let mut balanced = false;
        while state.tick < 3 * CYCLE {
            walk(&mut state, 0., 1);
            if let Some(grip) = state.grip() {
                assert_eq!(grip.collider.entity, TIMBER[1].body.entity);
                gripped = true;
            }
            if state.bank_builder().unwrap().stage == Stage::CheckBalance {
                assert!(gripped && state.grip().is_none());
                balanced |= matches!(trial(&state).log_support(&state.physics),
                    Some(LogSupport::Branch { combined_center }) if combined_center < 0.);
            }
            if state.control.jump_held {
                assert!(balanced);
                assert!(state.physics.motion(TIMBER[0].body).unwrap().position.x > 0.);
            }
        }
        assert!(balanced);
        at_foot(&state);
        assert_eq!(state.bank_builder().unwrap().stage, Stage::Dry);
        assert_eq!(trial(&state).contact_ticks, 0);
        assert!(state.grip().is_none());
        assert_eq!(state.slips, 0);
    }
}

#[test]
fn builder_accepts_an_existing_counterweight_and_leaves_it_alone() {
    let mut state = start();
    load(&mut state, 32);
    hold(&mut state, builder_button(), 1);
    while state.tick < 3 * CYCLE {
        walk(&mut state, 0., 1);
        assert!(state.grip().is_none());
    }
    at_foot(&state);
    assert_eq!(state.bank_builder().unwrap().stage, builder::Stage::Dry);
}

#[test]
fn a_shorter_push_can_brace_the_log_between_the_shelf_and_the_branch() {
    for (n, retreat) in [(28, 5), (29, 13)] {
        let mut state = start();
        load(&mut state, n);
        // At first the log leans on the suit. Step away and let it
        // find the corner of the shelf before asking the pilot to test it.
        assert_eq!(trial(&state).log_support(&state.physics), None);
        walk(&mut state, -1., retreat);
        walk(&mut state, 0., 90);
        assert_eq!(
            trial(&state).log_support(&state.physics),
            Some(LogSupport::Braced)
        );
        hold(&mut state, builder_button(), 1);
        while state.tick < 3 * CYCLE {
            walk(&mut state, 0., 1);
            assert!(state.grip().is_none());
        }
        at_foot(&state);
        assert_eq!(
            trial(&state).log_support(&state.physics),
            Some(LogSupport::Braced)
        );
        assert_eq!(state.bank_builder().unwrap().stage, builder::Stage::Dry);
        assert_eq!(trial(&state).contact_ticks, 0);
    }
}

#[test]
fn builder_walks_to_a_weight_out_of_reach_and_retry_restores_both_pieces() {
    let mut state = start();
    let original = SpacelingLabScenario::observe(&state).payload;
    walk(&mut state, -1., 18);
    walk(&mut state, 0., 35);
    assert!(state.target().is_none());
    hold(&mut state, builder_button(), 1);
    let mut gripped = false;
    while state.tick < 3 * CYCLE {
        walk(&mut state, 0., 1);
        gripped |= state
            .grip()
            .is_some_and(|grip| grip.collider.entity == TIMBER[1].body.entity);
    }
    assert!(gripped && state.grip().is_none());
    assert_eq!(state.bank_builder().unwrap().stage, builder::Stage::Dry);
    at_foot(&state);
    assert!(state.physics.motion(TIMBER[0].body).unwrap().position.x > 0.);
    hold(
        &mut state,
        SpacelingLabAction {
            counterweight_held: true,
            ..Default::default()
        },
        15,
    );
    assert_eq!(state.tick, 15);
    wait_until(&mut state, 60);
    assert_eq!(original, SpacelingLabScenario::observe(&state).payload);
}
