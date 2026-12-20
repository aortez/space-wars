//! Resolve the two sides of a collision against their own moving fields.
//! The pair shares one energy budget and one capacity decision.
use super::*;
use engine_rapier::{
    terrain::{LooseTerrain, RockCollision, RockFace},
    world::BodyId,
};

#[derive(Clone, Debug)]
pub struct Collision {
    pub tick: u64,
    pub contact: RockCollision,
    pub sides: [Impact; 2],
    /// Centre of each entry cell in the planet frame before the cuts.
    pub entries: [Vec2; 2],
    pub angles: [f32; 2],
}
#[derive(Clone, Debug)]
pub struct Collisions {
    pending: Option<RockCollision>,
    pub waves: [pulse::Wave; 2],
    pub last: Option<Collision>,
    pub count: u32,
    pub peak: f32,
    pub work: f32,
    pub stale: u32,
    pub refused: u32,
    pub opened: usize,
    pub cracked: usize,
}

impl Collisions {
    pub(crate) fn new(bed: MaterialId) -> Self {
        Self {
            pending: None,
            waves: std::array::from_fn(|_| pulse::Wave::new(bed)),
            last: None,
            count: 0,
            peak: 0.,
            work: 0.,
            stale: 0,
            refused: 0,
            opened: 0,
            cracked: 0,
        }
    }
    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }
    pub(crate) fn sample(
        &mut self,
        pool: &mut LooseTerrain,
        world: &PhysicsWorld,
        used: Option<BodyId>,
    ) {
        self.pending = pool.sample_rock_collision(world, used, 2.);
    }
    pub(super) fn commit(&mut self, state: &mut SpacewarsState, dust: &mut Dust) {
        let Some(contact) = self.pending.take() else {
            return;
        };
        let [a, b] = contact.faces;
        let (Some(first), Some(second)) = (Target::find(state, a), Target::find(state, b)) else {
            self.stale += 1;
            return;
        };
        // Equal material impedance. Neither side can use the other's
        // unspent work. Leave an odd fine-grain slot in the pool.
        let work = 0.5 * contact.work;
        let room = dust.room().map(|n| n / 2);
        let mut impact = Collision {
            tick: (state.tick + 1).saturating_sub(siege::WARMUP),
            contact,
            sides: std::array::from_fn(|_| Impact {
                work,
                ..Default::default()
            }),
            entries: [first.entry, second.entry],
            angles: [first.angle, second.angle],
        };
        let [wa, wb] = &mut self.waves;
        let cuts = [first.plan(wa, work, room), second.plan(wb, work, room)];
        let mut pieces = 0;
        let mut clods = 0;
        let mut packets = 0;
        for cut in cuts.iter().flatten() {
            pieces += cut.plan.fragment_count();
            clods += cut.plan.grain_count();
            packets += cut.ejecta.fine_count() * PER_CELL;
        }
        if admit(state, pieces, clods, packets) {
            for (cut, r) in cuts.into_iter().zip(&mut impact.sides) {
                if let Some(cut) = cut {
                    cut.apply(state, dust, r);
                    debug_assert!(!r.refused);
                    self.opened += r.coarse + r.pulverized;
                    self.cracked += r.cracked;
                }
            }
        } else {
            self.refused += 1;
            for r in &mut impact.sides {
                r.refused = true;
            }
        }
        self.count += 1;
        self.work += contact.work;
        self.peak = self.peak.max(contact.work);
        self.last = Some(impact);
    }
}

struct Target<'a> {
    face: RockFace,
    field: &'a Terrain,
    cell: CellCoord,
    entry: Vec2,
    angle: f32,
}
impl<'a> Target<'a> {
    fn find(state: &'a SpacewarsState, face: RockFace) -> Option<Self> {
        let (field, geometry) = source(&state.terrain, face.body.entity)?;
        if field.revision() != face.revision {
            return None;
        }
        let c = face.local;
        let cell = geometry
            .contact_cell(field, c.position, c.normal)
            .or_else(|| corner_contact(field, geometry, c.position))?;
        let pose = state.physics.world.motion(face.body)?;
        let p = state.planets[0];
        let angle = pose.angle - p.wrapper_angle;
        let entry = GrainRotation::Wide.rotate(pose.position - p.position, -p.wrapper_angle)
            + GrainRotation::Wide.rotate(field.cell_center(cell), angle);
        Some(Self {
            face,
            field,
            cell,
            entry,
            angle,
        })
    }

    fn plan(self, wave: &mut pulse::Wave, work: f32, room: Option<usize>) -> Option<Cut> {
        let result = wave.solve(
            self.field,
            self.cell,
            self.face.local.normal,
            work,
            room,
            &mut [],
        );
        Cut::prepare(self.face.body.entity, self.field, result)
    }
}
