use super::*;
use crate::{
    spaceling::joinery::{TimberPeg, TimberStack},
    tree::LooseWood,
    world::{JointId, JointRole},
};

const FOOT: JointId = JointId::new(PhysicsId::new(3), JointRole::PRIMARY);
const SEAM: JointId = JointId::new(PhysicsId::new(4), JointRole::PRIMARY);

fn advance(world: &mut PhysicsWorld, pilot: &mut SpacelingAssembly, steps: usize) {
    for _ in 0..steps {
        let gravity = world.gravity();
        pilot.apply_control(world, SpacelingControl::default(), gravity, DT);
        world.step(DT);
    }
}

fn moving_floor(angle: f32, velocity: Vec2, span: f32) -> (PhysicsWorld, ColliderId) {
    let up = Vec2::Y.rotate_radians(angle);
    let mut world = PhysicsWorld::new(PhysicsWorldConfig {
        gravity: GRAVITY.rotate_radians(angle),
        ..Default::default()
    });
    let support = ColliderId::new(FLOOR, ColliderRole::PRIMARY, 0);
    assert!(world.insert_body(
        BodyId::new(FLOOR, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::KinematicVelocity,
            position: up * -0.5,
            angle,
            linear_velocity: velocity,
            ..Default::default()
        },
        &[ColliderSpec::cuboid(support, span * 0.5, 0.5)],
    ));
    (world, support)
}

// A known pair of blocks isolates the reach and contact checks from
// the flight that delivers the upper block in the shelter trial.
fn stack(
    angle: f32,
    speed: f32,
    side: f32,
    offset: f32,
) -> (PhysicsWorld, SpacelingAssembly, TimberStack) {
    let up = Vec2::Y.rotate_radians(angle);
    let out = right(up) * side;
    let velocity = out * speed;
    let (mut world, support) = moving_floor(angle, velocity, 6.);
    let block = |world: &mut PhysicsWorld, id: JointId, position| {
        let wood = LooseWood {
            body: BodyId::new(id.entity, BodyRole::PRIMARY),
            half: Vec2::new(0.25, 0.25),
            rounded: false,
        };
        assert!(wood.insert(
            world,
            BodySpec {
                position,
                angle,
                linear_velocity: velocity,
                ..Default::default()
            }
        ));
        wood
    };
    let lower = block(&mut world, FOOT, up * 0.25);
    let mut pilot = SpacelingAssembly::insert(
        &mut world,
        SPACELING,
        up * 0.45 + out * 0.56,
        angle,
        SpacelingSpec::default(),
    )
    .unwrap();
    assert!(world.set_velocity(pilot.body(), velocity, 0., true));
    advance(&mut world, &mut pilot, 35);
    let peg = TimberPeg {
        timber: lower,
        support,
        foot: FOOT,
    };
    assert!(!peg.fasten(&pilot, &mut world, side));
    assert!(peg.fasten(&pilot, &mut world, -side));
    advance(&mut world, &mut pilot, 40);
    let bottom = world.motion(lower.body).unwrap().position;
    let upper = block(&mut world, SEAM, bottom + out * offset + up * 0.505);
    advance(&mut world, &mut pilot, 125);
    (
        world,
        pilot,
        TimberStack {
            lower,
            upper,
            support: FOOT,
        },
    )
}

#[test]
fn the_builder_compensates_for_drag_in_both_directions_on_moving_ground() {
    use crate::spaceling::shelter::build::{
        BuildStage, FLOORBOARD_HALF, Fastening, RAISED_BASE_HALF, ShelterBuilder, ShelterSite,
    };
    use crate::tree::DRAG;

    // Carry the roof into the drag, mirror the entire job, then
    // reverse the direction of travel. Repeat with a raised floor.
    for (angle, speed, side, raised) in [
        (0.8, 1.5, 1., false),
        (2.7, -3., -1., false),
        (-2.4, -2.5, 1., false),
        (0.8, 1.5, 1., true),
        (2.7, -3., -1., true),
        (-2.4, -2.5, 1., true),
    ] {
        let up = Vec2::Y.rotate_radians(angle);
        let out = right(up) * side;
        let velocity = right(up) * speed;
        let (mut world, support) = moving_floor(angle, velocity, 12.);
        let mut stock = |joint: JointId, offset: f32, half: Vec2, turned: bool| {
            let wood = LooseWood {
                body: BodyId::new(joint.entity, BodyRole::PRIMARY),
                half,
                rounded: false,
            };
            assert!(wood.insert(
                &mut world,
                BodySpec {
                    position: out * offset + up * if turned { half.x } else { half.y },
                    angle: if turned {
                        angle + std::f32::consts::FRAC_PI_2
                    } else {
                        angle
                    },
                    linear_velocity: velocity,
                    linear_damping: DRAG,
                    angular_damping: DRAG,
                    can_sleep: false,
                    ccd_enabled: true,
                    ..Default::default()
                }
            ));
            wood
        };
        let half = Vec2::new(0.25, 0.25);
        let roof_joint = JointId::new(PhysicsId::new(5), JointRole::PRIMARY);
        let base = if raised { RAISED_BASE_HALF } else { half };
        let site = ShelterSite {
            base: TimberPeg {
                timber: stock(FOOT, 0., base, raised),
                support,
                foot: FOOT,
            },
            block: stock(SEAM, 1.70, half, false),
            branch: stock(
                roof_joint,
                if raised { -2.75 } else { -2.15 },
                Vec2::new(0.8, 0.125),
                false,
            ),
            floor: raised.then(|| {
                let foot = JointId::new(PhysicsId::new(6), JointRole::PRIMARY);
                TimberPeg {
                    timber: stock(foot, -1.12, FLOORBOARD_HALF, true),
                    support,
                    foot,
                }
            }),
            wall_joint: SEAM,
            roof_joint,
        };
        let spec = SpacelingSpec::default();
        let mut pilot = SpacelingAssembly::insert(
            &mut world,
            SPACELING,
            out * 0.63 + up * spec.half_height(),
            angle,
            spec,
        )
        .unwrap();
        assert!(world.set_velocity(pilot.body(), velocity, 0., true));
        assert!(pilot.equip_jetpack(1.));
        let mut facing = -side;
        let mut builder = ShelterBuilder::default();
        let mut work = Fastening::default();
        let gravity = world.gravity();
        let seconds = if raised { 38 } else { 30 };
        for _ in 0..seconds * 60 {
            let action = builder.decide(site, &pilot, &world, facing, DT);
            pilot.control_grip(&mut world, &mut facing, action.walk, action.toggle, |id| {
                id != support
            });
            if builder.fasten_held() {
                assert_eq!(action.walk, 0.);
                assert!(!action.jump_held && !action.toggle);
            }
            work.apply(site, &pilot, &mut world, facing, builder.fasten_held(), DT);
            let control = SpacelingControl {
                walk: action.walk,
                jump_held: action.jump_held,
            };
            pilot.apply_control(&mut world, control, gravity, DT);
            world.step(DT);
        }
        assert_eq!(builder.stage(), BuildStage::Inside, "speed {speed}");
        assert!(site.intact(&world));
        if let Some(board) = site.floor {
            assert_eq!(
                pilot
                    .snapshot(&world)
                    .unwrap()
                    .support
                    .unwrap()
                    .collider
                    .entity,
                board.timber.body.entity
            );
        }
        assert!(pilot.grip(&world).is_none());
        assert_eq!(pilot.snapshot(&world).unwrap().knockdowns, 0);
    }
}

#[test]
fn join_from_either_side_on_moving_ground_without_repositioning() {
    for (angle, speed, side) in [(0., 0., 1.), (0.9, 1.7, -1.), (-1.4, -0.8, 1.)] {
        let (mut world, mut pilot, pair) = stack(angle, speed, side, 0.045);
        assert!(pair.fitting_point(&pilot, &world, -side).is_some());
        assert!(!pair.fasten(&pilot, &mut world, side, SEAM));
        assert!(!pair.fasten(&pilot, &mut world, -side, FOOT));
        let poses = |w: &PhysicsWorld| [pair.lower, pair.upper].map(|p| w.motion(p.body).unwrap());
        let before = poses(&world);
        assert!(pair.fasten(&pilot, &mut world, -side, SEAM));
        assert_eq!(before, poses(&world));
        assert!(!pair.fasten(
            &pilot,
            &mut world,
            -side,
            JointId::new(SPACELING, JointRole::PRIMARY)
        ));
        advance(&mut world, &mut pilot, 120);
        assert!(pair.secured(&world, SEAM));
        assert!(world.connection(SEAM).unwrap().load.axial < -1.);
        assert!(world.remove_connection(FOOT));
        assert!(!pair.secured(&world, SEAM));
        assert!(world.contains_joint(SEAM));
    }
}

#[test]
fn a_slipping_block_an_occupied_hand_or_a_lost_peg_interrupt_the_fit() {
    let (mut world, mut pilot, pair) = stack(0., 0., 1., 0.045);
    assert!(pair.fitting_point(&pilot, &world, -1.).is_some());
    let upper = pair.upper.body;
    let id = ColliderId::new(upper.entity, ColliderRole::PRIMARY, 0);
    assert!(pilot.try_grip(&mut world, id, -1.));
    assert!(!pair.fasten(&pilot, &mut world, -1., SEAM));
    assert!(pilot.release_grip(&mut world));
    assert!(world.set_velocity(upper, Vec2::X, 0., true));
    assert!(!pair.fasten(&pilot, &mut world, -1., SEAM));
    assert!(world.set_velocity(upper, Vec2::ZERO, 0., true));
    assert!(pair.fitting_point(&pilot, &world, -1.).is_some());
    assert!(world.remove_connection(FOOT));
    assert!(!pair.fasten(&pilot, &mut world, -1., SEAM));
    assert_eq!(world.joint_count(), 0);
}

#[test]
fn require_a_bearing_face_and_room_around_the_pin() {
    let (mut world, pilot, pair) = stack(0., 0., 1., 0.15);
    assert!(
        pilot
            .grip_point(
                &world,
                ColliderId::new(SEAM.entity, ColliderRole::PRIMARY, 0),
                -1.
            )
            .is_some()
    );
    assert!(!pair.fasten(&pilot, &mut world, -1., SEAM));
    let (mut world, pilot, pair) = stack(0., 0., 1., 0.045);
    let upper = pair.upper.body;
    let pose = world.motion(upper).unwrap();
    for (gap, angle) in [(0.08, 0.), (0., 0.2)] {
        assert!(world.set_pose(upper, pose.position + Vec2::Y * gap, angle, true));
        assert!(!pair.fasten(&pilot, &mut world, -1., SEAM));
    }
    assert_eq!(world.joint_count(), 1);
}

#[test]
fn a_floor_pin_needs_a_clear_reach_and_a_board_supported_at_both_ends() {
    for x in [0.0, 0.4] {
        let (mut world, support) = moving_floor(0., Vec2::ZERO, 1.);
        let timber = LooseWood {
            body: BodyId::new(FOOT.entity, BodyRole::PRIMARY),
            half: Vec2::new(0.04, 0.20),
            rounded: false,
        };
        let board = TimberPeg {
            timber,
            support,
            foot: FOOT,
        };
        let mut pilot = SpacelingAssembly::insert(
            &mut world,
            SPACELING,
            Vec2::new(x - 0.36, 0.45),
            0.,
            SpacelingSpec::default(),
        )
        .unwrap();
        assert!(timber.insert(
            &mut world,
            BodySpec {
                position: Vec2::new(x, 0.04),
                angle: std::f32::consts::FRAC_PI_2,
                ..Default::default()
            }
        ));
        advance(&mut world, &mut pilot, 30);
        assert!(!board.fasten(&pilot, &mut world, 1.));
        assert!(!board.fasten_floor(&pilot, &mut world, -1.));
        let handle = ColliderId::new(timber.body.entity, ColliderRole::PRIMARY, 0);
        assert!(pilot.try_grip(&mut world, handle, 1.));
        assert!(!board.fasten_floor(&pilot, &mut world, 1.));
        assert!(pilot.release_grip(&mut world));
        if x > 0. {
            assert!(!board.fasten_floor(&pilot, &mut world, 1.));
            continue;
        }
        let before = world.motion(timber.body).unwrap();
        let hand = board.floor_point(&pilot, &world, 1.).unwrap();
        assert!(hand.distance_to(Vec2::new(0., 0.08)) < 0.01);
        assert!(board.fasten_floor(&pilot, &mut world, 1.));
        assert_eq!(world.motion(timber.body).unwrap(), before);
        assert!(board.anchored(&world));
        assert!(!board.fasten_floor(&pilot, &mut world, 1.));
        assert!(world.remove_connection(FOOT));
        assert!(!board.anchored(&world));
    }
}
