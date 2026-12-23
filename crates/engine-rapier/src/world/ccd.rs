// SPDX-License-Identifier: Apache-2.0
// Compound traversal adapted from Parry 0.29.0, Copyright Dimforge.
// See vendor/rapier2d/LICENSE for the Apache-2.0 license text.
//! Contact queries for round debris and conservative pruning for CCD sweeps.
//!
//! Parry 0.29's compound traversal bounds each node with a sphere. Thin terrain
//! pieces have large spheres, so many distant pieces reach its iterative sweep.
//! Reject disjoint swept boxes first. Surviving nodes retain Parry's ordering,
//! full time interval and exact leaf query, including separating penetrations.
//!
//! The traversal follows Parry's nonlinear_shape_cast_composite_shape_shape.rs
//! (Apache-2.0). Polyline sweeps also check the segment tree before dispatch.

use rapier2d::parry::{
    bounding_volume::{Aabb, BoundingVolume},
    math::{Pose, Real, Vector},
    query::{
        ClosestPoints, Contact, ContactManifold, ContactManifoldsWorkspace, DefaultQueryDispatcher,
        NonlinearRigidMotion, PersistentQueryDispatcher, QueryDispatcher, ShapeCastHit,
        ShapeCastOptions, Unsupported,
        details::{NonlinearShapeCastMode, NormalConstraints, contact_manifold_ball_ball},
    },
    shape::{Ball, Compound, Polyline, Shape, ShapeType},
};

#[derive(Clone, Copy)]
pub(super) struct CompoundCcdDispatcher;

macro_rules! delegate {
    ($name:ident ($($arg:ident: $ty:ty),* $(,)?) -> $result:ty) => {
        fn $name(&self, $($arg: $ty),*) -> Result<$result, Unsupported> {
            DefaultQueryDispatcher.$name($($arg),*)
        }
    };
}

impl QueryDispatcher for CompoundCcdDispatcher {
    delegate!(intersection_test(pos12: &Pose, a: &dyn Shape, b: &dyn Shape) -> bool);
    delegate!(distance(pos12: &Pose, a: &dyn Shape, b: &dyn Shape) -> Real);
    delegate!(
        contact(pos12: &Pose, a: &dyn Shape, b: &dyn Shape, prediction: Real) -> Option<Contact>
    );
    delegate!(
        closest_points(pos12: &Pose, a: &dyn Shape, b: &dyn Shape, max_dist: Real) -> ClosestPoints
    );
    delegate!(
        cast_shapes(
            pos12: &Pose,
            vel12: Vector,
            a: &dyn Shape,
            b: &dyn Shape,
            options: ShapeCastOptions,
        ) -> Option<ShapeCastHit>
    );

    fn cast_shapes_nonlinear(
        &self,
        motion1: &NonlinearRigidMotion,
        shape1: &dyn Shape,
        motion2: &NonlinearRigidMotion,
        shape2: &dyn Shape,
        start_time: Real,
        end_time: Real,
        stop_at_penetration: bool,
    ) -> Result<Option<ShapeCastHit>, Unsupported> {
        #[cfg(feature = "ccd-diagnostics")]
        let _scope = super::ccd_diagnostics::Scope::enter(shape1, shape2);
        // The world boundary surrounds every body. Its overall box cannot
        // eliminate a single one, even those far from every segment.
        let boundary = if let Some(line) = shape1.as_polyline() {
            Some((line, motion1, shape2, motion2))
        } else {
            shape2
                .as_polyline()
                .map(|line| (line, motion2, shape1, motion1))
        };
        if let Some((line, motion, other, other_motion)) = boundary
            && misses_line(line, motion, other, other_motion, start_time, end_time)
        {
            #[cfg(feature = "ccd-diagnostics")]
            super::ccd_diagnostics::polyline_miss();
            return Ok(None);
        }
        if let Some(compound) = shape1.as_compound() {
            return Ok(cast_compound(
                motion1,
                compound,
                motion2,
                shape2,
                start_time,
                end_time,
                stop_at_penetration,
            ));
        }
        // Preserve the default dispatch order for other composite shape types.
        if shape1.as_composite_shape().is_none()
            && let Some(compound) = shape2.as_compound()
        {
            return Ok(cast_compound(
                motion2,
                compound,
                motion1,
                shape1,
                start_time,
                end_time,
                stop_at_penetration,
            )
            .map(|hit| hit.swapped()));
        }
        DefaultQueryDispatcher.cast_shapes_nonlinear(
            motion1,
            shape1,
            motion2,
            shape2,
            start_time,
            end_time,
            stop_at_penetration,
        )
    }
}

impl<ManifoldData: Default + Clone, ContactData: Default + Copy>
    PersistentQueryDispatcher<ManifoldData, ContactData> for CompoundCcdDispatcher
{
    fn contact_manifolds(
        &self,
        pos12: &Pose,
        a: &dyn Shape,
        b: &dyn Shape,
        prediction: Real,
        manifolds: &mut Vec<ContactManifold<ManifoldData, ContactData>>,
        workspace: &mut Option<ContactManifoldsWorkspace>,
    ) -> Result<(), Unsupported> {
        if a.shape_type() == ShapeType::Ball && b.shape_type() == ShapeType::Ball {
            let ball1 = a.as_ball().unwrap();
            let ball2 = b.as_ball().unwrap();
            let sum = ball1.radius + ball2.radius + prediction;
            let safe = sum * 1.0001 + 1.0e-5;
            if pos12.translation.length_squared() > safe * safe {
                if !manifolds.is_empty() {
                    manifolds[0].points.clear();
                }
                return Ok(());
            }
            // The tree can retain two overlapping swept boxes long after
            // their grains have moved apart. Only allocate a persistent
            // manifold when there is a point to remember.
            if manifolds.is_empty() && workspace.is_none() {
                let mut candidate = ContactManifold::new();
                contact_manifold_ball_ball(pos12, ball1, ball2, prediction, &mut candidate);
                if !candidate.points.is_empty() {
                    manifolds.push(candidate);
                }
                return Ok(());
            }
            if manifolds.is_empty() {
                manifolds.push(ContactManifold::new());
            }
            contact_manifold_ball_ball(pos12, ball1, ball2, prediction, &mut manifolds[0]);
            return Ok(());
        }

        // Keep all other shape pairs on Parry's default dispatcher.
        DefaultQueryDispatcher.contact_manifolds(pos12, a, b, prediction, manifolds, workspace)
    }

    delegate!(
        contact_manifold_convex_convex(
            pos12: &Pose,
            a: &dyn Shape,
            b: &dyn Shape,
            normal_constraints1: Option<&dyn NormalConstraints>,
            normal_constraints2: Option<&dyn NormalConstraints>,
            prediction: Real,
            manifold: &mut ContactManifold<ManifoldData, ContactData>,
        ) -> ()
    );
}

#[allow(clippy::too_many_arguments)]
fn cast_compound(
    motion1: &NonlinearRigidMotion,
    compound: &Compound,
    motion2: &NonlinearRigidMotion,
    shape2: &dyn Shape,
    start_time: Real,
    end_time: Real,
    stop_at_penetration: bool,
) -> Option<ShapeCastHit> {
    let sphere2 = shape2.compute_local_bounding_sphere();
    let sweep1 = SweptBounds::new(motion1, start_time, end_time);
    let box2 = SweptBounds::new(motion2, start_time, end_time).bounds(shape2.compute_local_aabb());
    compound
        .bvh()
        .find_best(
            end_time,
            |node, _| {
                let aabb1 = node.aabb();
                let rejected = matches!(box2, Some(box2) if !sweep1.intersects(aabb1, &box2));
                #[cfg(feature = "ccd-diagnostics")]
                super::ccd_diagnostics::node(rejected);
                if rejected {
                    return Real::MAX;
                }
                let center1 = aabb1.center();
                let ball1 = Ball::new(aabb1.half_extents().length());
                let ball2 = Ball::new(sphere2.radius());
                rapier2d::parry::query::details::cast_shapes_nonlinear_support_map_support_map(
                    &DefaultQueryDispatcher,
                    &motion1.prepend_translation(center1),
                    &ball1,
                    &ball1,
                    &motion2.prepend_translation(sphere2.center),
                    &ball2,
                    &ball2,
                    start_time,
                    end_time,
                    NonlinearShapeCastMode::StopAtPenetration,
                )
                .map(|hit| hit.time_of_impact)
                .unwrap_or(Real::MAX)
            },
            |part_id, _| {
                #[cfg(feature = "ccd-diagnostics")]
                super::ccd_diagnostics::leaf();
                let (part_pos, part_shape) = &compound.shapes()[part_id as usize];
                CompoundCcdDispatcher
                    .cast_shapes_nonlinear(
                        &motion1.prepend(*part_pos),
                        part_shape.as_ref(),
                        motion2,
                        shape2,
                        start_time,
                        end_time,
                        stop_at_penetration,
                    )
                    .ok()?
                    .map(|hit| hit.transform1_by(part_pos))
            },
        )
        .map(|(_, hit)| hit)
}

// Only rule out the whole pair. If any swept segment box could touch the
// other shape, keep the original dispatch order, hit ties and witnesses.
fn misses_line(
    line: &Polyline,
    motion: &NonlinearRigidMotion,
    other: &dyn Shape,
    other_motion: &NonlinearRigidMotion,
    start: Real,
    end: Real,
) -> bool {
    let Some(target) =
        SweptBounds::new(other_motion, start, end).bounds(other.compute_local_aabb())
    else {
        return false;
    };
    let sweep = SweptBounds::new(motion, start, end);
    line.bvh()
        .leaves(|node| sweep.intersects(node.aabb(), &target))
        .next()
        .is_none()
}

struct SweptBounds {
    start_t: Vector,
    start_c: Real,
    start_s: Real,
    start_ac: Real,
    start_as: Real,
    end_t: Vector,
    end_c: Real,
    end_s: Real,
    end_ac: Real,
    end_as: Real,
    local_center: Vector,
    local_center_max: Real,
    rotation_travel: Real,
    stationary: bool,
}

impl SweptBounds {
    fn new(motion: &NonlinearRigidMotion, start_time: Real, end_time: Real) -> Self {
        let duration = end_time - start_time;
        let start = motion.position_at_time(start_time);
        let end = motion.position_at_time(end_time);
        let rotation_travel = ((motion.angvel * duration).powi(2) / 8.0).min(2.0);
        let stationary = start == end && rotation_travel == 0.0;
        let (sc, ss) = (start.rotation.re, start.rotation.im);
        let (ec, es) = (end.rotation.re, end.rotation.im);
        Self {
            start_t: start.translation,
            start_c: sc,
            start_s: ss,
            start_ac: sc.abs(),
            start_as: ss.abs(),
            end_t: end.translation,
            end_c: ec,
            end_s: es,
            end_ac: ec.abs(),
            end_as: es.abs(),
            local_center: motion.local_center,
            local_center_max: motion.local_center.abs().max_element(),
            rotation_travel,
            stationary,
        }
    }

    #[inline(always)]
    fn linear_aabb(&self, center: Vector, half: Vector) -> Aabb {
        let s_cx = self.start_c * center.x - self.start_s * center.y + self.start_t.x;
        let s_cy = self.start_s * center.x + self.start_c * center.y + self.start_t.y;
        let s_hx = self.start_ac * half.x + self.start_as * half.y;
        let s_hy = self.start_as * half.x + self.start_ac * half.y;
        let s_min = Vector::new(s_cx - s_hx, s_cy - s_hy);
        let s_max = Vector::new(s_cx + s_hx, s_cy + s_hy);
        if self.stationary {
            return Aabb::new(s_min, s_max);
        }
        let e_cx = self.end_c * center.x - self.end_s * center.y + self.end_t.x;
        let e_cy = self.end_s * center.x + self.end_c * center.y + self.end_t.y;
        let e_hx = self.end_ac * half.x + self.end_as * half.y;
        let e_hy = self.end_as * half.x + self.end_ac * half.y;
        let e_min = Vector::new(e_cx - e_hx, e_cy - e_hy);
        let e_max = Vector::new(e_cx + e_hx, e_cy + e_hy);
        Aabb::new(s_min.min(e_min), s_max.max(e_max))
    }

    /// Exact conservative intersection test matching `self.bounds(local).is_none_or(|b| b.intersects(other))`,
    /// rejecting clearly disjoint BVH nodes with an L1 radius upper bound before `sqrt`.
    #[inline]
    fn intersects(&self, local: Aabb, other: &Aabb) -> bool {
        let center = local.center();
        let half = local.half_extents();
        let linear = self.linear_aabb(center, half);
        let d = (center - self.local_center).abs() + half;
        // `d.x + d.y >= d.length()`, so loosening by `radius_ub` is strictly conservative.
        let radius_ub = d.x + d.y;
        let scale_base =
            linear.mins.abs().max(linear.maxs.abs()).max_element() + self.local_center_max;
        let pad_ub = radius_ub * self.rotation_travel
            + 1.0e-4
            + (scale_base + radius_ub) * (128.0 * Real::EPSILON);
        if pad_ub.is_finite() && linear.mins.is_finite() && linear.maxs.is_finite() {
            let loose_ub = linear.loosened(pad_ub);
            if loose_ub.mins.is_finite() && loose_ub.maxs.is_finite() {
                if !loose_ub.intersects(other) {
                    return false;
                }
                if self.rotation_travel == 0.0 && linear.intersects(other) {
                    return true;
                }
            }
        }
        let radius = d.length();
        let padding = radius * self.rotation_travel
            + 1.0e-4
            + (scale_base + radius) * (128.0 * Real::EPSILON);
        if !padding.is_finite() || !linear.mins.is_finite() || !linear.maxs.is_finite() {
            return true;
        }
        let result = linear.loosened(padding);
        if !result.mins.is_finite() || !result.maxs.is_finite() {
            return true;
        }
        result.intersects(other)
    }

    fn bounds(&self, local: Aabb) -> Option<Aabb> {
        let center = local.center();
        let half = local.half_extents();
        let linear = self.linear_aabb(center, half);
        let radius = ((center - self.local_center).abs() + half).length();
        // Relative to the chord joining each point's endpoints, its rotational
        // deviation is at most r*angle^2/8 (the linear interpolation error bound
        // from |p''(t)| <= r*omega^2). It is also bounded by 2*r for any number
        // of full turns. Translation cancels; an offset pivot is in the radius.
        let rotational_margin = radius * self.rotation_travel;
        // Keep near-touching candidates for Parry's tolerances and floating-point
        // transforms, including cancellation around distant rotation centers.
        let scale =
            linear.mins.abs().max(linear.maxs.abs()).max_element() + self.local_center_max + radius;
        let padding = rotational_margin + 1.0e-4 + scale * (128.0 * Real::EPSILON);
        if !padding.is_finite() || !linear.mins.is_finite() || !linear.maxs.is_finite() {
            return None;
        }
        let result = linear.loosened(padding);
        // Non-finite geometry cannot safely be rejected by this filter.
        (result.mins.is_finite() && result.maxs.is_finite()).then_some(result)
    }
}

#[cfg(test)]
mod tests;
