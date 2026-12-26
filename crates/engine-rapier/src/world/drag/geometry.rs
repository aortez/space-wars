use super::*;
use std::sync::Arc;

const MAX_PARTS: usize = 16_384;
const MAX_POINTS: usize = 131_072;

/// Reusable per-participant scratch. Only local geometry is cached. The
/// solver's reference-counted shapes change identity on replacement or edit.
#[derive(Clone, Debug, Default)]
pub struct DragGeometry {
    inputs: Vec<(Pose, SharedShape)>,
    section: DragSection,
    intervals: Vec<(f32, f32)>,
}

/// A value snapshot of the solid outlines, without solver handles or sensors.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DragSection {
    points: Vec<Vector>,
    // End of each part's point range, plus rounding radius (balls/capsules).
    parts: Vec<(usize, f32)>,
}

impl DragGeometry {
    pub(super) fn width(
        &mut self,
        body: &RigidBody,
        colliders: &ColliderSet,
        axis: Vector,
    ) -> Result<f32, DragError> {
        self.refresh(body, colliders)?;
        self.intervals.resize(self.section.parts.len(), (0.0, 0.0));
        Ok(self.section.width(axis, &mut self.intervals))
    }

    fn refresh(&mut self, body: &RigidBody, colliders: &ColliderSet) -> Result<(), DragError> {
        if body.colliders().len() > MAX_PARTS {
            return Err(DragError::GeometryLimit);
        }
        let solids = body
            .colliders()
            .iter()
            .map(|h| &colliders[*h])
            .filter(|c| c.is_enabled() && !c.is_sensor())
            .map(|c| {
                (
                    *c.position_wrt_parent().expect("attached collider"),
                    c.shared_shape(),
                )
            });
        let mut cached = self.inputs.iter();
        let same = solids.clone().all(|(pose, shape)| {
            cached
                .next()
                .is_some_and(|(old, shared)| *old == pose && Arc::ptr_eq(&shape.0, &shared.0))
        }) && cached.next().is_none();
        if !same {
            let mut next = Self::default();
            for (pose, shape) in solids {
                next.inputs.push((pose, shape.clone()));
                if let Some(compound) = shape.as_compound() {
                    for (local, child) in compound.shapes() {
                        next.section.add_part(pose * *local, child)?;
                    }
                } else {
                    next.section.add_part(pose, shape)?;
                }
            }
            *self = next;
        }

        Ok(())
    }
}

impl PhysicsWorld {
    /// Copy only the local outlines of one observed body for free-flight prediction.
    pub fn drag_section(&self, id: BodyId) -> Result<DragSection, DragError> {
        let handle = self.body_handle(id).ok_or(DragError::MissingBody)?;
        let mut geometry = DragGeometry::default();
        geometry.refresh(&self.raw.bodies[handle], &self.raw.colliders)?;
        Ok(geometry.section)
    }
}

impl DragSection {
    /// Known design geometry, e.g. a future wing sweep or a projectile.
    pub fn polygon_with_discs(vertices: &[Vec2], discs: &[(Vec2, f32)]) -> Self {
        let mut section = Self::default();
        section
            .points
            .extend(vertices.iter().map(|p| Vector::new(p.x, p.y)));
        section.parts.push((section.points.len(), 0.0));
        for &(p, radius) in discs {
            section.points.push(Vector::new(p.x, p.y));
            section.parts.push((section.points.len(), radius));
        }
        section
    }

    /// Project onto the cross-flow axis in body coordinates.
    pub fn projected_width(&self, relative: Vec2, angle: f32) -> f32 {
        if relative == Vec2::ZERO {
            return 0.0;
        }
        let axis = Vec2::new(-relative.y, relative.x)
            .normalized()
            .rotate_radians(-angle);
        let axis = Vector::new(axis.x, axis.y);
        let mut short = [(0.0, 0.0); 4];
        if self.parts.len() <= short.len() {
            self.width(axis, &mut short[..self.parts.len()])
        } else {
            self.width(axis, &mut vec![(0.0, 0.0); self.parts.len()])
        }
    }

    fn width(&self, axis: Vector, intervals: &mut [(f32, f32)]) -> f32 {
        // Merge projected intervals. Overlap contributes once, and actual
        // gaps between parts let air through. No polygon union or world mesh.
        let mut start = 0;
        for (&(end, radius), interval) in self.parts.iter().zip(intervals.iter_mut()) {
            let mut lo = f32::INFINITY;
            let mut hi = f32::NEG_INFINITY;
            for point in &self.points[start..end] {
                let projection = point.dot(axis);
                lo = lo.min(projection);
                hi = hi.max(projection);
            }
            start = end;
            *interval = (lo - radius, hi + radius);
        }
        intervals.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let mut right = f32::NEG_INFINITY;
        let mut width = 0.0;
        for &(lo, hi) in intervals.iter() {
            if hi > right {
                width += hi - lo.max(right);
                right = hi;
            }
        }
        width
    }

    fn add_part(&mut self, pose: Pose, shape: &SharedShape) -> Result<(), DragError> {
        if self.parts.len() == MAX_PARTS {
            return Err(DragError::GeometryLimit);
        }
        let (points, radius): (&[Vector], f32) = if let Some(ball) = shape.as_ball() {
            (&[Vector::ZERO], ball.radius)
        } else if let Some(capsule) = shape.as_capsule() {
            (&[capsule.segment.a, capsule.segment.b], capsule.radius)
        } else if let Some(rect) = shape.as_cuboid() {
            let h = rect.half_extents;
            (
                &[h, -h, Vector::new(h.x, -h.y), Vector::new(-h.x, h.y)],
                0.0,
            )
        } else if let Some(polygon) = shape.as_convex_polygon() {
            (polygon.points(), 0.0)
        } else if let Some(line) = shape.as_polyline() {
            (line.vertices(), 0.0)
        } else {
            return Err(DragError::InvalidGeometry);
        };
        if self.points.len() + points.len() > MAX_POINTS {
            return Err(DragError::GeometryLimit);
        }
        for &point in points {
            let local = pose * point;
            if !local.is_finite() {
                return Err(DragError::InvalidGeometry);
            }
            self.points.push(local);
        }
        self.parts.push((self.points.len(), radius));
        Ok(())
    }
}
