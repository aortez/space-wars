//! Numbered parts are independent masonry. Part zero is the fixed quarry,
//! including the rock still joined to it through the laser target.
use super::*;
use engine_rapier::terrain::PreparedRelease;
use seam::{BEDROCK, CLAY, SANDSTONE};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
pub enum Site {
    #[default]
    Tower,
    Vault,
    Stack,
    Rib,
    Braced,
    Crown,
    Props,
    Moon(planet::Arena),
}

impl Site {
    pub fn label(self) -> &'static str {
        match self {
            Self::Tower => "Tower",
            Self::Vault => "Vault",
            Self::Stack => "Stack",
            Self::Rib => "Short rib",
            Self::Braced => "Long rib",
            Self::Crown => "Crown",
            Self::Props => "Props",
            Self::Moon(arena) => arena.label(),
        }
    }

    pub(in crate::response) fn next(self) -> Self {
        match self {
            Self::Tower => Self::Vault,
            Self::Vault => Self::Stack,
            Self::Stack => Self::Rib,
            Self::Rib => Self::Braced,
            Self::Braced => Self::Crown,
            Self::Crown => Self::Props,
            Self::Props => Self::Tower,
            Self::Moon(arena) => Self::Moon(arena.next()),
        }
    }
    pub(in crate::response) fn spawn(self, seat: usize) -> Vec2 {
        match (seat, self) {
            (_, Self::Moon(arena)) => arena.spawn(seat),
            (0, Self::Crown | Self::Props) => Vec2::new(-19.5, -15.4),
            (0, _) => Vec2::new(-19.5, -7.4),
            (_, Self::Crown | Self::Props) => Vec2::new(2.5, -15.4),
            _ => Vec2::new(3., -15.4),
        }
    }

    // Three 80 t courses sit on a shelf joined to the wall by a pin.
    // The short props leave air under the shelf until it drops.
    fn crown(self, x: i32, y: i32) -> (usize, MaterialId) {
        if y <= PIT_FLOOR
            || x == -16 && y < -28
            || self == Self::Props && matches!(x, -8 | 16) && y <= PIT_FLOOR + 3
            || x == -15 && y == -28
        {
            (0, BEDROCK)
        } else if x == -16 && y == -28 {
            (0, SANDSTONE)
        } else if (-14..=25).contains(&x) && (-29..=2).contains(&y) {
            let course = ((y + 29) / 8) as usize;
            (
                course,
                if course.is_multiple_of(2) {
                    BEDROCK
                } else {
                    SANDSTONE
                },
            )
        } else {
            (0, MaterialId::VOID)
        }
    }

    fn part(self, at: CellCoord) -> (usize, MaterialId) {
        let x = at.x - FIELD_WIDTH as i32 / 2;
        let y = at.y - self.height() as i32 / 2;
        if let Self::Moon(a) = self {
            return a.part(x, y);
        }
        if matches!(self, Self::Crown | Self::Props) {
            return self.crown(x, y);
        }
        let tower = matches!(self, Self::Tower | Self::Vault);
        let vault = self == Self::Vault;
        let inset = (-18 - y).clamp(0, 4);
        if y <= PIT_FLOOR || (x <= -10 - inset || x >= 24 + inset) && y <= -18 {
            return (0, BEDROCK);
        }
        if tower {
            if x == -16 && y < -12 {
                return (0, BEDROCK);
            }
            if x == -16 && y == -12 || (-16..=-13).contains(&x) && (-11..=22).contains(&y) {
                return (0, SANDSTONE);
            }
        } else if x == -12 && (-17..=-7).contains(&y) {
            return (0, SANDSTONE);
        }

        // Lower piers, chamber ceiling, upper piers and main beam.
        // The vault adds corbels and a second course to the ceiling.
        let post = if tower { -1 } else { 0 };
        let mid = if vault { -16 } else { -17 };
        for (i, axis) in [post, 18].into_iter().enumerate() {
            let dx = (x - axis).abs();
            if y < -18 && dx <= 1 + i32::from(vault && y == -19) {
                return (1 + i, BEDROCK);
            }
            if (mid..-6).contains(&y) && dx <= 1 {
                return (4 + i, SANDSTONE);
            }
        }
        if (post - 3..=21).contains(&x) && (-18..mid).contains(&y) {
            return (3, if vault { SANDSTONE } else { CLAY });
        }
        let edge = if tower { -4 } else { -14 };
        if (edge..=21).contains(&x) && (-6..=-5).contains(&y) {
            let rib = match self {
                Self::Rib => 4,
                Self::Braced => 5,
                _ => -1,
            };
            return (6, if x.abs() <= rib { BEDROCK } else { SANDSTONE });
        }
        if !tower {
            if (-4..12).contains(&y) {
                if (-13..=-9).contains(&x) {
                    return (7, SANDSTONE);
                }
                if (15..=19).contains(&x) {
                    return (8, SANDSTONE);
                }
            }
            if (-14..=20).contains(&x) && (12..=13).contains(&y) {
                return (9, BEDROCK);
            }
        }
        (0, MaterialId::VOID)
    }

    fn height(self) -> u32 {
        if self == Self::Moon(planet::Arena::Crag) {
            265
        } else {
            FIELD_HEIGHT
        }
    }
    pub(in crate::response) fn terrain(self) -> Terrain {
        Terrain::generate(
            FIELD_WIDTH,
            self.height(),
            CELL_SIZE,
            seam::MATERIALS
                .map(|id| Material {
                    id,
                    hardness: seam::hardness(id),
                })
                .to_vec(),
            |at| self.part(at).1,
        )
        .expect("bounded quarry")
    }
}

impl ScorchedState {
    pub(in crate::response) fn enable_demolition(&mut self, site: Site) {
        self.tanks[0].elevation = cannon::MIN_ELEVATION;
        let f = &self.terrain[0].terrain;
        let mut groups = BTreeMap::<usize, Vec<_>>::new();
        let mut initial = [0; 3];
        for (i, c) in f.cells().iter().enumerate() {
            if c.material == MaterialId::VOID {
                continue;
            }
            let at = CellCoord::new(
                (i % FIELD_WIDTH as usize) as i32,
                (i / FIELD_WIDTH as usize) as i32,
            );
            initial[seam::MATERIALS
                .iter()
                .position(|&m| m == c.material)
                .unwrap()] += 1;
            let part = site.part(at).0;
            if part > 0 {
                groups.entry(part).or_default().push(at);
            }
        }
        let n = groups.len();
        if n > 0 {
            let plan = PreparedRelease::partition(f, groups.into_values()).unwrap();
            assert_eq!(plan.fragment_count(), n);
            assert!(
                self.duel
                    .materials()
                    .0
                    .commit(&mut self.physics, vec![(0, plan)])
                    .is_ok(),
                "separate courses fit"
            );
        }
        if let Site::Moon(a) = site {
            self.start_moon(a);
        }
        self.response.as_mut().unwrap().demolition = Some(Box::new(Structure {
            report: DemolitionReport {
                site,
                initial,
                ..Default::default()
            },
            ..Default::default()
        }));
    }
}
