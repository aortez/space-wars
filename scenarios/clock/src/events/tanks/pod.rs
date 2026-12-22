//! The escape pod keeps its auxiliary engine until the hills withdraw.
//! Only a stranded pilot with a clear hatch can leave it behind.
use super::*;
use engine_rapier::{
    thruster,
    world::{ColliderId, ColliderMassProperties, ColliderRole, ColliderShape, ColliderSpec},
};

/// The pod's outline in the duel's units, around its body's origin: a flat
/// base and a domed top. The dome above the hinge's height is the hatch.
pub const POD: [Vec2; 7] = [
    Vec2::new(-0.48, -0.45),
    Vec2::new(0.48, -0.45),
    Vec2::new(0.48, 0.05),
    Vec2::new(0.34, 0.37),
    Vec2::new(0.0, 0.5),
    Vec2::new(-0.34, 0.37),
    Vec2::new(-0.48, 0.05),
];
/// The area inside [`POD`], in the duel's units.
const POD_AREA: f32 = 0.79;
/// The hatch's hinge, on the pod's outline.
pub const HINGE: Vec2 = POD[6];

/// The end of the lid swings past the side of the shell. A pilot who
/// has just climbed out can still be leaning against the open lid.
pub fn swung(p: Vec2, open: f32) -> Vec2 {
    HINGE + (p - HINGE).rotate_radians(1.9 * open)
}

pub const POD_JET: PhysicsId = PhysicsId::new(canonical::STRANDED_THRUSTER.start);

pub(super) fn shell(entity: PhysicsId, scale: f32) -> ColliderSpec {
    let mut shell = ColliderSpec::convex_polygon(
        ColliderId::new(entity, ColliderRole::PRIMARY, 0),
        POD.map(|corner| corner * scale).to_vec(),
    );
    shell.collision_groups = wreck::GROUPS;
    shell.friction = 0.6;
    shell.restitution = 0.0;
    // Its weight lies in its base, so it takes a steep landing to tip it
    // over, as a weighted toy's does.
    let mass = POD_AREA * scale * scale;
    shell.mass_properties = Some(ColliderMassProperties {
        center: Vec2::new(0.0, -0.3) * scale,
        mass,
        inertia: mass * 0.15 * scale * scale,
    });
    shell
}

/// The auxiliary jet sits at the weighted pod's center of mass. Both
/// halves inherit its translation and spin. Leave the jet behind through
/// the open hatch as the casing travels down with the hills.
pub(crate) fn release_thruster(
    world: &mut PhysicsWorld,
    pod: BodyId,
    scale: f32,
) -> Option<thruster::Thruster> {
    let mut shell = shell(pod.entity, scale);
    let lump = shell.mass_properties.as_mut()?;
    lump.mass -= thruster::MASS;
    lump.inertia -= thruster::INERTIA;
    let pose = world.motion(pod)?;
    let motion = BodyMotion {
        position: world.center_of_mass(pod)?,
        ..pose
    };
    // Project the engine's lowest outside corner along world up to
    // the open lip. On its side, or with the crew still in the way,
    // the pod takes the engine down with it.
    let (tilt, upright) = libm::sincosf(motion.angle);
    let rise = HINGE.y * scale - lump.center.y + thruster::HALF.y;
    let opening =
        motion.position + Vec2::Y.rotate_radians(motion.angle) * (rise * 0.5 - thruster::HALF.y);
    let room = HINGE.x.abs() * scale - thruster::HALF.x;
    let base = lump.center.y - POD[0].y * scale;
    let mut lid = POD[2..]
        .iter()
        .map(|p| swung(*p, 1.) * scale)
        .collect::<Vec<_>>();
    if base < thruster::HALF.y
        || upright <= 0.
        || rise * tilt.abs() > room * upright
        || lump.mass <= 0.
        || lump.inertia <= 0.
        || !world.current_cuboid_is_clear(
            opening,
            motion.angle,
            Vec2::new(HINGE.x.abs() * scale, rise * 0.5),
            CollisionGroups::ALL,
            &[pod.entity],
        )
        || !world.current_polygons_are_clear(
            pose.position,
            motion.angle,
            std::slice::from_ref(&lid),
            CollisionGroups::ALL,
            &[pod.entity],
        )
    {
        return None;
    }
    // Retain the base and both side walls. The hull for an intact pod
    // also spans the opening and would kick the jet out of the hatch.
    lid.extend(POD[..3].iter().map(|p| *p * scale));
    shell.shape = ColliderShape::Polyline { vertices: lid };
    let jet = thruster::Thruster::insert(world, POD_JET, motion)?;
    if !world.replace_colliders(pod, ColliderRole::PRIMARY, &[shell]) {
        world.remove_entity(POD_JET);
        return None;
    }
    world.refresh_mass_properties(pod);
    Some(jet)
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_rapier::world::{BodyRole, BodySpec, PhysicsWorldConfig};

    fn pod(angle: f32) -> (PhysicsWorld, BodyId) {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig::default());
        let id = PhysicsId::new(canonical::TANKS_SURVIVORS.start + 2);
        let body = BodyId::new(id, BodyRole::PRIMARY);
        assert!(world.insert_body(
            body,
            BodySpec {
                angle,
                ..Default::default()
            },
            &[shell(id, 1.)]
        ));
        (world, body)
    }

    #[test]
    fn the_two_parts_keep_the_mass_inertia_and_motion_of_the_pod() {
        let (mut world, body) = pod(0.2);
        assert!(world.set_velocity(body, Vec2::new(3., -1.), -0.7, true));
        let old = world.motion(body).unwrap();
        let center = world.center_of_mass(body).unwrap();
        let mass = world.body_mass(body).unwrap();
        let moment = world.dynamic_body_inertia(body).unwrap();
        let engine = release_thruster(&mut world, body, 1.).unwrap();
        let mass_of = |b| world.body_mass(b).unwrap();
        let inertia = |b| world.dynamic_body_inertia(b).unwrap();
        assert!((mass_of(body) + mass_of(engine.body()) - mass).abs() < 1e-6);
        assert!((inertia(body) + inertia(engine.body()) - moment).abs() < 1e-6);
        for b in [body, engine.body()] {
            assert!(world.center_of_mass(b).unwrap().distance_to(center) < 1e-6);
            let now = world.motion(b).unwrap();
            assert!((old.angle - now.angle).abs() < 1e-6);
            assert_eq!(now.linear_velocity, old.linear_velocity);
            assert_eq!(now.angular_velocity, old.angular_velocity);
        }
        assert!(release_thruster(&mut world, body, 1.).is_none());
    }

    #[test]
    fn a_tipped_pod_or_a_blocked_hatch_keeps_the_engine() {
        for (angle, obstacle) in [
            (1.2, None),
            (0., Some(Vec2::ZERO)),
            (0., Some(Vec2::new(-1., 0.46))),
        ] {
            let (mut world, body) = pod(angle);
            if let Some(position) = obstacle {
                let id = PhysicsId::new(1);
                assert!(world.insert_body(
                    BodyId::new(id, BodyRole::PRIMARY),
                    BodySpec {
                        position,
                        ..Default::default()
                    },
                    &[ColliderSpec::ball(
                        ColliderId::new(id, ColliderRole::PRIMARY, 0),
                        0.14
                    )]
                ));
            }
            let mass = world.body_mass(body);
            assert!(release_thruster(&mut world, body, 1.).is_none());
            assert_eq!(world.body_mass(body), mass);
            assert!(!world.contains_entity(POD_JET));
        }
    }
}
