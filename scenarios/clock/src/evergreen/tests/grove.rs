use super::*;

pub(super) fn start(seed: u64, aspect_ratio: f32) -> ClockState {
    let mut s = ClockScenario::init(
        ClockConfig {
            aspect_ratio,
            event_profile: ClockEventProfile::Off,
            ..Default::default()
        },
        seed,
    );
    read(&mut s, 34);
    s.preview_event(Event::Evergreen);
    s
}

#[test]
fn staggered_seeds_share_one_storm_and_then_the_shelf_timer() {
    let mut s = start(42, 4. / 3.);
    let event = s.event_id();
    for count in 1..=3 {
        advance(&mut s, 60);
        assert_eq!(s.grove.len(), count);
    }
    let saplings = s.evergreens();
    assert_eq!(
        saplings.iter().map(|t| t.age).collect::<Vec<_>>(),
        [96, 56, 24]
    );
    read(&mut s, 35);
    assert_eq!(saplings, s.evergreens());
    advance(&mut s, 420);
    assert_eq!(s.event_id(), event);
    assert_eq!(s.event_phase(), Some(crate::EventPhase::Snowing));
    let trees = s.evergreens();
    let mut entities = BTreeSet::new();
    for (tree, age) in trees.iter().zip([320, 252, 192]) {
        assert_eq!(tree.age, age);
        assert!(!tree.anchors.is_empty());
        assert!(tree.paid_growth.iter().all(|&paid| paid > 0));
        assert!(tree.wood.iter().all(|b| b.alive && b.attached));
        for part in tree.wood.iter().chain([&tree.ball, &tree.plate]) {
            assert!(entities.insert(part.body.entity));
        }
    }
    let summary = s.arena_state();
    let bodies = summary
        .evergreen
        .iter()
        .chain(&summary.additional_evergreens)
        .map(|t| t.body);
    assert!(bodies.eq(trees.iter().map(|t| t.ball.body.entity.value())));
    assert_eq!(s.arena_accounting().residents, 1);
    toggle(&mut s);
    assert!(s.duck_visit.is_some());
    toggle(&mut s);
    advance(&mut s, crate::events::snow::TICKS as usize);
    assert_eq!(s.arena.owners(), [Owner::Evergreen]);
    assert!(s.snow_state().unwrap().finished);
    assert_eq!(s.plants.optical_refusals, 0);
    let after = s.evergreens();
    assert_eq!(after.len(), trees.len());
    for (before, now) in trees.iter().zip(&after) {
        assert_eq!(now.ball.body, before.ball.body);
        assert_eq!(now.age, before.age + 7);
        assert!(now.light_queries > 0 && now.light_queries <= MAX_LIGHT_QUERIES);
    }
    s.preview_event(Event::Evergreen);
    assert_eq!(s.event_phase(), Some(crate::EventPhase::Snowing));
    assert_eq!(s.evergreens(), after);
}

#[test]
fn a_single_seed_an_interruption_and_a_shallow_room_limit_the_grove() {
    let mut single = start(5, 4. / 3.);
    advance(&mut single, 180);
    assert_eq!(single.grove.len(), 1);
    let mut interrupted = start(42, 4. / 3.);
    advance(&mut interrupted, 90);
    assert_eq!(interrupted.grove.len(), 2);
    interrupted.finish_event();
    advance(&mut interrupted, 360);
    assert_eq!(
        interrupted
            .evergreens()
            .iter()
            .map(|t| t.age)
            .collect::<Vec<_>>(),
        [49, 15]
    );

    let mut wide = start(42, 16. / 9.);
    advance(&mut wide, 180);
    let trees = wide.evergreens();
    assert_eq!(trees.len(), 2);
    let gap = wide.left_bank();
    for (tree, x) in trees.iter().zip([gap, -gap]) {
        assert!((tree.plate.motion.position.x - x).abs() < 0.1);
    }
}

#[test]
fn a_blocked_second_seed_and_a_departing_tree_leave_the_last_one_alone() {
    use crate::arena_fixture::FixtureBall;
    let mut s = start(42, 4. / 3.);
    let layout = Layout::new(s.aspect_ratio());
    let Some(crate::events::ActiveEvent::Snow(storm)) = &s.active_event else {
        panic!()
    };
    let blocked = storm.growth.as_ref().unwrap().sites[1];
    s.admit_arena_fixture(&[FixtureBall {
        position: Vec2::new(blocked, layout.floor_y + 2.),
        velocity: Vec2::ZERO,
    }])
    .unwrap();
    advance(&mut s, 240);
    s.finish_event();
    let trees = s.evergreens();
    assert_eq!(trees.len(), 2);
    assert_eq!(trees[1].age, 48);
    let first = &trees[0];
    let world = s.arena.world_mut().unwrap();
    for part in first.wood.iter().chain([&first.ball, &first.plate]) {
        assert!(world.set_pose(
            part.body,
            part.motion.position - Vec2::Y * 200.,
            part.motion.angle,
            true
        ));
    }
    advance(&mut s, 1);
    assert_eq!(s.grove.len(), 1);
    assert!(!s.arena.world().unwrap().contains_body(first.ball.body));
    assert_eq!(s.evergreen().unwrap().ball.body, trees[1].ball.body);
    assert!(s.arena.holds(Owner::Evergreen));
    assert_eq!(s.arena_fixtures().len(), 1);
}

#[test]
fn the_inset_tree_leaves_an_entrance_on_either_bank() {
    for seed in [42, 43] {
        let mut s = start(seed, 5. / 3.);
        advance(&mut s, GROW_TICKS as usize);
        let trees = s.evergreens();
        assert_eq!(trees.len(), 3);
        let bank = trees[1].ball.motion.position.x;
        toggle(&mut s);
        advance(&mut s, 100);
        let duck = s.duck_visit.as_ref().unwrap().actor_body().unwrap();
        let pos = s.arena.world().unwrap().motion(duck).unwrap().position;
        assert_eq!(pos.x.signum(), bank.signum());
        assert!(
            pos.x.abs() > bank.abs() + HALF.x,
            "duck {pos:?}, tree at {bank}"
        );
        assert_eq!(s.grove.len(), 3);
    }
}
