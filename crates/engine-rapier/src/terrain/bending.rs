//! Brittle bending in half-metre terrain. Each joint joins two pieces
//! of the same rock. Its spring and the material on its faces can both
//! weaken. Only the spring's lost energy is reported as bending work.
use super::Vec2;
use crate::world::{BodyId, ConnectionRejection, Flexure, FlexureSample, JointId, PhysicsWorld};
use engine_material::{Beam, Material, ROCK};

/// Experimental properties of a section. Separating a face costs energy
/// per unit area, distinct from the work to pulverize a volume of rock.
#[derive(Clone, Copy, Debug)]
pub struct Stone {
    stiffness: f32,
    fracture_kj_m2: f32,
    speed_m_s: f32,
}

impl Stone {
    pub const SANDSTONE: Self = Self::new(1.1e6, 16., 1.6);
    pub const CLAY: Self = Self::new(2.0e5, 7., 1.1);
    pub const BEDROCK: Self = Self::new(5.0e6, 105., 3.0);

    const fn new(stiffness: f32, fracture_kj_m2: f32, speed_m_s: f32) -> Self {
        Self {
            stiffness,
            fracture_kj_m2,
            speed_m_s,
        }
    }
}

#[derive(Clone, Debug)]
pub struct RockJoint {
    link: Flexure,
    stone: Stone,
    beam: Beam,
    integrity: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Bend {
    /// Measured immediately before any softening in this step.
    pub sample: FlexureSample,
    pub load: f32,
    pub propagated: bool,
    pub integrity: f32,
    pub work_kj: f32,
}

impl RockJoint {
    pub fn insert(
        world: &mut PhysicsWorld,
        id: JointId,
        ends: [BodyId; 2],
        root: Vec2,
        axis: Vec2,
        stone: Stone,
        beam: Beam,
    ) -> Result<Self, ConnectionRejection> {
        let material = Material {
            stiffness: stone.stiffness,
            ..ROCK
        };
        let link = Flexure::insert(world, id, ends, root, axis, material, beam)?;
        Ok(Self {
            link,
            stone,
            beam,
            integrity: 1.,
        })
    }

    pub fn ends(&self) -> [BodyId; 2] {
        self.link.ends()
    }

    /// Move the bearing with a newly separated section without healing
    /// damage or changing the rest angle of the existing joint.
    pub fn transfer_root(&mut self, world: &mut PhysicsWorld, root: BodyId) -> bool {
        self.link.transfer_root(world, root)
    }

    /// Sample once per physics step. A cut shrinks the effective height
    /// shared by both faces. Bending can then propagate a crack through
    /// the depth of the slab even when no more material is being removed.
    /// A missing joint (for example, a consumed body) has no stored work.
    pub fn advance(
        &mut self,
        world: &mut PhysicsWorld,
        dt: f32,
        face_height: impl FnOnce([BodyId; 2]) -> f32,
    ) -> Option<Bend> {
        let sample = self.link.sample(world)?;
        let area = self.beam.height * self.beam.thickness;
        let energy = 0.5 * sample.stiffness * sample.turn * sample.turn;
        let load = energy / (self.integrity * area * self.stone.fracture_kj_m2);
        let height = face_height(self.ends());
        let limit = (height / self.beam.height).powi(3);
        let advance = (load - 1.).max(0.) * self.stone.speed_m_s * dt / self.beam.thickness;
        let intact = self.integrity.min(limit);
        let integrity = (intact - advance).max(0.);
        let work_kj = if integrity == self.integrity {
            0.
        } else {
            self.link.soften(world, integrity)?
        };
        self.integrity = integrity;
        Some(Bend {
            sample,
            load,
            propagated: integrity < intact,
            integrity,
            work_kj,
        })
    }
}
