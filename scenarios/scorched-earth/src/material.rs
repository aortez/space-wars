use super::*;
use engine_rapier::terrain::{PreparedRelease, TerrainBodyMut};
#[cfg(test)]
use engine_rapier::world::weapon::Recipients;
use engine_terrain::{Brush, EditMode, TerrainEdit, TerrainError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct MaterialBalance {
    pub initial: u64,
    pub solid: u64,
    pub loose: u64,
    /// Unfired material in the two Valley stores, zero elsewhere.
    pub stored: u64,
}

/// The solid fields, loose pool and IDs of one physical terrain experiment.
/// The parent field always occupies slot zero, even after a complete cut.
pub(super) struct Ground<'a> {
    pub terrain: &'a mut Vec<TerrainFragment>,
    pub grass: Option<&'a mut grass::Trial>,
    pub loose: &'a mut LooseTerrain,
    pub next_id: &'a mut u64,
    pub ids_end: u64,
}

pub(super) enum Refusal {
    Grains(engine_rapier::terrain::ReleaseCapacity),
    Fragments,
    Ids,
}

impl Ground<'_> {
    pub fn commit(
        &mut self,
        physics: &mut PhysicsWorld,
        plans: Vec<(usize, PreparedRelease)>,
    ) -> Result<(), Refusal> {
        if plans.is_empty() || self.terrain.is_empty() {
            return Ok(());
        }
        let ground = self.terrain[0].id;
        let mut grains = 0;
        let mut fragments = 0;
        let mut emptied = 0;
        for (index, plan) in &plans {
            grains += plan.grain_count();
            fragments += plan.fragment_count();
            emptied += usize::from(self.terrain[*index].id != ground && plan.source_empty());
        }
        // Admit the whole material transfer before touching any field or ID.
        // The caller still applies the impact to existing bodies if it cannot fit.
        let capacity = self.loose.release_capacity(grains);
        if !capacity.fits() {
            return Err(Refusal::Grains(capacity));
        }
        if self.terrain.len() - 1 - emptied + fragments > MAX_TERRAIN_FRAGMENTS {
            return Err(Refusal::Fragments);
        }
        let mut new_fragments = Vec::new();
        for (index, plan) in plans {
            let body = &mut self.terrain[index];
            let commit = self
                .loose
                .commit(
                    physics,
                    TerrainBodyMut {
                        terrain: &mut body.terrain,
                        geometry: &mut body.geometry,
                        assembly: &mut body.assembly,
                    },
                    plan,
                    self.next_id,
                )
                .expect("pre-admitted material transfer");
            if let Some(plants) = &mut self.grass {
                plants.release(physics, body.id, &commit, self.loose);
            }
            body.hash = body.terrain.hash();
            body.edited_chunks = commit.dirty_chunks;
            new_fragments.extend(commit.fragments);
        }
        self.terrain.retain(|body| {
            if body.id != ground && body.geometry.shape_count() == 0 {
                physics.remove_entity(body.id);
                false
            } else {
                true
            }
        });
        self.terrain.extend(new_fragments);
        self.reconcile_grass(physics);
        Ok(())
    }

    pub fn settle(
        &mut self,
        physics: &mut PhysicsWorld,
        gravity: impl FnMut(BodyId, Vec2) -> Vec2,
    ) {
        let commits = self
            .loose
            .settle_with_handoff(
                physics,
                self.terrain.iter_mut().map(|body| TerrainBodyMut {
                    terrain: &mut body.terrain,
                    geometry: &mut body.geometry,
                    assembly: &mut body.assembly,
                }),
                gravity,
                DT,
                |world, commit, terrain| {
                    if let Some(plants) = &mut self.grass {
                        plants.deposit(world, commit, terrain);
                    }
                },
            )
            .expect("valid shared deposition");
        if commits.is_empty() {
            return;
        }
        for commit in commits {
            let body = self
                .terrain
                .iter_mut()
                .find(|b| b.assembly.body() == commit.body)
                .unwrap();
            body.hash = body.terrain.hash();
            body.edited_chunks = commit.dirty_chunks;
        }
        self.reconcile_grass(physics);
    }

    fn reconcile_grass(&mut self, physics: &mut PhysicsWorld) {
        if let Some(plants) = &mut self.grass {
            if let Some(grove) = &mut plants.grove {
                grove.check_support(physics, self.terrain, self.loose);
            }
            plants.reconcile(grass::Land {
                world: physics,
                fields: self.terrain,
                loose: self.loose,
            });
        }
    }
}

impl Duel {
    /// Development capture, outside simulation timing. No scenario state changes.
    pub fn capture_packing(
        &mut self,
        physics: &mut PhysicsWorld,
    ) -> Result<Vec<engine_rapier::terrain::PackingSnapshot>, TerrainError> {
        self.loose.capture_packing(
            physics,
            self.terrain.iter_mut().map(|body| TerrainBodyMut {
                terrain: &mut body.terrain,
                geometry: &mut body.geometry,
                assembly: &mut body.assembly,
            }),
        )
    }

    fn release_material(&mut self, physics: &mut PhysicsWorld, point: Vec2) -> bool {
        if !self.material_ids_available() {
            self.rejected_blasts += 1;
            return false;
        }
        let mut plans = Vec::new();
        for (index, body) in self.terrain.iter().enumerate() {
            let motion = self.motion(physics, body.assembly.body()).unwrap();
            let Some(center) = body.terrain.local_to_cell(
                ((point - motion.position) * self.placement.scale).rotate_radians(-motion.angle),
            ) else {
                continue;
            };
            let brush = Brush::Circle {
                center,
                radius: (BLAST_RADIUS * self.placement.scale / body.terrain.cell_size()).round()
                    as u32,
            };
            if body
                .terrain
                .brush_cells(brush)
                .expect("bounded blast")
                .next()
                .is_none()
            {
                continue;
            }
            let plan = PreparedRelease::new(
                &body.terrain,
                &[TerrainEdit {
                    brush,
                    mode: EditMode::Remove,
                }],
            )
            .expect("valid release plan");
            plans.push((index, plan));
        }
        self.commit_releases(physics, plans)
    }

    pub(super) fn commit_releases(
        &mut self,
        physics: &mut PhysicsWorld,
        plans: Vec<(usize, PreparedRelease)>,
    ) -> bool {
        let result = self.materials().0.commit(physics, plans);
        self.record_release(result)
    }

    pub(super) fn materials(&mut self) -> (Ground<'_>, Option<&mut response::Trial>) {
        (
            Ground {
                grass: self.grass.as_deref_mut(),
                terrain: &mut self.terrain,
                loose: &mut self.loose,
                next_id: &mut self.next_id,
                ids_end: self.placement.material_ids_end(),
            },
            self.response.as_deref_mut(),
        )
    }

    pub(super) fn record_release(&mut self, result: Result<(), Refusal>) -> bool {
        if let Err(reason) = result {
            if let Refusal::Grains(capacity) = reason {
                self.last_capacity_rejection = Some(capacity);
            }
            self.rejected_blasts += 1;
            self.status =
                "Dirt capacity reached; ground retained. Loose dirt and tanks still react.";
            return false;
        }
        self.status = "Impact: displaced dirt falls, piles up and returns to the ground.";
        true
    }

    /// Digs a crater at `point` (native units) and pushes loose dirt and
    /// detached terrain fragments outward from `world_point`.
    pub(super) fn crater(&mut self, physics: &mut PhysicsWorld, point: Vec2, world_point: Vec2) {
        self.impacts += 1;
        self.flashes.push((point, self.tick));
        // A trial spends the work intercepted at the actual stop. A second
        // circular cut or a blanket impulse would spend the same burst twice.
        if let Some(trial) = &mut self.response {
            trial.last = ResponseReport::default();
            return;
        }
        self.release_material(physics, point);
        // A refused crater retains its cells, but cannot shield existing dirt.
        // Apply once after admission so newly released bodies share the impulse.
        let bodies: Vec<_> = self
            .loose
            .iter()
            .map(|g| g.body())
            .chain(
                self.terrain
                    .iter()
                    .filter(|b| b.id != self.placement.ground())
                    .map(|b| b.assembly.body()),
            )
            .collect();
        self.placement
            .debris_impulse(world_point)
            .apply(physics, bodies);
    }

    #[cfg(test)]
    pub(super) fn detonate_at(
        &mut self,
        physics: &mut PhysicsWorld,
        recipients: &mut impl Recipients,
        point: Vec2,
        owner: Option<usize>,
        dig: bool,
        push: bool,
    ) -> armor::ShotSummary {
        let world_point = self.placement.point_to_world(point);
        if dig {
            self.crater(physics, point, world_point);
        }
        let scale = self.placement.scale;
        let entity = PhysicsId::new(self.placement.ids.start + 20 + MAX_SHELLS as u64);
        let body = BodyId::new(entity, BodyRole::PRIMARY);
        let mut collider = ColliderSpec::ball(
            ColliderId::new(entity, ColliderRole::PRIMARY, 0),
            cannon::ROUND_RADIUS * scale,
        );
        collider.density = cannon::ROUND_MASS
            / (std::f32::consts::PI * cannon::ROUND_RADIUS * cannon::ROUND_RADIUS);
        collider.collision_groups = host::SHELL_BODY;
        collider.solver_groups = host::ROUND_SOLVER;
        assert!(physics.insert_body(
            body,
            BodySpec {
                kind: BodyKind::Dynamic,
                position: world_point,
                can_sleep: false,
                ..Default::default()
            },
            &[collider],
        ));
        let owner_entity = owner.map(|slot| self.tanks[slot].body.entity.value());
        let mut weapons = Weapons::new();
        weapons
            .launch(
                physics,
                armor::shot_spec(0, owner_entity, body, scale, 1, push),
            )
            .expect("valid charge");
        let tank_circles = self.tank_circles(physics);
        let entities = self.tanks.map(|tank| tank.body.entity);
        let live_entities =
            std::array::from_fn(|slot| self.retired[slot].is_none().then_some(entities[slot]));
        let mut duel_recipients = armor::DuelRecipients::new(
            &mut self.tanks,
            live_entities,
            tank_circles,
            scale,
            &mut self.host_keys,
            recipients,
        );
        weapons
            .detonate(physics, 0, &mut duel_recipients)
            .expect("detonate charge");
        let host_unmodeled = duel_recipients.into_host_unmodeled();
        let events = weapons.take_events();
        armor::summarize_events(&events, scale, &host_unmodeled)
            .remove(&0)
            .unwrap_or_default()
    }

    #[cfg(test)]
    pub(super) fn explode(&mut self, physics: &mut PhysicsWorld, point: Vec2) {
        self.explode_from(physics, point, None);
    }

    /// A burst at `point` without a shell, such as a scripted charge: its
    /// payload alone. A bot hears of damage when `owner` is the other tank.
    #[cfg(test)]
    pub(super) fn explode_from(
        &mut self,
        physics: &mut PhysicsWorld,
        point: Vec2,
        owner: Option<usize>,
    ) {
        let before = self.tanks.map(|tank| tank.health);
        let mut recipients = armor::NoRecipients;
        self.detonate_at(physics, &mut recipients, point, owner, true, true);
        let damage = std::array::from_fn(|slot| before[slot] - self.tanks[slot].health);
        self.notify_hits_damage(owner, damage);
    }

    pub fn slumping_diagnostics(&self) -> engine_rapier::terrain::SlumpingDiagnostics {
        self.loose.slumping_diagnostics()
    }

    pub fn cohesion_diagnostics(&self) -> engine_rapier::terrain::CohesionDiagnostics {
        self.loose.cohesion_diagnostics()
    }

    pub fn impact_diagnostics(&self) -> engine_rapier::terrain::ImpactFractureDiagnostics {
        self.loose.impact_diagnostics()
    }

    pub(super) fn fracture_impacts(&mut self, physics: &mut PhysicsWorld) {
        if self.terrain.is_empty() || !self.material_ids_available() {
            return;
        }
        if self.loose.config().impact_fracture.is_none() {
            return;
        }
        let capacity = MAX_TERRAIN_FRAGMENTS.saturating_sub(self.terrain.len() - 1);
        let commit = self
            .loose
            .fracture_impacts(
                physics,
                self.terrain.iter_mut().map(|body| TerrainBodyMut {
                    terrain: &mut body.terrain,
                    geometry: &mut body.geometry,
                    assembly: &mut body.assembly,
                }),
                &mut self.next_id,
                capacity,
            )
            .expect("valid shared impact fracture");
        if let Some(commit) = commit {
            self.register_yield(physics, commit);
        }
    }

    /// A falling host body chips only as much rock as the ground absorbed.
    /// Keep shell queries on the solved geometry. If a shell already edited
    /// this field or the whole transfer will not fit, discard the hit.
    pub(super) fn chip_ground(
        &mut self,
        physics: &mut PhysicsWorld,
        hit: armor::contacts::GroundImpact,
    ) {
        use engine_rapier::terrain::{ImpactFractureConfig, SlumpCommit};
        let scale = self.placement.scale;
        if self.terrain.is_empty() || !self.material_ids_available() {
            return;
        }
        let capacity = MAX_TERRAIN_FRAGMENTS.saturating_sub(self.terrain.len() - 1);
        let ground = self.placement.ground();
        let field = self
            .terrain
            .iter_mut()
            .find(|field| field.id == ground)
            .unwrap();
        if field.terrain.revision() != hit.revision {
            return;
        }
        let cell = field.terrain.cell_size() / scale;
        let cost = engine_material::ROCK.toughness
            * cell
            * cell
            * engine_rapier::tank::ARMOR_SECTION.thickness;
        let mut config = ImpactFractureConfig::default();
        config.max_cells = config.max_cells.min((hit.work / cost) as usize);
        if config.max_cells == 0 {
            return;
        }
        let Ok(plan) =
            PreparedRelease::impact_patch(&field.terrain, hit.contact, hit.speed, config)
        else {
            return;
        };
        if plan.grain_count() == 0
            || !self.loose.can_admit(plan.grain_count())
            || plan.fragment_count() > capacity
        {
            return;
        }
        let body = field.assembly.body();
        let release = self
            .loose
            .commit(
                physics,
                TerrainBodyMut {
                    terrain: &mut field.terrain,
                    geometry: &mut field.geometry,
                    assembly: &mut field.assembly,
                },
                plan,
                &mut self.next_id,
            )
            .expect("pre-admitted ground impact");
        self.register_yield(physics, SlumpCommit { body, release });
    }

    pub(super) fn fracture_banks(&mut self, physics: &mut PhysicsWorld) {
        if self.terrain.is_empty() || !self.material_ids_available() {
            return;
        }
        if self.loose.config().cohesion.is_none() {
            return;
        }
        let capacity = MAX_TERRAIN_FRAGMENTS.saturating_sub(self.terrain.len() - 1);
        let commit = self
            .loose
            .fracture_banks(
                physics,
                self.terrain.iter_mut().map(|body| TerrainBodyMut {
                    terrain: &mut body.terrain,
                    geometry: &mut body.geometry,
                    assembly: &mut body.assembly,
                }),
                |_, _| Vec2::new(0.0, -GRAVITY * self.placement.scale),
                &mut self.next_id,
                capacity,
                DT,
            )
            .expect("valid shared bank failure");
        if let Some(commit) = commit {
            self.register_yield(physics, commit);
        }
    }

    pub(super) fn slump(&mut self, physics: &mut PhysicsWorld) {
        if self.terrain.is_empty() || !self.material_ids_available() {
            return;
        }
        let capacity = MAX_TERRAIN_FRAGMENTS.saturating_sub(self.terrain.len() - 1);
        let commit = self
            .loose
            .slump(
                physics,
                self.terrain.iter_mut().map(|body| TerrainBodyMut {
                    terrain: &mut body.terrain,
                    geometry: &mut body.geometry,
                    assembly: &mut body.assembly,
                }),
                |_, _| Vec2::new(0.0, -GRAVITY * self.placement.scale),
                &mut self.next_id,
                capacity,
                DT,
            )
            .expect("valid shared slumping");
        if let Some(commit) = commit {
            self.register_yield(physics, commit);
        }
    }

    fn register_yield(
        &mut self,
        physics: &mut PhysicsWorld,
        commit: engine_rapier::terrain::SlumpCommit,
    ) {
        let body = self
            .terrain
            .iter_mut()
            .find(|b| b.assembly.body() == commit.body)
            .unwrap();
        if let Some(plants) = &mut self.grass {
            plants.release(physics, body.id, &commit.release, &self.loose);
        }
        body.hash = body.terrain.hash();
        body.edited_chunks = commit.release.dirty_chunks;
        self.terrain.retain(|body| {
            if body.id != self.placement.ground() && body.geometry.shape_count() == 0 {
                physics.remove_entity(body.id);
                false
            } else {
                true
            }
        });
        self.terrain.extend(commit.release.fragments);
        self.materials().0.reconcile_grass(physics);
    }

    pub(super) fn settle(&mut self, physics: &mut PhysicsWorld) {
        if let Some(site) = self.arena() {
            self.materials().0.settle(physics, |_, p| site.gravity(p));
            return;
        }
        let down = Vec2::new(0.0, -GRAVITY * self.placement.scale);
        self.materials().0.settle(physics, |_, _| down);
    }

    /// Kept outside timed simulation steps. Offscreen dirt remains conserved.
    pub fn audit(&self, physics: &PhysicsWorld) -> Result<MaterialBalance, TerrainError> {
        self.loose.audit(physics)?;
        if let Some(trial) = &self.response {
            trial.dust.audit(physics, &self.terrain[0].terrain)?;
            self.audit_seam()?;
        }
        let mut solid = 0;
        for body in &self.terrain {
            if !body.geometry.is_current(&body.terrain) || body.hash != body.terrain.hash() {
                return Err(TerrainError("stale terrain geometry"));
            }
            solid += body
                .terrain
                .cells()
                .iter()
                .filter(|c| c.material != MaterialId::VOID)
                .count() as u64;
        }
        for body in self.body_ids() {
            let m = physics
                .motion(body)
                .ok_or(TerrainError("missing owned body"))?;
            if !m.position.x.is_finite()
                || !m.position.y.is_finite()
                || !m.angle.is_finite()
                || !m.linear_velocity.x.is_finite()
                || !m.linear_velocity.y.is_finite()
                || !m.angular_velocity.is_finite()
            {
                return Err(TerrainError("nonfinite motion"));
            }
        }
        if let Some(guns) = self.lasers() {
            for gun in guns {
                gun.audit()?;
            }
        }
        if let Some(water) = self.flood_report() {
            water.audit()?;
            self.audit_sediment()?;
        }
        let balance = MaterialBalance {
            initial: self.initial_cells,
            stored: self.stored_cells(),
            solid,
            loose: self.loose_cells() as u64,
        };
        if balance.solid + balance.loose + balance.stored != balance.initial {
            return Err(TerrainError("material conservation failed"));
        }
        Ok(balance)
    }
}

impl ScorchedState {
    pub fn capture_packing(
        &mut self,
    ) -> Result<Vec<engine_rapier::terrain::PackingSnapshot>, TerrainError> {
        self.duel.capture_packing(&mut self.physics)
    }

    #[cfg(test)]
    pub(super) fn explode(&mut self, point: Vec2) {
        self.duel.explode(&mut self.physics, point)
    }
    #[cfg(test)]
    pub(super) fn explode_from(&mut self, point: Vec2, owner: Option<usize>) {
        self.duel.explode_from(&mut self.physics, point, owner)
    }

    pub fn audit(&self) -> Result<MaterialBalance, TerrainError> {
        self.duel.audit(&self.physics)
    }
}
