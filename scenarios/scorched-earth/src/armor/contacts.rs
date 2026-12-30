//! Tank armor and the contacts that charge it (#331).
//!
//! The engine's contact charges price each new impact between two bound
//! surfaces after the step, from the motion the bodies brought into it. The
//! duel binds its tanks and its terrain, and keeps their surfaces:
//!
//! - A tank's hull and wheels are its armor, with the same plate depth. A hull
//!   meets others with a corner of radius `HULL_RADIUS`, and a wheel with its
//!   own radius.
//! - The bank prices as a fresh half-space of rock. A detached clump
//!   has only its own mass of rock to take the blow.
//!   A host can nominate bodies whose impacts chip the fixed bank. The
//!   bank spends its share of the strongest new impact after shell traces.
//!
//! Each impact charges the armor of the tanks it involves with the work the
//! law consumed there, and the step lists it in the duel's contacts. Rock
//! yields at half the armor's stress, so the ground takes the work of
//! settling, driving and a landing on a hull's face or on a sprung tank's
//! wheels. What costs a tank is a surface as strong as its own, such as the
//! other tank's, or a blow on one corner with its weight behind it. Pricing
//! moves nothing, so Rapier still decides the bounce.
//!
//! A sprung tank's frame takes the load that travels between opposite
//! faces. Only work left over from a hit can buckle it in that hit.
//!
//! Two things are not priced against the armor:
//!
//! - Supports, the steady loads of resting and driving.
//! - Loose dirt, which has no region. A grain's mass is 0.25, and as rock it
//!   would have to strike a hull at 56 u/s to cost it anything, and a burst
//!   throws dirt at 16 u/s at most. With every grain bound, capture added
//!   about 15% to a duel's step, against about 3% without.
//!
//! A world prices contacts once [`capture_contacts`] has turned capture on in
//! it. A host that doesn't call it has a duel whose contacts cost nothing.
//!
//! A host declares the surfaces of its own bodies through the engine's
//! [`ContactSurfaces`], for the sources it has bound. The duel makes the
//! step's one call to the charges, so it prices the host's impacts too.
//!
//! The world's lengths are the placement's scale times Scorched's. The duel's
//! bodies keep their densities there, so their masses grow with the square of
//! the scale, their speeds with it and their energies with its fourth power.
//! A material whose stiffness, strength and toughness grow with the scale
//! then loses the same share of its capacity to the same contact at every
//! scale. The duel's surfaces are such materials, and it sees the host's
//! surfaces the same way, as it does the host's recipients: each loses the
//! share of its capacity that the same contact would cost it at scale 1.
use super::*;
use crate::host::{Contact, ContactDiagnostics, ContactTimes};
use engine_material::ROCK;
use engine_rapier::grass::damage::Traffic;
use engine_rapier::tank::HULL_RADIUS;
use engine_rapier::world::ContactPoint;
use engine_rapier::world::loading::charges::{
    ContactCharge, ContactSurface, ContactSurfaces, Depth,
};
use engine_rapier::world::loading::{
    CaptureConfig, ContactSource, EpisodeId, EpisodeTransition, RegionId, RegionToken,
};

/// The rock behind the terrain's surface: the most a region holds, so that no
/// impact uses it up.
const UNWORN_VOLUME: f32 = 1.0e12;
/// How many retired regions' tokens to keep before forgetting them.
const PRUNE_SLACK: usize = 64;

/// What stands behind one of the duel's regions.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Part {
    /// A tank's hull, by slot: the rigid hull or the sprung chassis.
    Hull(usize),
    /// A sprung tank's wheel, by the tank's slot.
    Wheel(usize),
    /// Terrain, attached or fallen.
    Ground { volume: f32 },
}

/// The regions contact charges keep for a duel.
#[derive(Debug, Clone, Default)]
pub(crate) struct Contacts {
    /// Each bound body's region. A removed body's token stays until a prune.
    regions: BTreeMap<BodyId, RegionToken>,
    parts: BTreeMap<RegionToken, Part>,
    /// How many tokens to hold before forgetting the retired ones.
    prune_at: usize,
    #[cfg(test)]
    pub(crate) charges: Vec<ContactCharge>,
    pub(crate) diagnostics: ContactDiagnostics,
    pub(crate) times: ContactTimes,
    pub(crate) ground_strikers: std::ops::Range<u64>,
}

/// One new impact on a terrain field. Its point and outward normal are
/// local to that field. Speed and work are in Scorched's units.
pub(crate) struct GroundImpact {
    pub revision: u64,
    pub contact: ContactPoint,
    pub speed: f32,
    pub work: f32,
}

pub(crate) struct TerrainHit {
    pub target: PhysicsId,
    pub impact: GroundImpact,
    /// The second surface can spend its own share of this same collision.
    pub receiver: Option<(PhysicsId, GroundImpact)>,
}

/// One side's share in world units. Only locate the strongest impact.
struct GroundStrike {
    target: PhysicsId,
    episode: EpisodeId,
    side: usize,
    speed: f32,
    work: f32,
}

impl GroundStrike {
    fn locate(self, duel: &Duel, world: &PhysicsWorld) -> Option<GroundImpact> {
        let field = duel.terrain.iter().find(|field| field.id == self.target)?;
        let kind = if self.target == duel.placement.ground() {
            BodyKind::Fixed
        } else {
            BodyKind::Dynamic
        };
        if world.body_kind(field.assembly.body()) != Some(kind) {
            return None;
        }
        self.on_field(
            world,
            field,
            duel.placement.scale,
            duel.loose.grain_rotation(),
        )
    }
    fn on_field(
        self,
        world: &PhysicsWorld,
        field: &TerrainFragment,
        scale: f32,
        rotation: engine_rapier::terrain::GrainRotation,
    ) -> Option<GroundImpact> {
        let Self {
            target,
            episode,
            side,
            speed,
            work,
        } = self;

        let batch = world.loading_batches().iter().find(|batch| {
            batch
                .events
                .iter()
                .any(|e| e.id == episode && e.transition == EpisodeTransition::Impact)
        })?;
        let hit = batch
            .contacts
            .iter()
            .filter(|c| c.episode == Some(episode))
            .max_by(|a, b| a.closing_speed.total_cmp(&b.closing_speed))?;
        debug_assert_eq!(field.id, target);
        let id = field.assembly.body();
        let pose = world.motion(id)?;
        let outward = if side == 0 { hit.normal } else { -hit.normal };
        Some(GroundImpact {
            revision: field.terrain.revision(),
            contact: ContactPoint {
                position: rotation.rotate(hit.point - pose.position, -pose.angle),
                normal: rotation.rotate(outward, -pose.angle),
            },
            speed: speed / scale,
            work: (f64::from(work) * f64::from(scale).powi(-4)) as f32,
        })
    }
}

mod masonry;

fn stone_surface(volume: f32, scale: f32) -> Option<ContactSurface> {
    Some(ContactSurface {
        region: Region::new(scaled(ROCK, scale), volume).ok()?,
        thickness: ARMOR_SECTION.thickness * scale,
        depth: Depth::Patch(None),
        radius: None,
    })
}

impl Contacts {
    fn rock_volumes(
        &mut self,
        world: &PhysicsWorld,
        terrain: &[TerrainFragment],
        ground: PhysicsId,
        scale: f32,
    ) {
        for fragment in terrain {
            let body = fragment.assembly.body();
            if body.entity == ground {
                continue;
            }
            if let Some(token) = self.regions.get(&body)
                && let Some(Part::Ground { volume }) = self.parts.get_mut(token)
                && let Some(mass) = world.body_mass(body)
                && mass > 0.0
            {
                *volume = mass / scaled(ROCK, scale).density;
            }
        }
    }

    fn bind_parts(
        &mut self,
        world: &mut PhysicsWorld,
        part: impl Fn(&PhysicsWorld, ColliderId) -> Option<Part>,
    ) {
        let unbound: Vec<(ColliderId, BodyId, Part)> = world
            .collider_ids()
            .filter_map(|collider| Some((collider, part(world, collider)?)))
            .filter(|&(collider, _)| world.loading_binding(collider).is_none())
            .filter_map(|(collider, part)| Some((collider, world.collider_body(collider)?, part)))
            .collect();
        for (collider, body, part) in unbound {
            self.bind(world, collider, body, part);
        }
        self.prune(world);
    }

    /// Binds `collider` to the region of `body`, its parent, making the
    /// region if the body has none. A sprung tank's bodies have a region
    /// each.
    fn bind(&mut self, world: &mut PhysicsWorld, collider: ColliderId, body: BodyId, part: Part) {
        let live = self
            .regions
            .get(&body)
            .copied()
            .filter(|&token| world.loading_region_is_live(token));
        let token = match live {
            Some(token) => token,
            None => {
                let id = RegionId {
                    entity: body.entity,
                    part: body.role.value(),
                };
                let Ok(token) = world.create_loading_region(id, body) else {
                    self.diagnostics.refused_bindings += 1;
                    return;
                };
                self.regions.insert(body, token);
                self.parts.insert(token, part);
                token
            }
        };
        let source = ContactSource {
            region: token,
            patch: 0,
        };
        if world.bind_loading_collider(collider, source).is_err() {
            self.diagnostics.refused_bindings += 1;
        }
    }

    /// Forgets the regions the world retired with their bodies, once enough
    /// have gathered.
    fn prune(&mut self, world: &PhysicsWorld) {
        if self.regions.len() > self.prune_at {
            self.regions
                .retain(|_, token| world.loading_region_is_live(*token));
            self.parts
                .retain(|token, _| world.loading_region_is_live(*token));
            self.prune_at = 2 * self.regions.len() + PRUNE_SLACK;
        }
    }
}

/// Capture's bounds for a world that holds a duel: its defaults, with room
/// for several times the bindings and the contacts of the busiest duels
/// measured. Capture visits loose dirt's contacts too, though it binds none.
fn capture() -> CaptureConfig {
    CaptureConfig {
        max_bindings: 8_192,
        max_episodes: 4_096,
        max_visits_per_batch: 65_536,
        max_contacts_per_batch: 8_192,
        max_records_per_step: 32_768,
        ..CaptureConfig::default()
    }
}

/// Turns on what a duel in `world` needs to price its tanks' contacts:
/// contact capture, with room for a duel unless the world already has its
/// own, and speculative arrivals. Neither changes the physics. Returns
/// whether the world now prices contacts. One with the engine's native
/// material response can't.
pub fn capture_contacts(world: &mut PhysicsWorld) -> bool {
    let _ = world.enable_loading_capture(capture());
    let _ = world.enable_speculative_arrivals();
    world.admits_speculative_arrivals()
}

/// `material` as a world `scale` times Scorched's size holds it.
pub(super) fn scaled(material: engine_material::Material, scale: f32) -> engine_material::Material {
    engine_material::Material {
        density: material.density / scale,
        stiffness: material.stiffness * scale,
        strength: material.strength * scale,
        toughness: material.toughness * scale,
        ..material
    }
}

/// `region` made of `material`, `volume` of it, with the same share of its
/// capacity left, and the factor that takes work charged to it back to
/// `region`. There is none if the law would refuse the material or the
/// volume.
fn seen(
    region: &Region,
    material: engine_material::Material,
    volume: f32,
) -> Option<(Region, f64)> {
    let capacity = f64::from(Region::new(material, volume).ok()?.capacity());
    let share = region.remaining_precise() / f64::from(region.capacity());
    let seen =
        Region::with_remaining(material, volume, (share * capacity).clamp(0.0, capacity)).ok()?;
    Some((seen, f64::from(region.capacity()) / capacity))
}

/// A tank's armor as a world `scale` times Scorched's size prices it.
pub(super) fn armor_at(armor: &Region, scale: f32) -> Option<(Region, f64)> {
    if scale == 1.0 {
        return Some((*armor, 1.0));
    }
    seen(
        armor,
        scaled(armor.material(), scale),
        armor.volume() * scale.powi(3),
    )
}

/// A host's region as the duel sees it at `scale`: its material at that
/// scale, in the volume the host gave.
pub(super) fn guest_at(region: &Region, scale: f32) -> Option<(Region, f64)> {
    if scale == 1.0 {
        return Some((*region, 1.0));
    }
    seen(region, scaled(region.material(), scale), region.volume())
}

/// What `work` charged to `seen`, a region as the world prices it and the
/// factor back from it, comes to in `region`'s own units. A charge that takes
/// all the priced region had left takes all that `region` has left, so that
/// rounding on the way back never leaves a sliver of a failed region standing.
pub(super) fn charged_back(region: &Region, (seen, back): (Region, f64), work: f32) -> f32 {
    if work >= seen.remaining() {
        region.remaining()
    } else {
        (f64::from(work) * back) as f32
    }
}

/// The host keeps no surfaces of its own: standalone Scorched, and hosts that
/// declare none.
pub(crate) struct NoSurfaces;

impl ContactSurfaces for NoSurfaces {
    fn surface(&self, _source: ContactSource) -> Option<ContactSurface> {
        None
    }

    fn absorb(&mut self, _source: ContactSource, _work: f32) {}
}

/// The surfaces behind the world's sources: the duel's own, and the host's as
/// the duel sees them.
struct Surfaces<'a> {
    parts: &'a BTreeMap<RegionToken, Part>,
    tanks: &'a mut [Tank; 2],
    wheel_radius: f32,
    scale: f32,
    host: &'a mut dyn ContactSurfaces,
}

impl ContactSurfaces for Surfaces<'_> {
    fn surface(&self, source: ContactSource) -> Option<ContactSurface> {
        let scale = self.scale;
        let Some(&part) = self.parts.get(&source.region) else {
            let surface = self.host.surface(source)?;
            let (region, _) = guest_at(&surface.region, scale)?;
            return Some(ContactSurface { region, ..surface });
        };
        let (slot, radius) = match part {
            Part::Hull(slot) => (slot, HULL_RADIUS),
            Part::Wheel(slot) => (slot, self.wheel_radius),
            Part::Ground { volume } => {
                return stone_surface(volume, scale);
            }
        };
        let (region, _) = armor_at(&self.tanks[slot].armor, scale)?;
        Some(ContactSurface {
            region,
            thickness: ARMOR_SECTION.thickness * scale,
            depth: Depth::Fixed(ARMOR_SECTION.depth * scale),
            radius: Some(radius * scale),
        })
    }

    fn absorb(&mut self, source: ContactSource, work: f32) {
        let scale = self.scale;
        match self.parts.get(&source.region) {
            Some(&(Part::Hull(slot) | Part::Wheel(slot))) => {
                let armor = &self.tanks[slot].armor;
                if let Some(seen) = armor_at(armor, scale) {
                    let work = charged_back(armor, seen, work);
                    self.tanks[slot].absorb(work);
                }
            }
            Some(Part::Ground { .. }) => {}
            None => {
                let Some(surface) = self.host.surface(source) else {
                    return;
                };
                if let Some(seen) = guest_at(&surface.region, scale) {
                    self.host
                        .absorb(source, charged_back(&surface.region, seen, work));
                }
            }
        }
    }

    fn protected(&self, source: ContactSource) -> bool {
        match self.parts.get(&source.region) {
            Some(Part::Hull(_) | Part::Wheel(_)) => false,
            Some(Part::Ground { .. }) => true,
            None => self.host.protected(source),
        }
    }
}

/// Use the same contact widths and solver impulses as the armor path.
/// A steady load can deform vegetation, but never spends tank armor.
struct Press<'a>(Surfaces<'a>);

impl Traffic for Press<'_> {
    fn vehicle_radius(&self, source: ContactSource) -> Option<f32> {
        match self.0.parts.get(&source.region)? {
            Part::Hull(_) => Some(HULL_RADIUS),
            Part::Wheel(_) => Some(self.0.wheel_radius),
            Part::Ground { .. } => None,
        }
    }
    fn ground(&self, source: ContactSource) -> bool {
        matches!(self.0.parts.get(&source.region), Some(Part::Ground { .. }))
    }
}

impl ContactSurfaces for Press<'_> {
    fn prices_support(&self, sources: [ContactSource; 2]) -> bool {
        self.vehicle_support(sources)
    }
    fn surface(&self, source: ContactSource) -> Option<ContactSurface> {
        self.0.surface(source)
    }
    fn protected(&self, _: ContactSource) -> bool {
        true
    }
    fn absorb(&mut self, _: ContactSource, _: f32) {}
}

impl Duel {
    /// Binds each collider of a tank or of the terrain that has no region
    /// yet: a new body's, or a body's new colliders, as dug terrain's are.
    /// Runs before each step. The host binds its own.
    pub(crate) fn bind_contacts(&mut self, world: &mut PhysicsWorld) {
        if !world.admits_speculative_arrivals() {
            return;
        }
        for (tank, gear) in self.tanks.iter().zip(&self.running_gear) {
            if tank.health > 0.0 {
                engine_rapier::tank::Frame::observe(world, gear);
            }
        }
        let contacts = &mut self.contacts;
        contacts.bind_parts(world, |world, collider| {
            let slot = (0..2).find(|&slot| {
                self.retired[slot].is_none() && collider.entity == self.tanks[slot].body.entity
            });
            if let Some(slot) = slot {
                let hull = world.collider_body(collider)? == self.tanks[slot].body;
                return Some(if hull {
                    Part::Hull(slot)
                } else {
                    Part::Wheel(slot)
                });
            }
            self.terrain
                .iter()
                .any(|fragment| fragment.assembly.body().entity == collider.entity)
                .then_some(Part::Ground {
                    volume: UNWORN_VOLUME,
                })
        });
    }

    /// Prices the step's new impacts, charges each tank's armor with what
    /// its own consumed and lists them in the duel's contacts. Runs after
    /// each step, before the step's shells land, so each impact is priced on
    /// the armor its tank brought into the step, less what the step's
    /// earlier impacts consumed.
    pub(crate) fn charge_contacts(
        &mut self,
        world: &mut PhysicsWorld,
        host: &mut impl ContactSurfaces,
    ) -> Option<TerrainHit> {
        if !world.admits_speculative_arrivals() {
            return None;
        }
        let scale = self.placement.scale;
        let ground = self.placement.ground();
        let moon = self.arena().is_some();
        let falling_terrain = self
            .response
            .as_ref()
            .is_some_and(|t| t.dust.totals.enabled);
        let Self {
            contacts,
            contact_events,
            tanks,
            config,
            ..
        } = self;
        contacts.diagnostics.rejected_batches += world.loading_diagnostics().rejected_batches;
        // Most steps start no impact, and have nothing to price.
        let impacts = world
            .loading_batches()
            .iter()
            .flat_map(|batch| &batch.events)
            .any(|event| event.transition == EpisodeTransition::Impact);
        let (host, grass): (&mut dyn ContactSurfaces, _) = match self.grass.as_deref_mut() {
            Some(g) => (
                match &mut g.grove {
                    Some(grove) => grove,
                    None => host,
                },
                g.damage.as_mut(),
            ),
            None => (host, None),
        };
        let charges = if impacts {
            // A detached piece can lose more dirt between contacts while
            // keeping the same region. Use the mass it brings to this hit.
            contacts.rock_volumes(world, &self.terrain, ground, scale);
            world
                .charge_contact_impacts(&mut Surfaces {
                    parts: &contacts.parts,
                    tanks,
                    wheel_radius: config.wheel_tuning.radius,
                    scale,
                    host,
                })
                .ok()?
        } else {
            Vec::new()
        };
        if let Some(grass) = grass
            && grass.active()
        {
            let _span = engine_rapier::profile::span("grass_loads");
            let mut press = Press(Surfaces {
                parts: &contacts.parts,
                tanks,
                wheel_radius: config.wheel_tuning.radius,
                scale,
                host,
            });
            let loads = world
                .charge_contact_supports(&mut press)
                .expect("contact capture enabled");
            grass.crush(world, &loads, DT, &press);
        }
        // Load can reach the wheels after the step that priced the hit.
        for (seat, (tank, gear)) in tanks.iter_mut().zip(&self.running_gear).enumerate() {
            if tank.health > 0.0 {
                if seat == 1
                    && let Some(trial) = &mut self.response
                    && let Some(press) = trial.press.as_deref_mut()
                {
                    use engine_rapier::tank::FrameSupport;
                    let support = if trial.scene == crate::Landscape::Press(crate::Press::Rolling) {
                        FrameSupport::LoadedWheels
                    } else {
                        FrameSupport::AllContacts
                    };
                    press.record(
                        tank.frame
                            .advance_measured(world, gear, &charges, scale, support),
                    );
                } else {
                    tank.frame.advance(world, gear, &charges, scale);
                }
                if tank.frame.failed() {
                    tank.health = 0.0;
                    gear.release_wheels(world, tank.body.entity.value());
                }
            }
        }
        #[cfg(test)]
        contacts.charges.clone_from(&charges);
        let slot = |source: ContactSource| match contacts.parts.get(&source.region) {
            Some(&(Part::Hull(slot) | Part::Wheel(slot))) => Some(slot),
            _ => None,
        };
        // Work and energy in Scorched's units.
        let back = f64::from(scale).powi(-4);
        let mut strongest: Option<GroundStrike> = None;
        let mut receiver = None;
        let pair = moon.then(|| Contacts::rock_pair(world, &self.terrain, &charges));
        for charge in charges {
            let (ContactCharge::Charged {
                sources,
                closing_speed,
                ..
            }
            | ContactCharge::Unpriced {
                sources,
                closing_speed,
                ..
            }) = &charge;
            let (sources, closing_speed) = (*sources, *closing_speed);
            let slots = sources.map(slot);
            if slots == [None, None] {
                // A host nominates bodies that can chip its bank. The
                // standalone trial can also spend each rock surface's
                // own share. A resting contact pays nothing.
                if !moon
                    && (falling_terrain || !contacts.ground_strikers.is_empty())
                    && let ContactCharge::Charged {
                        episode, outcome, ..
                    } = charge
                    && let Some(bank) = sources.iter().position(|s| s.region.id.entity == ground)
                    && closing_speed
                        > engine_rapier::terrain::ImpactFractureConfig::default().yield_speed
                            * scale
                {
                    let other = sources[1 - bank].region.id.entity;
                    let side = if falling_terrain && self.terrain.iter().any(|f| f.id == other) {
                        1 - bank
                    } else if contacts.ground_strikers.contains(&other.value()) {
                        bank
                    } else {
                        continue;
                    };
                    if outcome.consumed[side] > strongest.as_ref().map_or(0.0, |hit| hit.work) {
                        receiver = (side != bank
                            && self.response.as_ref().is_some_and(|t| t.cascade.is_some())
                            && outcome.consumed[bank] > 0.)
                            .then_some(GroundStrike {
                                target: ground,
                                episode,
                                side: bank,
                                speed: closing_speed,
                                work: outcome.consumed[bank],
                            });
                        strongest = Some(GroundStrike {
                            target: sources[side].region.id.entity,
                            episode,
                            side,
                            speed: closing_speed,
                            work: outcome.consumed[side],
                        });
                    }
                }
                continue;
            }
            let mut contact = Contact {
                entities: sources.map(|source| source.region.id.entity),
                tanks: slots,
                closing_speed,
                energy: 0.0,
                absorbed: [0.0; 2],
                unpriced: None,
            };
            match charge {
                ContactCharge::Charged { outcome, .. } => {
                    contact.energy = (f64::from(outcome.ledger.available) * back) as f32;
                    contact.absorbed = [0, 1].map(|side| {
                        slots[side]
                            .map_or(0.0, |_| (f64::from(outcome.consumed[side]) * back) as f32)
                    });
                }
                ContactCharge::Unpriced { energy, reason, .. } => {
                    contact.energy = energy.map_or(0.0, |energy| (f64::from(energy) * back) as f32);
                    contact.unpriced = Some(reason);
                    contacts.diagnostics.unpriced += 1;
                }
            }
            contact_events.push(contact);
        }
        if let Some(hits) = pair {
            let mut hits = hits.into_iter();
            let (target, impact) = hits.next()?;
            return Some(TerrainHit {
                target,
                impact,
                receiver: hits.next(),
            });
        }
        let strike = strongest?;
        Some(TerrainHit {
            target: strike.target,
            impact: strike.locate(self, world)?,
            receiver: receiver.and_then(|r| r.locate(self, world).map(|hit| (ground, hit))),
        })
    }
}

#[cfg(test)]
mod tests;
