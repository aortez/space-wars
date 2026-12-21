//! Matched cannon shots through a crest, a weak bed and a hollow bank.
use super::*;

pub(super) const BED: MaterialId = MaterialId(3);
pub(super) const CREST: Vec2 = Vec2::new(-2., 40.75);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hill {
    /// A cuttable summit above the valley road.
    Rockslide(Slope),
    /// Uniform bluff. The high profile has one more surface layer.
    Fault {
        high: bool,
    },
    Bluff,
    Slot,
    Solid,
    Layered,
    Bank,
    Overhang,
    WestPier,
    EastPier,
    Salvo,
    Shaft(Floor),
    Collision(Floor),
    Cascade(Floor),
    Pinch(Floor),
    Creep(Floor),
    Flexure(Floor),
    Keystone(Floor),
    /// A single rock mass over the service tunnel for a frame load test.
    Monolith,
    /// The same overhang with a tooth across the escape route.
    Gate,
    /// A physical slab held by an erodible joint at the tunnel mouth.
    Shear {
        short: bool,
    },
    /// A crown between two shoulders, joined in three layers.
    Cleave {
        heavy: bool,
    },
    /// One live slab with a bearing on each side of the tunnel.
    Transfer {
        short: bool,
    },
}

impl Hill {
    pub const PAIRS: [[Self; 2]; 3] = [
        [Self::Bluff, Self::Slot],
        [Self::Solid, Self::Layered],
        [Self::Bank, Self::Bank],
    ];

    pub const AFTERSHOCK: [[Self; 2]; 3] = [
        [Self::Bank, Self::Overhang],
        [Self::WestPier, Self::EastPier],
        [Self::Salvo, Self::Salvo],
    ];

    pub const COLLISION: [[Self; 2]; 3] = [
        [Self::Shaft(Floor::Solid), Self::Collision(Floor::Solid)],
        [Self::Shaft(Floor::Thin), Self::Collision(Floor::Thin)],
        [Self::Collision(Floor::Thick), Self::Collision(Floor::Thick)],
    ];

    /// Matched single-pair and cascade trials, with ticks of gun elevation.
    pub const CASCADE: [([Self; 2], u64); 3] = [
        (Self::compare_collisions(Floor::Thin), 16),
        (Self::compare_collisions(Floor::Thin), 3),
        (Self::compare_collisions(Floor::Layered), 17),
    ];

    const fn compare_collisions(floor: Floor) -> [Self; 2] {
        [Self::Collision(floor), Self::Cascade(floor)]
    }

    /// Same openings and wave budget, allowing an opposed third block.
    pub const PINCH: [([Self; 2], u64); 3] = [
        (Self::compare_pinch(Floor::Thin), 18),
        (Self::compare_pinch(Floor::Thin), 5),
        (Self::compare_pinch(Floor::Layered), 5),
    ];

    const fn compare_pinch(floor: Floor) -> [Self; 2] {
        [Self::Cascade(floor), Self::Pinch(floor)]
    }

    /// Same impacts, with and without slow crushing after the fall.
    pub const CREEP: [([Self; 2], u64); 3] = [
        (Self::compare_creep(Floor::Layered), 0),
        (Self::compare_creep(Floor::Thin), 3),
        (Self::compare_creep(Floor::Layered), 7),
    ];

    const fn compare_creep(floor: Floor) -> [Self; 2] {
        [Self::Pinch(floor), Self::Creep(floor)]
    }

    /// Same falling blocks, with and without bending of the intact floor.
    pub const FLEXURE: [([Self; 2], u64); 3] = [
        (Self::compare_flexure(Floor::Thin), 0),
        (Self::compare_flexure(Floor::Layered), 5),
        (Self::compare_flexure(Floor::Thin), 7),
    ];

    const fn compare_flexure(floor: Floor) -> [Self; 2] {
        [Self::Creep(floor), Self::Flexure(floor)]
    }

    /// Identical shots. Only the carved rock changes between runs.
    pub const KEYSTONE: [([Self; 2], u64); 3] = [
        (
            [Self::Keystone(Floor::Vault), Self::Keystone(Floor::Thin)],
            11,
        ),
        (
            [Self::Keystone(Floor::Pier), Self::Keystone(Floor::Notched)],
            14,
        ),
        (
            [
                Self::Keystone(Floor::Notched),
                Self::Keystone(Floor::Undercut),
            ],
            7,
        ),
    ];

    pub(super) fn bends(self) -> bool {
        matches!(
            self,
            Self::Overhang
                | Self::WestPier
                | Self::EastPier
                | Self::Salvo
                | Self::Shaft(_)
                | Self::Collision(_)
                | Self::Cascade(_)
                | Self::Pinch(_)
                | Self::Creep(_)
                | Self::Flexure(_)
                | Self::Keystone(_)
        )
    }

    pub(super) fn hollow(self) -> bool {
        self == Self::Bank || self.bends()
    }

    pub(super) fn suspended(self) -> bool {
        matches!(
            self,
            Self::Shear { .. } | Self::Transfer { .. } | Self::Cleave { .. }
        )
    }

    // The two-bearing roof straddles the radial gravity line. The single
    // bearing experiments keep their original position on the hillside.
    pub(crate) fn roof_center(self) -> i32 {
        if matches!(self, Self::Transfer { .. }) {
            0
        } else {
            -10
        }
    }

    pub(crate) fn cap(self, x: i32, y: i32) -> bool {
        let top = if matches!(
            self,
            Self::Shear { short: true } | Self::Transfer { short: true }
        ) {
            65
        } else {
            110
        };
        let radius = (2 + 2 * (y - 45).max(0)).min(29);
        (40..=top).contains(&y) && (x - self.roof_center()).abs() <= radius
    }

    /// Coordinates in half-metre cells from the planet centre.
    pub(super) fn cell(self, x: i32, y: i32) -> Option<MaterialId> {
        if let Self::Rockslide(slope) = self
            && y > 68
        {
            return Some(if slope.rock(x, y) {
                MaterialId(1)
            } else {
                MaterialId::VOID
            });
        }
        if let Self::Fault { high } = self
            && y > 68
        {
            let height = 1 + i32::from(high);
            let roof = (81 + height + (x + 10).div_euclid(2)).min(92 + height - (x - 5).max(0) * 2);
            let floor = if x <= -11 { 69 } else { 76 + ((x + 10) / 6) };
            let solid = (-30..=12).contains(&x) && (floor..=roof).contains(&y);
            return Some(if solid {
                MaterialId(1)
            } else {
                MaterialId::VOID
            });
        }
        if (matches!(self, Self::Monolith | Self::Gate) || self.suspended()) && y >= 34 {
            if let Self::Cleave { heavy } = self {
                return Some(if terrain::fracture::cleave::cell(x, y, heavy) {
                    MaterialId(1)
                } else {
                    MaterialId::VOID
                });
            }
            // Leave the floor intact. The vertical cutter severs the link
            // between the left bank and the tapered cap.
            let slab = self.cap(x, y);
            let x = x - self.roof_center();
            let left = (-42..-3).contains(&x) && y <= 40 && !(x >= -22 && y < 38);
            let pin = x == -3 && y == 40;
            let right = matches!(self, Self::Transfer { .. })
                && ((x == 3 && y == 40)
                    || ((4..=42).contains(&x) && y <= 40 && (x > 22 || y >= 38)));
            let tooth = self == Self::Gate && x == -8 && (36..38).contains(&y);
            return Some(if left || pin || right || slab || tooth {
                MaterialId(1)
            } else {
                MaterialId::VOID
            });
        }
        if let Self::Shaft(floor)
        | Self::Collision(floor)
        | Self::Cascade(floor)
        | Self::Pinch(floor)
        | Self::Creep(floor)
        | Self::Flexure(floor)
        | Self::Keystone(floor) = self
            && let Some(material) = floor.cell(x, y)
        {
            return Some(material);
        }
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
        let pier = match self {
            Self::WestPier => (-2..=-1).contains(&x),
            Self::EastPier => (-1..=0).contains(&x),
            _ => false,
        };
        if self.hollow() && (-12..=5).contains(&x) && y < 74 && !pier {
            return None;
        }
        let weak = (self == Self::Layered || self.hollow()) && y == 74;
        Some(if weak { BED } else { MaterialId(2) })
    }

    /// Number of ticks raising the barrel from the same starting position.
    pub fn pan(self, second: bool) -> u64 {
        match self {
            Self::Bluff | Self::Slot => 8,
            Self::Solid | Self::Layered => 16,
            Self::Overhang | Self::WestPier | Self::EastPier => 12,
            Self::Shaft(floor)
            | Self::Collision(floor)
            | Self::Cascade(floor)
            | Self::Pinch(floor)
            | Self::Creep(floor)
            | Self::Flexure(floor)
            | Self::Keystone(floor) => floor.pan(second),
            Self::Salvo => 21,
            Self::Monolith
            | Self::Gate
            | Self::Shear { .. }
            | Self::Transfer { .. }
            | Self::Cleave { .. }
            | Self::Fault { .. }
            | Self::Rockslide(_) => 0,
            Self::Bank => {
                if second {
                    11
                } else {
                    12
                }
            }
        }
    }

    pub fn opening(self, second: bool, tick: u64) -> SurfaceTankAction {
        let mut input = Self::input(self.pan(second), tick);
        if self == Self::Salvo {
            let lower = if second { 4 } else { 5 };
            if (77..77 + lower).contains(&tick) {
                input.aim = -1.;
            }
            input.fire |= tick == 180;
        }
        input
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
