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
    pub(crate) rotation: GrainRotation,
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
            rotation: GrainRotation::Standard,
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
            .strongest_landing_with_rotation(world, ground, 2., self.rotation)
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
        let first = state.terrain.next_fragment;
        let precomputed_shatter = if engine_core::parallel::enabled()
            && self.shatter.is_some()
            && contact.body.entity != physics::planet_entity(0)
            && let Some((pid, pfield, pentry, ppose, plifts, proom, phit, pwork)) =
                prepare_displace_wave(state, dust, hit.clone(), work)
            && let Some((sid, sfield, scell, spose, scenter, sburst, sopen)) = self
                .shatter
                .as_ref()
                .unwrap()
                .prepare_strike_input(state, contact)
        {
            let wave = &mut self.wave;
            let (prepared_shatter, prepared_displace) = engine_core::parallel::join(
                || {
                    flexure::fault::shatter::Shatter::run_strike_compute(
                        sid,
                        sfield,
                        scell,
                        contact.rock,
                        spose,
                        scenter,
                        sburst,
                        sopen,
                    )
                },
                || {
                    run_displace_wave(
                        pid,
                        pfield,
                        pentry,
                        ppose,
                        plifts,
                        proom,
                        phit,
                        pwork,
                        Some(wave),
                    )
                },
            );
            // Commit planet ground cut first in exact original sequential order.
            {
                #[cfg(feature = "ccd-diagnostics")]
                let _trace_displace = crate::step_diagnostics::Scope::new("release.displace");
                commit_displace(
                    state,
                    dust,
                    Some(&mut self.wave),
                    prepared_displace,
                    Some(contact),
                    &mut impact,
                );
            }
            Some(prepared_shatter)
        } else {
            displace(
                state,
                dust,
                Some(&mut self.wave),
                hit,
                Some(contact),
                &mut impact,
            );
            None
        };
        if self.wave.frames.is_empty() {
            self.stale += 1;
            return;
        }
        // Only new rigid terrain liberated by this ground wave counts.
        // The incoming body may also split during the other half of the hit.
        let tick = (state.tick + 1).saturating_sub(siege::WARMUP);
        if impact.detached_tonnes > 0.
            && let Some(report) = state
                .terrain
                .rockfall
                .as_mut()
                .and_then(|r| r.runout.as_mut())
        {
            report.entrain(
                tick,
                contact,
                impact.detached_tonnes,
                state.terrain.fragments.range(first..).map(|(&id, _)| id),
            );
        }
        if let Some(blocks) = &mut self.shatter {
            if let Some(prepared) = precomputed_shatter {
                blocks.commit_strike(state, contact, Some(prepared));
            } else {
                blocks.strike(state, contact);
            }
        }
        self.count += 1;
        self.work += work;
        self.peak = self.peak.max(work);
        self.opened += impact.coarse + impact.pulverized;
        self.detached += impact.detached_tonnes;
        self.last = Some(Touchdown {
            tick,
            contact,
            impact,
            failures: self.wave.failures.len(),
        });
    }
}
