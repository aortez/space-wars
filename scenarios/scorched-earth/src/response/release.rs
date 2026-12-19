use super::*;
use engine_material::ROCK;
use engine_rapier::{
    terrain::{GrainSeed, MaterialEdit, PreparedRelease},
    world::{ContactPoint, weapon::ShotContact},
};

/// Only the standalone trial adds dirt to the blast geometry. A round
/// exchanges momentum with the fines directly through the physics solver.
pub(crate) struct Surfaces<'a> {
    pub terrain: &'a [TerrainFragment],
    pub loose: &'a LooseTerrain,
    pub trial: &'a Trial,
}

impl Surfaces<'_> {
    pub fn contact(&self, body: BodyId) -> ShotContact {
        if self.trial.dust.contains(body.entity) {
            ShotContact::Pass
        } else if self.terrain.iter().any(|f| f.assembly.body() == body)
            || self.loose.iter().any(|g| g.body() == body)
        {
            ShotContact::Surface {
                radius: CELL_SIZE * 0.5,
                thickness: pulse::DEPTH,
            }
        } else {
            ShotContact::Stop
        }
    }
}

struct Surface {
    body: BodyId,
    point: Vec2,
    normal: Vec2,
}

impl Surface {
    /// A free piece without a broken bond can recoil as a whole.
    fn recoil(&self, physics: &mut PhysicsWorld, work: f32) -> f32 {
        let mass = physics.body_mass(self.body).unwrap();
        let energy = work * (1. - ROCK.damping);
        let delta = -self.normal * (2. * energy / mass).sqrt();
        physics.apply_velocity_delta(self.body, delta, true);
        energy
    }
}

impl Duel {
    pub(crate) fn displace(
        &mut self,
        physics: &mut PhysicsWorld,
        body: BodyId,
        contact: ContactPoint,
        work: f32,
    ) {
        // Another shot in the same step may have broken up the struck piece.
        if physics.motion(body).is_none() {
            return;
        }
        let hit = Surface {
            body,
            point: contact.position,
            normal: contact.normal,
        };
        let mut report = ResponseReport {
            work,
            ..Default::default()
        };
        if work.is_finite() && work > 0. {
            if let Some(index) = self
                .terrain
                .iter()
                .position(|f| f.assembly.body() == hit.body)
            {
                let motion = physics.motion(hit.body).unwrap();
                let contact = ContactPoint {
                    position: (hit.point - motion.position).rotate_radians(-motion.angle),
                    normal: hit.normal.rotate_radians(-motion.angle),
                };
                self.apply_pulse(physics, index, contact, &mut report);
                if report.fracture == 0.
                    && report.kinetic == 0.
                    && !report.refused
                    && hit.body.entity != self.placement.ground()
                {
                    report.kinetic = hit.recoil(physics, work);
                }
            } else {
                if let Some((index, contact, share)) = self.supporting_field(physics, &hit) {
                    report.transmitted = work * share;
                    report.work = report.transmitted;
                    self.apply_pulse(physics, index, contact, &mut report);
                    report.work = work;
                }
                report.kinetic += hit.recoil(physics, work - report.transmitted);
            }
        }
        self.response.as_mut().unwrap().last = report;
    }

    /// A jammed clod can transmit compression to the bank. Follow one
    /// load path, projected onto the best aligned contact at each clod,
    /// damping it as in the pulse. Never add together competing paths,
    /// jump a gap or pass through the tank. Stop after four contacts.
    fn supporting_field(
        &self,
        world: &PhysicsWorld,
        hit: &Surface,
    ) -> Option<(usize, ContactPoint, f32)> {
        if !self.response.as_ref()?.dust.totals.enabled {
            return None;
        }
        let mut body = hit.body;
        let mut normal = hit.normal;
        let mut share = 1.;
        let mut seen = Vec::new();
        for _ in 0..4 {
            let grain = self.loose.iter().find(|g| g.body() == body)?;
            seen.push(body.entity);
            let (alignment, c) = world
                .surface_contacts(grain.collider())
                .filter(|c| c.separation <= 0. && !seen.contains(&c.collider.entity))
                .map(|c| (normal.dot(c.normal), c))
                .filter(|(a, _)| *a > 0.)
                .max_by(|a, b| a.0.total_cmp(&b.0).then(a.1.collider.cmp(&b.1.collider)))?;
            normal = c.normal;
            share *= alignment.min(1.).powi(2) * (1. - ROCK.damping).sqrt();
            body = world.collider_body(c.collider)?;
            if let Some(index) = self.terrain.iter().position(|f| f.assembly.body() == body) {
                return Some((index, c.local_surface, share));
            }
        }
        None
    }

    /// Apply only the fresh work charged to this falling body. Its
    /// collision response is already in the solver's post-impact motion.
    /// A simultaneous shell may have changed or removed the contact.
    pub(crate) fn land_fragment(
        &mut self,
        physics: &mut PhysicsWorld,
        target: PhysicsId,
        impact: armor::contacts::GroundImpact,
    ) {
        let Some(index) = self
            .terrain
            .iter()
            .position(|f| f.id == target && f.terrain.revision() == impact.revision)
        else {
            return;
        };
        let mut report = ResponseReport {
            work: impact.work,
            ..Default::default()
        };
        self.apply_pulse(physics, index, impact.contact, &mut report);
        let totals = &mut self.response.as_mut().unwrap().dust.totals;
        totals.landing_cells += report.released as u64;
        totals.landing_fines += report.pulverized as u64;
    }

    fn apply_pulse(
        &mut self,
        physics: &mut PhysicsWorld,
        index: usize,
        contact: ContactPoint,
        report: &mut ResponseReport,
    ) {
        let source = &self.terrain[index];
        let body = source.assembly.body();
        let motion = physics.motion(body).unwrap();
        let normal = contact.normal;
        let Some(entry) = source
            .geometry
            .contact_cell(&source.terrain, contact.position, normal)
        else {
            return;
        };
        let dust = &self.response.as_ref().unwrap().dust;
        let mut lifts = dust.supported(physics, source);
        let result = pulse::solve(
            &source.terrain,
            entry,
            normal,
            report.work,
            dust.room(),
            &mut lifts,
        );
        if result.edits.is_empty() {
            for lift in lifts {
                lift.apply(physics, motion.angle, report);
            }
            return;
        }
        // Reserve the subcell samples and retain the source's original
        // material, durability and pose before a cut can empty its parent.
        let center = physics.center_of_mass(body).unwrap();
        let fine: Vec<_> = result
            .kicks
            .iter()
            .filter(|k| k.fine)
            .map(|kick| {
                (
                    GrainSeed {
                        cell: source.terrain.cell(kick.cell).unwrap(),
                        cell_size: CELL_SIZE,
                        parent_offset: source.terrain.cell_center(kick.cell),
                    },
                    kick.velocity,
                )
            })
            .collect();
        let mut edits: Vec<_> = result
            .edits
            .iter()
            .copied()
            .map(MaterialEdit::Release)
            .collect();
        // These cells transfer directly to the fine pool. The ordinary
        // loose pool must never create a second, full-size copy.
        for kick in result.kicks.iter().filter(|k| k.fine) {
            edits[kick.edit] = MaterialEdit::Discard(result.edits[kick.edit]);
        }
        let plan = PreparedRelease::from_edits(&source.terrain, edits).expect("local edits");
        let released = result.kicks.len();
        assert_eq!(plan.discarded_cells() as usize, fine.len());
        assert_eq!(plan.grain_count() + fine.len(), released);
        let before = self.loose.len();
        let detached = plan.fragment_count();
        let needed = detached + plan.grain_count() + fine.len() * dust::PER_CELL;
        if !self.material_ids_available()
            || self.next_id.checked_add(needed as u64).is_none_or(|end| {
                end > self.placement.ids.end
                    || (self.next_id..end).any(|id| physics.contains_entity(PhysicsId::new(id)))
            })
        {
            self.rejected_blasts += 1;
            report.refused = true;
            return;
        }
        if !self.commit_releases(physics, vec![(index, plan)]) {
            report.refused = true;
            return;
        }
        report.cracked = result.edits.len() - released;
        report.released = released;
        report.detached = detached;
        for piece in self.terrain.iter().rev().take(detached) {
            report.detached_tonnes += physics.body_mass(piece.assembly.body()).unwrap();
        }
        report.fracture = result.fracture;
        for lift in lifts {
            lift.apply(physics, motion.angle, report);
        }
        // Single-cell edits release grains in edit order. Commit gave them
        // the translation and spin of their parent. Add only the local kick.
        for (grain, kick) in self
            .loose
            .iter()
            .skip(before)
            .zip(result.kicks.iter().filter(|k| !k.fine))
        {
            let body = grain.body();
            let delta = kick.velocity.rotate_radians(motion.angle);
            report.kinetic += 0.5 * physics.body_mass(body).unwrap() * delta.length_squared();
            physics.apply_velocity_delta(body, delta, true);
        }
        report.pulverized = fine.len();
        let dust = &mut self.response.as_mut().unwrap().dust;
        if index == 0 {
            dust.deposits.retain(|&(x, y)| {
                self.terrain[0]
                    .terrain
                    .cell(engine_terrain::CellCoord::new(x, y))
                    .is_some_and(|c| c.material == DIRT)
            });
        }
        dust.totals.kept_coarse += result.limited as u64;
        for (seed, velocity) in fine {
            report.kinetic +=
                dust.scatter(physics, &mut self.next_id, motion, center, seed, velocity);
        }
    }
}
