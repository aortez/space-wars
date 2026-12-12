//! Immutable course geometry shared by character collision, rain supports and
//! rendering. Copies happen only at event/visit boundaries, never per tick.
use super::{ArenaTerrain, planner::Course};
use crate::layout::Layout;
use engine_core::Vec2;
use engine_water::{Boundary, PoolSpec};

#[derive(Clone)]
pub(crate) struct CourseGeometry {
    pub layout: Layout,
    pub width: f32,
    pub radius: f32,
    pub direction: f32,
    pub course: Course,
}

impl CourseGeometry {
    pub fn from_terrain(terrain: &ArenaTerrain) -> Self {
        Self {
            layout: terrain.layout,
            width: terrain.width,
            radius: terrain.radius,
            direction: terrain.direction,
            course: terrain.course.clone().expect("duck course"),
        }
    }

    pub fn screen_position(&self, p: Vec2) -> Vec2 {
        Vec2::new((p.x - self.width * 0.5) * self.direction, p.y)
    }

    /// The course's solid slabs/columns, as a visit's terrain inserts them.
    pub fn slabs(&self) -> Vec<(Vec2, Vec2)> {
        self.course
            .surfaces
            .iter()
            .map(|surface| {
                let a = self.screen_position(Vec2::new(
                    surface.start,
                    surface.bottom_y(self.layout.floor_y, self.layout.bounds_min.y),
                ));
                let b = self
                    .screen_position(Vec2::new(surface.end, self.layout.floor_y + surface.height));
                (Vec2::new(a.x.min(b.x), a.y), Vec2::new(a.x.max(b.x), b.y))
            })
            .collect()
    }

    /// Exactly the visible/collidable top of each ground bank, with gaps left open.
    /// Higher adjacent slabs are spill lips, not permeable vertical walls. On 2D
    /// portal courses, only horizontally disjoint ground floor columns (`bottom.is_none()`)
    /// form water pools so rising floor water can never vertically overlap a
    /// floating slab's water volume and double-count buoyancy.
    pub fn water_pools(&self) -> Vec<PoolSpec> {
        let portal = self.course.is_portal_course();
        let mut spans: Vec<_> = self
            .course
            .surfaces
            .iter()
            .filter(|s| !portal || s.bottom.is_none())
            .map(|s| {
                let a = self.screen_position(Vec2::new(s.start.max(0.0), 0.0)).x;
                let b = self
                    .screen_position(Vec2::new(s.end.min(self.width), 0.0))
                    .x;
                (
                    f64::from(a.min(b)),
                    f64::from(a.max(b)),
                    f64::from(self.layout.floor_y + s.height),
                )
            })
            .collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        spans
            .iter()
            .enumerate()
            .map(|(i, &(left, right, top))| {
                // Across all <= 7 slabs this uses at most 128 + 7 columns.
                let columns = ((right - left) / f64::from(self.width) * 128.0)
                    .ceil()
                    .max(1.0) as usize;
                let boundary = |edge| {
                    let (x, neighbor) = if edge == 0 {
                        (left, i.checked_sub(1).and_then(|n| spans.get(n)))
                    } else {
                        (right, spans.get(i + 1))
                    };
                    if (x.abs() - f64::from(self.width * 0.5)).abs() < 1e-4 {
                        Boundary::Closed
                    } else {
                        let lip = neighbor
                            .filter(|s| ((if edge == 0 { s.1 } else { s.0 }) - x).abs() < 1e-4)
                            .map_or(top, |s| top.max(s.2));
                        Boundary::Spill { lip }
                    }
                };
                PoolSpec {
                    left,
                    column_width: (right - left) / columns as f64,
                    bed: vec![top; columns],
                    boundaries: [boundary(0), boundary(1)],
                }
            })
            .collect()
    }
}
