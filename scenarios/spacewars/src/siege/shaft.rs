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
    /// A thin crown with a stepped underside.
    Vault,
    /// Twin tunnels with a central pier.
    Pier,
    Notched,
    Severed,
    Undercut,
    /// Full pier, intact abutments and a recess for a steerable cutter.
    Quarry,
    /// Same excavation, with pressure redistributed after each break.
    Rupture,
    /// Keep loading the surviving sections after a hole opens in the roof.
    Divide,
    /// Split roof with a service tunnel leading out of the left chamber.
    Rescue,
}

impl Floor {
    pub(crate) const TOP: i32 = 48;
    pub(crate) const LEFT: i32 = -12;
    pub(crate) const WIDTH: usize = 18;
    pub(crate) const CHAMBER: i32 = 12;
    pub const PAIRS: [[Self; 2]; 3] = [
        [Self::Fixed, Self::Thin],
        [Self::Solid, Self::Layered],
        [Self::Thick, Self::Thick],
    ];

    pub(super) fn pan(self, second: bool) -> u64 {
        match self {
            Self::Fixed
            | Self::Thin
            | Self::Vault
            | Self::Pier
            | Self::Notched
            | Self::Severed
            | Self::Undercut => 19,
            Self::Quarry | Self::Rupture | Self::Divide | Self::Rescue => 7,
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
                Self::Fixed
                | Self::Thin
                | Self::Vault
                | Self::Pier
                | Self::Notched
                | Self::Severed
                | Self::Undercut
                | Self::Quarry
                | Self::Rupture
                | Self::Divide
                | Self::Rescue => 2,
                Self::Solid | Self::Layered => 4,
                Self::Thick => 5,
            }
    }

    pub(super) fn cell(self, x: i32, y: i32) -> Option<MaterialId> {
        if matches!(
            self,
            Self::Quarry | Self::Rupture | Self::Divide | Self::Rescue
        ) && x == Self::LEFT - 1
            && (37..self.bottom() - 2).contains(&y)
        {
            return Some(MaterialId::VOID);
        }
        if self == Self::Rescue && (-32..Self::LEFT).contains(&x) && (34..38).contains(&y) {
            return Some(MaterialId::VOID);
        }
        // A vertical kerf severs the four faces at the left abutment.
        if self == Self::Undercut
            && x == Self::LEFT - 1
            && (self.bottom() - 2..Self::TOP).contains(&y)
        {
            return Some(MaterialId::VOID);
        }
        if !(Self::LEFT..Self::LEFT + Self::WIDTH as i32).contains(&x) {
            return None;
        }
        let bottom = self.bottom();
        if (bottom - Self::CHAMBER..bottom).contains(&y) {
            let depth = bottom - y;
            let wall = (x - Self::LEFT).min(Self::LEFT + Self::WIDTH as i32 - 1 - x);
            if self == Self::Vault && depth <= (5 - 2 * wall).max(0) {
                return None;
            }
            if matches!(
                self,
                Self::Pier
                    | Self::Notched
                    | Self::Severed
                    | Self::Undercut
                    | Self::Quarry
                    | Self::Rupture
                    | Self::Divide
                    | Self::Rescue
            ) {
                let pier = (-4..=-3).contains(&x);
                if depth == 2 && pier {
                    // Excavate either one cell or the entire course.
                    return Some(match self {
                        Self::Severed => MaterialId::VOID,
                        Self::Notched | Self::Undercut if x == -3 => MaterialId::VOID,
                        _ => hill::BED,
                    });
                }
                if pier
                    || depth <= 2 - wall
                    || (depth == 1 || depth >= 10) && (-5..=-2).contains(&x)
                {
                    return None;
                }
            }
            return Some(MaterialId::VOID);
        }
        if (Self::TOP..=68).contains(&y) {
            Some(MaterialId::VOID)
        } else if y == bottom && matches!(self, Self::Layered | Self::Thick) {
            Some(hill::BED)
        } else {
            None
        }
    }
}

impl Siege {
    /// The irregular chambers count only material in the lower half.
    /// This keeps the underside of an arch out of the reading when the
    /// ledge survey transfers it to movable panels.
    pub fn shaft_line(&self) -> f32 {
        match self.site {
            Site::Shock(Hill::Keystone(floor)) => {
                floor.underside() - 0.5 * (Floor::CHAMBER as f32 * 0.5)
            }
            Site::Shock(
                Hill::Shaft(floor)
                | Hill::Collision(floor)
                | Hill::Cascade(floor)
                | Hill::Pinch(floor)
                | Hill::Creep(floor)
                | Hill::Flexure(floor),
            ) => floor.underside(),
            _ => 0.,
        }
    }
    /// Current mass of moving terrain cells and full-size clods whose
    /// centres have passed below the measuring line in this shaft.
    /// Fines and solid terrain still in the planet field are excluded.
    pub fn below_floor(&self) -> f32 {
        let line = self.shaft_line();
        if line == 0. {
            return 0.;
        }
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
