use super::*;
use crate::spaceling::grip::GripLoss;

const DT: f32 = 1. / 60.;

fn reachable(object: u64) -> Option<HandObservation> {
    Some(HandObservation::Reachable {
        object,
        point: Vec2::ZERO,
    })
}

fn holding(object: u64, motion: GripMotion) -> Option<HandObservation> {
    Some(HandObservation::Holding {
        object,
        point: Vec2::ZERO,
        side: -1.,
        force: 1.,
        motion,
    })
}

fn caught(away: f32) -> Clearance {
    let mut task = Clearance::new(13, away);
    assert!(task.decide(reachable(13), false, true, 0., DT).toggle);
    for _ in 0..20 {
        let action = task.decide(holding(13, GripMotion::Holding), false, true, 0., DT);
        assert!(!action.toggle);
    }
    task
}

#[test]
fn slipping_or_losing_footing_does_not_start_another_pull_in_midair() {
    let mut task = caught(1.);
    for _ in 0..10 {
        let action = task.decide(holding(13, GripMotion::NeedFooting), false, false, 0., DT);
        assert_eq!(action, ClearanceAction::default());
    }
    assert_eq!(task.step(), ClearanceStep::Pull);
    assert!(
        task.decide(holding(13, GripMotion::Holding), false, true, 0., DT)
            .walk
            > 0.
    );
    let lost = Some(HandObservation::Lost(GripLoss::Slipped));
    for _ in 0..90 {
        assert!(!task.decide(lost, false, true, 0., DT).toggle);
    }
    assert_eq!(task.step(), ClearanceStep::Blocked);
}

#[test]
fn a_coasting_load_can_finish_the_job_after_release() {
    let mut task = caught(-1.);
    assert!(
        task.decide(holding(13, GripMotion::Stalled), false, true, 0., DT)
            .toggle
    );
    assert_eq!(task.step(), ClearanceStep::Recheck);
    for _ in 0..8 {
        assert_eq!(
            task.decide(reachable(7), false, true, 0., DT),
            ClearanceAction::default()
        );
    }
    assert_eq!(
        task.decide(reachable(7), true, true, 0., DT),
        ClearanceAction::default()
    );
    assert_eq!(task.step(), ClearanceStep::Clear);
}

#[test]
fn a_missing_original_cannot_be_replaced_by_whatever_the_hand_finds() {
    for away in [-1., 1.] {
        let mut task = caught(away);
        task.decide(holding(13, GripMotion::Stalled), false, true, 0., DT);
        for _ in 0..40 {
            if task.decide(reachable(13), false, true, 0., DT).walk * away > 0. {
                break;
            }
        }
        assert_eq!(task.step(), ClearanceStep::LookAhead);
        task.decide(reachable(8), false, true, 0., DT);
        assert!(task.decide(reachable(8), false, true, 0., DT).toggle);
        for _ in 0..20 {
            task.decide(holding(8, GripMotion::Trying), false, true, 0., DT);
        }
        assert!(
            task.decide(holding(8, GripMotion::Moving), false, true, 0., DT)
                .toggle
        );
        assert_eq!(task.step(), ClearanceStep::Return);
        let mut turned_back = false;
        for _ in 0..150 {
            let a = task.decide(reachable(23), false, true, 0., DT);
            assert!(!a.toggle);
            turned_back |= a.walk * away < 0.;
        }
        assert!(turned_back);
        assert_eq!(task.step(), ClearanceStep::Blocked);
    }
}

#[test]
fn immediate_success_still_waits_for_a_fresh_release_edge() {
    let mut task = Clearance::new(13, 1.);
    assert!(task.decide(reachable(13), false, true, 0., DT).toggle);
    let grip = holding(13, GripMotion::Holding);
    assert_eq!(
        task.decide(grip, true, true, 0., DT),
        ClearanceAction::default()
    );
    assert!(!task.finished());
    assert!(task.decide(grip, true, true, 0., DT).toggle);
    assert_eq!(task.step(), ClearanceStep::Clear);
}

#[test]
fn turning_once_is_enough_to_rule_out_a_second_piece() {
    let mut task = caught(1.);
    task.decide(holding(13, GripMotion::Stalled), false, true, 0., DT);
    let mut steps = 0;
    for _ in 0..60 {
        let a = task.decide(None, false, true, 0., DT);
        assert!(!a.toggle);
        steps += usize::from(a.walk != 0.);
    }
    assert_eq!(steps, 1);
    assert_eq!(task.step(), ClearanceStep::Blocked);
}

#[test]
fn a_sighted_obstacle_is_rechecked_after_turning() {
    for other in [None, reachable(13), reachable(23)] {
        let mut task = Clearance::after_stall(13, 1., 8);
        for _ in 0..40 {
            let action = task.decide(reachable(13), false, true, 0., DT);
            assert!(!action.toggle);
            if action.walk > 0. {
                break;
            }
        }
        assert_eq!(task.step(), ClearanceStep::LookAhead);
        assert_eq!(
            task.decide(other, false, true, 0., DT),
            ClearanceAction::default()
        );
        assert_eq!(task.step(), ClearanceStep::Blocked);
    }
}

fn caught_obstacle() -> Clearance {
    let mut task = Clearance::after_stall(13, 1., 8);
    for _ in 0..40 {
        if task.decide(reachable(13), false, true, 0., DT).walk > 0. {
            break;
        }
    }
    task.decide(reachable(8), false, true, 0., DT);
    assert!(task.decide(reachable(8), false, true, 0., DT).toggle);
    task
}

#[test]
fn a_push_follows_through_only_while_the_arm_is_compressed() {
    let mut task = caught_obstacle();
    let moving = holding(8, GripMotion::Moving);
    let push = |task: &mut Clearance, space, reach| {
        task.advance(moving, false, true, space, Some(reach), DT)
    };
    assert!(push(&mut task, 0., RADIUS).walk > 0.);
    assert!(push(&mut task, 2. * RADIUS, RADIUS).walk > 0.);
    let mut pinned = task;
    assert!(push(&mut task, 2. * RADIUS, HAND_OFFSET).toggle);
    assert!(push(&mut pinned, HAND_OFFSET, RADIUS).toggle);
    assert_eq!(task.step(), ClearanceStep::Return);
    assert_eq!(pinned.step(), ClearanceStep::Return);
}

#[test]
fn only_a_yielding_end_gets_one_short_lift() {
    let mut task = caught_obstacle();
    let jam = holding(8, GripMotion::Stalled);
    let advance =
        |task: &mut Clearance, at, footing| task.advance(jam, false, footing, at, Some(0.18), DT);
    task.advance(
        holding(8, GripMotion::Trying),
        false,
        true,
        0.,
        Some(RADIUS),
        DT,
    );
    let mut fixed = task;
    assert!(advance(&mut fixed, 0., true).toggle);
    assert_eq!(fixed.step(), ClearanceStep::Blocked);

    let first = advance(&mut task, 0.03, true);
    assert!(first.jump_held && !first.toggle);
    assert_eq!(task.step(), ClearanceStep::Lift);
    assert!(advance(&mut task, 0.05, false).jump_held);
    assert!(!advance(&mut task, 0.10, false).jump_held);
    let mut stuck = task;
    // The face has to move a suit width from the start of the lift.
    assert!(!advance(&mut task, 0.31, false).toggle);
    assert!(advance(&mut task, 0.34, false).toggle);
    assert_eq!(task.step(), ClearanceStep::Return);

    for _ in 0..35 {
        let action = advance(&mut stuck, 0.1, true);
        assert!(!action.jump_held);
        if action.toggle {
            break;
        }
    }
    assert_eq!(stuck.step(), ClearanceStep::Blocked);
}
