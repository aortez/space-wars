//! Matched cannon shots through a crest, a weak bed and a hollow bank.
use super::*;

pub(super) const BED: MaterialId = MaterialId(3);
pub(super) const CREST: Vec2 = Vec2::new(-2., 40.75);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hill {
    Bluff,
    Slot,
    Solid,
    Layered,
    Bank,
}

impl Hill {
    pub const PAIRS: [[Self; 2]; 3] = [
        [Self::Bluff, Self::Slot],
        [Self::Solid, Self::Layered],
        [Self::Bank, Self::Bank],
    ];

    /// Coordinates in half-metre cells from the planet centre.
    pub(super) fn cell(self, x: i32, y: i32) -> Option<MaterialId> {
        let (lip, slope) = match self {
            Self::Bluff | Self::Slot => (5, 4),
            _ => (8, 2),
        };
        let rise = 81 - (-8 - x).max(0).max((x - lip + 3).max(0) * slope);
        if y <= 68 || y > rise || x > lip {
            return None;
        }
        // The slot ends at the road. The longer path around it is still solid.
        if self == Self::Slot && x == 0 {
            return None;
        }
        if self == Self::Bank && (-12..=5).contains(&x) && y < 74 {
            return None;
        }
        let weak = matches!(self, Self::Layered | Self::Bank) && y == 74;
        Some(if weak { BED } else { MaterialId(2) })
    }

    /// Number of ticks raising the barrel from the same starting position.
    pub fn pan(self, second: bool) -> u64 {
        match self {
            Self::Bluff | Self::Slot => 8,
            Self::Solid | Self::Layered => 16,
            Self::Bank => {
                if second {
                    11
                } else {
                    12
                }
            }
        }
    }

    pub fn input(pan: u64, tick: u64) -> SurfaceTankAction {
        SurfaceTankAction {
            aim: if tick <= pan { 1. } else { 0. },
            brake: true,
            fire: tick == 61,
            ..Default::default()
        }
    }
}

impl Siege {
    pub fn wave(&self) -> Option<&engine_rapier::terrain::pulse::Wave> {
        self.world.terrain.fracture.as_ref()?.wave.as_ref()
    }

    /// Only the original grains still in flight or at rest, in planet space.
    pub fn marked(&self) -> impl Iterator<Item = Vec2> + '_ {
        self.world
            .terrain
            .fracture
            .iter()
            .flat_map(|t| &t.dust.packets)
            .filter(|p| p.on_starting_strip)
            .filter_map(|p| self.world.physics.world.motion(p.grain.body()))
            .map(|m| self.local(m.position))
    }
}
