//! Terrain surface eligibility for moss tissue; no duplicate physiology.
use crate::grass::{clipping::Pose, damage::Site};
use crate::root_uptake::ContactReason;
use engine_core::Vec2;
use engine_terrain::{CellCoord, MaterialId, Terrain, TerrainGeometry};

/// Fixed in the material frame. A crop changes the coordinates of both
/// points, but never changes the offset or selects a replacement neighbor.
#[derive(Clone, Copy)]
pub struct Anchor {
    pub loose: bool,
    pub buried: bool,
    pub up: [i32; 2],
    pub material: MaterialId,
}

impl Anchor {
    pub fn reach(self) -> f32 {
        if self.up.contains(&0) {
            0.5
        } else {
            std::f32::consts::FRAC_1_SQRT_2
        }
    }

    /// A rotating grain packs back into the receiving grid. Select the
    /// nearest of its eight faces by direction, never by free space.
    pub fn pack(&mut self, normal: Vec2) {
        const FACES: [[i32; 2]; 8] = [
            [1, 0],
            [-1, 0],
            [0, 1],
            [0, -1],
            [1, 1],
            [-1, 1],
            [1, -1],
            [-1, -1],
        ];
        let score = |[x, y]: [i32; 2]| Vec2::new(x as f32, y as f32).normalized().dot(normal);
        self.up = FACES
            .into_iter()
            .max_by(|&a, &b| score(a).total_cmp(&score(b)))
            .unwrap();
    }

    /// Two adjacent cushions on the same body need touching source cells,
    /// including at a corner. Nearby air on opposite walls is insufficient.
    pub fn touches(self, parent: [i32; 2], next: Self, cell: [i32; 2]) -> bool {
        let a = self.source(parent);
        let b = next.source(cell);
        a[0].abs_diff(b[0]) <= 1 && a[1].abs_diff(b[1]) <= 1
    }

    /// The thin cushion spans one cell. A covering cell shields it from
    /// projectiles but can transmit a solved load through the outer face.
    pub fn damage_site(self, pose: Pose, cell_size: f32, attached: bool) -> Site {
        let covered = self.buried && attached;
        let reach = if covered { self.reach() } else { -self.reach() };
        let foot = pose.position + pose.up * (reach * cell_size);
        let radius = 0.17 * cell_size;
        Site {
            foot,
            center: foot + pose.up * radius,
            radius,
            contact_radius: 0.5 * cell_size,
            exposed: !covered,
        }
    }

    pub fn source(self, cell: [i32; 2]) -> [i32; 2] {
        [cell[0] - self.up[0], cell[1] - self.up[1]]
    }
}

const NEIGHBORS: [[i32; 2]; 8] = [
    [-1, -1],
    [0, -1],
    [1, -1],
    [-1, 0],
    [1, 0],
    [-1, 1],
    [0, 1],
    [1, 1],
];

/// A moss cell is a lightweight point at its local cell center. It lies on a
/// surface when that center is outside canonical solid geometry and any of the
/// eight neighboring cell centers is inside it, of any material. Corner contact
/// lets a patch wrap convex edges; nothing bridges a wider air gap. One check per
/// tissue, however many neighbors touch, so contact never multiplies supply.
pub fn contact(terrain: &Terrain, geometry: &TerrainGeometry, cell: [i32; 2]) -> ContactReason {
    let solid = |c: [i32; 2]| {
        geometry
            .source_cell(terrain, terrain.cell_center(CellCoord::new(c[0], c[1])))
            .is_some()
    };
    if solid(cell) {
        return ContactReason::Enclosed;
    }
    let touching = NEIGHBORS.iter().any(|d| {
        let (Some(x), Some(y)) = (cell[0].checked_add(d[0]), cell[1].checked_add(d[1])) else {
            return false;
        };
        solid([x, y])
    });
    if touching {
        ContactReason::Eligible
    } else {
        ContactReason::Air
    }
}

/// Moss placement: inside the finite terrain domain and in surface contact.
pub fn site(terrain: &Terrain, geometry: &TerrainGeometry, cell: [i32; 2]) -> bool {
    terrain.cell(CellCoord::new(cell[0], cell[1])).is_some()
        && contact(terrain, geometry, cell) == ContactReason::Eligible
}

#[cfg(test)]
mod moss_surface_contract;
