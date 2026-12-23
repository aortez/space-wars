//! Exercise the two builds through the same inputs as the client.
use super::*;

use engine_rapier::spaceling::shelter::build::BuildStage;

fn yard(layout: Layout) -> SpacelingLabState {
    let mut state = SpacelingLabScenario::init(Default::default(), 0);
    for _ in 0..if layout == Layout::Raised { 5 } else { 4 } {
        hold(
            &mut state,
            SpacelingLabAction {
                scavenge_held: true,
                ..Default::default()
            },
            1,
        );
        walk(&mut state, 0., 1);
    }
    assert_eq!(trial(&state).layout, layout);
    assert_eq!(state.physics.joint_count(), 0);
    state
}

#[test]
fn the_builder_lifts_two_timbers_and_walks_out_and_back_under_its_own_roof() {
    check_build(Layout::Construction);
    check_build(Layout::Raised);
}

fn check_build(layout: Layout) {
    use BuildStage::*;
    let mut state = yard(layout);
    let site = state.site().unwrap();
    let mut grips = vec![];
    let mut lifts = vec![];
    let mut visits = vec![];
    let mut pins = vec![];
    while state.tick < 5 * CYCLE {
        let holding = state.grip().is_some();
        walk(&mut state, 0., 1);
        let suit = state.spaceling_snapshot();
        let stage = state.construction().unwrap().stage();
        assert_ne!(stage, Stopped);
        assert_eq!(suit.knockdowns, 0);
        if state.tick > 3 * CYCLE {
            // The gauges empty every cycle. Check the suit on every
            // tick through two complete showers after the return.
            assert_eq!(stage, Inside);
            assert!(!trial(&state).hit);
            assert!(trial(&state).clear(&state.physics));
        }
        if matches!(stage, Leave | Return | Inside) && visits.last() != Some(&stage) {
            assert!(site.intact(&state.physics));
            let (edge, _) = state.physics.body_solid_bounds(site.branch.body).unwrap();
            let dx = suit.motion.position.x - edge.x;
            if stage == Return {
                assert!(dx < -state.spaceling_spec.radius);
            } else {
                assert!(dx > state.spaceling_spec.radius);
            }
            visits.push(stage);
        }
        if let Some(g) = state.grip() {
            if !holding {
                grips.push(g.collider.entity);
            }
            if state.spaceling.jetpack().unwrap().active && !lifts.contains(&g.collider.entity) {
                lifts.push(g.collider.entity);
            }
        }
        for joint in site.pins() {
            if state.physics.contains_joint(joint) && !pins.contains(&joint) {
                assert!(state.grip().is_none() && suit.grounded() && state.fasten_held);
                pins.push(joint);
            }
        }
    }
    assert_eq!(grips, [site.block.body.entity, site.branch.body.entity]);
    assert_eq!(lifts, grips);
    let mut expected = vec![site.base.foot, site.wall_joint];
    if let Some(board) = site.floor {
        expected.push(board.foot);
        let (wall, _) = state
            .physics
            .body_solid_bounds(site.base.timber.body)
            .unwrap();
        let (lip, edge) = state.physics.body_solid_bounds(board.timber.body).unwrap();
        let (eave, _) = state.physics.body_solid_bounds(site.branch.body).unwrap();
        assert!(lip.x > eave.x + 0.05);
        assert!((0.03..0.08).contains(&(wall.x - edge.x)));
        let suit = state.spaceling_snapshot();
        assert_eq!(
            suit.support.unwrap().collider.entity,
            board.timber.body.entity
        );
        assert!(suit.motion.position.y > state.spaceling.spec().half_height() + 0.04);
    }
    expected.push(site.roof_joint);
    assert_eq!(pins, expected);
    assert_eq!(visits, [Leave, Return, Inside]);
    assert!(site.intact(&state.physics));
    assert_eq!(state.slips, 0);
    assert_eq!(trial(&state).contact_ticks, 0);
    let [dry, open] = trial(&state).catches();
    assert!(dry == 0 && open > 0, "{dry} {open}");
}

#[test]
fn the_same_walk_jump_grip_and_pin_inputs_rebuild_the_shelter_without_the_planner() {
    replay(Layout::Construction);
    replay(Layout::Raised);
}

fn replay(layout: Layout) {
    let mut auto = SpacelingLabState::new(Default::default(), Some(layout));
    let mut manual = SpacelingLabState::new(Default::default(), Some(layout));
    let site = auto.site().unwrap();
    for tick in 0..3 * CYCLE {
        hold(
            &mut auto,
            if tick == 0 {
                builder_button()
            } else {
                SpacelingLabAction::default()
            },
            1,
        );
        hold(
            &mut manual,
            SpacelingLabAction {
                walk: auto.control.walk,
                jump_held: auto.control.jump_held,
                grip_held: auto.grip_held,
                fasten_held: auto.fasten_held,
                ..Default::default()
            },
            1,
        );
        assert!(manual.builder.is_none());
        assert_eq!(
            auto.spaceling_snapshot(),
            manual.spaceling_snapshot(),
            "tick {tick}"
        );
        assert_eq!(auto.grip(), manual.grip());
        assert_eq!(auto.fastening.hand(), manual.fastening.hand());
        for wood in manual.wood() {
            assert_eq!(
                auto.physics.motion(wood.body),
                manual.physics.motion(wood.body)
            );
        }
    }
    assert!(site.intact(&manual.physics));
    assert_eq!(auto.construction().unwrap().stage(), BuildStage::Inside);
}

#[test]
fn a_pin_needs_a_full_second_with_the_same_free_hand() {
    let mut state = yard(Layout::Construction);
    let pin = SpacelingLabAction {
        fasten_held: true,
        ..Default::default()
    };
    hold(&mut state, pin, 35);
    assert!(state.builder.is_none());
    assert!(state.fastening.hand().is_some());
    walk(&mut state, 0., 1);
    assert_eq!(state.fastening.progress(), 0.);
    hold(&mut state, pin, 35);
    assert!(!state.site().unwrap().base.anchored(&state.physics));
    hold(&mut state, SpacelingLabAction { walk: -0.02, ..pin }, 1);
    assert!(state.fastening.hand().is_none());
    hold(&mut state, pin, 59);
    assert!(!state.site().unwrap().base.anchored(&state.physics));
    hold(&mut state, pin, 1);
    assert!(state.site().unwrap().base.anchored(&state.physics));
    assert_eq!(state.physics.joint_count(), 1);
    hold(&mut state, builder_button(), 1);
    wait_until(&mut state, 3 * CYCLE);
    assert!(state.site().unwrap().intact(&state.physics));
}

#[test]
fn a_lost_base_during_the_lift_releases_the_block_and_aborts_the_build() {
    let mut state = yard(Layout::Construction);
    while state.tick < CYCLE
        && !state
            .grip()
            .is_some_and(|_| state.spaceling.jetpack().unwrap().active)
    {
        walk(&mut state, 0., 1);
    }
    assert!(state.grip().is_some());
    assert!(
        state
            .physics
            .remove_connection(state.site().unwrap().base.foot)
    );
    walk(&mut state, 0., 1);
    assert_eq!(state.construction().unwrap().stage(), BuildStage::Stopped);
    assert!(state.grip().is_none());
    assert!(state.builder_goal().is_none());
    assert_eq!(state.physics.joint_count(), 0);
}

#[test]
fn pushing_the_board_leaves_an_open_strip_and_pinning_needs_a_steady_hand() {
    use BuildStage::*;
    let mut state = yard(Layout::Raised);
    let site = state.site().unwrap();
    let board = site.floor.unwrap();
    let start = state.physics.motion(board.timber.body).unwrap().position;
    let mut contact = false;
    while state.tick < 2 * CYCLE {
        walk(&mut state, 0., 1);
        let stage = state.construction().unwrap().stage();
        assert_ne!(stage, Stopped);
        if stage == PushFloor {
            contact |= state
                .physics
                .surface_contacts(state.spaceling.collider())
                .any(|c| c.collider.entity == board.timber.body.entity);
        }
        if stage == PinFloor && state.fastening.progress() > 0.5 {
            break;
        }
    }
    assert!(contact);
    assert!(site.wall_up(&state.physics));
    assert!(state.physics.motion(board.timber.body).unwrap().position.x > start.x + 0.50);
    assert!(state.fastening.hand().is_some());
    assert!(!board.anchored(&state.physics));
    hold(&mut state, builder_button(), 1);
    assert!(state.builder.is_none());
    assert_eq!(state.fastening.progress(), 0.);
    let pin = SpacelingLabAction {
        fasten_held: true,
        ..Default::default()
    };
    hold(&mut state, pin, 59);
    assert!(!board.anchored(&state.physics));
    hold(&mut state, pin, 1);
    assert!(board.anchored(&state.physics));
    assert!(!site.intact(&state.physics));
    hold(&mut state, builder_button(), 1);
    wait_until(&mut state, 4 * CYCLE);
    assert_eq!(state.construction().unwrap().stage(), Inside);
    assert!(site.intact(&state.physics));
}

#[test]
fn a_lost_floor_stops_a_lift_and_prompts_an_exit_from_a_finished_shelter() {
    use BuildStage::*;
    for stage in [Lift, Inside] {
        let mut state = yard(Layout::Raised);
        let site = state.site().unwrap();
        let board = site.floor.unwrap();
        while state.tick < 3 * CYCLE {
            let job = state.construction().unwrap();
            if job.building_roof() && job.stage() == stage {
                break;
            }
            walk(&mut state, 0., 1);
        }
        assert_eq!(state.construction().unwrap().stage(), stage);
        assert_eq!(state.grip().is_some(), stage == Lift);
        assert!(state.physics.remove_connection(board.foot));
        assert!(!site.intact(&state.physics));
        walk(&mut state, 0., 1);
        assert!(state.grip().is_none());
        if stage == Lift {
            assert_eq!(state.construction().unwrap().stage(), Stopped);
            assert!(state.builder_goal().is_none());
        } else {
            assert_eq!(state.construction().unwrap().stage(), Evacuate);
            walk(&mut state, 0., 180);
            assert_eq!(state.construction().unwrap().stage(), Outside);
            assert_eq!(state.spaceling_snapshot().knockdowns, 0);
        }
    }
}
