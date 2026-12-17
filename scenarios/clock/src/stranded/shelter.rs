//! A lit block can shed water straight onto the ledge below it.
//! Remember where runoff collected, even after it drips away.
use super::*;
use crate::{
    fonts::CellMask,
    rain::{PUDDLE_DEPTH, RainEvent},
};
use engine_rapier::spaceling::shelter::{Protection, ShelterHistory};
use engine_water::WaterWorld;
use std::collections::BTreeMap;

/// Five centimeters up the suit, for half a second in a row.
const BOOT_HEIGHT: f32 = 0.05;
const WET_TICKS: u64 = SECOND / 2;

/// Bare stone and a step on the same cell have different flood histories.
/// A glyph replacement retires both, even at the same coordinates.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Footing {
    cell: [u8; 3],
    surface: SurfaceId,
    wood: Option<BodyId>,
}

#[derive(Default)]
pub(super) struct Shelter {
    visits: BTreeMap<Footing, ShelterHistory>,
    runoff: [CellMask; DIGIT_SLOT_COUNT],
    /// Greatest measured depth on each half of a sheltered ledge.
    high_water: BTreeMap<[u8; 3], [f32; 2]>,
    wet_ticks: u64,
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
        self.runoff.fill(CellMask::default());
        self.high_water.clear();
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
        self.visits.retain(|f, _| usize::from(f.cell[0]) != slot);
        self.high_water.retain(|key, _| usize::from(key[0]) != slot);
        self.runoff[slot] = CellMask::default();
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
        let &[left, right] = self.high_water.get(&block.key)?;
        let depth = left.min(right);
        // Leave the boot height as freeboard for the displaced water.
        (BOOT_HEIGHT..height)
            .contains(&depth)
            .then_some(if left < right { -1. } else { 1. })
    }

    fn dry(&self, block: Block) -> bool {
        let (slot, cell) = block.spot();
        !self.runoff[slot].contains(cell)
    }

    fn watch(&mut self, blocks: &[Block], rain: &RainEvent) {
        let pitch = rain.layout.pitch;
        for &block in blocks {
            if !block.covered {
                continue;
            }
            let (slot, cell) = block.spot();
            if let Some(pool) = rain.runoff(slot, cell) {
                let peaks = self.high_water.entry(block.key).or_default();
                for (peak, col) in peaks.iter_mut().zip(pool.columns()) {
                    *peak = peak.max((col.surface - col.bed) as f32);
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
        self.shelter
            .visits
            .entry(site.footing(wood))
            .or_default()
            .observe(rain.tick, SECOND, protected);
    }

    pub(super) fn better_shelter(
        &mut self,
        blocks: &[Block],
        around: Surroundings<'_>,
    ) -> Option<Block> {
        let rain = around.rain_step?;
        // Another shower can find it still standing under the last roof.
        if self.phase == Phase::Standing && self.place.block().is_some_and(|block| block.covered) {
            self.enter(Phase::Sheltering);
        }
        self.shelter.watch(blocks, rain);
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
        // A brief puddle can drain before the crossing is over. Only leave
        // this digit for waist-deep water, after at least a second of wet
        // boots and at least as long as the flight would take.
        let leave_digit = wet >= SECOND && here.runoff_reaches(rain, self.motion().position);
        let worth_trip = |block: &Block| match away(block) {
            0 => true,
            1 if leave_digit => wet >= Flight::crossing_ticks(block.feet - self.feet),
            _ => false,
        };
        // Don't descend into the runoff, or trade for a higher roof.
        // Try the same digit first, then its immediate neighbors.
        blocks
            .iter()
            .copied()
            .filter(|block| {
                block.key != here.key
                    && block.covered
                    && block.headroom <= here.headroom
                    && block.feet.y >= here.feet.y
                    && self.shelter.dry(*block)
                    && worth_trip(block)
                    && !around.near_crow(block.feet, self.layout.pitch)
                    && !around.wet(block.feet)
            })
            .min_by(|a, b| {
                away(a).cmp(&away(b)).then_with(|| {
                    a.feet
                        .distance_to(self.feet)
                        .total_cmp(&b.feet.distance_to(self.feet))
                })
            })
    }
}
