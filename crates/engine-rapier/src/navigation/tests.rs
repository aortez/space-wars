use super::*;

fn target() -> NavigationGoal {
    NavigationGoal {
        arrival: Some(ArrivalCriteria::within(0.5)),
        ..NavigationGoal::target(1, Vec2::X, Vec2::Y)
    }
}

fn sample() -> NavigationSample {
    NavigationSample {
        position: Vec2::X,
        velocity: Vec2::Y,
        ..Default::default()
    }
}

#[test]
fn an_unconstrained_crossing_still_requires_contact_with_the_goal() {
    let mut p = GoalProgress::default();
    let goal = target();
    let mut s = NavigationSample {
        position: Vec2::ZERO,
        velocity: Vec2::X * 20.,
        spin: -4.,
        ..sample()
    };
    p.observe(10, goal, s).unwrap();
    assert_eq!(p.outcome, None);
    s.position = Vec2::X * 1.5;
    p.observe(11, goal, s).unwrap();
    assert_eq!(p.outcome, Some(GoalOutcome::Arrived));
    assert_eq!(p.dwell_ticks, 0);
    assert!(!NavigationGoal::target(1, s.position, s.velocity).qualifies(s));
}

#[test]
fn zero_limits_match_target_motion_and_posture_in_world_axes() {
    let rotated = Vec2::X.rotate_radians(1.9);
    let mut s = NavigationSample {
        grounded: true,
        balanced: true,
        facing: Some(rotated),
        ..sample()
    };
    let mut goal = target();
    goal.arrival = Some(ArrivalCriteria {
        max_speed: Some(0.),
        max_spin: Some(0.),
        require_grounded: true,
        require_balanced: true,
        facing: Some(Facing {
            direction: rotated,
            min_dot: 0.95,
        }),
        ..ArrivalCriteria::within(0.1)
    });
    assert!(goal.qualifies(s));
    for wrong in [
        NavigationSample {
            grounded: false,
            ..s
        },
        NavigationSample {
            balanced: false,
            ..s
        },
        NavigationSample { facing: None, ..s },
        NavigationSample {
            facing: Some(-rotated),
            ..s
        },
        NavigationSample { spin: -0.001, ..s },
        NavigationSample {
            velocity: Vec2::ZERO,
            ..s
        },
    ] {
        assert!(!goal.qualifies(wrong));
    }
    s.facing = Some(rotated.rotate_radians(0.2));
    assert!(goal.qualifies(s));
}

#[test]
fn an_exact_facing_requirement_accepts_the_same_direction_after_rotation() {
    for degree in 0..360 {
        let direction = Vec2::X.rotate_radians((degree as f32).to_radians());
        let facing = Facing {
            direction,
            min_dot: 1.,
        };
        assert!(facing.accepts(direction));
        assert!(!facing.accepts(direction.rotate_radians(0.01)));
    }
}

#[test]
fn a_moving_goal_counts_uninterrupted_intervals_and_can_arrive_on_the_deadline() {
    let mut goal = target();
    goal.deadline_ticks = Some(5);
    goal.arrival.as_mut().unwrap().dwell_ticks = 2;
    let mut p = GoalProgress::default();
    for (offset, expected) in [0, 1, 0, 0, 1, 2].into_iter().enumerate() {
        goal.position.y = offset as f32;
        let tick = 50 + offset as u64;
        let s = NavigationSample {
            position: if offset == 2 {
                Vec2::ZERO
            } else {
                goal.position
            },
            ..sample()
        };
        p.observe(tick, goal, s).unwrap();
        p.observe(tick, goal, s).unwrap();
        assert_eq!(p.elapsed_ticks, offset as u32);
        assert_eq!(p.dwell_ticks, expected);
        assert_eq!(p.outcome, (offset == 5).then_some(GoalOutcome::Arrived));
    }
    p.observe(56, goal, sample()).unwrap();
    assert_eq!(p.outcome, Some(GoalOutcome::Arrived));
    goal.id += 1;
    p.observe(56, goal, sample()).unwrap();
    assert_eq!((p.elapsed_ticks, p.dwell_ticks, p.outcome), (0, 0, None));
    for tick in 57..=61 {
        p.observe(tick, goal, sample()).unwrap();
    }
    assert_eq!(p.outcome, Some(GoalOutcome::Deadline));
}

#[test]
fn longer_visits_and_open_ended_goals_do_not_inherit_a_ship_timeout() {
    for limit in [Some(4050), None] {
        let mut p = GoalProgress::default();
        let goal = NavigationGoal {
            deadline_ticks: limit,
            ..target()
        };
        for tick in 0..=4050 {
            p.observe(tick, goal, NavigationSample::default()).unwrap();
        }
        assert_eq!(p.outcome, limit.map(|_| GoalOutcome::Deadline));
    }
}

#[test]
fn bad_inputs_and_skips_do_not_spend_or_earn_time() {
    let mut goal = target();
    goal.deadline_ticks = Some(8);
    goal.arrival.as_mut().unwrap().dwell_ticks = 2;
    let mut p = GoalProgress::default();
    p.observe(5, goal, sample()).unwrap();
    let before = p;
    assert!(p.observe(7, goal, sample()).is_err());
    assert!(p.observe(4, goal, sample()).is_err());
    assert!(
        p.observe(
            6,
            goal,
            NavigationSample {
                spin: f32::NAN,
                ..sample()
            }
        )
        .is_err()
    );
    for invalid in [
        NavigationGoal {
            deadline_ticks: Some(1),
            ..goal
        },
        NavigationGoal {
            position: Vec2::splat(f32::INFINITY),
            ..goal
        },
        NavigationGoal {
            velocity: Vec2::splat(f32::NAN),
            ..goal
        },
    ] {
        assert!(p.observe(6, invalid, sample()).is_err());
    }
    for criteria in [
        ArrivalCriteria::within(-1.),
        ArrivalCriteria {
            max_speed: Some(f32::NAN),
            ..ArrivalCriteria::within(1.)
        },
        ArrivalCriteria {
            max_spin: Some(-1.),
            ..ArrivalCriteria::within(1.)
        },
        ArrivalCriteria {
            facing: Some(Facing {
                direction: Vec2::ZERO,
                min_dot: 0.,
            }),
            ..ArrivalCriteria::within(1.)
        },
        ArrivalCriteria {
            facing: Some(Facing {
                direction: Vec2::X,
                min_dot: 1.1,
            }),
            ..ArrivalCriteria::within(1.)
        },
    ] {
        assert!(
            !NavigationGoal {
                arrival: Some(criteria),
                ..goal
            }
            .valid()
        );
    }
    assert_eq!(p, before);
}
