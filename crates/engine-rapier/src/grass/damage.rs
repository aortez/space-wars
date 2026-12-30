//! One material record per tissue. Live blades, exposed clippings and cushions
//! enter weapon queries. A cover can transmit a real compressive load.
use crate::world::{
    BodyId, CollisionGroups, PhysicsId, PhysicsWorld, RayCastOptions,
    loading::{ContactSource, charges::SupportCharge},
    weapon::{Reachable, Recipient, Recipients, WeaponEvent},
};
use engine_core::{
    Vec2,
    plants::{self, Plants},
};
use engine_material::{
    Part, Region, SOFT_TISSUE, Section, SustainedLoad, Target, TissueIntegrity, TissueMaterial,
    TissueTable, footprint_overlaps, patch_width_from_radii,
};
use serde::Serialize;
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

// A tuft occupies only a thin slice of a beam or blast. Its material is
// sparse within the query disk. Neither dimension affects collision.
const SECTION: Section = Section::new(0.01, 0.1);
const TABLE: TissueTable = TissueTable {
    identity: 0x4752_4153_534d_0001,
    roles: [TissueMaterial {
        material: SOFT_TISSUE,
        volume_per_size: 0.0005,
    }; 6],
};
// Above Spacewars' body namespaces. Never recycle a key while a shell flies.
pub const TISSUE: u64 = 1 << 63;
pub const CONTACT_BUDGET: usize = 512;
pub const VISIBILITY_BUDGET: usize = 65_536;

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
pub struct Footprint {
    pub id: u64,
    pub body: Option<BodyId>,
    // Support-local for attached tissues, world-space for clippings.
    pub foot: Vec2,
    pub center: Vec2,
    radius: f32,
    // Pressure acts across a mat's base, even where a low tip would miss a beam.
    contact_radius: f32,
    exposed: bool,
    pub position: Vec2,
}

#[derive(Debug, Clone)]
pub struct Damage {
    groups: CollisionGroups,
    contact_budget: usize,
    pub stats: GrassDamage,
    material: TissueIntegrity,
    footprints: Vec<Footprint>,
}

/// Only vehicle-on-soil pairs are allowed to press a patch. The host owns
/// the body identities and the radius on the currently installed vehicle.
pub trait Traffic {
    fn vehicle_radius(&self, source: ContactSource) -> Option<f32>;
    fn ground(&self, source: ContactSource) -> bool;

    fn vehicle_support(&self, pair: [ContactSource; 2]) -> bool {
        (self.vehicle_radius(pair[0]).is_some() && self.ground(pair[1]))
            || (self.vehicle_radius(pair[1]).is_some() && self.ground(pair[0]))
    }
}

impl Damage {
    pub fn new(plants: &Plants, groups: CollisionGroups) -> Self {
        Self {
            groups,
            contact_budget: CONTACT_BUDGET,
            stats: GrassDamage::default(),
            material: TissueIntegrity::new(TABLE, plants).expect("grass material table"),
            footprints: Vec::with_capacity(plants.observe().config.max_tissues),
        }
    }

    /// Limit the search for loaded supports, including contacts rejected by the
    /// host's traffic filter. A partial search never applies partial pressure.
    pub fn with_contact_budget(mut self, visits: usize) -> Self {
        self.contact_budget = visits;
        self
    }

    /// Rebuild only the query geometry. Partial damage follows tissue identity
    /// through growth and changes of carrier.
    pub fn begin(&mut self, plants: &Plants) {
        self.material.sync(plants).expect("consistent tissue roles");
        self.stats.contact_visits = 0;
        self.stats.visibility_visits = 0;
        self.stats.footprint_tests = 0;
        self.footprints.clear();
    }

    pub fn material(&self) -> &TissueIntegrity {
        &self.material
    }

    pub fn footprints(&self) -> &[Footprint] {
        &self.footprints
    }

    /// The contact disk is centered at the foot in the supporting body's
    /// frame. Exposed tissue also presents a thin target to weapon sweeps.
    pub fn place(&mut self, physics: &PhysicsWorld, id: u64, body: Option<BodyId>, site: Site) {
        let local = |point| {
            body.and_then(|b| physics.world_point_to_body(b, point))
                .unwrap_or(point)
        };
        self.footprints.push(Footprint {
            id,
            body,
            foot: local(site.foot),
            center: local(site.center),
            position: site.center,
            exposed: site.exposed,
            radius: site.radius,
            contact_radius: site.contact_radius,
        });
    }

    /// The single exit for mechanical failure. Drain each exhausted region
    /// once, before the host moves or removes the surrounding soil.
    pub fn apply_failures(&mut self, plants: &mut Plants) -> Vec<u64> {
        let failed = self.material.take_failures();
        if !failed.is_empty() {
            let before = plants.observe().ledger.loss;
            plants.damage_many(&failed, 100).expect("tracked plants");
            self.stats.failures += failed.len() as u64;
            let after = plants.observe().ledger.loss;
            for i in 0..3 {
                self.stats.loss[i] += after[i] - before[i];
            }
        }
        failed
    }

    pub fn active(&self) -> bool {
        !self.footprints.is_empty()
    }

    pub fn circles(&self) -> impl Iterator<Item = Reachable> + '_ {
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
    pub fn visible(&mut self, world: &PhysicsWorld, from: Vec2, to: Vec2) -> bool {
        let distance = from.distance_to(to);
        if distance <= f32::EPSILON.sqrt() {
            return true;
        }
        let mut remaining = VISIBILITY_BUDGET - self.stats.visibility_visits;
        let options = RayCastOptions {
            max_distance: distance,
            collision_groups: self.groups,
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

    pub fn region(&self, key: u64) -> Option<(Region, Section)> {
        Some((*self.material.region(key.checked_sub(TISSUE)?)?, SECTION))
    }

    pub fn absorb(&mut self, key: u64, work: f32) -> bool {
        let Some(id) = key.checked_sub(TISSUE) else {
            return false;
        };
        self.material.charge(id, work).expect("admitted tissue");
        true
    }

    pub fn record(&mut self, event: &WeaponEvent) {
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

    pub fn crush(
        &mut self,
        world: &PhysicsWorld,
        loads: &[SupportCharge],
        dt: f32,
        traffic: &impl Traffic,
    ) {
        for b in &mut self.footprints {
            if let Some(body) = b.body
                && let Some(p) = world.body_point_to_world(body, b.center)
            {
                b.position = p;
            }
        }
        let budget = Cell::new(self.contact_budget);
        let contacts = self.contacts(world, loads, &budget, dt, traffic);
        self.stats.contact_visits = self.contact_budget - budget.get();
        let Some(contacts) = contacts else {
            self.stats.rejected_contacts += 1;
            return;
        };
        self.press(contacts, dt);
    }

    pub fn press(&mut self, contacts: impl IntoIterator<Item = Patch>, dt: f32) {
        // One pressure per actor and tissue, even at collider seams. Patches
        // divide force by occupied length before any work is charged.
        let mut pressures = BTreeMap::<(PhysicsId, u64), (f32, f32)>::new();
        for patch in contacts {
            let targets: Vec<_> = self
                .footprints
                .iter()
                .filter(|b| b.body == Some(patch.ground) && b.contact_radius > 0.)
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
    pub fn contacts(
        &mut self,
        world: &PhysicsWorld,
        loads: &[SupportCharge],
        budget: &Cell<usize>,
        dt: f32,
        traffic: &impl Traffic,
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
            if !traffic.vehicle_support(record.sources) {
                continue;
            }
            let mut pair = record.colliders;
            if traffic
                .vehicle_radius(world.loading_binding(pair[0])?)
                .is_none()
            {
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
                && traffic.vehicle_support(*sources)
            {
                steady.insert(*sources, (*force, *width));
            }
        }
        let mut groups = BTreeMap::<_, Vec<Patch>>::new();
        for actor in actors {
            spend()?;
            let a = world.loading_binding(actor)?;
            let radius = traffic.vehicle_radius(a)?;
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
pub fn distribute_support(points: &mut [Patch], force: f32, width: f32) {
    let total: f32 = points.iter().map(|p| p.force).sum();
    for p in points {
        let fraction = p.force / total;
        p.force = force * fraction;
        p.width = width * fraction;
    }
}

pub struct Patch {
    pub actor: PhysicsId,
    pub ground: BodyId,
    pub point: Vec2,
    pub normal: Vec2,
    pub force: f32,
    pub width: f32,
}

pub struct Site {
    pub foot: Vec2,
    pub center: Vec2,
    pub radius: f32,
    pub contact_radius: f32,
    pub exposed: bool,
}

impl Recipients for Damage {
    fn near(&self, center: Vec2, radius: f32) -> Vec<Reachable> {
        let _span = crate::profile::span("grass_near");
        self.circles()
            .filter(|c| c.center.distance_to(center) <= radius + c.radius)
            .collect()
    }
    fn tissue_visible(&mut self, world: &PhysicsWorld, from: Vec2, to: Vec2) -> bool {
        let _span = crate::profile::span("grass_visibility");
        self.visible(world, from, to)
    }
    fn region(&self, key: u64) -> Option<(Region, Section)> {
        self.region(key)
    }
    fn absorb(&mut self, key: u64, work: f32) {
        self.absorb(key, work);
    }
}
