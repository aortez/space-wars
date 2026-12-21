//! A beam whose owner models fracture by reducing the bending stiffness.
//! Shares the physical hinge with structural connections. Its owner tracks
//! the crack and pays for it with the elastic energy lost on softening.
use super::*;

#[derive(Clone, Debug)]
pub struct Flexure {
    id: JointId,
    handle: super::super::ImpulseJointHandle,
    ends: [BodyId; 2],
    stiffness: f32,
    damping: f32,
    remaining: f32,
    pull: Option<f32>,
}

#[derive(Clone, Copy, Debug)]
pub struct FlexureSample {
    pub root: Vec2,
    pub angle: f32,
    pub turn: f32,
    pub stiffness: f32,
    /// Energy in the two linear springs of a compliant anchor.
    pub linear_energy: f32,
    /// Constraint impulse in the root frame for the last solver substep.
    pub impulse: Vec2,
}

impl Flexure {
    /// Join the two bodies in their current pose. The rest angle remains
    /// fixed for the life of the hinge, even as its section gives way.
    pub fn insert(
        world: &mut PhysicsWorld,
        id: JointId,
        ends: [BodyId; 2],
        root: Vec2,
        axis: Vec2,
        material: Material,
        beam: Beam,
    ) -> Result<Self, ConnectionRejection> {
        let connection =
            Connection::new(material, beam).map_err(|_| ConnectionRejection::Geometry)?;
        world.join(
            id,
            ends[0],
            ends[1],
            root,
            axis,
            connection,
            Joining::Flexure,
        )?;
        Ok(Self::installed(world, id, ends, None))
    }

    /// Use the same three springs as PhysicsWorld::insert_anchor, with
    /// damage owned by the host. Several such joints can support one body
    /// without constraining the distance between the same bodies twice.
    pub fn insert_anchor(
        world: &mut PhysicsWorld,
        id: JointId,
        spec: AnchorSpec,
    ) -> Result<Self, ConnectionRejection> {
        let pull = anchor_stiffness(&spec.connection);
        world.join(
            id,
            spec.support,
            spec.body,
            spec.at,
            spec.axis,
            spec.connection,
            Joining::FlexibleAnchor,
        )?;
        Ok(Self::installed(
            world,
            id,
            [spec.support, spec.body],
            Some(pull),
        ))
    }

    fn installed(world: &PhysicsWorld, id: JointId, ends: [BodyId; 2], pull: Option<f32>) -> Self {
        let spring = world
            .impulse_joint(id)
            .unwrap()
            .data
            .motor(JointAxis::AngX)
            .unwrap();
        let handle = world.joints[world.joint_indices[&id]].handle;
        Self {
            id,
            handle,
            ends,
            stiffness: spring.stiffness,
            damping: spring.damping,
            remaining: 1.,
            pull,
        }
    }

    pub fn ends(&self) -> [BodyId; 2] {
        self.ends
    }

    pub fn sample(&self, world: &PhysicsWorld) -> Option<FlexureSample> {
        let i = *world.joint_indices.get(&self.id)?;
        let entry = world.joints.get(i)?;
        if self.handle != entry.handle
            || self.remaining <= 0.
            || self.ends != [entry.body_a, entry.body_b]
            || world.connections.contains_key(&self.id)
        {
            return None;
        }
        let joint = world.impulse_joint(self.id)?;
        let root = *world.raw.bodies[joint.body1()].position() * joint.data.local_frame1;
        let held =
            world.raw.bodies[joint.body2()].position().rotation * joint.data.local_frame2.rotation;
        let stiffness = joint.data.motor(JointAxis::AngX)?.stiffness;
        if stiffness != self.stiffness * self.remaining {
            return None;
        }
        let (impulse, linear_energy) = if let Some(pull) = self.pull {
            let k = pull * self.remaining;
            for axis in [JointAxis::LinX, JointAxis::LinY] {
                if joint.data.motor(axis)?.stiffness != k {
                    return None;
                }
            }
            let end = *world.raw.bodies[joint.body2()].position() * joint.data.local_frame2;
            let d = end.translation - root.translation;
            (anchor_impulses(joint), 0.5 * k * d.dot(d))
        } else {
            (hinge_impulses(joint, &world.raw.bodies), 0.)
        };
        let [axial, shear, _] = impulse;
        Some(FlexureSample {
            linear_energy,
            impulse: Vec2::new(axial, shear),
            root: super::super::from_rapier(root.translation),
            angle: root.rotation.angle(),
            turn: (root.rotation.inverse() * held).angle(),
            stiffness,
        })
    }

    /// Move the bearing to material cut out of its old body. Keep both
    /// joint frames fixed in world space, including the current deflection.
    /// Re-creating a fresh spring here would silently unload the beam.
    pub(crate) fn transfer_root(&mut self, world: &mut PhysicsWorld, root: BodyId) -> bool {
        if root == self.ends[1] || self.sample(world).is_none() {
            return false;
        }
        let Some(next) = world.body_handle(root) else {
            return false;
        };
        let old = world.impulse_joint(self.id).unwrap();
        let mut data = old.data;
        let frame = *world.raw.bodies[old.body1()].position() * data.local_frame1;
        data.local_frame1 = world.raw.bodies[next].position().inverse() * frame;
        // Both bodies, the original joint and its ownership have been validated.
        assert!(world.remove_joint(self.id));
        assert!(world.insert_raw_joint(self.id, root, self.ends[1], data));
        self.ends[0] = root;
        self.handle = world.joints[world.joint_indices[&self.id]].handle;
        true
    }

    /// Reduce the fraction of the original stiffness. Return the spring
    /// energy released at the actual bend. A zero fraction frees both ends.
    pub fn soften(&mut self, world: &mut PhysicsWorld, remaining: f32) -> Option<f32> {
        if !(0.0..=self.remaining).contains(&remaining) {
            return None;
        }
        let s = self.sample(world)?;
        if remaining == self.remaining {
            return Some(0.);
        }
        let k = self.stiffness * remaining;
        if remaining == 0. {
            world.remove_joint(self.id);
        } else {
            let joint = &mut world.impulse_joint_mut(self.id)?.data;
            if let Some(pull) = self.pull {
                for axis in [JointAxis::LinX, JointAxis::LinY] {
                    joint.set_motor_position(axis, 0., pull * remaining, 0.);
                }
            }
            joint.set_motor_position(JointAxis::AngX, 0., k, self.damping * remaining.sqrt());
        }
        let work = s.linear_energy * ((self.remaining - remaining) / self.remaining);
        self.remaining = remaining;
        Some(0.5 * (s.stiffness - k) * s.turn * s.turn + work)
    }
}
