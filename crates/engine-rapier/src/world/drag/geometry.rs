use super::*;
use std::sync::Arc;

const MAX_PARTS: usize = 16_384;
const MAX_POINTS: usize = 131_072;

/// Reusable per-participant scratch. Only local geometry is cached. The
/// solver's reference-counted shapes change identity on replacement or edit.
#[derive(Clone, Debug, Default)]
pub struct DragGeometry {
    inputs: Vec<(Pose, SharedShape)>,
    points: Vec<Vector>,
    // End of each part's point range, plus rounding radius (balls/capsules).
    parts: Vec<(usize, f32)>,
    intervals: Vec<(f32, f32)>,
}

impl DragGeometry {
    pub(super) fn width(
        &mut self,
        body: &RigidBody,
        colliders: &ColliderSet,
        axis: Vector,
    ) -> Result<f32, DragError> {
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
                        next.add_part(pose * *local, child)?;
                    }
                } else {
                    next.add_part(pose, shape)?;
                }
            }
            *self = next;
        }

        // Merge projected intervals. Overlap contributes once, and actual
        // gaps between parts let air through. No polygon union or world mesh.
        self.intervals.clear();
        let mut start = 0;
        for &(end, radius) in &self.parts {
            let mut lo = f32::INFINITY;
            let mut hi = f32::NEG_INFINITY;
            for point in &self.points[start..end] {
                let projection = point.dot(axis);
                lo = lo.min(projection);
                hi = hi.max(projection);
            }
            start = end;
            self.intervals.push((lo - radius, hi + radius));
        }
        self.intervals.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let mut right = f32::NEG_INFINITY;
        let mut width = 0.0;
        for &(lo, hi) in &self.intervals {
            if hi > right {
                width += hi - lo.max(right);
                right = hi;
            }
        }
        Ok(width)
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
