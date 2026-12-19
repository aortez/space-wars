//! Tank armor and the shells that charge it (#331, #765).
//!
//! A tank's armor is one material region that the duel keeps, and its health
//! is that region's integrity. Each shell flies as a physics body through the
//! engine's [`Weapons`](engine_rapier::world::weapon::Weapons) system with the
//! shared cannon's parameters (`engine_rapier::cannon`): a kinetic part from
//! its body's mass and launch speed, and an explosive payload. A shell that
//! stops on a tank charges that tank's armor once, then bursts outside nearby
//! bodies, dividing its payload among the tanks and host recipients within
//! reach. Ordinary duels leave dirt out of the blast geometry. The standalone
//! terrain trial includes the patch of dirt that actually stopped the shot.
//!
//! A host can put its own recipients in the shells' way through the engine's
//! [`Recipients`]: tissue that a shell passes on its way and that a burst
//! reaches, which the host keeps and charges, and bodies that stop a burst's
//! energy, which is reported rather than charged.
//!
//! Lengths, masses and energies in the duel's state and `host::Impact` reports
//! are in Scorched's native units, whatever `placement.scale` is. Inside the
//! physics world, lengths grow by `scale`, masses by `scale^2`, speeds by
//! `scale` and energies by `scale^4`, and `DuelRecipients` scales materials
//! the same way `armor::contacts` does so a hosted duel takes the same damage
//! at every scale.
use super::*;
use engine_material::{Part, PartLedger, Section, SourceId, SourceLedger};
pub(crate) use engine_rapier::tank::armor;
use engine_rapier::tank::{ARMOR_SECTION, FULL_HEALTH};
use engine_rapier::world::ContactPoint;
use engine_rapier::world::weapon::{
    Blast, BlastPush, Exclusion, Reachable, Recipient, Recipients, ShotContact, ShotSpec,
    WeaponEvent,
};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

/// Circles standing in for the sprung chassis, in its body's frame. They lie
/// within the 3.2 by 0.8 m hull collider, so a shell bursting off the hull is
/// outside them. The wheels are circles of their own.
const CHASSIS: [(Vec2, f32); 3] = [
    (Vec2::new(-1.2, 0.0), 0.4),
    (Vec2::new(0.0, 0.0), 0.4),
    (Vec2::new(1.2, 0.0), 0.4),
];

/// Maps arbitrary host recipient `u64` keys onto internal keys `2..` so tank
/// armor keys (`0`, `1`) never collide with or drop any host key (including
/// `0`, `1`, `u64::MAX - 1`, or `u64::MAX`).
#[derive(Debug, Clone, Default)]
pub(super) struct HostKeys {
    to_internal: BTreeMap<u64, u64>,
    to_host: Vec<u64>,
}

impl HostKeys {
    fn encode(&mut self, host_key: u64) -> u64 {
        if let Some(&internal) = self.to_internal.get(&host_key) {
            return internal;
        }
        let internal = 2 + self.to_host.len() as u64;
        self.to_host.push(host_key);
        self.to_internal.insert(host_key, internal);
        internal
    }

    fn decode(&self, internal_key: u64) -> Option<u64> {
        let index = usize::try_from(internal_key.checked_sub(2)?).ok()?;
        self.to_host.get(index).copied()
    }
}

fn tank_key(slot: usize) -> u64 {
    slot as u64
}

fn tank_slot(key: u64) -> Option<usize> {
    (key < 2).then_some(key as usize)
}

/// A tank's armor with `health` left on the 0 to 100 scale.
pub(crate) fn armor_left(health: f32) -> Region {
    let full = armor();
    let capacity = f64::from(full.capacity());
    Region::with_remaining(
        full.material(),
        full.volume(),
        (capacity * f64::from(health) / f64::from(FULL_HEALTH)).clamp(0.0, capacity),
    )
    .expect("the armor's volume is in the law's range")
}

/// The engine weapon shot specification for a cannon round at `scale`.
pub(super) fn shot_spec(
    id: SourceId,
    owner: Option<u64>,
    body: BodyId,
    scale: f32,
    remaining_ticks: u32,
    push: bool,
) -> ShotSpec {
    let casing = if scale == 1.0 {
        cannon::casing()
    } else {
        Region::new(
            contacts::scaled(engine_material::SHELL, scale),
            cannon::CASING_VOLUME * scale.powi(3),
        )
        .expect("scaled casing fits the material law")
    };
    let blast = cannon::BLAST;
    let blast_push = push.then_some(blast.push).flatten().map(|push| BlastPush {
        radius: push.radius * scale,
        speed: push.speed * scale,
    });
    ShotSpec {
        id,
        owner,
        body,
        region: casing,
        section: Section::new(
            cannon::CASING.thickness * scale,
            cannon::CASING.depth * scale,
        ),
        radius: cannon::ROUND_RADIUS * scale,
        lifetime: (remaining_ticks.max(1) as f32 - 0.5) * DT,
        blast: Some(Blast {
            energy: (f64::from(blast.energy) * f64::from(scale).powi(4)) as f32,
            radius: blast.radius * scale,
            height: blast.height * scale,
            push: blast_push,
        }),
        protected: None,
    }
}

impl Tank {
    /// Charges the armor with `work` and returns what it took. Health follows
    /// the armor's integrity until a scenario rule has ended the tank.
    pub(crate) fn absorb(&mut self, work: f32) -> f32 {
        let left = self.armor.absorb(work).unwrap_or(work);
        if self.health > 0.0 {
            self.health = self.armor.normalized_health();
        }
        work - left
    }
}

/// What one shell's hit and burst did, summarized in Scorched's native units.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct ShotSummary {
    /// The struck collider and its world-space contact, with the outward normal.
    pub stopped: Option<(ColliderId, ContactPoint)>,
    /// Whether the engine weapon source retired this step (stopped or expired).
    pub retired: bool,
    /// Where the shell's energy went, in Scorched's native units.
    pub ledger: SourceLedger,
    /// Work each tank's armor absorbed, by slot.
    pub absorbed: [f32; 2],
    /// Energy of each tank's push from the burst, by slot.
    pub pushed: [f32; 2],
    /// Energy stopped by bodies outside the material model.
    pub unmodeled: f32,
    /// Shares of unmodeled energy stopped by individual host bodies declared as
    /// `Recipient::Unmodeled`.
    pub intercepted: Vec<(BodyId, f32)>,
}

/// The host has no recipients of its own: standalone Scorched, and hosts that
/// supply none.
pub(crate) struct NoRecipients;

impl Recipients for NoRecipients {
    fn near(&self, _center: Vec2, _radius: f32) -> Vec<Reachable> {
        Vec::new()
    }

    fn region(&self, _key: u64) -> Option<(Region, Section)> {
        None
    }

    fn absorb(&mut self, _key: u64, _work: f32) {}
}

/// Bridges `Duel`'s tanks and a host's `Recipients` into `Weapons::settle`,
/// scaling materials to the world's `scale` and charging results back.
pub(super) struct DuelRecipients<'a, H> {
    tanks: &'a mut [Tank; 2],
    entities: [Option<PhysicsId>; 2],
    tank_circles: Vec<Reachable>,
    scale: f32,
    host_keys: RefCell<&'a mut HostKeys>,
    host: &'a mut H,
    /// Bodies declared as unmodeled by the host or the trial's contact patch.
    host_unmodeled: RefCell<BTreeSet<BodyId>>,
    pub(super) surfaces: Option<response::Surfaces<'a>>,
}

impl<'a, H: Recipients> DuelRecipients<'a, H> {
    pub(super) fn new(
        tanks: &'a mut [Tank; 2],
        entities: [Option<PhysicsId>; 2],
        tank_circles: Vec<Reachable>,
        scale: f32,
        host_keys: &'a mut HostKeys,
        host: &'a mut H,
    ) -> Self {
        Self {
            tanks,
            entities,
            tank_circles,
            scale,
            host_keys: RefCell::new(host_keys),
            host,
            host_unmodeled: RefCell::new(BTreeSet::new()),
            surfaces: None,
        }
    }

    pub(super) fn into_host_unmodeled(self) -> BTreeSet<BodyId> {
        self.host_unmodeled.into_inner()
    }
}

impl<H: Recipients> Recipients for DuelRecipients<'_, H> {
    fn shot_contact(&self, body: BodyId) -> ShotContact {
        let contact = match &self.surfaces {
            Some(surfaces) => surfaces.contact(body),
            None => self.host.shot_contact(body),
        };
        if matches!(contact, ShotContact::Surface { .. }) {
            self.host_unmodeled.borrow_mut().insert(body);
        }
        contact
    }

    fn near(&self, center: Vec2, radius: f32) -> Vec<Reachable> {
        let mut reachable: Vec<Reachable> = self
            .tank_circles
            .iter()
            .copied()
            .filter(|circle| circle.center.distance_to(center) - circle.radius <= radius)
            .collect();
        let mut host_unmodeled = self.host_unmodeled.borrow_mut();
        let mut host_keys = self.host_keys.borrow_mut();
        for mut circle in self.host.near(center, radius) {
            match circle.recipient {
                Recipient::Tissue(key) => {
                    circle.recipient = Recipient::Tissue(host_keys.encode(key));
                }
                Recipient::Body { key, entity } => {
                    circle.recipient = Recipient::Body {
                        key: host_keys.encode(key),
                        entity,
                    };
                }
                Recipient::Unmodeled(body) => {
                    host_unmodeled.insert(body);
                }
                Recipient::Region(_) => {}
            }
            reachable.push(circle);
        }
        reachable
    }

    fn region(&self, key: u64) -> Option<(Region, Section)> {
        if let Some(slot) = tank_slot(key) {
            let (region, _) = contacts::armor_at(&self.tanks[slot].armor, self.scale)?;
            let section = Section::new(
                ARMOR_SECTION.thickness * self.scale,
                ARMOR_SECTION.depth * self.scale,
            );
            return Some((region, section));
        }
        let host_key = self.host_keys.borrow().decode(key)?;
        let (region, section) = self.host.region(host_key)?;
        // Reject invalid host sections here so Weapons treats spoiled tissue as
        // unmodeled cover instead of refusing the entire burst.
        section.validate().ok()?;
        let (seen, _) = contacts::guest_at(&region, self.scale)?;
        Some((seen, section))
    }

    fn absorb(&mut self, key: u64, work: f32) {
        if let Some(slot) = tank_slot(key) {
            let armor = &self.tanks[slot].armor;
            if let Some(seen) = contacts::armor_at(armor, self.scale) {
                let native = contacts::charged_back(armor, seen, work);
                self.tanks[slot].absorb(native);
            }
            return;
        }
        let Some(host_key) = self.host_keys.get_mut().decode(key) else {
            return;
        };
        let Some((region, _)) = self.host.region(host_key) else {
            return;
        };
        if let Some(seen) = contacts::guest_at(&region, self.scale) {
            self.host
                .absorb(host_key, contacts::charged_back(&region, seen, work));
        }
    }

    fn body(&self, body: BodyId) -> Option<u64> {
        if let Some(slot) = (0..2).find(|&slot| self.entities[slot] == Some(body.entity)) {
            return Some(tank_key(slot));
        }
        self.host
            .body(body)
            .map(|key| self.host_keys.borrow_mut().encode(key))
    }

    fn protected(&self, recipient: Recipient) -> bool {
        let host_recipient = match recipient {
            Recipient::Body { key, entity } => {
                if tank_slot(key).is_some() {
                    return false;
                }
                let Some(host_key) = self.host_keys.borrow().decode(key) else {
                    return false;
                };
                Recipient::Body {
                    key: host_key,
                    entity,
                }
            }
            Recipient::Tissue(key) => {
                let Some(host_key) = self.host_keys.borrow().decode(key) else {
                    return false;
                };
                Recipient::Tissue(host_key)
            }
            other => other,
        };
        self.host.protected(host_recipient)
    }
}

fn scale_part(part: PartLedger, factor: f64) -> PartLedger {
    PartLedger {
        budget: part.budget * factor,
        delivered: part.delivered * factor,
        absorbed: part.absorbed * factor,
        excess: part.excess * factor,
    }
}

fn scale_ledger(ledger: SourceLedger, factor: f64) -> SourceLedger {
    SourceLedger {
        kinetic: scale_part(ledger.kinetic, factor),
        payload: scale_part(ledger.payload, factor),
        beam: scale_part(ledger.beam, factor),
    }
}

/// Aggregates engine weapon events by `SourceId`, converting energies back into
/// Scorched's native units.
pub(super) fn summarize_events(
    events: &[WeaponEvent],
    scale: f32,
    host_unmodeled: &BTreeSet<BodyId>,
) -> BTreeMap<SourceId, ShotSummary> {
    let inv_energy = f64::from(scale).powi(-4);
    let mut summaries = BTreeMap::<SourceId, ShotSummary>::new();
    for event in events {
        match event {
            WeaponEvent::Stopped {
                source,
                collider,
                point,
                normal,
                ..
            } => {
                summaries.entry(*source).or_default().stopped = Some((
                    *collider,
                    ContactPoint {
                        position: *point,
                        normal: *normal,
                    },
                ));
            }
            WeaponEvent::Delivered {
                source,
                part,
                recipient,
                outcome,
            } => {
                if let Recipient::Body { key, .. } = *recipient
                    && let Some(slot) = tank_slot(key)
                {
                    let consumed = match part {
                        Part::Kinetic => outcome.consumed[1],
                        Part::Payload | Part::Beam => outcome.consumed[0],
                    };
                    summaries.entry(*source).or_default().absorbed[slot] +=
                        (f64::from(consumed) * inv_energy) as f32;
                }
            }
            WeaponEvent::Pushed {
                source,
                recipient,
                energy,
            } => {
                if let Recipient::Body { key, .. } = *recipient
                    && let Some(slot) = tank_slot(key)
                {
                    summaries.entry(*source).or_default().pushed[slot] +=
                        (f64::from(*energy) * inv_energy) as f32;
                }
            }
            WeaponEvent::Excluded {
                source,
                part,
                recipient,
                reason: Exclusion::Unmodeled,
                energy,
            } => {
                let native = (f64::from(*energy) * inv_energy) as f32;
                let entry = summaries.entry(*source).or_default();
                entry.unmodeled += native;
                if let Recipient::Unmodeled(body) = *recipient
                    && (*part == Part::Payload || host_unmodeled.contains(&body))
                {
                    if let Some((_, share)) = entry
                        .intercepted
                        .iter_mut()
                        .find(|(existing, _)| *existing == body)
                    {
                        *share += native;
                    } else {
                        entry.intercepted.push((body, native));
                    }
                }
            }
            WeaponEvent::Retired { source, ledger, .. } => {
                let entry = summaries.entry(*source).or_default();
                entry.retired = true;
                entry.ledger = scale_ledger(*ledger, inv_energy);
            }
            WeaponEvent::Excluded { .. }
            | WeaponEvent::Refused { .. }
            | WeaponEvent::Burst { .. }
            | WeaponEvent::Traced { .. } => {}
        }
    }
    summaries
}

impl Duel {
    /// The circles of each tank still in the duel, in world units, for
    /// `Weapons` blasts.
    pub(super) fn tank_circles(&self, physics: &PhysicsWorld) -> Vec<Reachable> {
        let scale = self.placement.scale;
        let thickness = ARMOR_SECTION.thickness * scale;
        let mut circles = Vec::new();
        for (slot, tank) in self.tanks.iter().enumerate() {
            if self.retired[slot].is_some() {
                continue;
            }
            let Some(motion) = physics.motion(tank.body) else {
                continue;
            };
            let recipient = Recipient::Body {
                key: tank_key(slot),
                entity: tank.body.entity,
            };
            for (offset, radius) in CHASSIS {
                circles.push(Reachable {
                    recipient,
                    center: motion.position + (offset * scale).rotate_radians(motion.angle),
                    radius: radius * scale,
                    thickness,
                });
            }
            for wheel in self.running_gear[slot].bodies().into_iter().skip(1) {
                if let Some(wheel) = physics.motion(wheel) {
                    circles.push(Reachable {
                        recipient,
                        center: wheel.position,
                        radius: self.config.wheel_tuning.radius * scale,
                        thickness,
                    });
                }
            }
        }
        circles
    }

    /// Tells each bot what `owner`'s shot cost its tank.
    pub(super) fn notify_hits_damage(&mut self, owner: Option<usize>, damage: [f32; 2]) {
        for (player, lost) in damage.into_iter().enumerate() {
            if owner.is_some_and(|owner| owner != player) && lost > 0.0 {
                self.bots[player].hit(self.tick, lost);
            }
        }
    }
}

pub(crate) mod contacts;
#[cfg(test)]
mod tests;
