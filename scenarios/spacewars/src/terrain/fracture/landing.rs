//! A falling slab can send a second pulse through the planet. Keep it
//! separate from gun contacts, including the shell count and replay.
use super::*;
use engine_rapier::{
    terrain::{Landing, LooseTerrain},
    world::BodyId,
};

#[derive(Clone, Debug)]
pub struct Touchdown {
    pub tick: u64,
    pub contact: Landing,
    pub impact: Impact,
    pub failures: usize,
}

#[derive(Clone, Debug)]
pub struct Landings {
    pending: Option<(u64, Landing)>,
    pub wave: pulse::Wave,
    pub shatter: Option<Box<flexure::fault::shatter::Shatter>>,
    pub last: Option<Touchdown>,
    pub count: u32,
    /// Largest individual pulse into the ground in kJ.
    pub peak: f32,
    /// Contacts dropped after a field edit or loss of their entry cell.
    pub stale: u32,
    /// Cells turned into clods or fines by ground pulses.
    pub opened: usize,
    pub detached: f32,
    pub work: f32,
}

impl Landings {
    pub(crate) fn new(bed: MaterialId) -> Self {
        Self {
            pending: None,
            shatter: None,
            wave: pulse::Wave::new(bed),
            last: None,
            count: 0,
            peak: 0.,
            stale: 0,
            opened: 0,
            detached: 0.,
            work: 0.,
        }
    }

    pub(crate) fn source(&self) -> Option<BodyId> {
        self.pending.map(|(_, hit)| hit.body)
    }

    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    pub(crate) fn sample(
        &mut self,
        pool: &LooseTerrain,
        world: &PhysicsWorld,
        ground: BodyId,
        field: &Terrain,
    ) {
        // The 2 m/s threshold excludes resting loads and small settling
        // motions. Only this lab asks the ground to respond.
        self.pending = pool
            .strongest_landing(world, ground, 2.)
            .map(|hit| (field.revision(), hit));
    }

    pub(super) fn commit(&mut self, state: &mut SpacewarsState, dust: &mut Dust) {
        let Some((revision, contact)) = self.pending.take() else {
            return;
        };
        if state.terrain.planets[&0].field.revision() != revision {
            self.stale += 1;
            return;
        }
        // Equal rock on both sides. Give the struck rock half the
        // estimated loss. The solver already applied the collision impulse.
        let work = contact.loss * 0.5;
        let hit = Strike {
            source: contact.body.entity.value(),
            body: physics::planet_entity(0),
            local: contact.ground,
            work,
        };
        let mut impact = Impact {
            work,
            ..Default::default()
        };
        self.wave.frames.clear();
        self.wave.failures.clear();
        displace(state, dust, Some(&mut self.wave), hit, &mut impact);
        if self.wave.frames.is_empty() {
            self.stale += 1;
            return;
        }
        if let Some(blocks) = &mut self.shatter {
            blocks.strike(state, contact);
        }
        self.count += 1;
        self.work += work;
        self.peak = self.peak.max(work);
        self.opened += impact.coarse + impact.pulverized;
        self.detached += impact.detached_tonnes;
        self.last = Some(Touchdown {
            tick: (state.tick + 1).saturating_sub(siege::WARMUP),
            contact,
            impact,
            failures: self.wave.failures.len(),
        });
    }
}
