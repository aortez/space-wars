//! Two voids in the hollow bank, separated by a floor of intact cells.
use super::*;
use engine_terrain::CellCoord;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Floor {
    Fixed,
    Thin,
    Solid,
    Layered,
    Thick,
}

impl Floor {
    pub(crate) const TOP: i32 = 48;
    pub(crate) const LEFT: i32 = -12;
    pub(crate) const WIDTH: usize = 18;
    pub const PAIRS: [[Self; 2]; 3] = [
        [Self::Fixed, Self::Thin],
        [Self::Solid, Self::Layered],
        [Self::Thick, Self::Thick],
    ];

    pub(super) fn pan(self, second: bool) -> u64 {
        match self {
            Self::Fixed | Self::Thin => 19,
            Self::Solid | Self::Layered => 17,
            Self::Thick => {
                if second {
                    19
                } else {
                    18
                }
            }
        }
    }

    /// Local height of the underside of the intact floor, in metres.
    pub fn underside(self) -> f32 {
        (self.bottom() as f32 - 0.5) * 0.5
    }

    pub(crate) fn bottom(self) -> i32 {
        Self::TOP
            - match self {
                Self::Fixed | Self::Thin => 2,
                Self::Solid | Self::Layered => 4,
                Self::Thick => 5,
            }
    }

    pub(super) fn cell(self, x: i32, y: i32) -> Option<MaterialId> {
        if !(Self::LEFT..Self::LEFT + Self::WIDTH as i32).contains(&x) {
            return None;
        }
        let bottom = self.bottom();
        if (Self::TOP..=68).contains(&y) || (bottom - 12..bottom).contains(&y) {
            Some(MaterialId::VOID)
        } else if y == bottom && matches!(self, Self::Layered | Self::Thick) {
            Some(hill::BED)
        } else {
            None
        }
    }
}

impl Siege {
    /// Current mass of moving terrain cells and full-size clods whose
    /// centres have passed below the original underside in this shaft.
    /// Fines and solid terrain still in the planet field are excluded.
    pub fn below_floor(&self) -> f32 {
        let Site::Shock(
            Hill::Shaft(floor)
            | Hill::Collision(floor)
            | Hill::Cascade(floor)
            | Hill::Pinch(floor)
            | Hill::Creep(floor)
            | Hill::Flexure(floor),
        ) = self.site
        else {
            return 0.;
        };
        let line = floor.underside();
        let below = |p| {
            let local = self.local(p);
            local.y < line && (-6.25..2.75).contains(&local.x)
        };
        let world = &self.world.physics.world;
        let mut cells = 0usize;
        for f in self.world.terrain_fragments() {
            let Some(m) = world.motion(f.assembly.body()) else {
                continue;
            };
            let w = f.terrain.width() as i32;
            for (i, c) in f.terrain.cells().iter().enumerate() {
                if c.material == MaterialId::VOID {
                    continue;
                }
                let i = i as i32;
                let q = f.terrain.cell_center(CellCoord::new(i % w, i / w));
                if below(m.position + GrainRotation::Wide.rotate(q, m.angle)) {
                    cells += 1;
                }
            }
        }
        if let Some(pool) = self.world.loose_terrain() {
            cells += pool
                .iter()
                .filter_map(|g| world.motion(g.body()))
                .filter(|m| below(m.position))
                .count();
        }
        cells as f32 * 0.25
    }
}
