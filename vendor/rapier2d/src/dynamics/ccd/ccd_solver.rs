use super::TOIEntry;
use crate::alloc_prelude::*;
#[cfg(feature = "ccd-diagnostics")]
use crate::counters::ccd_probe::{self, Phase, PhaseSpan};
use crate::dynamics::{IntegrationParameters, IslandManager, RigidBodyHandle, RigidBodySet};
use crate::geometry::pair_bits::PairBits;
use crate::geometry::{
    Aabb, BroadPhaseBvh, Collider, ColliderHandle, ColliderParent, ColliderSet, CollisionEvent,
    NarrowPhase,
};
use crate::math::{Real, Vector};
use crate::parry::bounding_volume::BoundingVolume;
use crate::parry::utils::SortedPair;
use crate::pipeline::{ActiveHooks, EventHandler, PairFilterContext, PhysicsHooks, QueryFilter};
use crate::prelude::{ActiveEvents, CollisionEventFlags};
use alloc::collections::BinaryHeap;
use parry::utils::hashmap::HashMap;

/// Collider local-shape thickness cache persisted across physics steps.
/// Entries are keyed by each collider's monotonic `shape_version`, so shape
/// edits (including in-place `shape_mut`), intervening collision pipelines,
/// deserialization, and cross-world pipeline reuse can never read a stale
/// measurement.
#[derive(Default)]
pub(crate) struct ThicknessCache {
    slots: Vec<(u64, Real)>,
    overflow_compounds: HashMap<u32, (u64, Real)>,
    /// Cached inner clear disk `(center, r_in)` for one static polyline per step.
    #[cfg(feature = "dim2")]
    polyline_disk: Option<(ColliderHandle, Option<(Vector, Real)>)>,
    /// Reusable scratch for `ComovingPartition::build` to avoid per-substep
    /// heap allocations.
    #[cfg(feature = "dim2")]
    pub(super) comoving_outliers: Vec<Outlier>,
    #[cfg(feature = "dim2")]
    pub(super) comoving_margins: Vec<Real>,
}

impl ThicknessCache {
    // Bound the allocation for a sparse arena. Above this limit retain
    // the original compound cache and direct primitive queries.
    const SLOT_LIMIT: usize = 1024;

    pub(crate) fn begin_step(&mut self, removed_colliders: &[ColliderHandle]) {
        #[cfg(feature = "dim2")]
        {
            self.polyline_disk = None;
        }
        // Drop removed overflow entries when PhysicsPipeline observes removals;
        // keying by arena slot also keeps entries bounded if another pipeline
        // consumes `removed_colliders` before the next physics step.
        if !self.overflow_compounds.is_empty() {
            for &handle in removed_colliders {
                let slot = handle.into_raw_parts().0;
                if slot as usize >= Self::SLOT_LIMIT {
                    self.overflow_compounds.swap_remove(&slot);
                }
            }
        }
    }

    #[cfg(feature = "ccd-diagnostics")]
    pub(crate) fn overflow_len(&self) -> usize {
        self.overflow_compounds.len()
    }

    #[inline]
    fn get(&mut self, handle: ColliderHandle, collider: &Collider) -> Real {
        // A cached `Ball` has `ccd_thickness() == radius` and is never a
        // compound, so read it inline without touching `slots` or vtables.
        if let Some(r) = collider.ball_radius_inline() {
            return r;
        }

        #[cfg(feature = "ccd-diagnostics")]
        if collider.shape.as_compound().is_some() {
            ccd_probe::compound_lookup();
        }

        let version = collider.shape_version;
        if version == 0 {
            return Self::measure(collider);
        }

        let raw_slot = handle.into_raw_parts().0;
        let slot = raw_slot as usize;
        if slot >= Self::SLOT_LIMIT {
            if collider.shape.as_compound().is_some() {
                if let Some(&(cached_ver, val)) = self.overflow_compounds.get(&raw_slot)
                    && cached_ver == version
                {
                    return val;
                }
                let val = Self::measure(collider);
                self.overflow_compounds.insert(raw_slot, (version, val));
                return val;
            }
            return Self::measure(collider);
        }

        if slot >= self.slots.len() {
            self.slots.resize((slot + 1).next_power_of_two(), (0, 0.0));
        }
        let entry = &mut self.slots[slot];
        if entry.0 == version {
            return entry.1;
        }
        let val = Self::measure(collider);
        *entry = (version, val);
        val
    }

    fn measure(collider: &Collider) -> Real {
        #[cfg(feature = "ccd-diagnostics")]
        let _span = if let Some(compound) = collider.shape.as_compound() {
            ccd_probe::compound_miss(compound.shapes().len());
            PhaseSpan::new(Phase::CompoundThickness)
        } else {
            PhaseSpan::new(Phase::PrimitiveThickness)
        };
        collider.shape.ccd_thickness()
    }

    #[cfg(feature = "dim2")]
    fn static_polyline_disk(
        &mut self,
        handle: ColliderHandle,
        line: &parry::shape::Polyline,
        pose: &crate::math::Pose,
        world_aabb: Aabb,
    ) -> Option<(Vector, Real)> {
        if let Some((cached, disk)) = self.polyline_disk
            && cached == handle
        {
            return disk;
        }
        let disk = static_polyline_clear_disk(line, pose, world_aabb);
        if self.polyline_disk.is_none() {
            self.polyline_disk = Some((handle, disk));
        }
        disk
    }
}

/// Track first visits in one CCD search. Colliders cannot be inserted or
/// removed during the search, so the arena slots alone identify the pair.
/// Only membership matters here. Always process the first visit in BVH order.
#[derive(Default)]
struct PairsSeen {
    bits: PairBits,
    overflow: HashMap<SortedPair<u32>, ()>,
}

impl PairsSeen {
    #[inline]
    fn insert(&mut self, a: ColliderHandle, b: ColliderHandle) -> bool {
        self.bits.insert(a, b).unwrap_or_else(|| {
            let pair = SortedPair::new(a.into_raw_parts().0, b.into_raw_parts().0);
            self.overflow.insert(pair, ()).is_none()
        })
    }
}

/// A world boundary can overlap every swept box yet have no contact points.
/// Check at most one repeated polyline per search. The proof is valid only
/// while this search holds the same immutable narrow phase.
#[derive(Default)]
enum PolylineContacts {
    #[default]
    Unseen,
    Seen(ColliderHandle),
    Empty(ColliderHandle),
    Occupied,
}

impl PolylineContacts {
    fn distance(
        &mut self,
        narrow_phase: &NarrowPhase,
        a: ColliderHandle,
        b: ColliderHandle,
        co1: &Collider,
        co2: &Collider,
    ) -> Real {
        #[cfg(feature = "ccd-diagnostics")]
        let _contact_span = PhaseSpan::new(Phase::ContactLookup);

        // Avoid scanning the neighbors of a line used only once. Other
        // shapes can appear between two requests for the same line.
        if matches!(self, Self::Unseen | Self::Seen(_)) {
            let line = if co2.shape.as_polyline().is_some() {
                Some(b)
            } else if co1.shape.as_polyline().is_some() {
                Some(a)
            } else {
                None
            };
            if let Some(line) = line {
                if matches!(*self, Self::Seen(previous) if previous == line) {
                    let empty = narrow_phase.contact_pairs_with(line).all(|pair| {
                        #[cfg(feature = "ccd-diagnostics")]
                        ccd_probe::polyline_pair();
                        // Include speculative points, even without a solver contact.
                        pair.manifolds.iter().all(|m| m.points.is_empty())
                    });
                    *self = if empty {
                        Self::Empty(line)
                    } else {
                        Self::Occupied
                    };
                } else {
                    *self = Self::Seen(line);
                }
            }
        }

        if matches!(*self, Self::Empty(line) if a == line || b == line) {
            #[cfg(feature = "ccd-diagnostics")]
            ccd_probe::empty_polyline_hit();
            return 0.0;
        }

        narrow_phase
            .contact_pair(a, b)
            .and_then(|p| p.find_deepest_contact())
            .map(|c| c.1.dist)
            .unwrap_or(0.0)
    }
}

/// Partition enabled colliders relative to a reference velocity `v_ref`.
///
/// Any collider `c` with `dt * (|linvel_c - v_ref| + |angvel_c| * ccd_max_dist_c) < thickness_c`
/// is co-moving. By the triangle inequality, any pair `(c1, c2)` of two co-moving
/// colliders satisfies `dt * vel12(c1, c2) < thickness_c1 + thickness_c2`, so
/// `TOIEntry::try_from_colliders_with_thickness` is guaranteed to return `None`
/// for every co-moving/co-moving pair. Co-moving CCD bodies therefore only need
/// to be tested against the small outlier list.
#[cfg(feature = "dim2")]
pub(super) struct Outlier {
    handle: ColliderHandle,
    aabb: Aabb,
    /// Signed thickness margin `thickness - dt * dev * 1.0001 - 1e-6` relative
    /// to `v_ref`. Any partner with `margin1 + outlier.margin > 0.0` is
    /// guaranteed to fail `TOIEntry`'s relative-travel threshold.
    margin: Real,
    /// If this outlier is a static non-sensor polyline, `(center, r_in)` where
    /// every polyline segment lies at distance `>= r_in + 1e-2` from `center`.
    clear_disk: Option<(Vector, Real)>,
}

#[cfg(feature = "dim2")]
struct ComovingPartition {
    v_ref: Vector,
    outlier_bits: [u64; 16],
    overflow_outliers: HashMap<ColliderHandle, ()>,
    outliers: Vec<Outlier>,
    /// Cached per-slot margins computed during `build` for `slot < BIT_LIMIT`.
    slot_margins: Vec<Real>,
    /// Union AABB of all outliers without a `clear_disk`, for O(1) rejection
    /// of single-ball co-moving bodies far from every non-disk outlier.
    non_disk_aabb: Option<Aabb>,
    /// Minimum margin across outliers without a `clear_disk`. If
    /// `margin1 + min_non_disk_margin > 0.0`, no non-disk outlier can hit.
    min_non_disk_margin: Real,
    disk_outlier_count: usize,
    /// When `disk_outlier_count == 1`, holds `(margin, center, r_in)` so
    /// `fast_skip_single_ball` checks it in O(1) without scanning `outliers`.
    single_disk_outlier: Option<(Real, Vector, Real)>,
    /// Cached first static non-sensor polyline clear disk for fast outlier filtering.
    polyline_disk: Option<(ColliderHandle, Vector, Real)>,
}

#[cfg(feature = "dim2")]
impl ComovingPartition {
    const MIN_ACTIVE_BODIES: usize = 16;
    const MAX_OUTLIERS: usize = 256;
    const BIT_LIMIT: u32 = 1024;

    fn return_scratch(self, thicknesses: &mut ThicknessCache) {
        thicknesses.comoving_outliers = self.outliers;
        thicknesses.comoving_margins = self.slot_margins;
    }

    fn build(
        dt: Real,
        islands: &IslandManager,
        bodies: &RigidBodySet,
        colliders: &ColliderSet,
        broad_phase: &BroadPhaseBvh,
        thicknesses: &mut ThicknessCache,
        skip_sensors: bool,
    ) -> Option<Self> {
        let mut active_count = 0usize;
        for handle in islands.active_bodies() {
            if bodies[handle].ccd.ccd_active {
                active_count += 1;
            }
        }
        if active_count < Self::MIN_ACTIVE_BODIES {
            return None;
        }

        // Sample up to 9 strided active CCD velocities and take the
        // component-wise median so a few fast projectiles cannot skew `v_ref`.
        let stride = (active_count / 9).max(1);
        let mut xs = [0.0 as Real; 9];
        let mut ys = [0.0 as Real; 9];
        let mut samples = 0usize;
        let mut seen = 0usize;
        for handle in islands.active_bodies() {
            let rb = &bodies[handle];
            if rb.ccd.ccd_active {
                if seen % stride == 0 && samples < 9 {
                    xs[samples] = rb.ccd_vels.linvel.x;
                    ys[samples] = rb.ccd_vels.linvel.y;
                    samples += 1;
                }
                seen += 1;
            }
        }
        let xs = &mut xs[..samples];
        let ys = &mut ys[..samples];
        xs.sort_by(Real::total_cmp);
        ys.sort_by(Real::total_cmp);
        let v_ref = Vector::new(xs[samples / 2], ys[samples / 2]);
        if !v_ref.x.is_finite() || !v_ref.y.is_finite() {
            return None;
        }

        let mut outlier_bits = [0u64; 16];
        let mut overflow_outliers = HashMap::default();
        let mut outliers = core::mem::take(&mut thicknesses.comoving_outliers);
        outliers.clear();
        let mut slot_margins = core::mem::take(&mut thicknesses.comoving_margins);
        let mut non_disk_aabb: Option<Aabb> = None;
        let mut min_non_disk_margin = Real::INFINITY;
        let mut disk_outlier_count = 0usize;
        let mut single_disk_outlier = None;
        let mut polyline_disk = None;
        let mut comoving_ccd = 0usize;

        for leaf in broad_phase.tree.leaves(|_| true) {
            let Some((co, handle)) = colliders.get_unknown_gen(leaf) else {
                continue;
            };
            if !co.is_enabled() || (skip_sensors && co.is_sensor()) {
                continue;
            }
            let slot = handle.into_raw_parts().0;
            let rb = co.parent.map(|p| &bodies[p.handle]);
            let linvel = rb.map(|b| b.ccd_vels.linvel).unwrap_or_default();
            let angvel = rb.map(|b| b.ccd_vels.angvel).unwrap_or(0.0);
            let max_dist = rb.map(|b| b.ccd.ccd_max_dist).unwrap_or(0.0);
            let thickness = thicknesses.get(handle, co);
            let lin_dev = if linvel == v_ref {
                0.0
            } else {
                (linvel - v_ref).length()
            };
            let dev = lin_dev + angvel.abs() * max_dist;
            let margin = if dev.is_finite() && thickness.is_finite() {
                thickness - (dt * dev * 1.0001 + 1.0e-6)
            } else {
                Real::NEG_INFINITY
            };

            if slot < Self::BIT_LIMIT {
                let s = slot as usize;
                if s >= slot_margins.len() {
                    slot_margins.resize((s + 1).next_power_of_two(), Real::NEG_INFINITY);
                }
                slot_margins[s] = margin;
            }

            if margin > 0.0 {
                if rb.is_some_and(|b| b.ccd.ccd_active) {
                    comoving_ccd += 1;
                }
                continue;
            }

            if outliers.len() >= Self::MAX_OUTLIERS {
                thicknesses.comoving_outliers = outliers;
                thicknesses.comoving_margins = slot_margins;
                return None;
            }

            if slot < Self::BIT_LIMIT {
                outlier_bits[(slot / 64) as usize] |= 1u64 << (slot % 64);
            } else {
                overflow_outliers.insert(handle, ());
            }

            let aabb = broad_phase
                .tree
                .leaf_node(slot)
                .map(|node| node.aabb())
                .unwrap_or_else(|| co.compute_aabb());

            // Dynamic bodies without CCD have `ccd_vels` zeroed while `TOIEntry`
            // still tests them at `next_position`, so only parentless colliders
            // and stationary fixed bodies can certify a static clear disk.
            let is_stationary_body =
                rb.is_none_or(|b| b.is_fixed() && b.pos.position == b.pos.next_position);
            let clear_disk = if !co.is_sensor()
                && co.ball_radius_inline().is_none()
                && is_stationary_body
                && linvel == Vector::ZERO
                && angvel == 0.0
                && let Some(line) = co.shape.as_polyline()
            {
                let disk = thicknesses.static_polyline_disk(handle, line, &co.pos.0, aabb);
                if let Some((center, r_in)) = disk
                    && polyline_disk.is_none()
                {
                    polyline_disk = Some((handle, center, r_in));
                }
                disk
            } else {
                None
            };

            if let Some((center, r_in)) = clear_disk {
                disk_outlier_count += 1;
                single_disk_outlier = if disk_outlier_count == 1 {
                    Some((margin, center, r_in))
                } else {
                    None
                };
            } else {
                min_non_disk_margin = min_non_disk_margin.min(margin);
                non_disk_aabb = Some(match non_disk_aabb {
                    Some(prev) => prev.merged(&aabb),
                    None => aabb,
                });
            }

            outliers.push(Outlier {
                handle,
                aabb,
                margin,
                clear_disk,
            });
        }

        if comoving_ccd < Self::MIN_ACTIVE_BODIES {
            thicknesses.comoving_outliers = outliers;
            thicknesses.comoving_margins = slot_margins;
            return None;
        }

        Some(Self {
            v_ref,
            outlier_bits,
            overflow_outliers,
            outliers,
            slot_margins,
            non_disk_aabb,
            min_non_disk_margin,
            disk_outlier_count,
            single_disk_outlier,
            polyline_disk,
        })
    }

    #[inline]
    fn margin_for(
        &self,
        ch1: ColliderHandle,
        co1: &Collider,
        rb1: &crate::dynamics::RigidBody,
        dt: Real,
        thicknesses: &mut ThicknessCache,
    ) -> Real {
        let slot = ch1.into_raw_parts().0 as usize;
        if slot < self.slot_margins.len() {
            return self.slot_margins[slot];
        }
        let dev1 = self.body_dev(rb1);
        let t1 = thicknesses.get(ch1, co1);
        t1 - (dt * dev1 * 1.0001 + 1.0e-6)
    }

    #[inline]
    fn fast_skip_single_ball(
        &self,
        ch1: ColliderHandle,
        co1: &Collider,
        rb1: &crate::dynamics::RigidBody,
        dt: Real,
        include_forces: bool,
        thicknesses: &mut ThicknessCache,
    ) -> bool {
        if self.is_outlier(ch1) {
            return false;
        }
        if self.outliers.is_empty() {
            return true;
        }
        let margin1 = self.margin_for(ch1, co1, rb1, dt, thicknesses);
        let need_non_disk = margin1 + self.min_non_disk_margin <= 0.0;
        if !need_non_disk && self.disk_outlier_count == 0 {
            return true;
        }
        let Some(radius) = co1.ball_radius() else {
            return false;
        };
        if need_non_disk {
            let Some(co_parent) = co1.parent.as_ref() else {
                return false;
            };
            if co_parent.pos_wrt_parent != crate::math::Pose::IDENTITY
                || rb1.mprops.local_mprops.local_com != Vector::ZERO
            {
                return false;
            }
            let p0 = co1.pos.translation;
            let new_linvel = rb1.ccd_vels.linvel
                + (rb1.forces.force * rb1.mprops.effective_inv_mass) * dt;
            let p1 = rb1.pos.position.translation + new_linvel * dt;
            let r = Vector::splat(radius);
            let aabb1 = Aabb::new((p0 - r).min(p1 - r), (p0 + r).max(p1 + r));
            if let Some(nd_aabb) = self.non_disk_aabb
                && aabb1.intersects(&nd_aabb)
            {
                for outlier in &self.outliers {
                    if outlier.clear_disk.is_none()
                        && margin1 + outlier.margin <= 0.0
                        && aabb1.intersects(&outlier.aabb)
                    {
                        return false;
                    }
                }
            }
            if let Some((disk_margin, center, r_in)) = self.single_disk_outlier {
                if margin1 + disk_margin <= 0.0
                    && !aabb_inside_clear_disk(&aabb1, rb1, dt, true, center, r_in)
                {
                    return false;
                }
            } else if self.disk_outlier_count > 0 {
                for outlier in &self.outliers {
                    if let Some((center, r_in)) = outlier.clear_disk
                        && margin1 + outlier.margin <= 0.0
                        && !aabb_inside_clear_disk(&aabb1, rb1, dt, true, center, r_in)
                    {
                        return false;
                    }
                }
            }
            return true;
        }
        if let Some((disk_margin, center, r_in)) = self.single_disk_outlier {
            if margin1 + disk_margin <= 0.0
                && !ball_inside_clear_disk(co1, radius, rb1, dt, include_forces, center, r_in)
            {
                return false;
            }
            return true;
        }
        for outlier in &self.outliers {
            if let Some((center, r_in)) = outlier.clear_disk
                && margin1 + outlier.margin <= 0.0
                && !ball_inside_clear_disk(co1, radius, rb1, dt, include_forces, center, r_in)
            {
                return false;
            }
        }
        true
    }

    #[inline]
    fn body_dev(&self, rb: &crate::dynamics::RigidBody) -> Real {
        (rb.ccd_vels.linvel - self.v_ref).length() + rb.ccd_vels.angvel.abs() * rb.ccd.ccd_max_dist
    }

    #[inline]
    fn is_outlier(&self, handle: ColliderHandle) -> bool {
        let slot = handle.into_raw_parts().0;
        if slot < Self::BIT_LIMIT {
            (self.outlier_bits[(slot / 64) as usize] & (1u64 << (slot % 64))) != 0
        } else {
            self.overflow_outliers.contains_key(&handle)
        }
    }
}

#[cfg(feature = "dim2")]
fn static_polyline_clear_disk(
    line: &parry::shape::Polyline,
    pose: &crate::math::Pose,
    world_aabb: Aabb,
) -> Option<(Vector, Real)> {
    if line.num_segments() == 0 {
        return None;
    }
    let center = world_aabb.center();
    if !center.x.is_finite() || !center.y.is_finite() {
        return None;
    }
    let mut min_dist_sq = Real::INFINITY;
    for seg in line.segments() {
        let a = pose * seg.a;
        let b = pose * seg.b;
        let ab = b - a;
        let ap = center - a;
        let ab_len_sq = ab.length_squared();
        let dist_sq = if ab_len_sq > 0.0 {
            let t = (ap.dot(ab) / ab_len_sq).clamp(0.0, 1.0);
            (center - (a + ab * t)).length_squared()
        } else {
            ap.length_squared()
        };
        if dist_sq < min_dist_sq {
            min_dist_sq = dist_sq;
        }
    }
    let r_in = min_dist_sq.sqrt() - 1.0e-2;
    (r_in.is_finite() && r_in > 0.0).then_some((center, r_in))
}

#[inline(always)]
fn compute_swept_aabb_fast(co: &Collider, pos1: &crate::math::Pose) -> Aabb {
    if let Some(radius) = co.ball_radius() {
        let r = Vector::splat(radius);
        let p0 = co.pos.translation;
        let p1 = pos1.translation;
        Aabb::new((p0 - r).min(p1 - r), (p0 + r).max(p1 + r))
    } else {
        co.shape.compute_swept_aabb(&co.pos, pos1)
    }
}

#[inline(always)]
fn compute_ball_swept_aabb_forced(
    co: &Collider,
    co_parent: &ColliderParent,
    rb: &crate::dynamics::RigidBody,
    vels: &crate::dynamics::RigidBodyVelocity<Real>,
    dt: Real,
) -> Option<Aabb> {
    let radius = co.ball_radius()?;
    if co_parent.pos_wrt_parent != crate::math::Pose::IDENTITY
        || rb.mprops.local_mprops.local_com != Vector::ZERO
    {
        return None;
    }
    let p0 = co.pos.translation;
    let new_linvel = vels.linvel + (rb.forces.force * rb.mprops.effective_inv_mass) * dt;
    let p1 = rb.pos.position.translation + new_linvel * dt;
    let r = Vector::splat(radius);
    Some(Aabb::new((p0 - r).min(p1 - r), (p0 + r).max(p1 + r)))
}

#[cfg(feature = "dim2")]
#[inline]
fn aabb_inside_clear_disk(
    aabb: &Aabb,
    rb: &crate::dynamics::RigidBody,
    dt: Real,
    include_forces: bool,
    center: Vector,
    r_in: Real,
) -> bool {
    let radius = rb.ccd.ccd_max_dist + rb.mprops.local_mprops.local_com.length();
    let rot_margin = radius * ((rb.ccd_vels.angvel * dt).powi(2) * 0.125).min(2.0);
    let force_margin = if include_forces {
        let lin_acc = (rb.forces.force * rb.mprops.effective_inv_mass).length();
        let ang_acc = (rb.mprops.effective_world_inv_inertia * rb.forces.torque).abs();
        (lin_acc + ang_acc * radius) * dt * dt
    } else {
        0.0
    };
    let margin = rot_margin + force_margin + 1.0e-3;
    if !margin.is_finite() || !aabb.mins.is_finite() || !aabb.maxs.is_finite() {
        return false;
    }
    let padded = aabb.loosened(margin);
    let dx = (padded.mins.x - center.x)
        .abs()
        .max((padded.maxs.x - center.x).abs());
    let dy = (padded.mins.y - center.y)
        .abs()
        .max((padded.maxs.y - center.y).abs());
    dx * dx + dy * dy < r_in * r_in
}

#[cfg(feature = "dim2")]
#[inline]
fn ball_inside_clear_disk(
    co: &Collider,
    ball_radius: Real,
    rb: &crate::dynamics::RigidBody,
    dt: Real,
    include_forces: bool,
    center: Vector,
    r_in: Real,
) -> bool {
    let pos = co.pos.translation;
    let linvel_bound = rb.ccd_vels.linvel.x.abs() + rb.ccd_vels.linvel.y.abs();
    let mut lin_disp = linvel_bound * dt;
    let mut ang_bound = rb.ccd_vels.angvel.abs() * dt;
    if include_forces {
        let lin_acc = (rb.forces.force * rb.mprops.effective_inv_mass).abs();
        lin_disp += (lin_acc.x + lin_acc.y) * dt * dt;
        let ang_acc = (rb.mprops.effective_world_inv_inertia * rb.forces.torque).abs();
        ang_bound += ang_acc * dt * dt;
    }
    let local_com = rb.mprops.local_mprops.local_com;
    let com = if local_com == Vector::ZERO {
        rb.pos.position.translation
    } else {
        rb.pos.position * local_com
    };
    let r_com = (pos - com).abs();
    let rot_disp = (r_com.x + r_com.y) * ang_bound.min(2.0);
    let max_reach = ball_radius + lin_disp + rot_disp + 1.0e-3;
    let limit = r_in - max_reach;
    limit.is_finite() && limit > 0.0 && (pos - center).length_squared() < limit * limit
}

/// Returns `true` if the user's `filter_contact_pair` hook rejected this
/// pair. Mirrors the narrow-phase filter call in `NarrowPhase::compute_contacts`
/// so CCD respects the same user-level contact filtering (see issue #754).
///
/// Note: the narrow phase may invoke this hook for sensor pairs too (it
/// uses `solver_flags` to decide downstream). The CCD sweep sites skip
/// sensors before calling this helper, which is intentional — CCD only
/// resolves contact TOIs, and sensor intersections are reported elsewhere.
#[inline]
fn pair_filtered_out_by_hooks(
    hooks: &dyn PhysicsHooks,
    bodies: &RigidBodySet,
    colliders: &ColliderSet,
    co1: &Collider,
    co2: &Collider,
    ch1: ColliderHandle,
    ch2: ColliderHandle,
    bh1: Option<RigidBodyHandle>,
    bh2: Option<RigidBodyHandle>,
) -> bool {
    let active_hooks = co1.flags.active_hooks | co2.flags.active_hooks;
    if !active_hooks.contains(ActiveHooks::FILTER_CONTACT_PAIRS) {
        return false;
    }
    let context = PairFilterContext {
        bodies,
        colliders,
        rigid_body1: bh1,
        rigid_body2: bh2,
        collider1: ch1,
        collider2: ch2,
    };
    hooks.filter_contact_pair(&context).is_none()
}

pub enum PredictedImpacts {
    Impacts(HashMap<RigidBodyHandle, Real>),
    ImpactsAfterEndTime(Real),
    NoImpacts,
}

/// Continuous Collision Detection solver that prevents fast objects from tunneling through geometry.
///
/// CCD (Continuous Collision Detection) solves the "tunneling problem" where fast-moving objects
/// pass through thin walls because they move more than the wall's thickness in one timestep.
///
/// ## How it works
///
/// 1. Detects which bodies are moving fast enough to potentially tunnel
/// 2. Predicts where/when they would impact during the timestep
/// 3. Clamps their motion to stop just before impact
/// 4. Next frame, normal collision detection handles the contact
///
/// ## When to use CCD
///
/// Enable CCD on bodies that:
/// - Move very fast (bullets, projectiles)
/// - Are small and hit thin geometry
/// - Must NEVER pass through walls (gameplay-critical)
///
/// **Cost**: More expensive than regular collision detection. Only use when needed!
///
/// Enable via `RigidBodyBuilder::ccd_enabled(true)` or `body.enable_ccd(true)`.
#[derive(Clone, Default)]
#[cfg_attr(feature = "serde-serialize", derive(Serialize, Deserialize))]
pub struct CCDSolver;

impl CCDSolver {
    /// Initializes a new CCD solver
    pub fn new() -> Self {
        Self
    }

    /// Apply motion-clamping to the bodies affected by the given `impacts`.
    ///
    /// The `impacts` should be the result of a previous call to `self.predict_next_impacts`.
    pub fn clamp_motions(&self, dt: Real, bodies: &mut RigidBodySet, impacts: &PredictedImpacts) {
        if let PredictedImpacts::Impacts(tois) = impacts {
            for (handle, toi) in tois {
                let rb = bodies.index_mut_internal(*handle);
                let local_com = &rb.mprops.local_mprops.local_com;

                let min_toi = (rb.ccd.ccd_thickness
                    * 0.15
                    * crate::utils::inv(rb.ccd.max_point_velocity(&rb.ccd_vels)))
                .min(dt);
                // println!(
                //     "Min toi: {}, Toi: {}, thick: {}, max_vel: {}",
                //     min_toi,
                //     toi,
                //     rb.ccd.ccd_thickness,
                //     rb.ccd.max_point_velocity(&rb.integrated_vels)
                // );
                let new_pos = rb
                    .ccd_vels
                    .integrate(toi.max(min_toi), &rb.pos.position, local_com);
                rb.pos.next_position = new_pos;
            }
        }
    }

    /// Updates the set of bodies that needs CCD to be resolved.
    ///
    /// Returns `true` if any rigid-body must have CCD resolved.
    pub fn update_ccd_active_flags(
        &self,
        islands: &IslandManager,
        bodies: &mut RigidBodySet,
        dt: Real,
        include_forces: bool,
    ) -> bool {
        let mut ccd_active = false;

        // println!("Checking CCD activation");
        for handle in islands.active_bodies() {
            let rb = bodies.index_mut_internal(handle);

            if rb.ccd.ccd_enabled {
                let forces = if include_forces {
                    Some(&rb.forces)
                } else {
                    None
                };
                let moving_fast = rb.ccd.is_moving_fast(dt, &rb.ccd_vels, forces);
                rb.ccd.ccd_active = moving_fast;
                ccd_active = ccd_active || moving_fast;
            }
        }

        ccd_active
    }

    /// Find the first time a CCD-enabled body has a non-sensor collider hitting another non-sensor collider.
    pub fn find_first_impact(
        &mut self,
        dt: Real, // NOTE: this doesn’t necessarily match the `params.dt`.
        params: &IntegrationParameters,
        islands: &IslandManager,
        bodies: &RigidBodySet,
        colliders: &ColliderSet,
        broad_phase: &mut BroadPhaseBvh,
        narrow_phase: &NarrowPhase,
        hooks: &dyn PhysicsHooks,
    ) -> Option<Real> {
        self.find_first_impact_with_cache(
            dt,
            params,
            islands,
            bodies,
            colliders,
            broad_phase,
            narrow_phase,
            hooks,
            &mut ThicknessCache::default(),
        )
    }

    #[profiling::function]
    pub(crate) fn find_first_impact_with_cache(
        &mut self,
        dt: Real,
        params: &IntegrationParameters,
        islands: &IslandManager,
        bodies: &RigidBodySet,
        colliders: &ColliderSet,
        broad_phase: &mut BroadPhaseBvh,
        narrow_phase: &NarrowPhase,
        hooks: &dyn PhysicsHooks,
        thicknesses: &mut ThicknessCache,
    ) -> Option<Real> {
        #[cfg(feature = "ccd-diagnostics")]
        let setup_span = PhaseSpan::new(Phase::FirstSetup);
        // Update the query pipeline with the colliders’ predicted positions.
        for (handle, co) in colliders.iter_enabled() {
            if let Some(co_parent) = co.parent {
                let rb = &bodies[co_parent.handle];
                if rb.is_ccd_active() {
                    #[cfg(feature = "ccd-diagnostics")]
                    let bounds_span = PhaseSpan::new(Phase::Bounds);
                    let swept_aabb = if let Some(aabb) =
                        compute_ball_swept_aabb_forced(co, &co_parent, rb, &rb.vels, dt)
                    {
                        aabb
                    } else {
                        let predicted_pos = rb.pos.integrate_forces_and_velocities(
                            dt,
                            &rb.forces,
                            &rb.vels,
                            &rb.mprops,
                        );
                        let next_position = predicted_pos * co_parent.pos_wrt_parent;
                        compute_swept_aabb_fast(co, &next_position)
                    };
                    #[cfg(feature = "ccd-diagnostics")]
                    drop(bounds_span);
                    #[cfg(feature = "ccd-diagnostics")]
                    let _update_span = PhaseSpan::new(Phase::BvhUpdate);
                    broad_phase.set_aabb(params, handle, swept_aabb);
                }
            }
        }

        #[cfg(feature = "dim2")]
        let partition = ComovingPartition::build(
            dt,
            islands,
            bodies,
            colliders,
            broad_phase,
            thicknesses,
            true,
        );

        let query_pipeline = broad_phase.as_query_pipeline(
            narrow_phase.query_dispatcher(),
            bodies,
            colliders,
            QueryFilter::default(),
        );

        let mut pairs_seen = PairsSeen::default();
        let mut contacts = PolylineContacts::default();
        let mut min_toi = dt;

        #[cfg(feature = "ccd-diagnostics")]
        drop(setup_span);
        #[cfg(feature = "ccd-diagnostics")]
        let _search_span = PhaseSpan::new(Phase::FirstSearch);
        for handle in islands.active_bodies() {
            let rb1 = &bodies[handle];

            if rb1.ccd.ccd_active {
                #[cfg(feature = "dim2")]
                if rb1.colliders.0.len() == 1
                    && let Some(p) = partition.as_ref()
                {
                    let ch1 = rb1.colliders.0[0];
                    let co1 = &colliders[ch1];
                    if co1.is_sensor()
                        || p.fast_skip_single_ball(ch1, co1, rb1, dt, true, thicknesses)
                    {
                        continue;
                    }
                }

                let mut predicted_body_pos1 = None;

                for ch1 in &rb1.colliders.0 {
                    let co1 = &colliders[*ch1];
                    let co1_parent = co1
                        .parent
                        .as_ref()
                        .expect("Could not find the ColliderParent component.");

                    if co1.is_sensor() {
                        continue; // Ignore sensors.
                    }

                    #[cfg(feature = "dim2")]
                    let comoving_outliers = partition
                        .as_ref()
                        .filter(|p| !p.is_outlier(*ch1))
                        .map(|p| p.outliers.as_slice());
                    #[cfg(feature = "dim2")]
                    if let Some([]) = comoving_outliers {
                        continue;
                    }

                    #[cfg(feature = "ccd-diagnostics")]
                    let bounds_span = PhaseSpan::new(Phase::Bounds);
                    let aabb1 = if let Some(aabb) =
                        compute_ball_swept_aabb_forced(co1, co1_parent, rb1, &rb1.ccd_vels, dt)
                    {
                        aabb
                    } else {
                        let body_pos = *predicted_body_pos1.get_or_insert_with(|| {
                            rb1.pos.integrate_forces_and_velocities(
                                dt,
                                &rb1.forces,
                                &rb1.ccd_vels,
                                &rb1.mprops,
                            )
                        });
                        let predicted_collider_pos1 = body_pos * co1_parent.pos_wrt_parent;
                        compute_swept_aabb_fast(co1, &predicted_collider_pos1)
                    };
                    #[cfg(feature = "ccd-diagnostics")]
                    drop(bounds_span);

                    #[cfg(feature = "dim2")]
                    let comoving_margin = comoving_outliers
                        .map(|_| partition.as_ref().unwrap().margin_for(*ch1, co1, rb1, dt, thicknesses));

                    let mut check_candidate = |ch2: ColliderHandle| {
                        #[cfg(feature = "ccd-diagnostics")]
                        ccd_probe::candidate(Phase::FirstSearch);
                        if *ch1 == ch2 {
                            // Ignore self-intersection.
                            return;
                        }

                        if pairs_seen.insert(*ch1, ch2) {
                            let co1 = &colliders[*ch1];
                            let co2 = &colliders[ch2];

                            let bh1 = co1.parent.map(|p| p.handle);
                            let bh2 = co2.parent.map(|p| p.handle);

                            // Ignore self-intersection and sensors and apply collision groups filter.
                            if bh1 == bh2                                                       // Ignore self-intersection.
                                    || (co1.is_sensor() || co2.is_sensor())                         // Ignore sensors.
                                    || !co1.flags.collision_groups.test(co2.flags.collision_groups) // Apply collision groups.
                                    || !co1.flags.solver_groups.test(co2.flags.solver_groups)
                            // Apply solver groups.
                            {
                                return;
                            }

                            if pair_filtered_out_by_hooks(
                                hooks, bodies, colliders, co1, co2, *ch1, ch2, bh1, bh2,
                            ) {
                                return;
                            }

                            // Most CCD candidates are rejected using shape thickness
                            // alone. Traverse the contact graph only if that check passes.
                            let smallest_dist =
                                || contacts.distance(narrow_phase, *ch1, ch2, co1, co2);

                            let rb2 = bh2.and_then(|h| bodies.get(h));

                            if let Some(toi) = TOIEntry::try_from_colliders_with_thickness(
                                narrow_phase.query_dispatcher(),
                                *ch1,
                                ch2,
                                co1,
                                co2,
                                Some(rb1),
                                rb2,
                                None,
                                None,
                                0.0,
                                min_toi,
                                smallest_dist,
                                || thicknesses.get(*ch1, co1) + thicknesses.get(ch2, co2),
                            ) {
                                min_toi = min_toi.min(toi.toi);
                            }
                        }
                    };

                    #[cfg(feature = "dim2")]
                    if let Some(outliers) = comoving_outliers {
                        let margin1 = comoving_margin.unwrap();
                        for outlier in outliers {
                            if margin1 + outlier.margin > 0.0 {
                                continue;
                            }
                            if let Some((center, r_in)) = outlier.clear_disk
                                && aabb_inside_clear_disk(&aabb1, rb1, dt, true, center, r_in)
                            {
                                continue;
                            }
                            if aabb1.intersects(&outlier.aabb) {
                                check_candidate(outlier.handle);
                            }
                        }
                        continue;
                    }

                    #[cfg(feature = "dim2")]
                    let skip_polyline = partition
                        .as_ref()
                        .and_then(|p| p.polyline_disk)
                        .filter(|&(_, center, r_in)| {
                            aabb_inside_clear_disk(&aabb1, rb1, dt, true, center, r_in)
                        })
                        .map(|(h, _, _)| h);

                    let candidates = query_pipeline.intersect_aabb_conservative(aabb1);
                    #[cfg(feature = "ccd-diagnostics")]
                    let candidates = ccd_probe::timed_candidates(candidates);
                    for (ch2, _) in candidates {
                        #[cfg(feature = "dim2")]
                        if skip_polyline == Some(ch2) {
                            continue;
                        }
                        check_candidate(ch2);
                    }
                }
            }
        }

        #[cfg(feature = "dim2")]
        if let Some(p) = partition {
            p.return_scratch(thicknesses);
        }

        if min_toi < dt {
            Some(min_toi)
        } else {
            None
        }
    }

    /// Outputs the set of bodies as well as their first time-of-impact event.
    pub fn predict_impacts_at_next_positions(
        &mut self,
        params: &IntegrationParameters,
        islands: &IslandManager,
        bodies: &RigidBodySet,
        colliders: &ColliderSet,
        broad_phase: &mut BroadPhaseBvh,
        narrow_phase: &NarrowPhase,
        hooks: &dyn PhysicsHooks,
        events: &dyn EventHandler,
    ) -> PredictedImpacts {
        self.predict_impacts_at_next_positions_with_cache(
            params,
            islands,
            bodies,
            colliders,
            broad_phase,
            narrow_phase,
            hooks,
            events,
            &mut ThicknessCache::default(),
        )
    }

    #[profiling::function]
    pub(crate) fn predict_impacts_at_next_positions_with_cache(
        &mut self,
        params: &IntegrationParameters,
        islands: &IslandManager,
        bodies: &RigidBodySet,
        colliders: &ColliderSet,
        broad_phase: &mut BroadPhaseBvh,
        narrow_phase: &NarrowPhase,
        hooks: &dyn PhysicsHooks,
        events: &dyn EventHandler,
        thicknesses: &mut ThicknessCache,
    ) -> PredictedImpacts {
        #[cfg(feature = "ccd-diagnostics")]
        let setup_span = PhaseSpan::new(Phase::ClampSetup);
        let dt = params.dt;
        let mut frozen = HashMap::<_, Real>::default();
        let mut all_toi = BinaryHeap::new();
        let mut pairs_seen = PairsSeen::default();
        let mut contacts = PolylineContacts::default();
        let mut min_overstep = dt;

        // Update the query pipeline with the colliders’ `next_position`.
        for (handle, co) in colliders.iter_enabled() {
            if let Some(co_parent) = co.parent {
                let rb = &bodies[co_parent.handle];
                if rb.is_ccd_active() {
                    #[cfg(feature = "ccd-diagnostics")]
                    let bounds_span = PhaseSpan::new(Phase::Bounds);
                    let swept_aabb = if let Some(radius) = co.ball_radius() {
                        let p1 = if co_parent.pos_wrt_parent == crate::math::Pose::IDENTITY {
                            rb.pos.next_position.translation
                        } else {
                            rb.pos.next_position * co_parent.pos_wrt_parent.translation
                        };
                        let r = Vector::splat(radius);
                        let p0 = co.pos.translation;
                        Aabb::new((p0 - r).min(p1 - r), (p0 + r).max(p1 + r))
                    } else {
                        let next_position = rb.pos.next_position * co_parent.pos_wrt_parent;
                        co.shape.compute_swept_aabb(&co.pos, &next_position)
                    };
                    #[cfg(feature = "ccd-diagnostics")]
                    drop(bounds_span);
                    #[cfg(feature = "ccd-diagnostics")]
                    let _update_span = PhaseSpan::new(Phase::BvhUpdate);
                    broad_phase.set_aabb(params, handle, swept_aabb);
                }
            }
        }

        #[cfg(feature = "dim2")]
        let partition = ComovingPartition::build(
            dt,
            islands,
            bodies,
            colliders,
            broad_phase,
            thicknesses,
            false,
        );

        let query_pipeline = broad_phase.as_query_pipeline(
            narrow_phase.query_dispatcher(),
            bodies,
            colliders,
            QueryFilter::default(),
        );

        /*
         *
         * First, collect all TOIs.
         *
         */
        #[cfg(feature = "ccd-diagnostics")]
        drop(setup_span);
        #[cfg(feature = "ccd-diagnostics")]
        let search_span = PhaseSpan::new(Phase::ClampSearch);
        // TODO: don't iterate through all the colliders.
        for handle in islands.active_bodies() {
            let rb1 = &bodies[handle];

            if rb1.ccd.ccd_active {
                #[cfg(feature = "dim2")]
                if rb1.colliders.0.len() == 1
                    && let Some(p) = partition.as_ref()
                {
                    let ch1 = rb1.colliders.0[0];
                    let co1 = &colliders[ch1];
                    if p.fast_skip_single_ball(ch1, co1, rb1, dt, false, thicknesses) {
                        continue;
                    }
                }

                let mut predicted_body_pos1 = None;

                for ch1 in &rb1.colliders.0 {
                    let co1 = &colliders[*ch1];
                    let co_parent1 = co1
                        .parent
                        .as_ref()
                        .expect("Could not find the ColliderParent component.");

                    #[cfg(feature = "dim2")]
                    let comoving_outliers = partition
                        .as_ref()
                        .filter(|p| !p.is_outlier(*ch1))
                        .map(|p| p.outliers.as_slice());
                    #[cfg(feature = "dim2")]
                    if let Some([]) = comoving_outliers {
                        continue;
                    }

                    #[cfg(feature = "ccd-diagnostics")]
                    let bounds_span = PhaseSpan::new(Phase::Bounds);
                    let aabb1 = if let Some(aabb) =
                        compute_ball_swept_aabb_forced(co1, co_parent1, rb1, &rb1.ccd_vels, dt)
                    {
                        aabb
                    } else {
                        let body_pos = *predicted_body_pos1.get_or_insert_with(|| {
                            rb1.pos.integrate_forces_and_velocities(
                                dt,
                                &rb1.forces,
                                &rb1.ccd_vels,
                                &rb1.mprops,
                            )
                        });
                        let predicted_collider_pos1 = body_pos * co_parent1.pos_wrt_parent;
                        compute_swept_aabb_fast(co1, &predicted_collider_pos1)
                    };
                    #[cfg(feature = "ccd-diagnostics")]
                    drop(bounds_span);

                    #[cfg(feature = "dim2")]
                    let comoving_margin = comoving_outliers
                        .map(|_| partition.as_ref().unwrap().margin_for(*ch1, co1, rb1, dt, thicknesses));

                    let mut check_candidate = |ch2: ColliderHandle| {
                        #[cfg(feature = "ccd-diagnostics")]
                        ccd_probe::candidate(Phase::ClampSearch);
                        if *ch1 == ch2 {
                            // Ignore self-intersection.
                            return;
                        }

                        if pairs_seen.insert(*ch1, ch2) {
                            let co1 = &colliders[*ch1];
                            let co2 = &colliders[ch2];

                            let bh1 = co1.parent.map(|p| p.handle);
                            let bh2 = co2.parent.map(|p| p.handle);

                            // Ignore self-intersections and apply groups filter.
                            if bh1 == bh2
                                || !co1.flags.collision_groups.test(co2.flags.collision_groups)
                            {
                                return;
                            }

                            if pair_filtered_out_by_hooks(
                                hooks, bodies, colliders, co1, co2, *ch1, ch2, bh1, bh2,
                            ) {
                                return;
                            }

                            // Most CCD candidates are rejected using shape thickness
                            // alone. Traverse the contact graph only if that check passes.
                            let smallest_dist =
                                || contacts.distance(narrow_phase, *ch1, ch2, co1, co2);

                            let rb1 = bh1.map(|h| &bodies[h]);
                            let rb2 = bh2.map(|h| &bodies[h]);

                            if let Some(toi) = TOIEntry::try_from_colliders_with_thickness(
                                query_pipeline.dispatcher,
                                *ch1,
                                ch2,
                                co1,
                                co2,
                                rb1,
                                rb2,
                                None,
                                None,
                                0.0,
                                // NOTE: we use dt here only once we know that
                                // there is at least one TOI before dt.
                                min_overstep,
                                smallest_dist,
                                || thicknesses.get(*ch1, co1) + thicknesses.get(ch2, co2),
                            ) {
                                if toi.toi > dt {
                                    min_overstep = min_overstep.min(toi.toi);
                                } else {
                                    min_overstep = dt;
                                    all_toi.push(toi);
                                }
                            }
                        }
                    };

                    // `aabb1` integrates `rb1.forces` while `TOIEntry` sweeps
                    // unforced `rb1.ccd_vels`; include the force margin so a
                    // decelerating body whose forced AABB shrinks inside `r_in`
                    // cannot skip a boundary impact.
                    #[cfg(feature = "dim2")]
                    if let Some(outliers) = comoving_outliers {
                        let margin1 = comoving_margin.unwrap();
                        for outlier in outliers {
                            if margin1 + outlier.margin > 0.0 {
                                continue;
                            }
                            if let Some((center, r_in)) = outlier.clear_disk
                                && aabb_inside_clear_disk(&aabb1, rb1, dt, true, center, r_in)
                            {
                                continue;
                            }
                            if aabb1.intersects(&outlier.aabb) {
                                check_candidate(outlier.handle);
                            }
                        }
                        continue;
                    }

                    #[cfg(feature = "dim2")]
                    let skip_polyline = partition
                        .as_ref()
                        .and_then(|p| p.polyline_disk)
                        .filter(|&(_, center, r_in)| {
                            aabb_inside_clear_disk(&aabb1, rb1, dt, true, center, r_in)
                        })
                        .map(|(h, _, _)| h);

                    let candidates = query_pipeline.intersect_aabb_conservative(aabb1);
                    #[cfg(feature = "ccd-diagnostics")]
                    let candidates = ccd_probe::timed_candidates(candidates);
                    for (ch2, _) in candidates {
                        #[cfg(feature = "dim2")]
                        if skip_polyline == Some(ch2) {
                            continue;
                        }
                        check_candidate(ch2);
                    }
                }
            }
        }

        #[cfg(feature = "dim2")]
        if let Some(p) = partition {
            p.return_scratch(thicknesses);
        }

        /*
         *
         * If the smallest TOI is outside of the time interval, return.
         *
         */
        #[cfg(feature = "ccd-diagnostics")]
        drop(search_span);
        if min_overstep == dt && all_toi.is_empty() {
            return PredictedImpacts::NoImpacts;
        } else if min_overstep > dt {
            return PredictedImpacts::ImpactsAfterEndTime(min_overstep);
        }

        // NOTE: all fixed bodies (and kinematic bodies?) should be considered as "frozen", this
        // may avoid some resweeps.
        let mut pseudo_intersections_to_check = vec![];

        #[cfg(feature = "ccd-diagnostics")]
        let _resweep_span = PhaseSpan::new(Phase::Resweep);
        while let Some(toi) = all_toi.pop() {
            assert!(toi.toi <= dt);

            let rb1 = toi.b1.and_then(|b| bodies.get(b));
            let rb2 = toi.b2.and_then(|b| bodies.get(b));

            let mut colliders_to_check = Vec::new();
            let should_freeze1 = rb1.is_some()
                && rb1.unwrap().ccd.ccd_active
                && !frozen.contains_key(&toi.b1.unwrap());
            let should_freeze2 = rb2.is_some()
                && rb2.unwrap().ccd.ccd_active
                && !frozen.contains_key(&toi.b2.unwrap());

            if !should_freeze1 && !should_freeze2 {
                continue;
            }

            if toi.is_pseudo_intersection_test {
                // NOTE: this test is redundant with the previous `if !should_freeze && ...`
                //       but let's keep it to avoid tricky regressions if we end up swapping both
                //       `if` for some reason in the future.
                if should_freeze1 || should_freeze2 {
                    // This is only an intersection so we don't have to freeze and there is no
                    // need to resweep. However, we will need to see if we have to generate
                    // intersection events, so push the TOI for further testing.
                    pseudo_intersections_to_check.push(toi);
                }
                continue;
            }

            if should_freeze1 {
                let _ = frozen.insert(toi.b1.unwrap(), toi.toi);
                colliders_to_check.extend_from_slice(&rb1.unwrap().colliders.0);
            }

            if should_freeze2 {
                let _ = frozen.insert(toi.b2.unwrap(), toi.toi);
                colliders_to_check.extend_from_slice(&rb2.unwrap().colliders.0);
            }

            let start_time = toi.toi;

            // NOTE: the 1 and 2 indices (e.g., `ch1`, `ch2`) below are unrelated to the
            //       ones we used above.
            for ch1 in &colliders_to_check {
                let co1 = &colliders[*ch1];
                let co1_parent = co1.parent.as_ref().unwrap();
                let rb1 = &bodies[co1_parent.handle];

                let co_next_pos1 = rb1.pos.next_position * co1_parent.pos_wrt_parent;
                #[cfg(feature = "ccd-diagnostics")]
                let bounds_span = PhaseSpan::new(Phase::Bounds);
                let aabb = compute_swept_aabb_fast(co1, &co_next_pos1);
                #[cfg(feature = "ccd-diagnostics")]
                drop(bounds_span);

                let candidates = query_pipeline.intersect_aabb_conservative(aabb);
                #[cfg(feature = "ccd-diagnostics")]
                let candidates = ccd_probe::timed_candidates(candidates);
                for (ch2, _) in candidates {
                    #[cfg(feature = "ccd-diagnostics")]
                    ccd_probe::candidate(Phase::Resweep);
                    let co2 = &colliders[ch2];

                    let bh1 = co1.parent.map(|p| p.handle);
                    let bh2 = co2.parent.map(|p| p.handle);

                    // Ignore self-intersection and apply groups filter.
                    if bh1 == bh2 || !co1.flags.collision_groups.test(co2.flags.collision_groups) {
                        continue;
                    }

                    if pair_filtered_out_by_hooks(
                        hooks, bodies, colliders, co1, co2, *ch1, ch2, bh1, bh2,
                    ) {
                        continue;
                    }

                    let frozen1 = bh1.and_then(|h| frozen.get(&h));
                    let frozen2 = bh2.and_then(|h| frozen.get(&h));

                    let rb1 = bh1.and_then(|h| bodies.get(h));
                    let rb2 = bh2.and_then(|h| bodies.get(h));

                    if (frozen1.is_some() || !rb1.map(|b| b.ccd.ccd_active).unwrap_or(false))
                        && (frozen2.is_some() || !rb2.map(|b| b.ccd.ccd_active).unwrap_or(false))
                    {
                        // We already did a resweep.
                        continue;
                    }

                    // Most CCD candidates are rejected using shape thickness
                    // alone. Traverse the contact graph only if that check passes.
                    let smallest_dist = || contacts.distance(narrow_phase, *ch1, ch2, co1, co2);

                    if let Some(toi) = TOIEntry::try_from_colliders_with_thickness(
                        query_pipeline.dispatcher,
                        *ch1,
                        ch2,
                        co1,
                        co2,
                        rb1,
                        rb2,
                        frozen1.copied(),
                        frozen2.copied(),
                        start_time,
                        dt,
                        smallest_dist,
                        || thicknesses.get(*ch1, co1) + thicknesses.get(ch2, co2),
                    ) {
                        all_toi.push(toi);
                    }
                }
            }
        }

        for toi in pseudo_intersections_to_check {
            // See if the intersection is still active once the bodies
            // reach their final positions.
            // - If the intersection is still active, don't report it yet. It will be
            //   reported by the narrow-phase at the next timestep/substep.
            // - If the intersection isn't active anymore, and it wasn't intersecting
            //   before, then we need to generate one interaction-start and one interaction-stop
            //   events because it will never be detected by the narrow-phase because of tunneling.
            let co1 = &colliders[toi.c1];
            let co2 = &colliders[toi.c2];

            if !co1.is_sensor() && !co2.is_sensor() {
                // TODO: this happens if we found a TOI between two non-sensor
                //       colliders with mismatching solver_flags. It is not clear
                //       what we should do in this case: we could report a
                //       contact started/contact stopped event for example. But in
                //       that case, what contact pair should be pass to these events?
                // For now we just ignore this special case. Let's wait for an actual
                // use-case to come up before we determine what we want to do here.
                continue;
            }

            let co_next_pos1 = if let Some(b1) = toi.b1 {
                let co_parent1: &ColliderParent = co1.parent.as_ref().unwrap();
                let rb1 = &bodies[b1];
                let local_com1 = &rb1.mprops.local_mprops.local_com;
                let frozen1 = frozen.get(&b1);
                let pos1 = frozen1
                    .map(|t| rb1.ccd_vels.integrate(*t, &rb1.pos.position, local_com1))
                    .unwrap_or(rb1.pos.next_position);
                pos1 * co_parent1.pos_wrt_parent
            } else {
                co1.pos.0
            };

            let co_next_pos2 = if let Some(b2) = toi.b2 {
                let co_parent2: &ColliderParent = co2.parent.as_ref().unwrap();
                let rb2 = &bodies[b2];
                let local_com2 = &rb2.mprops.local_mprops.local_com;
                let frozen2 = frozen.get(&b2);
                let pos2 = frozen2
                    .map(|t| rb2.ccd_vels.integrate(*t, &rb2.pos.position, local_com2))
                    .unwrap_or(rb2.pos.next_position);
                pos2 * co_parent2.pos_wrt_parent
            } else {
                co2.pos.0
            };

            let prev_coll_pos12 = co1.pos.inv_mul(&co2.pos);
            let next_coll_pos12 = co_next_pos1.inv_mul(&co_next_pos2);

            let intersect_before = query_pipeline
                .dispatcher
                .intersection_test(&prev_coll_pos12, co1.shape.as_ref(), co2.shape.as_ref())
                .unwrap_or(false);

            let intersect_after = query_pipeline
                .dispatcher
                .intersection_test(&next_coll_pos12, co1.shape.as_ref(), co2.shape.as_ref())
                .unwrap_or(false);

            if !intersect_before
                && !intersect_after
                && (co1.flags.active_events | co2.flags.active_events)
                    .contains(ActiveEvents::COLLISION_EVENTS)
            {
                // Emit one intersection-started and one intersection-stopped event.
                events.handle_collision_event(
                    bodies,
                    colliders,
                    CollisionEvent::Started(toi.c1, toi.c2, CollisionEventFlags::SENSOR),
                    None,
                );
                events.handle_collision_event(
                    bodies,
                    colliders,
                    CollisionEvent::Stopped(toi.c1, toi.c2, CollisionEventFlags::SENSOR),
                    None,
                );
            }
        }

        PredictedImpacts::Impacts(frozen)
    }
}
