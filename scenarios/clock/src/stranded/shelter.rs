//! A lit block can shed water straight onto the ledge below it.
//! Remember where runoff collected, even after it drips away.
mod gauge;
mod levels;
mod tide;

use super::*;
use crate::{
    fonts::CellMask,
    rain::{PUDDLE_DEPTH, RainEvent},
};
use engine_rapier::spaceling::shelter::{Protection, ShelterHistory};
use engine_water::WaterWorld;
use gauge::StepGauge;
use std::collections::BTreeMap;

/// Five centimeters up the suit, for half a second in a row.
const BOOT_HEIGHT: f32 = 0.05;
const WET_TICKS: u64 = SECOND / 2;
/// How much extra charge a better site is worth. The landing reserve
/// must still be available on every route.
pub(super) const DETOUR_ENERGY: f32 = 0.06;

/// Bare stone and a step on the same cell have different flood histories.
/// A glyph replacement retires both, even at the same coordinates.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Footing {
    cell: [u8; 3],
    surface: SurfaceId,
    wood: Option<BodyId>,
}

/// Where this particular offcut was left.
struct Step {
    site: Block,
    /// A step discovered during an interrupted climb can offer shelter
    /// without a completed delivery to resume.
    delivery: Option<scavenging::Trip>,
    /// Compare installed steps at their actual heights. The spare
    /// can turn on end when lifted onto a previously dry shelf.
    installed: Option<StepGauge>,
    /// Compare possible moves at the original height on this digit.
    gauges: BTreeMap<[u8; 3], StepGauge>,
}

#[derive(Default)]
struct WaterMark {
    peaks: [f32; 2],
    samples: u64,
}

pub(super) enum Refuge {
    Roof(Block),
    Step(Block, ColliderId, Vec2),
}

#[derive(Default)]
pub(super) struct Shelter {
    pub(super) bank: tide::FloodLine,
    visits: BTreeMap<Footing, ShelterHistory>,
    /// Count observed changes even after the old surfaces are gone.
    changes: [u8; DIGIT_SLOT_COUNT],
    losses: BTreeMap<[u8; 3], u8>,
    runoff: [CellMask; DIGIT_SLOT_COUNT],
    /// Greatest measured depth on each half of a sheltered ledge.
    high_water: BTreeMap<[u8; 3], WaterMark>,
    steps: BTreeMap<BodyId, Step>,
    wet_ticks: u64,
    hop: levels::Hop,
    pub(super) moved: bool,
}

impl Block {
    fn footing(self, wood: Option<BodyId>) -> Footing {
        Footing {
            cell: self.key,
            surface: self.surface,
            wood,
        }
    }

    fn runoff_reaches(self, rain: &RainEvent, at: Vec2) -> bool {
        let (slot, cell) = self.spot();
        rain.runoff(slot, cell)
            .is_some_and(|pool| WaterWorld::sample_pools(std::slice::from_ref(pool), at).is_some())
    }

    pub(super) fn wet_boot(self, rain: &RainEvent, feet: Vec2, angle: f32) -> bool {
        self.runoff_reaches(rain, feet + Vec2::Y.rotate_radians(angle) * BOOT_HEIGHT)
    }

    pub(super) fn spot(self) -> (usize, GridCell) {
        let [slot, x, y] = self.key;
        (
            usize::from(slot),
            GridCell {
                x: x as i8,
                y: y as i8,
            },
        )
    }
}

impl Shelter {
    fn begin_shower(&mut self) {
        self.hop = levels::Hop::default();
        self.runoff.fill(CellMask::default());
        self.high_water.clear();
        for step in self.steps.values_mut() {
            for gauge in step.gauges.values_mut().chain(&mut step.installed) {
                gauge.begin_shower();
            }
        }
        self.wet_ticks = 0;
        self.moved = false;
        for history in self.visits.values_mut() {
            history.begin_storm();
        }
    }

    pub(super) fn protection(&self, site: Block, wood: Option<BodyId>) -> Protection {
        self.visits
            .get(&site.footing(wood))
            .map_or(Protection::Untested, ShelterHistory::protection)
    }

    pub(super) fn forget_digit(&mut self, slot: usize) {
        self.changes[slot] = self.changes[slot].saturating_add(1);
        self.losses.retain(|key, _| usize::from(key[0]) != slot);
        self.visits.retain(|f, _| usize::from(f.cell[0]) != slot);
        self.high_water.retain(|key, _| usize::from(key[0]) != slot);
        self.steps
            .retain(|_, step| usize::from(step.site.key[0]) != slot);
        self.runoff[slot] = CellMask::default();
    }

    /// Count a missing step once, when committing to a search.
    pub(super) fn lost_step(&mut self, site: Block) {
        let count = self.losses.entry(site.key).or_default();
        *count = count.saturating_add(1);
    }

    /// Give a repair one chance on the original ledge. After repeated
    /// losses or digit changes, prefer a steadier site if one is in reach.
    /// A wet bare ledge can still make a good foundation for a step.
    pub(super) fn build_preference(&self, site: Block, wood: BodyId) -> (bool, Protection) {
        let changes = self.changes[usize::from(site.key[0])];
        let losses = self.losses.get(&site.key).copied().unwrap_or_default();
        (changes < 2 && losses < 2, self.protection(site, Some(wood)))
    }

    pub(super) fn step_sites(&self, layout: Layout, around: Surroundings<'_>) -> Vec<Block> {
        if self.high_water.is_empty() {
            return Vec::new();
        }
        blocks(layout, around.surfaces)
            .into_iter()
            .filter(|b| {
                b.covered
                    && self.high_water.contains_key(&b.key)
                    && !around.near_crow(b.feet, layout.pitch)
            })
            .collect()
    }

    pub(super) fn measured(&self, block: Block) -> bool {
        self.high_water.contains_key(&block.key)
    }

    /// Pick the less flooded half where a step of this height would
    /// have kept the boots clear. Already dry ledges need no work.
    pub(super) fn step_side(&self, block: Block, height: f32) -> Option<f32> {
        Some(StepGauge::new(self.high_water.get(&block.key)?.peaks, height)?.side())
    }

    /// A late change of digit can leave a dry-looking ledge that
    /// missed part of the shower. Wait for a complete reading.
    pub(super) fn depths(&self, site: Block) -> Option<[f32; 2]> {
        let mark = self.high_water.get(&site.key)?;
        (mark.samples == crate::rain::RAINING_TICKS).then_some(mark.peaks)
    }

    /// Prefer a lower roof on higher ground, on a stable digit.
    pub(super) fn backup_depths(&self, home: Block, site: Block) -> Option<[f32; 2]> {
        if site.headroom >= home.headroom
            || site.feet.y <= home.feet.y
            || self.changes[usize::from(site.key[0])] >= 2
        {
            return None;
        }
        self.depths(site)
    }

    /// A bare ledge is worth scouting if water reached the roof or
    /// the gap, yet neither half of the landing collected a puddle.
    pub(super) fn scout_depth(&self, home: Block, site: Block) -> Option<f32> {
        let [left, right] = self.backup_depths(home, site)?;
        let depth = left.max(right);
        (!self.dry(site)
            && f64::from(depth) < PUDDLE_DEPTH
            && self.protection(site, None) == Protection::Untested)
            .then_some(depth)
    }

    /// Actual dry footing wins. Between two unproven steps a full
    /// shower can show that the unoccupied one flooded even longer.
    /// This influences the choice without awarding a successful visit.
    pub(super) fn compare_steps(&self, a: BodyId, b: BodyId) -> std::cmp::Ordering {
        let reading = |wood| {
            let step = &self.steps[&wood];
            (
                self.protection(step.site, Some(wood)),
                step.installed.as_ref(),
            )
        };
        let (pa, ga) = reading(a);
        let (pb, gb) = reading(b);
        if pa != Protection::Proven
            && pb != Protection::Proven
            && let (Some(x), Some(y)) = (ga, gb)
        {
            let runoff = x.drier_than(y).cmp(&y.drier_than(x));
            if !runoff.is_eq() {
                return runoff;
            }
        }
        pa.cmp(&pb)
    }

    /// A new step may have no history, or both sites may have
    /// flooded before. Compare their actual heights in this storm.
    fn drier_now(&self, a: BodyId, b: BodyId) -> bool {
        self.steps[&a]
            .installed
            .as_ref()
            .zip(self.steps[&b].installed.as_ref())
            .is_some_and(|(there, here)| there.drier_now(here))
    }

    pub(super) fn delivery(&self, wood: BodyId) -> Option<scavenging::Trip> {
        self.steps.get(&wood)?.delivery
    }

    pub(super) fn knows_step(&self, wood: BodyId, site: Block) -> bool {
        self.steps.get(&wood).is_some_and(|step| step.site == site)
    }

    /// A mark in memory is a place to look, never a guarantee of support.
    pub(super) fn steps(&self) -> impl ExactSizeIterator<Item = (BodyId, Block)> + '_ {
        self.steps.iter().map(|(&wood, step)| (wood, step.site))
    }

    /// Compare only ledges of the same digit with readings from
    /// the shower that prompted this build. Replacing a lost piece
    /// at the same site retires the old mark.
    pub(super) fn remember_step(&mut self, wood: BodyId, site: Block, height: Option<f32>) {
        self.steps.retain(|_, step| step.site != site);
        let gauges = self
            .high_water
            .iter()
            .filter(|(key, _)| key[0] == site.key[0])
            .filter_map(|(&key, mark)| Some((key, StepGauge::new(mark.peaks, height?)?)))
            .collect();
        self.steps.insert(
            wood,
            Step {
                site,
                delivery: None,
                installed: None,
                gauges,
            },
        );
    }

    /// Keep the last delivery of each piece for later work. Moving
    /// within a digit leaves its original comparison marks intact.
    pub(super) fn delivered(
        &mut self,
        wood: BodyId,
        site: Block,
        trip: scavenging::Trip,
        top: Option<Vec2>,
    ) {
        if let Some(step) = self.steps.get_mut(&wood) {
            step.installed = top.map(|point| StepGauge::installed(point - site.feet));
            step.site = site;
            step.delivery = Some(trip);
        }
    }

    /// Don't repeat an interrupted approach until there is new evidence.
    pub(super) fn attempted_move(&mut self, wood: BodyId) {
        if let Some(step) = self.steps.get_mut(&wood) {
            for gauge in step.gauges.values_mut() {
                gauge.forget_previous();
            }
        }
    }

    /// Use the smaller saving of the last two showers, in ticks. A
    /// missing reading is unknown, even when the ledge looks dry now.
    pub(super) fn improvement(&self, wood: BodyId, there: Block) -> Option<(f32, u64)> {
        let step = self.steps.get(&wood)?;
        let source = step.gauges.get(&step.site.key)?;
        let target = step.gauges.get(&there.key)?;
        Some((target.side(), source.saved(target)?))
    }

    fn dry(&self, block: Block) -> bool {
        let (slot, cell) = block.spot();
        !self.runoff[slot].contains(cell)
    }

    fn watch(&mut self, blocks: &[Block], rain: &RainEvent, suit: SpacelingSpec) {
        let visor = suit.half_height() + suit.half_segment;
        let pitch = rain.layout.pitch;
        for &block in blocks {
            if !block.covered {
                continue;
            }
            let (slot, cell) = block.spot();
            if let Some(pool) = rain.runoff(slot, cell) {
                let mark = self.high_water.entry(block.key).or_default();
                if rain.tick <= crate::rain::RAINING_TICKS {
                    mark.samples += 1;
                }
                for (i, (peak, col)) in mark.peaks.iter_mut().zip(pool.columns()).enumerate() {
                    let depth = (col.surface - col.bed) as f32;
                    *peak = peak.max(depth);
                    for step in self.steps.values_mut() {
                        if step.site.key == block.key
                            && let Some(gauge) = &mut step.installed
                        {
                            gauge.observe_step(i, depth, visor);
                        }
                        if let Some(gauge) = step.gauges.get_mut(&block.key) {
                            gauge.observe(i, depth);
                        }
                    }
                }
            }
            if !self.dry(block) {
                continue;
            }
            // A dry landing can still be under a drip. Look for water
            // on the ledge, on its roof or falling in the gap between.
            let roof = GridCell {
                x: cell.x,
                y: cell.y + block.headroom as i8 + 1,
            };
            let puddle = |at| {
                rain.runoff(slot, at)
                    .is_some_and(|pool| pool.columns().any(|c| c.surface - c.bed >= PUDDLE_DEPTH))
            };
            let gap = (f32::from(block.headroom) + 1.0 - 2.0 * CELL_HALF) * pitch;
            if puddle(cell)
                || puddle(roof)
                || rain.water.parcels().iter().any(|drop| {
                    let offset = drop.position - block.feet;
                    offset.x.abs() < CELL_HALF * pitch && (0.0..gap).contains(&offset.y)
                })
            {
                self.runoff[slot].0 |= 1 << bit(cell);
            }
        }
    }
}

impl Stranded {
    /// Only an advancing tick can teach the pilot about a landing. Check
    /// the suit's contact before runoff can send it to another roof.
    pub(super) fn observe_shelter(
        &mut self,
        world: &PhysicsWorld,
        suit: SpacelingSnapshot,
        rain: &RainEvent,
    ) {
        if rain.tick == 1 {
            self.shelter.begin_shower();
        }
        self.shelter.bank.observe(rain);
        let (Some(site), Some(contact)) = (self.perch, suit.support) else {
            return;
        };
        if !site.covered
            || self.place.block() != Some(site)
            || !matches!(self.phase, Phase::Standing | Phase::Sheltering)
            || suit.balance != SpacelingBalance::Balanced
        {
            return;
        }
        let wood = if contact.collider.entity == perch() {
            None
        } else {
            let Some(piece) = self.supporting_step(world, site, contact.collider) else {
                return;
            };
            Some(piece)
        };
        let protected = !site.wet_boot(rain, self.feet, self.angle);
        // Lingering runoff can soak the boots, but a dry drain cycle
        // tells us little about the roof.
        if protected && rain.tick > crate::rain::RAINING_TICKS {
            return;
        }
        let record = self.shelter.visits.entry(site.footing(wood)).or_default();
        record.observe(rain.tick, SECOND, protected);
        // An interrupted climb can still have left a useful step.
        // The job stays abandoned. Require actual dry support first.
        if let Some(piece) = wood
            && record.protection() == Protection::Proven
            && !self.shelter.knows_step(piece, site)
        {
            self.shelter.remember_step(piece, site, None);
            if let Some(trip) = &mut self.trip {
                trip.confirm_shelter(piece, site);
            }
        }
    }

    /// Prefer a low roof on arrival and a short crossing during runoff.
    /// Within that group use experience only if the extra flight cost
    /// stays within six percent of a full pack.
    fn preferred_cover(
        &self,
        options: impl Iterator<Item = Block>,
        priority: impl Fn(&Block) -> u8,
    ) -> Option<Block> {
        let roofs: Vec<_> = options.collect();
        let nearer = |a: &Block, b: &Block| {
            a.feet
                .distance_to(self.feet)
                .total_cmp(&b.feet.distance_to(self.feet))
        };
        let first = roofs
            .iter()
            .min_by(|a, b| priority(a).cmp(&priority(b)).then_with(|| nearer(a, b)))?;
        let cost = |b: &Block| self.departure_energy(b.feet - self.feet);
        let limit = cost(first) + DETOUR_ENERGY;
        let benefit = |b: &Block| self.shelter.protection(*b, None);
        roofs
            .iter()
            .filter(|b| priority(b) == priority(first) && cost(b) <= limit)
            .min_by(|a, b| benefit(b).cmp(&benefit(a)).then_with(|| nearer(a, b)))
            .copied()
    }

    /// Rain can replace the floor on final approach. Finish a landing
    /// on a real dry panel if a charge there would put shelter in reach.
    pub(super) fn can_land_for_charge(
        &self,
        world: &PhysicsWorld,
        blocks: &[Block],
        around: Surroundings<'_>,
    ) -> bool {
        self.recharge_stop(world, around).is_some_and(|stop| {
            blocks.iter().any(|b| {
                self.departure_energy(b.feet - stop) <= 1. && self.clear_cover(world, b, around)
            })
        })
    }

    pub(super) fn recharge_stop(
        &self,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
    ) -> Option<Vec2> {
        let Place::Floor(at) = self.place else {
            return None;
        };
        if !around.rain_panels || self.flight.is_none() {
            return None;
        }
        let stop = self.ground(world, around, at.x)?;
        let radius = self.spaceling.spec().radius;
        // Directly above a dry landing, use the landing reserve to
        // finish braking. Pulling away would only spend it hovering.
        let above = (self.feet.x - stop.x).abs() < radius && self.feet.y >= stop.y;
        ((stop.y - at.y).abs() < radius
            && !around.wet(stop)
            && (above || self.reachable(world, stop)))
        .then_some(stop)
    }

    fn clear_cover(&self, world: &PhysicsWorld, block: &Block, around: Surroundings<'_>) -> bool {
        block.covered
            && !around.near_crow(block.feet, self.layout.pitch)
            && !around.wet(block.feet)
            && self.clear_perch(world, block)
    }

    pub(super) fn accessible_cover(
        &self,
        world: &PhysicsWorld,
        block: &Block,
        around: Surroundings<'_>,
    ) -> bool {
        self.reachable(world, block.feet) && self.clear_cover(world, block, around)
    }

    /// No need to scout or risk another lift when a low roof in
    /// reach has already kept the pilot dry.
    pub(super) fn has_proven_roof(
        &self,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        sites: &[Block],
        home: Block,
    ) -> bool {
        sites.iter().any(|b| {
            b.headroom <= home.headroom
                && self.shelter.protection(*b, None) == Protection::Proven
                && self.accessible_cover(world, b, around)
        })
    }

    pub(super) fn rain_cover(
        &self,
        world: &PhysicsWorld,
        blocks: &[Block],
        around: Surroundings<'_>,
    ) -> Option<Block> {
        let roofs = blocks
            .iter()
            .copied()
            .filter(|b| self.accessible_cover(world, b, around));
        self.preferred_cover(roofs, |b| b.headroom)
    }

    pub(super) fn better_shelter(
        &mut self,
        world: &PhysicsWorld,
        blocks: &[Block],
        around: Surroundings<'_>,
    ) -> Option<Refuge> {
        let rain = around.rain_step?;
        // Another shower can find it still standing under the last roof.
        if self.phase == Phase::Standing && self.place.block().is_some_and(|block| block.covered) {
            self.enter(Phase::Sheltering);
        }
        self.shelter.watch(blocks, rain, self.spaceling.spec());
        // One move for runoff per shower. A lost foothold, a crow or
        // rising floor water still gets its usual response.
        if self.shelter.moved {
            return None;
        }
        let here = self.place.block();
        if self.phase != Phase::Sheltering
            || !here.is_some_and(|block| block.wet_boot(rain, self.feet, self.angle))
        {
            self.shelter.wet_ticks = 0;
            return None;
        }
        self.shelter.wet_ticks += 1;
        let wet = self.shelter.wet_ticks;
        if wet < WET_TICKS {
            return None;
        }
        let here = here?;
        let away = |block: &Block| block.key[0].abs_diff(here.key[0]);
        // A brief puddle can drain before the crossing is over. Only
        // cross to another bare roof for waist-deep water, after at
        // least a second of wet boots and the expected flight time.
        let leave_digit = wet >= SECOND && here.runoff_reaches(rain, self.motion().position);
        let worth_trip = |block: &Block| match away(block) {
            0 => true,
            1 if leave_digit => wet >= Flight::crossing_ticks(block.feet - self.feet),
            _ => false,
        };
        // Don't descend into the runoff, or trade for a higher roof.
        // Try the same digit first, then its immediate neighbors.
        let roofs = blocks.iter().copied().filter(|block| {
            block.key != here.key
                && block.headroom <= here.headroom
                && block.feet.y >= here.feet.y
                && self.shelter.dry(*block)
                && worth_trip(block)
                && self.accessible_cover(world, block, around)
        });
        if let Some(roof) = self.preferred_cover(roofs, away) {
            return Some(Refuge::Roof(roof));
        }
        self.step_out_of_runoff(world, blocks, around, here)
    }

    /// The stone under an installed step can flood while its top
    /// stays dry. Check the wood itself. Keep the pilot's weight on
    /// a loose step, which can float away if left unattended.
    fn step_out_of_runoff(
        &self,
        world: &PhysicsWorld,
        blocks: &[Block],
        around: Surroundings<'_>,
        here: Block,
    ) -> Option<Refuge> {
        if self.shelter.steps().all(|(_, site)| site.key == here.key) {
            return None;
        }
        let support = self.spaceling.snapshot(world)?.support?.collider;
        let from = if support.entity == perch() {
            None
        } else {
            let step = self.supporting_step(world, here, support)?;
            // Rain can catch a builder between salvage trips. The
            // upper step is still a way out if the new site floods.
            if !here.braced(world, step) && !self.salvaged(step) {
                return None;
            }
            Some(step)
        };
        let landing = |(id, site): (BodyId, Block)| {
            if site.key == here.key || site.feet.y < here.feet.y || site.headroom > here.headroom {
                return None;
            }
            // Only cross to the next digit after a second of wet
            // boots and evidence that its step offers better shelter.
            let away = site.key[0].abs_diff(here.key[0]);
            match away {
                0 => {}
                1 if self.shelter.wet_ticks >= SECOND => {
                    let better = match from {
                        Some(step) => {
                            self.shelter.compare_steps(id, step).is_gt()
                                || self.shelter.drier_now(id, step)
                        }
                        None => self.shelter.protection(site, Some(id)) == Protection::Proven,
                    };
                    if !better {
                        return None;
                    }
                }
                _ => return None,
            }
            let (site, wood, top) = self.step_landing(world, blocks, around, site, id)?;
            self.reachable(world, top)
                .then_some((away, Refuge::Step(site, wood, top)))
        };
        self.shelter
            .steps()
            .filter_map(landing)
            .min_by_key(|(away, _)| *away)
            .map(|(_, step)| step)
    }
}
