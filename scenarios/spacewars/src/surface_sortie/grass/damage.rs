//! One material record per tissue. Live blades, exposed clippings and cushions
//! enter weapon queries. A cover can transmit a real compressive load.
use super::*;
use engine_material::{
    Part, Region, SOFT_TISSUE, Section, SustainedLoad, Target, TissueIntegrity, TissueMaterial,
    TissueTable, footprint_overlaps, patch_width_from_radii,
};
use engine_rapier::world::{
    PhysicsWorld,
    loading::{ContactSource, charges::SupportCharge},
    weapon::{Reachable, Recipient, WeaponEvent},
};
use std::cell::Cell;

// A tuft occupies only a thin slice of a beam or blast. Its material is
// sparse within the query disk. Neither dimension affects collision.
const SECTION: Section = Section::new(0.01, 0.1);
const TABLE: TissueTable = TissueTable {
    identity: 0x4752_4153_534d_0001,
    roles: [TissueMaterial {
        material: SOFT_TISSUE,
        volume_per_size: 0.0005,
    }; 5],
};
// Above Spacewars' body namespaces. Never recycle a key while a shell flies.
const TISSUE: u64 = 1 << 63;
const CONTACT_BUDGET: usize = 512;
const VISIBILITY_BUDGET: usize = 65_536;

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct GrassDamage {
    /// Totals since planting. Work is in tonne m²/s².
    pub failures: u64,
    pub loss: plants::Resources,
    pub laser_work: f64,
    pub projectile_work: f64,
    pub blast_work: f64,
    pub crush_work: f64,
    pub presses: u64,
    /// Steady vehicle supports sampled, including those outside the bed.
    pub steady: u64,
    pub rejected_contacts: u64,
    pub rejected_rays: u64,
    /// Work of the last physics step, including discarded searches.
    pub contact_visits: usize,
    pub footprint_tests: usize,
    pub visibility_visits: usize,
}

#[derive(Debug, Clone)]
struct Footprint {
    id: u64,
    body: Option<PhysicsBodyId>,
    // Support-local for attached tissues, world-space for clippings.
    foot: Vec2,
    center: Vec2,
    radius: f32,
    // Pressure acts across a mat's base, even where a low tip would miss a beam.
    contact_radius: f32,
    exposed: bool,
    position: Vec2,
}

#[derive(Debug, Clone)]
pub(crate) struct Damage {
    pub(super) stats: GrassDamage,
    material: TissueIntegrity,
    footprints: Vec<Footprint>,
}

impl Bed {
    pub(in crate::surface_sortie) fn prepare_damage(&mut self, world: &mut SpacewarsState) {
        self.refresh_poses(world);
        let observation = self.plants.observe();
        let damage = world.grass_damage.get_or_insert_with(|| {
            Box::new(Damage {
                stats: GrassDamage::default(),
                material: TissueIntegrity::new(TABLE, &self.plants).unwrap(),
                footprints: Vec::with_capacity(observation.config.max_tissues),
            })
        });
        damage.material.sync(&self.plants).unwrap();
        damage.stats.contact_visits = 0;
        damage.stats.visibility_visits = 0;
        damage.stats.footprint_tests = 0;
        damage.footprints.clear();
        let physics = &world.physics.world;
        for t in observation.tissues {
            let loose = self.recovery.is_some() && t.support.is_none();
            if t.health == 0
                || !(matches!(t.role, Role::Shoot | Role::Moss)
                    || loose && matches!(t.role, Role::Root | Role::Runner))
            {
                continue;
            }
            let contact = loose
                .then(|| {
                    self.clips
                        .iter()
                        .find(|c| c.members.contains(&t.id))
                        .and_then(|c| c.rest)
                })
                .flatten();
            let body = t
                .support
                .or(contact.map(|r| r.support))
                .map(|s| physics::primary_body(PhysicsId::new(s.body)));
            let local = |point| {
                body.and_then(|b| physics.world_point_to_body(b, point))
                    .unwrap_or(point)
            };
            let pose = self.poses[&t.id];
            let (foot, radius, exposed) = if t.role == Role::Moss {
                let a = self.moss.as_ref().unwrap().anchors[&t.id];
                let covered = a.buried && body.is_some();
                // The same thin soft section as a blade, with a disk half
                // the height of the 0.34 m cushion. A covering cell is hard
                // terrain. Only a solved press on its face can load the mat.
                let reach = if covered { a.reach() } else { -a.reach() };
                (pose.position + pose.up * reach, 0.17, !covered)
            } else if matches!(t.role, Role::Root | Role::Runner) {
                (pose.position, 0.10, true)
            } else {
                (
                    pose.position - pose.up * 0.5,
                    (0.5 * shoot_height(&t)).min(0.45),
                    true,
                )
            };
            let position = foot + pose.up * radius;
            damage.footprints.push(Footprint {
                id: t.id,
                exposed,
                body,
                foot: local(foot),
                center: local(position),
                radius,
                contact_radius: if t.role == Role::Moss { 0.5 } else { radius },
                position,
            });
        }
    }

    pub(in crate::surface_sortie) fn apply_failures(&mut self, world: &mut SpacewarsState) {
        let damage = world.grass_damage.as_mut().unwrap();
        let failures = damage.material.take_failures();
        if failures.is_empty() {
            return;
        }
        let before = self.plants.observe().ledger.loss;
        for id in failures {
            self.plants
                .damage(id, 100)
                .expect("live tissue of this bed");
            if let Some(ground) = &mut self.recovery {
                ground.policy.interrupt(id);
            }
            damage.stats.failures += 1;
        }
        let after = self.plants.observe().ledger.loss;
        for i in 0..3 {
            damage.stats.loss[i] += after[i] - before[i];
        }
    }
}

pub(super) fn shoot_height(t: &Tissue) -> f32 {
    (0.34 + 0.18 * f32::from(t.size)) * (0.25 + 0.75 * (f32::from(t.health) * 0.01))
}

impl Damage {
    pub(crate) fn active(&self) -> bool {
        !self.footprints.is_empty()
    }

    pub(crate) fn circles(&self) -> impl Iterator<Item = Reachable> + '_ {
        self.footprints
            .iter()
            .filter(|b| b.exposed && !self.material.region(b.id).unwrap().failed())
            .map(|b| Reachable {
                recipient: Recipient::Tissue(TISSUE | b.id),
                center: b.position,
                radius: b.radius,
                thickness: SECTION.thickness,
            })
    }

    // Share a fixed traversal budget across all terminal, sweep and blast
    // rays this step. The route query bills skipped colliders and compound
    // children. No clearance test is requested. An incomplete ray excludes
    // just this soft recipient before the source apportions any energy.
    pub(crate) fn visible(&mut self, world: &PhysicsWorld, from: Vec2, to: Vec2) -> bool {
        let distance = from.distance_to(to);
        if distance <= f32::EPSILON.sqrt() {
            return true;
        }
        let mut remaining = VISIBILITY_BUDGET - self.stats.visibility_visits;
        let options = engine_rapier::world::RayCastOptions {
            max_distance: distance,
            collision_groups: physics::tank_material_groups(),
            ..Default::default()
        };
        let result = world.tank_route_query(
            from,
            to - from,
            options,
            from,
            0.,
            0.,
            0.01,
            CollisionGroups::new(0, 0),
            &mut remaining,
        );
        self.stats.visibility_visits = VISIBILITY_BUDGET - remaining;
        if result.is_err() {
            self.stats.rejected_rays += 1;
        }
        matches!(result, Ok((None, _)))
    }

    pub(crate) fn region(&self, key: u64) -> Option<(Region, Section)> {
        Some((*self.material.region(key.checked_sub(TISSUE)?)?, SECTION))
    }

    pub(crate) fn absorb(&mut self, key: u64, work: f32) -> bool {
        let Some(id) = key.checked_sub(TISSUE) else {
            return false;
        };
        self.material.charge(id, work).expect("admitted tissue");
        true
    }

    pub(crate) fn record(&mut self, event: &WeaponEvent) {
        if let WeaponEvent::Delivered {
            part,
            recipient: Recipient::Tissue(_),
            outcome,
            ..
        } = event
        {
            let total = match part {
                Part::Kinetic => &mut self.stats.projectile_work,
                Part::Payload => &mut self.stats.blast_work,
                Part::Beam => &mut self.stats.laser_work,
            };
            *total += f64::from(outcome.consumed[0]);
        }
    }

    pub(crate) fn vehicle_support(sources: [ContactSource; 2]) -> bool {
        let entities = sources.map(|s| physics::classify_entity(s.region.id.entity));
        entities.iter().any(|e| {
            matches!(
                e,
                Some(MechanicalEntity::Tank(_) | MechanicalEntity::Ship(_))
            )
        }) && entities.iter().any(|e| {
            matches!(
                e,
                Some(
                    MechanicalEntity::Body(BodyId::Planet(_))
                        | MechanicalEntity::TerrainFragment(_)
                )
            )
        })
    }

    pub(crate) fn crush(&mut self, world: &PhysicsWorld, loads: &[SupportCharge], dt: f32) {
        for b in &mut self.footprints {
            if let Some(body) = b.body
                && let Some(p) = world.body_point_to_world(body, b.center)
            {
                b.position = p;
            }
        }
        let budget = Cell::new(CONTACT_BUDGET);
        let contacts = self.contacts(world, loads, &budget, dt);
        self.stats.contact_visits = CONTACT_BUDGET - budget.get();
        let Some(contacts) = contacts else {
            self.stats.rejected_contacts += 1;
            return;
        };
        self.press(contacts, dt);
    }

    fn press(&mut self, contacts: impl IntoIterator<Item = Patch>, dt: f32) {
        // One pressure per actor and tissue, even at collider seams. Patches
        // divide force by occupied length before any work is charged.
        let mut pressures = BTreeMap::<(PhysicsId, u64), (f32, f32)>::new();
        for patch in contacts {
            let targets: Vec<_> = self
                .footprints
                .iter()
                .filter(|b| b.body == Some(patch.ground))
                .map(|b| Target {
                    key: b.id,
                    center: b.foot,
                    radius: b.contact_radius,
                    thickness: SECTION.thickness,
                })
                .collect();
            self.stats.footprint_tests += self.footprints.len();
            let half = Vec2::new(patch.normal.y, -patch.normal.x) * (patch.width * 0.5);
            let Ok(overlaps) = footprint_overlaps(patch.point - half, patch.point + half, &targets)
            else {
                continue;
            };
            for hit in overlaps {
                let entry = pressures.entry((patch.actor, hit.key)).or_default();
                entry.0 += patch.force * hit.share;
                entry.1 += hit.width;
            }
        }
        for ((_, id), (force, width)) in pressures {
            if self.material.region(id).unwrap().failed() {
                continue;
            }
            let load = SustainedLoad {
                force,
                width,
                section: SECTION,
                duration: dt,
                measured_plastic_displacement: None,
            };
            if let Ok(outcome) = self.material.press(id, load) {
                self.stats.presses += 1;
                self.stats.crush_work += f64::from(outcome.consumed[0]);
            }
        }
    }

    // Look only at pairs the solver actually acted on. The bounded iterator
    // bills every pair, manifold and point visited, even those rejected here.
    fn contacts(
        &mut self,
        world: &PhysicsWorld,
        loads: &[SupportCharge],
        budget: &Cell<usize>,
        dt: f32,
    ) -> Option<Vec<Patch>> {
        if world.loading_diagnostics().rejected_batches > 0 {
            return None;
        }
        let mut actors = BTreeSet::new();
        let mut solved = BTreeSet::new();
        let spend = || {
            budget.set(budget.get().checked_sub(1)?);
            Some(())
        };
        for record in world.loading_batches().iter().flat_map(|b| &b.contacts) {
            spend()?;
            if !Self::vehicle_support(record.sources) {
                continue;
            }
            let mut pair = record.colliders;
            if !matches!(
                physics::classify_entity(pair[0].entity),
                Some(MechanicalEntity::Tank(_) | MechanicalEntity::Ship(_))
            ) {
                pair.swap(0, 1);
            }
            actors.insert(pair[0]);
            solved.insert(pair);
        }
        let mut steady = BTreeMap::new();
        for load in loads {
            spend()?;
            if let SupportCharge::Charged {
                sources,
                force,
                width,
                ..
            } = load
                && Self::vehicle_support(*sources)
            {
                steady.insert(*sources, (*force, *width));
            }
        }
        let mut groups = BTreeMap::<_, Vec<Patch>>::new();
        for actor in actors {
            spend()?;
            let a = world.loading_binding(actor)?;
            let radius = if matches!(
                physics::classify_entity(actor.entity),
                Some(MechanicalEntity::Tank(_))
            ) {
                engine_rapier::tank::contact_radius(
                    engine_rapier::world::BodyRole::new(a.region.id.part),
                    physics::tank_spec().wheel_radius,
                )
            } else {
                1.0
            };
            for pt in world.surface_contacts_bounded(actor, budget) {
                if !solved.contains(&[actor, pt.collider])
                    || !pt.impulses_enabled
                    || pt.normal_impulse <= 0.
                    || pt.separation > 0.05
                {
                    continue;
                }
                let mut pair = [a, world.loading_binding(pt.collider)?];
                pair.sort();
                groups.entry(pair).or_default().push(Patch {
                    actor: actor.entity,
                    ground: world.collider_body(pt.collider)?,
                    point: pt.local_surface.position,
                    normal: pt.local_surface.normal,
                    force: pt.normal_impulse / dt,
                    width: patch_width_from_radii(radius, None).ok()?,
                });
            }
            if budget.get() == 0 {
                return None;
            }
        }
        let mut patches = Vec::new();
        for (sources, mut points) in groups {
            // For a steady support distribute the engine's one priced load
            // across its loaded points. For landing or sliding use the normal
            // impulse applied in the final solve, excluding the warm start.
            if let Some(&(force, width)) = steady.get(&sources) {
                self.stats.steady += 1;
                distribute_support(&mut points, force, width);
            }
            patches.extend(points);
        }
        Some(patches)
    }
}

// The width belongs to the entire support, just like the force. Give
// each loaded point the same fraction of both so splitting a contact
// leaves its pressure unchanged.
fn distribute_support(points: &mut [Patch], force: f32, width: f32) {
    let total: f32 = points.iter().map(|p| p.force).sum();
    for p in points {
        let fraction = p.force / total;
        p.force = force * fraction;
        p.width = width * fraction;
    }
}

struct Patch {
    actor: PhysicsId,
    ground: PhysicsBodyId,
    point: Vec2,
    normal: Vec2,
    force: f32,
    width: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grown() -> SurfaceSortieState {
        let mut game = SurfaceSortieScenario::init_grass_fixture(1, None).unwrap();
        for _ in 0..1800 {
            SurfaceSortieScenario::step(&mut game, &[], Duration::from_nanos(16_666_667));
        }
        game
    }

    #[test]
    fn a_safe_press_costs_nothing_and_two_contact_points_share_one_overload() {
        let mut game = grown();
        let damage = game.world.grass_damage.as_mut().unwrap();
        let blade = damage.footprints[0].clone();
        let patch = |width, force| Patch {
            actor: physics::ship_entity(0),
            ground: blade.body.unwrap(),
            point: blade.foot,
            normal: (blade.center - blade.foot).normalized(),
            width,
            force,
        };
        let before = damage.material.clone();
        for _ in 0..600 {
            damage.press([patch(0.2, 0.2)], 1. / 60.);
        }
        assert_eq!(damage.stats.crush_work, 0.);
        assert_eq!(damage.material, before);
        let mut split = damage.clone();
        let mut substeps = damage.clone();
        damage.press([patch(0.2, 0.5)], 1. / 60.);
        let mut contacts = [patch(0.2, 0.25), patch(0.2, 0.25)];
        distribute_support(&mut contacts, 0.5, 0.2);
        split.press(contacts, 1. / 60.);
        for _ in 0..2 {
            substeps.press([patch(0.2, 0.5)], 1. / 120.);
        }
        assert_eq!(split.stats.presses, damage.stats.presses);
        let work = damage.stats.crush_work;
        assert!(work > 0. && work < 0.03);
        assert!((split.stats.crush_work - work).abs() < 1e-6);
        assert!((substeps.stats.crush_work - work).abs() < 1e-6);
        assert!(!damage.material.region(blade.id).unwrap().failed());
    }

    #[test]
    fn covered_moss_transmits_pressure_and_loses_its_stores_only_once() {
        let mut game = SurfaceSortieScenario::init_moss_fixture(7, None).unwrap();
        super::super::tests::mixed::cover(&mut game, 2);
        let bed = game.grass.as_mut().unwrap();
        bed.prepare_damage(&mut game.world);
        let damage = game.world.grass_damage.as_mut().unwrap();
        let mat = damage
            .footprints
            .iter()
            .find(|f| f.id == 2)
            .unwrap()
            .clone();
        assert!(
            !damage
                .circles()
                .any(|c| c.recipient == Recipient::Tissue(TISSUE | 2))
        );
        let patch = |force| Patch {
            actor: physics::ship_entity(0),
            ground: mat.body.unwrap(),
            point: mat.foot,
            normal: (mat.center - mat.foot).normalized(),
            width: 0.2,
            force,
        };
        let before = damage.material.clone();
        for _ in 0..60 {
            damage.press([patch(0.2)], 1. / 60.);
        }
        assert_eq!(damage.material, before);
        damage.press([patch(0.5)], 1. / 60.);
        assert!(damage.stats.crush_work > 0. && damage.stats.crush_work < 0.03);
        let partial = damage.material.clone();
        bed.prepare_damage(&mut game.world);
        let damage = game.world.grass_damage.as_mut().unwrap();
        assert_eq!(damage.material, partial);
        for _ in 0..2 {
            damage.press([patch(20.)], 1. / 60.);
        }
        assert!(damage.material.region(2).unwrap().failed());
        bed.apply_failures(&mut game.world);
        bed.apply_failures(&mut game.world);
        let stats = game.world.grass_damage.as_ref().unwrap().stats;
        assert_eq!(stats.failures, 1);
        assert_eq!(stats.loss, [12; 3]);
        assert!((stats.crush_work - 0.03).abs() < 1e-6);
    }

    #[test]
    fn a_landed_clipping_takes_a_vehicle_press_before_its_root_is_paid() {
        let mut game = super::super::tests::recovery::falling();
        super::super::tests::advance(&mut game, 110);
        assert!(game.grass_observation().unwrap().rooting[0].settled_ms > 0);
        let bed = game.grass.as_mut().unwrap();
        bed.prepare_damage(&mut game.world);
        let damage = game.world.grass_damage.as_mut().unwrap();
        let b = damage.footprints.iter().find(|b| b.id == 1).unwrap();
        let patch = Patch {
            actor: physics::ship_entity(0),
            ground: b.body.unwrap(),
            point: b.foot,
            normal: (b.center - b.foot).normalized(),
            force: 20.,
            width: 0.2,
        };
        damage.press([patch], 1. / 60.);
        assert!(damage.material.region(1).unwrap().failed());
        bed.apply_failures(&mut game.world);
        assert!(game.grass_observation().unwrap().rooting.is_empty());
        super::super::tests::advance(&mut game, 90);
        let o = game.grass_observation().unwrap();
        assert!(o.damage.crush_work > 0.);
        assert_eq!(o.recovered, 0);
    }

    #[test]
    fn exhausted_search_skips_the_whole_press_and_excludes_unverified_tissue() {
        let mut game = grown();
        let physics = &game.world.physics.world;
        let damage = game.world.grass_damage.as_mut().unwrap();
        let before = damage.material.clone();
        assert!(
            damage
                .contacts(physics, &[], &Cell::new(1), 1. / 60.)
                .is_none()
        );
        damage.stats.visibility_visits = VISIBILITY_BUDGET - 1;
        let from = damage.footprints[0].position;
        assert!(!damage.visible(physics, from, from + Vec2::X));
        assert_eq!(damage.stats.visibility_visits, VISIBILITY_BUDGET);
        assert_eq!(damage.stats.rejected_rays, 1);
        assert_eq!(damage.material, before);
    }
}
