//! Fit loose boards directly so the contact and hand checks do not
//! depend on how the builder chose to approach them.
use super::*;
use crate::spaceling::{
    joinery::{TimberBeam, TimberEnd},
    shelter::build::FLOORBOARD_HALF,
};

fn bench(angle: f32, gap: f32) -> (PhysicsWorld, ColliderId, SpacelingAssembly, TimberBeam) {
    let up = Vec2::Y.rotate_radians(angle);
    let along = right(up);
    let velocity = along * 1.2;
    let (mut world, support) = moving_floor(angle, velocity, 5.);
    let mut plank = |id: u64, distance, turned| {
        let entity = PhysicsId::new(id);
        let half = if turned {
            FLOORBOARD_HALF
        } else {
            Vec2::new(FLOORBOARD_HALF.y, FLOORBOARD_HALF.x)
        };
        let body = BodyId::new(entity, BodyRole::PRIMARY);
        let mut shape = ColliderSpec::cuboid(
            ColliderId::new(entity, ColliderRole::PRIMARY, 0),
            half.x,
            half.y,
        );
        // The same 50 cm depth after sawing along either local axis.
        shape.density = 0.5 * engine_material::WOOD.density;
        assert!(world.insert_body(
            body,
            BodySpec {
                position: up * FLOORBOARD_HALF.x + along * distance,
                linear_velocity: velocity,
                angle: if turned {
                    angle + std::f32::consts::FRAC_PI_2
                } else {
                    angle
                },
                ..Default::default()
            },
            &[shape]
        ));
        LooseWood {
            body,
            half,
            rounded: false,
        }
    };
    let beam = TimberBeam {
        middle: plank(3, 0., true),
        ends: Some([
            TimberEnd {
                plank: plank(4, 0.5 + gap, false),
                seam: SEAM,
            },
            TimberEnd {
                plank: plank(5, -0.5, true),
                seam: JointId::new(PhysicsId::new(5), JointRole::PRIMARY),
            },
        ]),
    };
    let mut pilot = SpacelingAssembly::insert(
        &mut world,
        SPACELING,
        up * 0.525,
        angle,
        SpacelingSpec::default(),
    )
    .unwrap();
    assert!(world.set_velocity(pilot.body(), velocity, 0., true));
    advance(&mut world, &mut pilot, 60);
    (world, support, pilot, beam)
}

#[test]
fn each_end_needs_a_free_reachable_face_on_the_same_support() {
    let (mut world, support, pilot, beam) = bench(0., 0.04);
    assert!(!beam.splice(&pilot, &mut world, support, 1.));
    assert_eq!(world.joint_count(), 0);

    let (mut world, support, pilot, beam) = bench(0., 0.);
    let other_floor = ColliderId::new(FLOOR, ColliderRole::PRIMARY, 1);
    assert!(!beam.splice(&pilot, &mut world, other_floor, 1.));
    assert!(!beam.splice(&pilot, &mut world, support, -1.));
    let [a, b] = beam.ends.unwrap();
    for ends in [
        [a, a],
        [a, TimberEnd { seam: a.seam, ..b }],
        [
            a,
            TimberEnd {
                plank: beam.middle,
                ..b
            },
        ],
    ] {
        let stale = TimberBeam {
            ends: Some(ends),
            ..beam
        };
        assert!(!stale.splice(&pilot, &mut world, support, 1.));
    }
    assert!(beam.splicing_point(&pilot, &world, support, 1.).is_some());
    assert!(world.set_velocity(a.plank.body, Vec2::ZERO, 0., true));
    assert!(!beam.splice(&pilot, &mut world, support, 1.));
    assert_eq!(world.joint_count(), 0);
}

#[test]
fn both_seams_keep_the_original_mass_poses_and_depth_in_a_moving_frame() {
    for angle in [0., 0.76, -2.6] {
        let (mut world, support, pilot, beam) = bench(angle, 0.);
        let [far, near] = beam.ends.unwrap();
        let bodies = [far.plank.body, beam.middle.body, near.plank.body];
        let before = bodies.map(|id| world.motion(id).unwrap());
        assert!(beam.splice(&pilot, &mut world, support, 1.), "{angle}");
        assert_eq!(beam.next_end(&world).unwrap().seam, near.seam);
        assert!(beam.lift_mass(&world).is_none());
        assert!(!beam.splice(&pilot, &mut world, support, 1.));
        assert!(beam.splice(&pilot, &mut world, support, -1.));
        assert_eq!(bodies.map(|id| world.motion(id).unwrap()), before);
        assert!((beam.lift_mass(&world).unwrap() - 0.03375).abs() < 1e-6);
        for end in [near, far] {
            let joint = world.connection(end.seam).unwrap();
            assert_eq!(
                (joint.root_body, joint.body),
                (beam.middle.body, end.plank.body)
            );
            let section = joint.connection.beam();
            assert!((section.thickness - 0.25).abs() < 1e-6);
            assert!((0.75 * 0.075..=0.075).contains(&section.height));
        }
        assert!(world.remove_connection(near.seam));
        assert!(!beam.intact(&world));
        assert!(beam.lift_mass(&world).is_none());
        assert!(world.contains_joint(far.seam));
        assert!(world.remove_entity(near.plank.body.entity));
        assert!(!beam.splice(&pilot, &mut world, support, -1.));
    }
}

#[test]
fn a_blow_to_the_end_can_take_just_one_plank_off_the_beam() {
    let (mut world, support, pilot, beam) = bench(0., 0.);
    assert!(beam.splice(&pilot, &mut world, support, 1.));
    assert!(beam.splice(&pilot, &mut world, support, -1.));
    let [far, near] = beam.ends.unwrap();
    let tip = world.motion(far.plank.body).unwrap().position + Vec2::X * 0.24;
    assert!(world.apply_impulse_at_point(far.plank.body, Vec2::Y * 0.087, tip, true));
    world.step(DT);
    // This far-end impact bends the opposite seam over the pilot's boots.
    assert!(world.connection(near.seam).unwrap().failure.is_some());
    assert!(!world.contains_joint(near.seam));
    assert!(world.contains_joint(far.seam));
    assert!(beam.lift_mass(&world).is_none());
    assert!(world.contains_body(near.plank.body));
    assert!(!beam.splice(&pilot, &mut world, support, -1.));
}
