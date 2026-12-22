//! A tree's balance, measured from its body: a trunk two cells tall, hinged
//! at its foot to a root plate that two roots anchor in the ground a cell to
//! either side. The lean and the center read against local gravity however it
//! points, a weight on one side moves them toward it, and the holds read each
//! hinge's and anchor's load and capacity left.
use super::*;
use crate::world::{
    AnchorSpec, BodyKind, BodyRole, BodySpec, ColliderId, ColliderMassProperties, ColliderRole,
    ColliderSpec, CollisionGroups, ConnectionSpec, JointRole, PhysicsId, PhysicsWorldConfig,
};
use engine_material::{Beam, Connection, FailureMode, Material, WOOD};

const GROUND: PhysicsId = PhysicsId::new(1);
const ROOTS: PhysicsId = PhysicsId::new(2);
const TRUNK: PhysicsId = PhysicsId::new(3);
const SNOW: PhysicsId = PhysicsId::new(4);
const ORGANISM: OrganismId = 9;
/// The tissues: a root on either side, and the trunk's wood.
const LEFT: TissueId = 1;
const RIGHT: TissueId = 2;
const STEM: TissueId = 3;

/// The dirt's grip on a root, as Garden Lab's tree bed has it.
const GRIP: Material = Material {
    name: "grip",
    density: 1.0,
    stiffness: 2.0e3,
    strength: 240.0,
    toughness: 20.0,
    damping: 0.0,
    mode: FailureMode::Ductile,
};

/// How fast the ground soaks up the plate's own motion, per second, since an
/// anchor's springs do not damp: as Garden Lab's tree bed damps a plate of
/// this mass that two roots grip.
const SOAKED: f32 = 121.0;

fn body(entity: PhysicsId) -> BodyId {
    BodyId::new(entity, BodyRole::PRIMARY)
}

/// A box that touches nothing and only weighs, `mass` at its middle.
fn weight(
    world: &mut PhysicsWorld,
    entity: PhysicsId,
    kind: BodyKind,
    at: Vec2,
    half: Vec2,
    mass: f32,
) {
    let mut collider = ColliderSpec::cuboid(
        ColliderId::new(entity, ColliderRole::PRIMARY, 0),
        half.x,
        half.y,
    );
    collider.mass_properties = Some(ColliderMassProperties {
        center: Vec2::ZERO,
        mass,
        inertia: mass * half.length_squared() / 3.0,
    });
    collider.sensor = true;
    collider.collision_groups = CollisionGroups::NONE;
    assert!(world.insert_body(
        body(entity),
        BodySpec {
            kind,
            position: at,
            can_sleep: false,
            ..BodySpec::default()
        },
        &[collider],
    ));
}

/// The tree as built, its foot at the origin, under `gravity`, its roots
/// gripping the ground with `grip`. The plate weighs half the trunk's one.
fn tree(gravity: Vec2, grip: Material) -> PhysicsWorld {
    let mut world = PhysicsWorld::new(PhysicsWorldConfig {
        gravity,
        ..PhysicsWorldConfig::default()
    });
    weight(
        &mut world,
        GROUND,
        BodyKind::Fixed,
        Vec2::new(0.0, -2.0),
        Vec2::new(4.0, 1.0),
        1.0,
    );
    weight(
        &mut world,
        ROOTS,
        BodyKind::Dynamic,
        Vec2::ZERO,
        Vec2::new(1.0, 0.25),
        0.5,
    );
    assert!(world.set_damping(body(ROOTS), SOAKED, SOAKED));
    weight(
        &mut world,
        TRUNK,
        BodyKind::Dynamic,
        Vec2::new(0.0, 1.0),
        Vec2::new(0.25, 1.0),
        1.0,
    );
    for (i, x) in [-1.0, 1.0].into_iter().enumerate() {
        world
            .insert_anchor(
                JointId::new(ROOTS, JointRole::new(1 + i as u32)),
                AnchorSpec {
                    support: body(GROUND),
                    body: body(ROOTS),
                    at: Vec2::new(x, 0.0),
                    axis: Vec2::new(0.0, -1.0),
                    connection: Connection::new(grip, Beam::new(0.5, 0.5, 1.0)).unwrap(),
                },
            )
            .unwrap();
    }
    world
        .insert_connection(
            JointId::new(TRUNK, JointRole::new(1)),
            ConnectionSpec {
                root_body: body(ROOTS),
                body: body(TRUNK),
                root: Vec2::ZERO,
                axis: Vec2::Y,
                connection: Connection::new(WOOD, Beam::new(0.5, 0.5, 2.0)).unwrap(),
                bends: true,
            },
        )
        .unwrap();
    world
}

/// Measure the tree, with `carried` fastened on its wood.
fn measured(world: &PhysicsWorld, carried: &[BodyId]) -> (Balance, Mechanics) {
    let wood = [(STEM, body(TRUNK), JointId::new(TRUNK, JointRole::new(1)))];
    let anchors = [
        (LEFT, JointId::new(ROOTS, JointRole::new(1))),
        (RIGHT, JointId::new(ROOTS, JointRole::new(2))),
    ];
    let mut mechanics = Mechanics::default();
    let body = TreeBody {
        organism: ORGANISM,
        roots: body(ROOTS),
        foot: Vec2::ZERO,
        up: Vec2::Y,
        cell: 1.0,
        wood: &wood,
        anchors: &anchors,
        carried,
        lost: 0,
    };
    let balance = measure(world, &body, &mut mechanics).unwrap();
    assert_eq!(mechanics.balance[&ORGANISM], balance);
    (balance, mechanics)
}

fn run(world: &mut PhysicsWorld, seconds: f32) {
    for _ in 0..(seconds * 60.0).round() as usize {
        world.step(1.0 / 60.0);
    }
}

#[test]
fn a_tree_standing_straight_leans_nothing_and_its_roots_share_its_weight() {
    let mut world = tree(Vec2::new(0.0, -10.0), GRIP);
    // As built, before a step loads anything: the trunk's weight lies a cell
    // straight up from its foot.
    let (b, m) = measured(&world, &[]);
    assert_eq!((b.lean, b.center, b.mass), (Some(0), Some([1000, 0]), 1000));
    assert_eq!((b.anchors, b.capacity, b.failing, b.lost), (2, 2000, 0, 0));
    assert_eq!((b.anchor_load, b.hinge_load), (0, 0));
    assert_eq!(m.holds.len(), 3);
    run(&mut world, 2.0);
    // Settled, it stands as straight, and its roots share its weight alike,
    // as near as a brain reads a load.
    let (b, m) = measured(&world, &[]);
    assert!(b.lean.unwrap().abs() <= 1, "{b:?}");
    let [up, across] = b.center.unwrap();
    assert!((up - 1000).abs() <= 10 && across.abs() <= 1, "{b:?}");
    let (left, right, stem) = (m.holds[&LEFT], m.holds[&RIGHT], m.holds[&STEM]);
    assert!(left.load > 0, "{m:?}");
    assert!(left.load.abs_diff(right.load) <= 1, "{m:?}");
    assert_eq!(b.anchor_load, left.load.max(right.load));
    assert_eq!(b.hinge_load, stem.load);
    assert!(stem.load > 0, "{m:?}");
    assert_eq!((b.anchors, b.failing, left.integrity), (2, 0, 1000));
}

#[test]
fn lean_and_center_read_against_local_gravity_however_it_points() {
    // Gravity turned 0.3 radians, so that down leans the other way from the
    // tree as built: the tree leans 0.3 toward its side, and the center of
    // its weight lies that way too.
    let turn = 0.3_f32;
    let world = tree(Vec2::new(libm::sinf(turn), -libm::cosf(turn)) * 10.0, GRIP);
    let (b, _) = measured(&world, &[]);
    assert_eq!(b.lean, Some(300));
    let [up, across] = b.center.unwrap();
    assert!((up - 955).abs() <= 1 && (across - 296).abs() <= 1, "{b:?}");
    // Upside down it leans half a turn.
    let world = tree(Vec2::new(0.0, 10.0), GRIP);
    let (b, _) = measured(&world, &[]);
    assert_eq!(b.lean.map(i16::unsigned_abs), Some(3142));
    assert_eq!(b.center, Some([-1000, 0]));
    // Without gravity there is no down: no lean and no center, while the
    // body's holds and mass read as ever.
    let world = tree(Vec2::ZERO, GRIP);
    let (b, m) = measured(&world, &[]);
    assert_eq!((b.lean, b.center, b.mass, b.anchors), (None, None, 1000, 2));
    assert_eq!(m.holds.len(), 3);
}

#[test]
fn a_weight_on_one_side_draws_the_center_and_the_lean_toward_it() {
    let mut world = tree(Vec2::new(0.0, -10.0), GRIP);
    // Snow as heavy as the trunk, fastened a cell to its side at its top.
    weight(
        &mut world,
        SNOW,
        BodyKind::Dynamic,
        Vec2::new(1.0, 2.0),
        Vec2::splat(0.25),
        1.0,
    );
    world
        .insert_connection(
            JointId::new(SNOW, JointRole::new(1)),
            ConnectionSpec {
                root_body: body(TRUNK),
                body: body(SNOW),
                root: Vec2::new(0.0, 2.0),
                axis: Vec2::X,
                connection: Connection::new(WOOD, Beam::new(0.5, 0.5, 1.0)).unwrap(),
                bends: false,
            },
        )
        .unwrap();
    let snow = [body(SNOW)];
    // Half the weight the roots hold up is the snow's: the center lies half a
    // cell toward it and one and a half up.
    let (b, _) = measured(&world, &snow);
    assert_eq!((b.mass, b.center), (2000, Some([1500, 500])));
    // Gravity drawing it half as hard, as on snow still building up, it
    // weighs half as much, and draws the center half as far.
    assert!(world.set_gravity_scale(body(SNOW), 0.5, true));
    let (b, _) = measured(&world, &snow);
    assert_eq!((b.mass, b.center), (1500, Some([1333, 333])));
    assert!(world.set_gravity_scale(body(SNOW), 1.0, true));
    run(&mut world, 3.0);
    // The tree leans toward the snow, which draws the center further, and the
    // root under it carries most of the load.
    let (b, m) = measured(&world, &snow);
    assert!(b.lean.unwrap() > 0, "{b:?}");
    assert!(b.center.unwrap()[1] > 500, "{b:?}");
    assert!(m.holds[&RIGHT].load > m.holds[&LEFT].load, "{m:?}");
    assert_eq!(b.anchor_load, m.holds[&RIGHT].load);
}

#[test]
fn anchors_past_their_safe_load_read_failing_and_one_gone_holds_nothing() {
    // A grip a twelfth as strong, too weak for the tree's weight but tough
    // enough to keep holding it a while.
    let weak = Material {
        strength: GRIP.strength / 12.0,
        toughness: 1.0e6,
        ..GRIP
    };
    let mut world = tree(Vec2::new(0.0, -10.0), weak);
    run(&mut world, 0.5);
    let (b, m) = measured(&world, &[]);
    assert!(
        m.holds[&LEFT].load > 1000 && m.holds[&RIGHT].load > 1000,
        "{m:?}"
    );
    assert_eq!((b.anchors, b.failing), (2, 2));
    assert!(b.capacity <= 2000, "{b:?}");
    // An anchor that is gone holds nothing, and the tree counts one.
    assert!(world.remove_connection(JointId::new(ROOTS, JointRole::new(1))));
    let (b, m) = measured(&world, &[]);
    assert_eq!((b.anchors, b.failing), (1, 1));
    assert!(!m.holds.contains_key(&LEFT));
    assert_eq!(b.capacity, u32::from(m.holds[&RIGHT].integrity));
}
