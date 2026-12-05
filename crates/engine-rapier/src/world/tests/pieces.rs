//! Entities that are parts of one piece, whose colliders pass through one
//! another's, as the parts of one jointed structure overlap where they join,
//! while each meets everything else.
use super::*;
use crate::world::loading::CaptureConfig;

const DT: f32 = 1.0 / 60.0;
/// The two boxes' half width, and how far each starts from the middle: they
/// overlap by half a box.
const HALF: f32 = 0.5;
const OFFSET: f32 = 0.25;

fn collider(entity: u64) -> ColliderId {
    ColliderId::new(PhysicsId::new(entity), ColliderRole::PRIMARY, 0)
}

fn body(entity: u64) -> BodyId {
    BodyId::new(PhysicsId::new(entity), BodyRole::PRIMARY)
}

fn entity(value: u64) -> PhysicsId {
    PhysicsId::new(value)
}

/// A world under gravity with a fixed floor, entity 1, its top at height 0.
fn floor(collect_events: bool) -> PhysicsWorld {
    let mut world = PhysicsWorld::new(PhysicsWorldConfig {
        gravity: Vec2::new(0.0, -10.0),
        collect_events,
        ..PhysicsWorldConfig::default()
    });
    assert!(world.insert_body(
        body(1),
        BodySpec {
            kind: BodyKind::Fixed,
            position: Vec2::new(0.0, -1.0),
            ..BodySpec::default()
        },
        &[ColliderSpec::cuboid(collider(1), 10.0, 1.0)],
    ));
    world
}

/// A box on the floor centered at `x`.
fn insert_box(world: &mut PhysicsWorld, entity: u64, x: f32) {
    assert!(world.insert_body(
        body(entity),
        BodySpec {
            position: Vec2::new(x, HALF),
            ..BodySpec::default()
        },
        &[ColliderSpec::cuboid(collider(entity), HALF, HALF)],
    ));
}

/// The floor with two boxes on it that overlap by half a box: entity 2 on
/// the left and entity 3 on the right.
fn overlapping(collect_events: bool) -> PhysicsWorld {
    let mut world = floor(collect_events);
    insert_box(&mut world, 2, -OFFSET);
    insert_box(&mut world, 3, OFFSET);
    world
}

/// A ball, entity 4, of radius 0.25 at height 3 over the middle.
fn insert_ball(world: &mut PhysicsWorld) {
    assert!(world.insert_body(
        body(4),
        BodySpec {
            position: Vec2::new(0.0, 3.0),
            can_sleep: false,
            ..BodySpec::default()
        },
        &[ColliderSpec::ball(collider(4), 0.25)],
    ));
}

fn x(world: &PhysicsWorld, entity: u64) -> f32 {
    world.motion(body(entity)).unwrap().position.x
}

fn y(world: &PhysicsWorld, entity: u64) -> f32 {
    world.motion(body(entity)).unwrap().position.y
}

/// How far apart the two boxes' centers are after `steps` more steps, and
/// whether they touched in them.
fn apart(world: &mut PhysicsWorld, steps: usize) -> (f32, bool) {
    let mut touched = false;
    for _ in 0..steps {
        world.step(DT);
        touched |= world.contact_events().iter().any(|event| {
            [event.collider_a, event.collider_b] == [collider(2), collider(3)]
                || [event.collider_a, event.collider_b] == [collider(3), collider(2)]
        });
    }
    (x(world, 3) - x(world, 2), touched)
}

fn asleep(world: &PhysicsWorld, entity: u64) -> bool {
    world.raw.bodies[world.body_handle(body(entity)).unwrap()].is_sleeping()
}

/// Steps until each of `entities` sleeps.
fn sleep(world: &mut PhysicsWorld, entities: &[u64]) {
    let mut steps = 0;
    while !entities.iter().all(|&e| asleep(world, e)) {
        world.step(DT);
        steps += 1;
        assert!(steps < 600, "they never slept");
    }
}

/// Apart, the two boxes push each other out. As parts of one piece they stay
/// where they overlap, and a ball still lands on them, whether or not the
/// world collects contact events.
#[test]
fn parts_of_one_piece_pass_through_each_other_and_meet_everything_else() {
    let mut world = overlapping(true);
    let (distance, touched) = apart(&mut world, 120);
    assert!(distance > 2.0 * HALF - 0.02, "{distance}");
    assert!(touched);
    for collect_events in [true, false] {
        let mut world = overlapping(collect_events);
        insert_ball(&mut world);
        assert!(world.join_piece(entity(2), 7));
        assert!(world.join_piece(entity(3), 7));
        assert_eq!(world.piece_of(entity(2)), Some(7));
        assert_eq!(world.piece_of(entity(4)), None);
        let (distance, touched) = apart(&mut world, 180);
        assert!((distance - 2.0 * OFFSET).abs() < 0.01, "{distance}");
        assert!(!touched);
        let ball = y(&world, 4);
        assert!((ball - (2.0 * HALF + 0.25)).abs() < 0.05, "{ball}");
    }
}

/// Parts of different pieces meet, as does a part and an entity of no piece.
#[test]
fn parts_of_different_pieces_meet() {
    for right in [Some(8), None] {
        let mut world = overlapping(true);
        assert!(world.join_piece(entity(2), 7));
        if let Some(piece) = right {
            assert!(world.join_piece(entity(3), piece));
        }
        let (distance, touched) = apart(&mut world, 120);
        assert!(distance > 2.0 * HALF - 0.02, "{distance}");
        assert!(touched);
    }
    assert!(!overlapping(true).join_piece(entity(9), 7));
}

/// A part that leaves its piece, or joins another, meets the piece's other
/// parts from the next step, even where the two sleep in each other.
#[test]
fn leaving_a_piece_at_rest_lets_the_parts_meet_at_once() {
    for leave in [true, false] {
        let mut world = overlapping(true);
        assert!(world.join_piece(entity(2), 7));
        assert!(world.join_piece(entity(3), 7));
        sleep(&mut world, &[2, 3]);
        if leave {
            assert!(world.leave_piece(entity(3)));
            assert!(!world.leave_piece(entity(3)));
            assert_eq!(world.piece_of(entity(3)), None);
        } else {
            assert!(world.join_piece(entity(3), 8));
            assert_eq!(world.piece_of(entity(3)), Some(8));
        }
        let (_, touched) = apart(&mut world, 1);
        assert!(touched);
        let (distance, _) = apart(&mut world, 120);
        assert!(distance > 2.0 * HALF - 0.02, "{distance}");
    }
}

/// Joining one piece takes effect from the next step even where the two rest
/// on each other: a box asleep on another falls through it once both are
/// parts of one piece.
#[test]
fn a_box_asleep_on_another_falls_through_it_once_they_are_one_piece() {
    let mut world = floor(true);
    insert_box(&mut world, 2, 0.0);
    assert!(world.insert_body(
        body(3),
        BodySpec {
            position: Vec2::new(0.0, 3.0 * HALF),
            ..BodySpec::default()
        },
        &[ColliderSpec::cuboid(collider(3), HALF, HALF)],
    ));
    sleep(&mut world, &[2, 3]);
    let resting = y(&world, 3);
    assert!((resting - 3.0 * HALF).abs() < 0.02, "{resting}");
    assert!(world.join_piece(entity(2), 7));
    assert!(world.join_piece(entity(3), 7));
    apart(&mut world, 120);
    let landed = y(&world, 3);
    assert!((landed - HALF).abs() < 0.02, "{landed}");
}

/// A part that stops passing through another entity still passes through the
/// other parts of its piece.
#[test]
fn ending_a_pass_through_keeps_a_part_in_its_piece() {
    let mut world = overlapping(true);
    insert_ball(&mut world);
    for part in [2, 3] {
        assert!(world.join_piece(entity(part), 7));
        assert!(world.pass_through(entity(part), entity(4)));
    }
    for part in [2, 3] {
        assert!(world.end_pass_through(entity(part)));
    }
    let (distance, touched) = apart(&mut world, 120);
    assert!((distance - 2.0 * OFFSET).abs() < 0.01, "{distance}");
    assert!(!touched);
}

/// A clone and a world rebuilt from a snapshot keep the pieces, and keep the
/// parts where they overlap as the original does. A world with a loading
/// capture, as Spacewars runs, clones through its snapshot. The snapshot also
/// carries a pass-through, whose section comes before the pieces'.
#[test]
fn clones_and_snapshots_keep_pieces() {
    for capture in [false, true] {
        let mut world = overlapping(true);
        insert_ball(&mut world);
        if capture {
            world
                .enable_loading_capture(CaptureConfig::default())
                .unwrap();
            world.enable_speculative_arrivals().unwrap();
        }
        assert!(world.join_piece(entity(2), 7));
        assert!(world.join_piece(entity(3), 7));
        assert!(world.pass_through(entity(4), entity(1)));
        world.step(DT);
        let snapshot = world.snapshot_bytes().unwrap();
        let restored = PhysicsWorld::from_snapshot_bytes(&snapshot).unwrap();
        for mut copy in [world.clone(), restored] {
            assert_eq!(copy.piece_of(entity(3)), Some(7));
            assert_eq!(copy.passes_through(entity(4)), Some(entity(1)));
            let (distance, touched) = apart(&mut copy, 120);
            assert!((distance - 2.0 * OFFSET).abs() < 0.01, "{distance}");
            assert!(!touched);
        }
    }
}

/// Colliders a part gains belong to its piece too. A part removed leaves its
/// piece, so one inserted again under its identity meets the other parts. A
/// part moved to another world is a part of the same piece there.
#[test]
fn new_colliders_join_and_removing_or_moving_a_part_takes_it_out() {
    let mut world = overlapping(true);
    assert!(world.join_piece(entity(2), 7));
    assert!(world.join_piece(entity(3), 7));
    assert!(world.replace_colliders(
        body(3),
        ColliderRole::PRIMARY,
        &[ColliderSpec::cuboid(collider(3), HALF + 0.1, HALF)],
    ));
    let (distance, touched) = apart(&mut world, 120);
    assert!((distance - 2.0 * OFFSET).abs() < 0.01, "{distance}");
    assert!(!touched);
    assert!(world.remove_entity(entity(3)));
    assert_eq!(world.piece_of(entity(3)), None);
    let beside = x(&world, 2) + 2.0 * OFFSET;
    insert_box(&mut world, 3, beside);
    let (distance, touched) = apart(&mut world, 120);
    assert!(distance > 2.0 * HALF - 0.02, "{distance}");
    assert!(touched);

    let mut world = overlapping(true);
    let mut target = floor(true);
    assert!(world.join_piece(entity(3), 7));
    assert!(world.transfer_entity(entity(3), &mut target));
    assert_eq!(world.piece_of(entity(3)), None);
    assert_eq!(target.piece_of(entity(3)), Some(7));
}
