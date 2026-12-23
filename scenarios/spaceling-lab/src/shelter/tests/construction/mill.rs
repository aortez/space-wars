//! Interrupt a real cut or joint in the three-plank trial.
use super::*;
use engine_rapier::spaceling::shelter::mill::RoofMill;

fn sled(state: &SpacelingLabState) -> &RoofMill {
    trial(state).mill.as_ref().unwrap()
}

#[test]
fn the_builder_can_finish_a_players_last_cut_and_take_it_to_the_wall() {
    for in_hand in [false, true] {
        let mut state = yard(Layout::Spliced);
        while state.tick < 2 * CYCLE && !(sled(&state).full() && state.grip().is_some() == in_hand)
        {
            walk(&mut state, 0., 1);
        }
        assert!(sled(&state).full());
        let last = sled(&state).planks[2].body;
        hold(&mut state, builder_button(), 1);
        assert!(state.builder.is_none());
        assert_eq!(state.grip().is_some(), in_hand);
        walk(&mut state, 0., 1);
        hold(&mut state, builder_button(), 1);
        walk(&mut state, 0., 5 * CYCLE);
        assert_eq!(state.construction().unwrap().stage(), BuildStage::Inside);
        assert_eq!(state.site().unwrap().roof.handle().body, last);
        assert_eq!(state.slips, 0);
    }
}

#[test]
fn the_saw_starts_over_on_release_and_a_lost_motor_stops_work() {
    let mut state = yard(Layout::Spliced);
    let cut = SpacelingLabAction {
        fasten_held: true,
        ..Default::default()
    };
    let original = sled(&state).stand.timber.body;
    hold(&mut state, cut, 30);
    assert!(state.builder.is_none());
    assert!(state.fastening.hand().is_some());
    walk(&mut state, 0., 1);
    assert_eq!(state.fastening.progress(), 0.);
    hold(&mut state, cut, 59);
    assert!(sled(&state).planks.is_empty());
    assert!(state.site().is_none());
    hold(&mut state, cut, 1);
    assert_eq!(sled(&state).planks.len(), 1);
    assert_eq!(sled(&state).planks[0].body, original);
    assert_ne!(sled(&state).stand.timber.body, original);
    assert_eq!(state.fastening.progress(), 0.);
    let clamp = sled(&state).stand.clamp;
    assert!(state.physics.remove_connection(clamp));
    hold(&mut state, cut, 100);
    assert_eq!(sled(&state).planks.len(), 1);
    assert!(state.fastening.hand().is_none());
}

fn building(stage: BuildStage) -> SpacelingLabState {
    let mut state = yard(Layout::Spliced);
    while state.tick < 5 * CYCLE {
        if state
            .construction()
            .is_some_and(|b| b.building_roof() && b.stage() == stage)
        {
            return state;
        }
        walk(&mut state, 0., 1);
    }
    panic!("missed {stage:?}");
}

#[test]
fn each_splice_needs_its_own_press_with_boots_on_the_middle_board() {
    let mut state = building(BuildStage::Splice);
    let site = state.site().unwrap();
    let [far, near] = site.roof.ends.unwrap();
    for _ in 0..60 {
        if state.fastening.progress() > 0.4 {
            break;
        }
        walk(&mut state, 0., 1);
    }
    assert!(state.fastening.hand().is_some());
    assert_eq!(
        state.spaceling_snapshot().support.unwrap().collider.entity,
        site.roof.middle.body.entity
    );
    hold(&mut state, builder_button(), 1);
    assert!(state.builder.is_none());
    assert_eq!(state.fastening.progress(), 0.);
    let pin = SpacelingLabAction {
        fasten_held: true,
        ..Default::default()
    };
    hold(&mut state, pin, 59);
    assert!(!state.physics.contains_joint(far.seam));
    hold(&mut state, pin, 1);
    assert!(state.physics.contains_joint(far.seam));
    assert!(!state.physics.contains_joint(near.seam));
    hold(&mut state, pin, 12);
    assert_eq!(state.fastening.progress(), 0.);
    walk(&mut state, -0.02, 1);
    hold(&mut state, pin, 59);
    assert!(!site.roof.intact(&state.physics));
    hold(&mut state, pin, 1);
    assert!(site.roof.intact(&state.physics));
    assert!(!site.intact(&state.physics));
}

#[test]
fn the_second_foot_needs_a_fresh_press_from_inside_the_door() {
    let mut state = building(BuildStage::Brace);
    let site = state.site().unwrap();
    let foot = site.inside_foot.unwrap();
    let first = site.base.foot;
    assert!(site.intact(&state.physics));
    assert!(!site.reinforced(&state.physics));
    let pin = SpacelingLabAction {
        fasten_held: true,
        ..Default::default()
    };
    walk(&mut state, 0., 30);
    assert!(state.fastening.progress() > 0.4);
    // Take over and face away from the post.
    walk(&mut state, -0.02, 1);
    assert!(state.builder.is_none());
    hold(&mut state, pin, 60);
    assert_eq!(state.fastening.progress(), 0.);
    assert!(!state.physics.contains_joint(foot));
    walk(&mut state, 0.02, 1);
    hold(&mut state, pin, 59);
    assert!(!state.physics.contains_joint(foot));
    assert_eq!(
        state.spaceling_snapshot().support.unwrap().collider.entity,
        site.floor.unwrap().timber.body.entity
    );
    hold(&mut state, pin, 1);
    assert!(site.reinforced(&state.physics));
    let [outside, inside] = [first, foot].map(|id| state.physics.connection_pose(id).unwrap().0);
    assert!((0.29..0.31).contains(&(outside.x - inside.x)));
    assert_eq!(
        state.physics.connection(foot).unwrap().connection.beam(),
        state.physics.connection(first).unwrap().connection.beam()
    );
    let joints = state.physics.joint_count();
    hold(&mut state, pin, 90);
    assert_eq!(state.physics.joint_count(), joints);
    assert_eq!(state.fastening.progress(), 0.);
    assert!(state.physics.remove_connection(foot));
    assert!(!site.reinforced(&state.physics));
    assert!(site.intact(&state.physics));
}

#[test]
fn losing_an_end_releases_a_load_or_sends_the_occupant_outside() {
    use BuildStage::*;
    for stage in [Lift, Inside] {
        let mut state = building(stage);
        let site = state.site().unwrap();
        let [far, near] = site.roof.ends.unwrap();
        assert!(site.roof.intact(&state.physics));
        assert_eq!(state.grip().is_some(), stage == Lift);
        assert!(state.physics.remove_connection(far.seam));
        assert!(!site.intact(&state.physics));
        assert!(state.physics.contains_joint(near.seam));
        assert_eq!(
            state.physics.contains_joint(site.roof_joint),
            stage == Inside
        );
        walk(&mut state, 0., 1);
        assert!(state.grip().is_none());
        if stage == Lift {
            assert_eq!(state.construction().unwrap().stage(), Stopped);
        } else {
            assert_eq!(state.construction().unwrap().stage(), Evacuate);
            walk(&mut state, 0., 180);
            assert_eq!(state.construction().unwrap().stage(), Outside);
            assert_eq!(state.spaceling_snapshot().knockdowns, 0);
        }
    }
}

#[test]
fn hand_a_parked_mill_back_to_the_builder() {
    let mut state = yard(Layout::Spliced);
    let rig = sled(&state).stand;
    let mark = rig
        .mill_stance(&state.spaceling, &state.physics, &sled(&state).jet)
        .unwrap();
    let center = mark + Vec2::Y * state.spaceling.spec().half_height();
    assert!(
        state
            .physics
            .set_pose(state.spaceling.body(), center, 0., true)
    );
    walk(&mut state, 0.02, 1);
    walk(&mut state, 0., 20);
    let tool = SpacelingLabAction {
        fasten_held: true,
        ..Default::default()
    };
    hold(&mut state, tool, 30);
    assert!(state.fastening.hand().is_some());
    assert!(!state.fastening.sawing());
    hold(&mut state, tool, 100);
    assert!(rig.anchored(&state.physics));
    assert!(sled(&state).planks.is_empty());
    walk(&mut state, 0., 1);
    hold(&mut state, builder_button(), 1);
    // The builder has to withdraw the peg, cross over to the
    // nozzle and work from the other end before the first cut.
    let mut freed = false;
    for _ in 0..7 * CYCLE {
        walk(&mut state, 0., 1);
        if !freed && !rig.anchored(&state.physics) {
            assert!(sled(&state).planks.is_empty());
            assert!(rig.clamped(&state.physics, &sled(&state).jet));
            freed = true;
        }
        if state
            .construction()
            .is_some_and(|b| b.stage() == BuildStage::Inside)
        {
            break;
        }
    }
    assert!(freed && sled(&state).full());
    assert!(state.site().unwrap().intact(&state.physics));
    assert_eq!(state.spaceling_snapshot().knockdowns, 0);
    assert_eq!(state.construction().unwrap().stage(), BuildStage::Inside);
}

#[test]
fn mill_foot_joint_is_distinct_from_first_spliced_plank_seam() {
    let mut state = yard(Layout::Spliced);
    let foot = sled(&state).stand.foot;
    for _ in 0..4 * CYCLE {
        walk(&mut state, 0., 1);
        if sled(&state).full() {
            break;
        }
    }
    assert!(sled(&state).full());
    let site = state.site().unwrap();
    let ends = site.roof.ends.unwrap();
    assert_ne!(foot, ends[0].seam);
    assert_ne!(foot, ends[1].seam);
}

#[test]
fn builder_handoff_while_grip_held_does_not_swallow_release_pulse() {
    let mut state = yard(Layout::Construction);
    // Walk up to the base timber, grip it manually, then hand control to
    // the builder while grip_was_held is still true from the previous tick.
    let base = state.site().unwrap().base.timber.body;
    let at = state.physics.motion(base).unwrap().position;
    assert!(state.physics.set_pose(
        state.spaceling.body(),
        Vec2::new(at.x - 0.52, 0.45),
        0.,
        true,
    ));
    walk(&mut state, 0.02, 1);
    walk(&mut state, 0., 20);
    hold(
        &mut state,
        SpacelingLabAction {
            grip_held: true,
            ..Default::default()
        },
        2,
    );
    assert!(state.grip().is_some());
    // Release grip and press builder toggle on the next tick; grip_was_held
    // is true entering this tick, and the builder must still release the grip.
    hold(&mut state, builder_button(), 1);
    walk(&mut state, 0., 3);
    assert!(state.grip().is_none());
}
