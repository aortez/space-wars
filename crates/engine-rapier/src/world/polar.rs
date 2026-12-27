//! Experimental polar observations of completed-step collision geometry.
//!
//! Area samples estimate occupied fraction; overlapping circumscribed subcells
//! supply a separate conservative signal. Neither is a movement permission.
//! Shapes are prepared once. Every observation reads the current query index,
//! so edits and additions become visible after the ordinary physics step.

use super::*;
use rapier2d::parry::{
    bounding_volume::{Aabb, BoundingVolume},
    query::{PointQuery, RayCast, intersection_test},
};
use std::f32::consts::{PI, TAU};

pub mod policy;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PolarConfig {
    pub sectors: usize,
    /// Strictly increasing distances, starting at zero, in world units.
    pub radial_edges: Vec<f32>,
    /// Equal-angle subdivisions within each sector.
    pub angular_samples: usize,
    /// Equal-area subdivisions within each radial band.
    pub radial_samples: usize,
}

impl Default for PolarConfig {
    fn default() -> Self {
        Self {
            sectors: 64,
            radial_edges: vec![0., 4., 8., 12., 18., 27., 40., 60., 90., 135., 200., 300.],
            angular_samples: 2,
            radial_samples: 2,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct PolarFilter<'a> {
    pub groups: CollisionGroups,
    pub excluded: &'a [PhysicsId],
    pub include_sensors: bool,
}

impl Default for PolarFilter<'_> {
    fn default() -> Self {
        Self {
            groups: CollisionGroups::ALL,
            excluded: &[],
            include_sensors: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PolarCell {
    /// Fraction of equal-area subcell centers inside solid geometry. An
    /// estimate, NOT an empty-space guarantee; thin walls may miss every center.
    pub sampled_occupancy: f32,
    /// Fraction of equal-area subcells whose circumscribed polygon intersects
    /// geometry. Upper coverage signal, not measured occupied area. Small hits
    /// can fill a large subcell. Arc overreach is recorded in the observation.
    pub overlap_coverage: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PolarRay {
    pub bearing: f32,
    /// Exact native first hit along this ray, not the nearest hit over a sector.
    /// None means no hit up to the configured maximum range.
    pub distance: Option<f32>,
    pub collider: Option<ColliderId>,
    /// World velocity of the surface at the hit point, including body rotation.
    pub surface_velocity: Option<Vec2>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PolarProfile {
    pub broadphase_ns: u64,
    pub cells_cuboid_ns: u64,
    pub cells_compound_ns: u64,
    pub cells_general_ns: u64,
    pub rays_ns: u64,
    pub nearest_ns: u64,
    pub finish_ns: u64,
    pub candidates_cuboid: u32,
    pub candidates_compound: u32,
    pub candidates_general: u32,
    pub native_queries: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PolarObservation {
    pub version: u32,
    pub config: PolarConfig,
    pub origin: Vec2,
    pub angle: f32,
    /// Radial band first, then sector; sector zero starts at local +x.
    pub cells: Vec<PolarCell>,
    /// Angular subcell centers; these retain distances without radial binning.
    pub rays: Vec<PolarRay>,
    /// Closest solid point, independent of ray sampling; zero if inside solid.
    pub nearest_point: Option<Vec2>,
    pub nearest_distance: Option<f32>,
    pub nearest_collider: Option<ColliderId>,
    pub nearest_surface_velocity: Option<Vec2>,
    pub native_queries: usize,
    pub max_arc_overreach: f32,
}

#[derive(Clone, Copy)]
struct SubcellBounds {
    center_rapier: Vector,
    aabb: Aabb,
}

/// Precomputed outward-pointing edge half-spaces (`nx * x + ny * y <= d`) in
/// sensor-local space for exact 2D SAT against axis-aligned cuboids. Triangular
/// inner-ring subcells pad slot 3 with `(0, 0, 0)` so every SAT test is a
/// fixed 4-edge check without loop-bound branches.
#[derive(Clone, Copy)]
struct SubcellEdges {
    edge_nx: [f32; 4],
    edge_ny: [f32; 4],
    edge_d: [f32; 4],
    verts_x: [f32; 4],
    verts_y: [f32; 4],
    vert_count: u8,
}

struct SubcellShape {
    pose: Pose,
    shape: SharedShape,
}

struct CellBounds {
    aabb: Aabb,
}

struct BandBounds {
    min_r: f32,
    max_r: f32,
}

struct RaySpec {
    bearing: f32,
    dir: Vector,
    /// Exact `1.0 / dir` matching Parry's `Aabb::cast_local_ray` reciprocal so
    /// identity-rotation cuboid raycasts avoid per-ray divisions with 0 ULP drift.
    inv_dir: Vector,
}

/// Factored angular geometry for one angular sub-sector `ai = sector * angular_samples + a`,
/// shared across all radial sub-bands. Keeps the hot cuboid SAT table at ~6 KiB in L1d
/// instead of streaming 448 KiB of per-subcell polygons on every tick.
#[derive(Clone, Copy)]
struct AngularWedge {
    u: Vector,
    inv_u: Vector,
    n_lo: Vector,
    n_hi: Vector,
    ux_min: f32,
    ux_max: f32,
    uy_min: f32,
    uy_max: f32,
    inv_ux_min: f32,
    inv_ux_max: f32,
    inv_uy_min: f32,
    inv_uy_max: f32,
}

impl AngularWedge {
    const ZERO: Self = Self {
        u: Vector::ZERO,
        inv_u: Vector::ZERO,
        n_lo: Vector::ZERO,
        n_hi: Vector::ZERO,
        ux_min: 0.0,
        ux_max: 0.0,
        uy_min: 0.0,
        uy_max: 0.0,
        inv_ux_min: 0.0,
        inv_ux_max: 0.0,
        inv_uy_min: 0.0,
        inv_uy_max: 0.0,
    };
}

/// Stack-resident cache of `AngularWedge`s rotated into a candidate body's
/// local frame (`delta_rot = parent_rot^-1 * sensor_rot`). All chunks belonging
/// to the same planet share one rotation and reuse the table at zero cost.
struct RotatedWedgeCache {
    valid: bool,
    rot_re: f32,
    rot_im: f32,
    angle_shift: f32,
    wedges: [AngularWedge; BITMASK_MAX_ANG],
}

impl RotatedWedgeCache {
    fn new() -> Self {
        Self {
            valid: false,
            rot_re: 0.0,
            rot_im: 0.0,
            angle_shift: 0.0,
            wedges: [AngularWedge::ZERO; BITMASK_MAX_ANG],
        }
    }

    #[inline]
    fn get_or_build(
        &mut self,
        base: &[AngularWedge],
        delta_rot: rapier2d::math::Rotation,
    ) -> (&[AngularWedge], f32) {
        let len = base.len();
        if !self.valid || self.rot_re != delta_rot.re || self.rot_im != delta_rot.im {
            let inv_safe = |v: f32| if v.abs() > 1e-6 { 1.0 / v } else { 0.0 };
            for (w, out) in base.iter().zip(self.wedges[..len].iter_mut()) {
                let u = delta_rot * w.u;
                // Recover exact wedge boundary unit rays from stored outward normals.
                let d_lo = delta_rot * Vector::new(-w.n_lo.y, w.n_lo.x);
                let d_hi = delta_rot * Vector::new(w.n_hi.y, -w.n_hi.x);
                // Convex subcell vertices lie strictly on rays `d_lo` and `d_hi`,
                // so extreme x/y projections are exact at `[min, max]` of the two rays.
                let ux_min = d_lo.x.min(d_hi.x);
                let ux_max = d_lo.x.max(d_hi.x);
                let uy_min = d_lo.y.min(d_hi.y);
                let uy_max = d_lo.y.max(d_hi.y);
                *out = AngularWedge {
                    u,
                    inv_u: Vector::new(inv_safe(u.x), inv_safe(u.y)),
                    n_lo: Vector::new(d_lo.y, -d_lo.x),
                    n_hi: Vector::new(-d_hi.y, d_hi.x),
                    ux_min,
                    ux_max,
                    uy_min,
                    uy_max,
                    inv_ux_min: inv_safe(ux_min),
                    inv_ux_max: inv_safe(ux_max),
                    inv_uy_min: inv_safe(uy_min),
                    inv_uy_max: inv_safe(uy_max),
                };
            }
            self.valid = true;
            self.rot_re = delta_rot.re;
            self.rot_im = delta_rot.im;
            self.angle_shift = libm::atan2f(delta_rot.im, delta_rot.re);
        }
        (&self.wedges[..len], self.angle_shift)
    }
}

/// Factored monotonic radial geometry for `rb = band * radial_samples + r`,
/// shared across all angular sub-sectors (~1 KiB in L1d). Padded 48-element
/// arrays allow branchless 3×16-wide SIMD threshold counting for standard
/// sensors (`num_rad <= 48`, e.g. 23 bands × 2 = 46) with zero binary searches.
struct RadialTables {
    inv_cos_half: f32,
    low_r: Vec<f32>,
    low_cos: Vec<f32>,
    middle: Vec<f32>,
    high: Vec<f32>,
    high_sec: Vec<f32>,
    low_r_48: [f32; 48],
    middle_48: [f32; 48],
    high_sec_48: [f32; 48],
}

pub struct PolarSensor {
    config: PolarConfig,
    per_cell: usize,
    range: f32,
    outer_bound: f32,
    subcell_bounds: Vec<SubcellBounds>,
    subcell_edges: Vec<SubcellEdges>,
    subcell_shapes: Vec<SubcellShape>,
    cells: Vec<CellBounds>,
    bands: Vec<BandBounds>,
    rays: Vec<RaySpec>,
    wedges: Vec<AngularWedge>,
    radial: RadialTables,
    max_arc_overreach: f32,
}

const STACK_SUBCELLS: usize = 5_888;
const STACK_RAYS: usize = 128;
const BITMASK_MAX_RAD: usize = 64;
const BITMASK_MAX_ANG: usize = 256;

type RayHit = (ColliderId, f32, bool);

/// Precomputed per-`Compound` metadata built once on collider registration
/// so `PolarSensor` never scans hundreds of child polygons per tick to locate
/// axis-aligned cuboids or empty-air regions of a terrain chunk.
#[derive(Debug, Clone)]
pub(crate) struct CompoundSummary {
    /// Indices of child shapes that are axis-aligned cuboids (`rotation.im == 0.0`).
    axis_aligned_cuboids: Vec<u32>,
    /// Union AABB of all remaining (non-axis-aligned-cuboid) children in compound-local space.
    non_cuboid_aabb: Option<Aabb>,
    /// 8×8 coarse occupancy mask over `non_cuboid_aabb` (`bit = gy * 8 + gx`).
    non_cuboid_mask: u64,
    /// Inverse coarse cell widths `(8.0 / width, 8.0 / height)`.
    non_cuboid_inv_cell: [f32; 2],
}

impl CompoundSummary {
    pub(crate) fn build(compound: &rapier2d::parry::shape::Compound) -> Self {
        let shapes = compound.shapes();
        let aabbs = compound.aabbs();
        let mut axis_aligned_cuboids = Vec::new();
        let mut non_cuboid_aabb: Option<Aabb> = None;

        for (idx, (child_local, child_shape)) in shapes.iter().enumerate() {
            if child_local.rotation.im == 0.0 && child_shape.as_cuboid().is_some() {
                axis_aligned_cuboids.push(idx as u32);
            } else {
                let child_aabb = aabbs[idx];
                non_cuboid_aabb = Some(match non_cuboid_aabb {
                    Some(acc) => acc.merged(&child_aabb),
                    None => child_aabb,
                });
            }
        }

        let Some(bounds) = non_cuboid_aabb else {
            return Self {
                axis_aligned_cuboids,
                non_cuboid_aabb: None,
                non_cuboid_mask: 0,
                non_cuboid_inv_cell: [0.0, 0.0],
            };
        };

        let extents = bounds.extents();
        if !extents.x.is_finite()
            || !extents.y.is_finite()
            || extents.x <= 1e-5
            || extents.y <= 1e-5
        {
            return Self {
                axis_aligned_cuboids,
                non_cuboid_aabb: Some(bounds),
                non_cuboid_mask: u64::MAX,
                non_cuboid_inv_cell: [0.0, 0.0],
            };
        }

        let inv_x = 8.0 / extents.x;
        let inv_y = 8.0 / extents.y;
        let min_x = bounds.mins.x;
        let min_y = bounds.mins.y;
        let eps = 1e-5_f32.max(extents.x.max(extents.y) * 1e-5);
        let mut mask = 0_u64;
        for (idx, (child_local, child_shape)) in shapes.iter().enumerate() {
            if child_local.rotation.im == 0.0 && child_shape.as_cuboid().is_some() {
                continue;
            }
            let a = aabbs[idx];
            let gx0 = (((a.mins.x - eps - min_x) * inv_x).floor() as i32).clamp(0, 7) as u32;
            let gx1 = (((a.maxs.x + eps - min_x) * inv_x).floor() as i32).clamp(0, 7) as u32;
            let gy0 = (((a.mins.y - eps - min_y) * inv_y).floor() as i32).clamp(0, 7) as u32;
            let gy1 = (((a.maxs.y + eps - min_y) * inv_y).floor() as i32).clamp(0, 7) as u32;
            let row_bits = ((1_u64 << (gx1 - gx0 + 1)) - 1) << gx0;
            for gy in gy0..=gy1 {
                mask |= row_bits << (gy * 8);
            }
        }

        Self {
            axis_aligned_cuboids,
            non_cuboid_aabb: Some(bounds),
            non_cuboid_mask: mask,
            non_cuboid_inv_cell: [inv_x, inv_y],
        }
    }

    #[inline]
    fn non_cuboid_overlaps_aabb(&self, query: &Aabb) -> bool {
        let Some(bounds) = self.non_cuboid_aabb else {
            return false;
        };
        if query.maxs.x < bounds.mins.x
            || query.mins.x > bounds.maxs.x
            || query.maxs.y < bounds.mins.y
            || query.mins.y > bounds.maxs.y
        {
            return false;
        }
        if self.non_cuboid_mask == u64::MAX {
            return true;
        }
        let inv_x = self.non_cuboid_inv_cell[0];
        let inv_y = self.non_cuboid_inv_cell[1];
        let gx0 = (((query.mins.x - bounds.mins.x) * inv_x).floor() as i32).clamp(0, 7) as u32;
        let gx1 = (((query.maxs.x - bounds.mins.x) * inv_x).floor() as i32).clamp(0, 7) as u32;
        let gy0 = (((query.mins.y - bounds.mins.y) * inv_y).floor() as i32).clamp(0, 7) as u32;
        let gy1 = (((query.maxs.y - bounds.mins.y) * inv_y).floor() as i32).clamp(0, 7) as u32;
        let row_bits = ((1_u64 << (gx1 - gx0 + 1)) - 1) << gx0;
        let mut cell_mask = 0_u64;
        for gy in gy0..=gy1 {
            cell_mask |= row_bits << (gy * 8);
        }
        (cell_mask & self.non_cuboid_mask) != 0
    }
}

struct Candidate<'a> {
    id: Option<ColliderId>,
    world_pose: Pose,
    local_aabb: Aabb,
    /// Exact sensor-local rectangle when both sensor and collider are
    /// axis-aligned (`angle == 0` and unrotated `Cuboid`), enabling
    /// direct 2D SAT without rotation rounding.
    local_rect: Option<Aabb>,
    /// Cuboid half-extents when both sensor and collider have identity
    /// rotation (`angle == 0` and `world_pose.rotation == identity`),
    /// enabling direct local slab raycasts with zero vtable dispatch or
    /// normal calculation.
    identity_cuboid_half: Option<Vector>,
    shape: &'a dyn rapier2d::parry::shape::Shape,
    compound_summary: Option<&'a CompoundSummary>,
    min_r: f32,
    max_r: f32,
    cull_pad: f32,
    angular_span: Option<(f32, f32)>,
    is_fixed: bool,
    /// Set by `rasterize_polyline_bitmasks` when no segment of a `Polyline`
    /// intersects the sensor's outer bounding box, so ray and nearest passes
    /// skip it immediately.
    polyline_empty: bool,
}

enum SubcellResults<'a> {
    Bitmasks {
        pts: &'a [u64],
        ovl: &'a [u64],
        deinterleaved_2x2: bool,
    },
    Bytes(&'a [u8]),
}

#[allow(clippy::large_enum_variant)]
enum SubcellScratch {
    Stack([u8; STACK_SUBCELLS]),
    Heap(Vec<u8>),
}

impl SubcellScratch {
    fn zeroed(len: usize) -> Self {
        if len <= STACK_SUBCELLS {
            Self::Stack([0; STACK_SUBCELLS])
        } else {
            Self::Heap(vec![0; len])
        }
    }

    fn as_mut_slice(&mut self, len: usize) -> &mut [u8] {
        match self {
            Self::Stack(buf) => &mut buf[..len],
            Self::Heap(buf) => &mut buf[..len],
        }
    }
}

#[allow(clippy::large_enum_variant)]
enum RayScratch {
    Stack([Option<RayHit>; STACK_RAYS]),
    Heap(Vec<Option<RayHit>>),
}

impl RayScratch {
    fn empty(len: usize) -> Self {
        if len <= STACK_RAYS {
            Self::Stack([None; STACK_RAYS])
        } else {
            Self::Heap(vec![None; len])
        }
    }

    fn as_mut_slice(&mut self, len: usize) -> &mut [Option<RayHit>] {
        match self {
            Self::Stack(buf) => &mut buf[..len],
            Self::Heap(buf) => &mut buf[..len],
        }
    }
}

#[inline]
pub(super) fn all_finite(values: &[f32]) -> bool {
    let mut acc = [0.0_f32; 16];
    let chunks = values.chunks_exact(16);
    let rem = chunks.remainder();
    for chunk in chunks {
        for (a, &v) in acc.iter_mut().zip(chunk) {
            *a += v * 0.0;
        }
    }
    let mut ok = 0.0_f32;
    for a in acc {
        ok += a;
    }
    for &v in rem {
        ok += v * 0.0;
    }
    ok == 0.0
}

impl PolarSensor {
    pub fn new(config: PolarConfig) -> Result<Self, &'static str> {
        Self::with_margin(config, 0.001)
    }

    fn with_margin(config: PolarConfig, margin: f32) -> Result<Self, &'static str> {
        if !(8..=256).contains(&config.sectors)
            || !(2..=65).contains(&config.radial_edges.len())
            || !(1..=8).contains(&config.angular_samples)
            || !(1..=8).contains(&config.radial_samples)
            || config.radial_edges[0] != 0.0
            || config
                .radial_edges
                .iter()
                .any(|v| !v.is_finite() || *v < 0.0 || *v > 100_000.)
            || config.radial_edges.windows(2).any(|v| v[1] - v[0] < 0.01)
            || config.sectors
                * (config.radial_edges.len() - 1)
                * config.angular_samples
                * config.radial_samples
                > 65_536
        {
            return Err("invalid or excessive polar configuration");
        }
        let delta = TAU / (config.sectors * config.angular_samples) as f32;
        let half = delta / 2.;
        let range = *config.radial_edges.last().unwrap();
        let max_arc_overreach = range * (1. / libm::cosf(half) - 1.) + margin / libm::cosf(half);
        let per_cell = config.angular_samples * config.radial_samples;
        let band_count = config.radial_edges.len() - 1;
        let total_subcells = band_count * config.sectors * per_cell;
        let mut subcell_bounds = Vec::with_capacity(total_subcells);
        let mut subcell_edges = Vec::with_capacity(total_subcells);
        let mut subcell_shapes = Vec::with_capacity(total_subcells);
        let mut cells = Vec::with_capacity(band_count * config.sectors);
        let mut bands = Vec::with_capacity(band_count);
        let mut outer_bound = range;
        for band in config.radial_edges.windows(2) {
            // The inner chord midpoint lies at `low * cos(half)`, inside `band[0] - margin`.
            let band_min_r = (band[0] - margin).max(0.) * libm::cosf(half);
            let mut band_max_r = band[1] + margin;
            for sector in 0..config.sectors {
                let mut cell_aabb: Option<Aabb> = None;
                for r in 0..config.radial_samples {
                    let b0 = f64::from(band[0]);
                    let b1 = f64::from(band[1]);
                    let radius =
                        |fraction: f64| (b0 * b0 + fraction * (b1 * b1 - b0 * b0)).sqrt() as f32;
                    let inner = radius(r as f64 / config.radial_samples as f64);
                    let outer = radius((r + 1) as f64 / config.radial_samples as f64);
                    let middle = radius((r as f64 + 0.5) / config.radial_samples as f64);
                    for a in 0..config.angular_samples {
                        let bearing = (sector * config.angular_samples + a) as f32 * delta + half;
                        // The inner chord lies inside the inner arc. The outer
                        // edge is tangent to the outer arc: this polygon covers
                        // the complete annular subcell, including thin features.
                        let low = (inner - margin).max(0.);
                        let high = outer + margin;
                        let high_y = high * libm::tanf(half);
                        let corner_r = libm::hypotf(high, high_y);
                        band_max_r = band_max_r.max(corner_r);
                        outer_bound = outer_bound.max(corner_r);
                        let mut vertices = vec![
                            Vector::new(low * libm::cosf(half), -low * libm::sinf(half)),
                            Vector::new(high, -high_y),
                            Vector::new(high, high_y),
                        ];
                        if low > 0. {
                            vertices
                                .push(Vector::new(low * libm::cosf(half), low * libm::sinf(half)));
                        }
                        let shape = SharedShape::convex_hull(&vertices)
                            .ok_or("degenerate polar subcell")?;
                        let poly = shape
                            .as_convex_polygon()
                            .ok_or("degenerate polar subcell")?;
                        if poly.points().len() != vertices.len() {
                            return Err("degenerate polar subcell");
                        }
                        let center = Vec2::new(libm::cosf(bearing), libm::sinf(bearing)) * middle;
                        let center_rapier = to_rapier(center);
                        let pose = Pose::new(Vector::ZERO, bearing);
                        if !shape.contains_point(&pose, center_rapier) {
                            return Err("degenerate polar subcell");
                        }
                        let aabb = shape.compute_aabb(&pose);
                        let local_verts: Vec<Vector> = vertices.iter().map(|&v| pose * v).collect();
                        let mut edge_nx = [0.0_f32; 4];
                        let mut edge_ny = [0.0_f32; 4];
                        let mut edge_d = [0.0_f32; 4];
                        let edge_count = local_verts.len();
                        let edge_tol = 1e-4_f32.max(corner_r * 1e-5);
                        for i in 0..edge_count {
                            let v0 = local_verts[i];
                            let v1 = local_verts[(i + 1) % edge_count];
                            let ex = v1.x - v0.x;
                            let ey = v1.y - v0.y;
                            let len = libm::hypotf(ex, ey);
                            if !len.is_finite() || len <= 1e-6 {
                                return Err("degenerate polar subcell");
                            }
                            // `vertices` is CCW, so `(ey, -ex)` points outward.
                            let nx = ey / len;
                            let ny = -ex / len;
                            let d = (nx * v0.x + ny * v0.y).max(nx * v1.x + ny * v1.y);
                            if !d.is_finite()
                                || nx * center_rapier.x + ny * center_rapier.y > d + edge_tol
                            {
                                return Err("degenerate polar subcell");
                            }
                            edge_nx[i] = nx;
                            edge_ny[i] = ny;
                            edge_d[i] = d;
                        }
                        cell_aabb = Some(match cell_aabb {
                            Some(mut existing) => {
                                existing.merge(&aabb);
                                existing
                            }
                            None => aabb,
                        });
                        subcell_bounds.push(SubcellBounds {
                            center_rapier,
                            aabb,
                        });
                        let mut verts_x = [local_verts[0].x; 4];
                        let mut verts_y = [local_verts[0].y; 4];
                        for (i, v) in local_verts.iter().enumerate() {
                            verts_x[i] = v.x;
                            verts_y[i] = v.y;
                        }
                        subcell_edges.push(SubcellEdges {
                            edge_nx,
                            edge_ny,
                            edge_d,
                            verts_x,
                            verts_y,
                            vert_count: edge_count as u8,
                        });
                        subcell_shapes.push(SubcellShape { pose, shape });
                    }
                }
                cells.push(CellBounds {
                    aabb: cell_aabb.expect("non-empty subcells per cell"),
                });
            }
            bands.push(BandBounds {
                min_r: band_min_r,
                max_r: band_max_r,
            });
        }
        let ray_count = config.sectors * config.angular_samples;
        let rays = (0..ray_count)
            .map(|i| {
                let bearing = (i as f32 + 0.5) * TAU / ray_count as f32;
                let dir = Vector::new(libm::cosf(bearing), libm::sinf(bearing));
                RaySpec {
                    bearing,
                    dir,
                    inv_dir: Vector::new(1.0 / dir.x, 1.0 / dir.y),
                }
            })
            .collect();
        let wedges = (0..ray_count)
            .map(|ai| {
                let bearing = ai as f32 * delta + half;
                let u = Vector::new(libm::cosf(bearing), libm::sinf(bearing));
                let lo_a = bearing - half;
                let hi_a = bearing + half;
                let dir_lo = Vector::new(libm::cosf(lo_a), libm::sinf(lo_a));
                let dir_hi = Vector::new(libm::cosf(hi_a), libm::sinf(hi_a));
                let ux_min = dir_lo.x.min(dir_hi.x);
                let ux_max = dir_lo.x.max(dir_hi.x);
                let uy_min = dir_lo.y.min(dir_hi.y);
                let uy_max = dir_lo.y.max(dir_hi.y);
                let inv_safe = |v: f32| if v.abs() > 1e-6 { 1.0 / v } else { 0.0 };
                AngularWedge {
                    u,
                    inv_u: Vector::new(inv_safe(u.x), inv_safe(u.y)),
                    n_lo: Vector::new(dir_lo.y, -dir_lo.x),
                    n_hi: Vector::new(-dir_hi.y, dir_hi.x),
                    ux_min,
                    ux_max,
                    uy_min,
                    uy_max,
                    inv_ux_min: inv_safe(ux_min),
                    inv_ux_max: inv_safe(ux_max),
                    inv_uy_min: inv_safe(uy_min),
                    inv_uy_max: inv_safe(uy_max),
                }
            })
            .collect();
        let num_rad = band_count * config.radial_samples;
        let cos_half = libm::cosf(half);
        let mut rad_low_r = Vec::with_capacity(num_rad);
        let mut rad_low_cos = Vec::with_capacity(num_rad);
        let mut rad_middle = Vec::with_capacity(num_rad);
        let mut rad_high = Vec::with_capacity(num_rad);
        let mut rad_high_sec = Vec::with_capacity(num_rad);
        for band in config.radial_edges.windows(2) {
            let b0 = f64::from(band[0]);
            let b1 = f64::from(band[1]);
            let radius = |fraction: f64| (b0 * b0 + fraction * (b1 * b1 - b0 * b0)).sqrt() as f32;
            for r in 0..config.radial_samples {
                let inner = radius(r as f64 / config.radial_samples as f64);
                let outer = radius((r + 1) as f64 / config.radial_samples as f64);
                let middle = radius((r as f64 + 0.5) / config.radial_samples as f64);
                let low = (inner - margin).max(0.0);
                let high = outer + margin;
                rad_low_r.push(low);
                rad_low_cos.push(low * cos_half);
                rad_middle.push(middle);
                rad_high.push(high);
                rad_high_sec.push(high / cos_half);
            }
        }
        let mut low_r_48 = [f32::INFINITY; 48];
        let mut middle_48 = [f32::INFINITY; 48];
        let mut high_sec_48 = [f32::INFINITY; 48];
        if num_rad <= 48 {
            low_r_48[..num_rad].copy_from_slice(&rad_low_r);
            middle_48[..num_rad].copy_from_slice(&rad_middle);
            high_sec_48[..num_rad].copy_from_slice(&rad_high_sec);
        }
        let radial = RadialTables {
            inv_cos_half: 1.0 / cos_half,
            low_r: rad_low_r,
            low_cos: rad_low_cos,
            middle: rad_middle,
            high: rad_high,
            high_sec: rad_high_sec,
            low_r_48,
            middle_48,
            high_sec_48,
        };
        Ok(Self {
            config,
            per_cell,
            range,
            outer_bound,
            subcell_bounds,
            subcell_edges,
            subcell_shapes,
            cells,
            bands,
            rays,
            wedges,
            radial,
            max_arc_overreach,
        })
    }

    pub fn config(&self) -> &PolarConfig {
        &self.config
    }

    pub(crate) fn matches_body_length(&self, body_length: f32) -> bool {
        self.config.sectors == 64
            && self.config.angular_samples == 2
            && self.config.radial_samples == 2
            && self.config.radial_edges.len() == policy::BAND_EDGES_BODY_LENGTHS.len()
            && self
                .config
                .radial_edges
                .iter()
                .zip(policy::BAND_EDGES_BODY_LENGTHS)
                .all(|(&edge, base)| edge == base * body_length)
    }

    pub fn observe(
        &self,
        world: &PhysicsWorld,
        origin: Vec2,
        angle: f32,
        options: PolarFilter<'_>,
    ) -> Result<PolarObservation, &'static str> {
        self.observe_core(
            world,
            origin,
            angle,
            options,
            |subcell_results, best_hits, nearest, native_queries| {
                let mut cell_pairs = vec![[0.0_f32; 2]; self.cells.len()];
                self.encode_cells(subcell_results, &mut cell_pairs);
                let cells = cell_pairs
                    .into_iter()
                    .map(|[sampled_occupancy, overlap_coverage]| PolarCell {
                        sampled_occupancy,
                        overlap_coverage,
                    })
                    .collect();

                let velocity_at =
                    |id: ColliderId, is_fixed: bool, point: Vec2| -> Result<Vec2, &'static str> {
                        if is_fixed {
                            return Ok(Vec2::ZERO);
                        }
                        let body = world.collider_body(id).ok_or("missing hit body")?;
                        world
                            .velocity_at_point(body, point)
                            .ok_or("missing hit velocity")
                    };

                let mut rays = Vec::with_capacity(self.rays.len());
                for (spec, &hit) in self.rays.iter().zip(best_hits) {
                    let surface_velocity = hit
                        .map(|(id, distance, is_fixed)| {
                            let world_dir = if angle == 0.0 {
                                Vec2::new(spec.dir.x, spec.dir.y)
                            } else {
                                let a = angle + spec.bearing;
                                Vec2::new(libm::cosf(a), libm::sinf(a))
                            };
                            velocity_at(id, is_fixed, origin + world_dir * distance)
                        })
                        .transpose()?;
                    rays.push(PolarRay {
                        bearing: spec.bearing,
                        distance: hit.map(|(_, distance, _)| distance),
                        collider: hit.map(|(id, _, _)| id),
                        surface_velocity,
                    });
                }

                let nearest_point = nearest.map(|(_, point, _, _)| point);
                let nearest_surface_velocity = nearest
                    .map(|(id, point, _, is_fixed)| velocity_at(id, is_fixed, point))
                    .transpose()?;
                Ok(PolarObservation {
                    version: 2,
                    config: self.config.clone(),
                    origin,
                    angle,
                    cells,
                    rays,
                    nearest_distance: nearest_point.map(|p| p.distance_to(origin)),
                    nearest_point,
                    nearest_collider: nearest.map(|(id, _, _, _)| id),
                    nearest_surface_velocity,
                    native_queries,
                    max_arc_overreach: self.max_arc_overreach,
                })
            },
        )
    }

    pub fn observe_policy_profiled_into(
        &self,
        world: &PhysicsWorld,
        observer: policy::Observer,
        options: PolarFilter<'_>,
        out: &mut policy::PolicyGeometry,
        profile: &mut PolarProfile,
    ) -> Result<(), &'static str> {
        self.observe_policy_inner(world, observer, options, out, Some(profile))
    }

    pub(crate) fn observe_policy_into(
        &self,
        world: &PhysicsWorld,
        observer: policy::Observer,
        options: PolarFilter<'_>,
        out: &mut policy::PolicyGeometry,
    ) -> Result<(), &'static str> {
        self.observe_policy_inner(world, observer, options, out, None)
    }

    fn observe_policy_inner(
        &self,
        world: &PhysicsWorld,
        observer: policy::Observer,
        options: PolarFilter<'_>,
        out: &mut policy::PolicyGeometry,
        profile: Option<&mut PolarProfile>,
    ) -> Result<(), &'static str> {
        let origin = observer.origin;
        let angle = observer.angle;
        let distance_scale = policy::DISTANCE_SCALE * observer.body_length;
        self.observe_core_inner(
            world,
            origin,
            angle,
            options,
            profile,
            |subcell_results, best_hits, nearest, _native_queries| {
                if out.cells.len() != self.cells.len() {
                    out.cells.resize(self.cells.len(), [0.0; 2]);
                }
                out.hazard_cells.clear();
                self.encode_cells(subcell_results, &mut out.cells);

                let fixed_rel_speed = observer.speed(Vec2::ZERO - observer.origin_velocity);
                let ray_count = self.rays.len();
                if out.rays.len() != ray_count {
                    out.rays.resize(ray_count, [0.0; 4]);
                }
                if out.ray_sources.len() != ray_count {
                    out.ray_sources.resize(ray_count, None);
                }
                for (((spec, &hit), ray_dst), source_dst) in self
                    .rays
                    .iter()
                    .zip(best_hits)
                    .zip(out.rays.iter_mut())
                    .zip(out.ray_sources.iter_mut())
                {
                    if let Some((id, distance, is_fixed)) = hit {
                        let v = if is_fixed {
                            fixed_rel_speed
                        } else {
                            let world_dir = if angle == 0.0 {
                                Vec2::new(spec.dir.x, spec.dir.y)
                            } else {
                                let a = angle + spec.bearing;
                                Vec2::new(libm::cosf(a), libm::sinf(a))
                            };
                            let body = world.collider_body(id).ok_or("missing hit body")?;
                            let surface_v = world
                                .velocity_at_point(body, origin + world_dir * distance)
                                .ok_or("missing hit velocity")?;
                            observer.speed(surface_v - observer.origin_velocity)
                        };
                        *ray_dst = [1.0, distance / distance_scale, v.x, v.y];
                        *source_dst = Some(id);
                    } else {
                        *ray_dst = [0.0; 4];
                        *source_dst = None;
                    }
                }

                let (nearest_arr, nearest_source) = match nearest {
                    Some((id, point, _, is_fixed)) => {
                        let d = point.distance_to(origin);
                        let rel_point = observer.displacement(point - origin);
                        let v = if is_fixed {
                            fixed_rel_speed
                        } else {
                            let body = world.collider_body(id).ok_or("missing hit body")?;
                            let surface_v = world
                                .velocity_at_point(body, point)
                                .ok_or("missing hit velocity")?;
                            observer.speed(surface_v - observer.origin_velocity)
                        };
                        (
                            [1.0, d / distance_scale, rel_point.x, rel_point.y, v.x, v.y],
                            Some(id),
                        )
                    }
                    None => ([0.0; 6], None),
                };

                out.nearest = nearest_arr;
                out.nearest_source = nearest_source;
                Ok(())
            },
        )
    }

    #[inline]
    fn encode_cells(&self, results: SubcellResults<'_>, dst: &mut [[f32; 2]]) {
        let sectors = self.config.sectors;
        let band_count = self.bands.len();
        if let SubcellResults::Bitmasks {
            pts,
            ovl,
            deinterleaved_2x2: true,
        } = results
        {
            let (pts_a0, pts_a1) = pts[..sectors * 2].split_at(sectors);
            let (ovl_a0, ovl_a1) = ovl[..sectors * 2].split_at(sectors);
            for band in 0..band_count {
                let shift = band * 2;
                let dst_row = &mut dst[band * sectors..(band + 1) * sectors];
                for (((&pa0, &pa1), (&oa0, &oa1)), cell_dst) in pts_a0
                    .iter()
                    .zip(pts_a1)
                    .zip(ovl_a0.iter().zip(ovl_a1))
                    .zip(dst_row.iter_mut())
                {
                    let p0 = ((pa0 >> shift) as u32) & 3;
                    let p1 = ((pa1 >> shift) as u32) & 3;
                    let o0 = ((oa0 >> shift) as u32) & 3;
                    let o1 = ((oa1 >> shift) as u32) & 3;
                    let points = (p0 & 1) + (p0 >> 1) + (p1 & 1) + (p1 >> 1);
                    let overlaps = (o0 & 1) + (o0 >> 1) + (o1 & 1) + (o1 >> 1);
                    *cell_dst = [points as f32 * 0.25, overlaps as f32 * 0.25];
                }
            }
            return;
        }
        self.encode_cells_general(results, dst);
    }

    #[cold]
    #[inline(never)]
    fn encode_cells_general(&self, results: SubcellResults<'_>, dst: &mut [[f32; 2]]) {
        let sectors = self.config.sectors;
        let band_count = self.bands.len();
        match results {
            SubcellResults::Bitmasks { pts, ovl, .. } => {
                let rs = self.config.radial_samples;
                let ang_s = self.config.angular_samples;
                let r_mask = (1_u64 << rs) - 1;
                let inv_per_cell = 1.0 / self.per_cell as f32;
                for band in 0..band_count {
                    let shift = band * rs;
                    let dst_row = &mut dst[band * sectors..(band + 1) * sectors];
                    for (sector, cell_dst) in dst_row.iter_mut().enumerate() {
                        let base_ai = sector * ang_s;
                        let mut points = 0_u32;
                        let mut overlaps = 0_u32;
                        for a in 0..ang_s {
                            points += ((pts[base_ai + a] >> shift) & r_mask).count_ones();
                            overlaps += ((ovl[base_ai + a] >> shift) & r_mask).count_ones();
                        }
                        *cell_dst = [points as f32 * inv_per_cell, overlaps as f32 * inv_per_cell];
                    }
                }
            }
            SubcellResults::Bytes(subcell_state) => {
                if self.per_cell == 4 {
                    for (cell_dst, chunk) in dst.iter_mut().zip(subcell_state.chunks_exact(4)) {
                        let [s0, s1, s2, s3] = [chunk[0], chunk[1], chunk[2], chunk[3]];
                        let points = u32::from(s0 == 2)
                            + u32::from(s1 == 2)
                            + u32::from(s2 == 2)
                            + u32::from(s3 == 2);
                        let overlaps = u32::from(s0 > 0)
                            + u32::from(s1 > 0)
                            + u32::from(s2 > 0)
                            + u32::from(s3 > 0);
                        *cell_dst = [points as f32 * 0.25, overlaps as f32 * 0.25];
                    }
                } else {
                    let inv_per_cell = 1.0 / self.per_cell as f32;
                    for (cell_dst, states) in dst
                        .iter_mut()
                        .zip(subcell_state.chunks_exact(self.per_cell))
                    {
                        let mut points = 0_u32;
                        let mut overlaps = 0_u32;
                        for &s in states {
                            points += u32::from(s == 2);
                            overlaps += u32::from(s > 0);
                        }
                        *cell_dst = [points as f32 * inv_per_cell, overlaps as f32 * inv_per_cell];
                    }
                }
            }
        }
    }

    fn observe_core<R>(
        &self,
        world: &PhysicsWorld,
        origin: Vec2,
        angle: f32,
        options: PolarFilter<'_>,
        finish: impl FnOnce(
            SubcellResults<'_>,
            &[Option<RayHit>],
            Option<(ColliderId, Vec2, f32, bool)>,
            usize,
        ) -> Result<R, &'static str>,
    ) -> Result<R, &'static str> {
        self.observe_core_inner(world, origin, angle, options, None, finish)
    }

    fn observe_core_inner<R>(
        &self,
        world: &PhysicsWorld,
        origin: Vec2,
        angle: f32,
        options: PolarFilter<'_>,
        mut profile: Option<&mut PolarProfile>,
        finish: impl FnOnce(
            SubcellResults<'_>,
            &[Option<RayHit>],
            Option<(ColliderId, Vec2, f32, bool)>,
            usize,
        ) -> Result<R, &'static str>,
    ) -> Result<R, &'static str> {
        if !finite_vec2(origin) || !angle.is_finite() {
            return Err("non-finite polar pose");
        }
        let t_broad = profile.as_ref().map(|_| std::time::Instant::now());
        let predicate = |_: ColliderHandle, c: &Collider| {
            decode_collider(c.user_data).is_none_or(|id| !options.excluded.contains(&id.entity))
        };
        let filter = QueryFilter {
            flags: if options.include_sensors {
                QueryFilterFlags::empty()
            } else {
                QueryFilterFlags::EXCLUDE_SENSORS
            },
            groups: Some(options.groups.to_rapier()),
            predicate: Some(&predicate),
            ..Default::default()
        };
        let query = world.raw.query_pipeline_with_filter(filter);
        let origin_r = to_rapier(origin);
        let frame = Pose::new(origin_r, angle);
        let inv_rot = frame.rotation.inverse();
        let origin_scale = origin.x.abs().max(origin.y.abs()).max(self.outer_bound);
        let origin_pad = 1e-4_f32.max(origin_scale * 1e-5);
        let sensor_aabb = Aabb::new(
            origin_r - Vector::splat(self.outer_bound + 0.01 + origin_pad),
            origin_r + Vector::splat(self.outer_bound + 0.01 + origin_pad),
        );

        let mut candidates = Vec::with_capacity(16);
        for (handle, collider) in query.intersect_aabb_conservative(sensor_aabb) {
            let id = decode_collider(collider.user_data);
            let world_pose = *collider.position();
            // Subtract origin before rotating to avoid large-coordinate cancellation.
            let local_pose = Pose {
                translation: inv_rot * (world_pose.translation - origin_r),
                rotation: inv_rot * world_pose.rotation,
            };
            let cand_scale = origin_scale
                .max(world_pose.translation.x.abs())
                .max(world_pose.translation.y.abs());
            let cull_pad = 1e-4_f32.max(cand_scale * 1e-5);
            let shape = collider.shape();
            let cuboid_half = if angle == 0.0 && world_pose.rotation.im == 0.0 {
                shape.as_cuboid().map(|cuboid| cuboid.half_extents)
            } else {
                None
            };
            let local_rect = cuboid_half.map(|h| {
                let c = local_pose.translation;
                Aabb::new(c - h, c + h)
            });
            let identity_cuboid_half = if world_pose.rotation.re == 1.0 {
                cuboid_half
            } else {
                None
            };
            let local_aabb = local_rect
                .unwrap_or_else(|| shape.compute_aabb(&local_pose))
                .loosened(cull_pad);
            let (min_r, max_r) = aabb_radial_bounds(&local_aabb);
            if min_r > self.outer_bound + 0.01 + cull_pad {
                continue;
            }
            let angular_span = aabb_angular_span(&local_aabb);
            let is_fixed = id.is_some()
                && collider
                    .parent()
                    .and_then(|handle| world.raw.bodies.get(handle))
                    .is_some_and(RigidBody::is_fixed);
            let compound_summary = if shape.as_compound().is_some() {
                world
                    .compound_summaries
                    .get(&handle)
                    .map(std::sync::Arc::as_ref)
            } else {
                None
            };
            candidates.push(Candidate {
                id,
                world_pose,
                local_aabb,
                local_rect,
                identity_cuboid_half,
                shape,
                compound_summary,
                min_r,
                max_r,
                cull_pad,
                angular_span,
                is_fixed,
                polyline_empty: false,
            });
        }
        // Nearest-first ordering tightens ray `max_toi` and nearest-point bounds
        // immediately while explicit `(distance, ColliderId)` tie-breaking keeps
        // results order-independent.
        candidates.sort_unstable_by(|a, b| a.min_r.total_cmp(&b.min_r));
        if let (Some(p), Some(t)) = (profile.as_deref_mut(), t_broad) {
            p.broadphase_ns += t.elapsed().as_nanos() as u64;
        }

        let mut native_queries = 1_usize; // broad-phase AABB pre-query
        let ang_s = self.config.angular_samples;
        let rad_s = self.config.radial_samples;
        let num_rad = self.radial.middle.len();
        let num_ang = self.wedges.len();
        let use_bitmasks = num_rad <= BITMASK_MAX_RAD && num_ang <= BITMASK_MAX_ANG;
        let deinterleaved_2x2 = use_bitmasks && ang_s == 2 && rad_s == 2;

        let mut pts_buf = [0_u64; BITMASK_MAX_ANG];
        let mut ovl_buf = [0_u64; BITMASK_MAX_ANG];
        let mut compound_leaves: Vec<usize> = Vec::new();
        let mut rotated_wedges = RotatedWedgeCache::new();
        let mut subcell_scratch = if use_bitmasks {
            SubcellScratch::Heap(Vec::new())
        } else {
            SubcellScratch::zeroed(self.subcell_bounds.len())
        };

        if use_bitmasks {
            let pts = &mut pts_buf[..num_ang];
            let ovl = &mut ovl_buf[..num_ang];
            for candidate in &mut candidates {
                let t_c = profile.as_ref().map(|_| std::time::Instant::now());
                if let Some(rect) = candidate.local_rect {
                    if deinterleaved_2x2 && num_rad <= 48 {
                        self.rasterize_cuboid_bitmasks_48(
                            candidate,
                            rect,
                            &self.wedges,
                            rapier2d::math::Rotation::IDENTITY,
                            0.0,
                            frame,
                            pts,
                            ovl,
                            &mut native_queries,
                        );
                    } else {
                        self.rasterize_cuboid_bitmasks_generic(
                            candidate,
                            rect,
                            &self.wedges,
                            rapier2d::math::Rotation::IDENTITY,
                            0.0,
                            frame,
                            pts,
                            ovl,
                            deinterleaved_2x2,
                            &mut native_queries,
                        );
                    }
                    if let (Some(p), Some(t)) = (profile.as_deref_mut(), t_c) {
                        p.cells_cuboid_ns += t.elapsed().as_nanos() as u64;
                        p.candidates_cuboid += 1;
                    }
                } else if let Some(cuboid) = candidate.shape.as_cuboid() {
                    let origin_in_parent = candidate.world_pose.inverse_transform_point(origin_r);
                    let half = cuboid.half_extents;
                    let rect = Aabb::new(-origin_in_parent - half, -origin_in_parent + half);
                    let parent_aabb = rect.loosened(candidate.cull_pad);
                    let (min_r, max_r) = aabb_radial_bounds(&parent_aabb);
                    if min_r <= self.outer_bound + 0.01 + candidate.cull_pad {
                        let delta_rot = candidate.world_pose.rotation.inverse() * frame.rotation;
                        let (wedges, angle_shift) =
                            rotated_wedges.get_or_build(&self.wedges, delta_rot);
                        let rotated_cand = Candidate {
                            local_aabb: parent_aabb,
                            local_rect: Some(rect),
                            min_r,
                            max_r,
                            angular_span: aabb_angular_span(&parent_aabb),
                            ..*candidate
                        };
                        if deinterleaved_2x2 && num_rad <= 48 {
                            self.rasterize_cuboid_bitmasks_48(
                                &rotated_cand,
                                rect,
                                wedges,
                                delta_rot,
                                angle_shift,
                                frame,
                                pts,
                                ovl,
                                &mut native_queries,
                            );
                        } else {
                            self.rasterize_cuboid_bitmasks_generic(
                                &rotated_cand,
                                rect,
                                wedges,
                                delta_rot,
                                angle_shift,
                                frame,
                                pts,
                                ovl,
                                deinterleaved_2x2,
                                &mut native_queries,
                            );
                        }
                    }
                    if let (Some(p), Some(t)) = (profile.as_deref_mut(), t_c) {
                        p.cells_cuboid_ns += t.elapsed().as_nanos() as u64;
                        p.candidates_cuboid += 1;
                    }
                } else if let Some(compound) = candidate.shape.as_compound() {
                    self.rasterize_compound_bitmasks(
                        candidate,
                        compound,
                        frame,
                        origin_r,
                        angle,
                        inv_rot,
                        origin_scale,
                        &mut rotated_wedges,
                        pts,
                        ovl,
                        deinterleaved_2x2,
                        &mut compound_leaves,
                        &mut native_queries,
                    );
                    if let (Some(p), Some(t)) = (profile.as_deref_mut(), t_c) {
                        p.cells_compound_ns += t.elapsed().as_nanos() as u64;
                        p.candidates_compound += 1;
                    }
                } else if let Some(polyline) = candidate.shape.as_polyline() {
                    candidate.polyline_empty = self.rasterize_polyline_bitmasks(
                        candidate,
                        polyline,
                        frame,
                        origin_r,
                        inv_rot,
                        pts,
                        ovl,
                        deinterleaved_2x2,
                        &mut compound_leaves,
                        &mut native_queries,
                    );
                    if let (Some(p), Some(t)) = (profile.as_deref_mut(), t_c) {
                        p.cells_general_ns += t.elapsed().as_nanos() as u64;
                        p.candidates_general += 1;
                    }
                } else {
                    self.rasterize_general_bitmasks(
                        candidate,
                        frame,
                        pts,
                        ovl,
                        deinterleaved_2x2,
                        &mut native_queries,
                    );
                    if let (Some(p), Some(t)) = (profile.as_deref_mut(), t_c) {
                        p.cells_general_ns += t.elapsed().as_nanos() as u64;
                        p.candidates_general += 1;
                    }
                }
            }
        } else {
            self.rasterize_bytes_fallback(
                &candidates,
                frame,
                subcell_scratch.as_mut_slice(self.subcell_bounds.len()),
                &mut native_queries,
            );
        }

        let t_rays = profile.as_ref().map(|_| std::time::Instant::now());
        let ray_count = self.rays.len();
        let inv_ray_angle = ray_count as f32 / TAU;
        let use_angular_ray_window = angle.abs() <= 16.0;
        let mut ray_scratch = RayScratch::empty(ray_count);
        let best_hits = ray_scratch.as_mut_slice(ray_count);
        // Precompute world/local ray directions once per observation instead of
        // repeating `cosf`/`sinf` across every `(candidate × ray)` pair.
        let mut precomp_world = [Vector::ZERO; STACK_RAYS];
        let mut precomp_local = [Vector::ZERO; STACK_RAYS];
        let has_precomp_rays = ray_count <= STACK_RAYS;
        if has_precomp_rays {
            if angle == 0.0 {
                for (i, spec) in self.rays.iter().enumerate() {
                    precomp_world[i] = spec.dir;
                    precomp_local[i] = spec.dir;
                }
            } else {
                for (i, spec) in self.rays.iter().enumerate() {
                    let a = angle + spec.bearing;
                    let wd = Vector::new(libm::cosf(a), libm::sinf(a));
                    precomp_world[i] = wd;
                    precomp_local[i] = inv_rot * wd;
                }
            }
        }
        for candidate in &candidates {
            let Some(id) = candidate.id else {
                continue;
            };
            if candidate.polyline_empty || candidate.min_r > self.range + candidate.cull_pad {
                continue;
            }
            let (r_start, r_count) = match candidate.angular_span {
                Some((a_lo, a_hi)) if use_angular_ray_window => {
                    let lo = (a_lo.rem_euclid(TAU) * inv_ray_angle).floor() as isize - 1;
                    let span_rays = ((a_hi - a_lo) * inv_ray_angle).ceil() as usize + 3;
                    if span_rays >= ray_count {
                        (0, ray_count)
                    } else {
                        (lo.rem_euclid(ray_count as isize) as usize, span_rays)
                    }
                }
                _ => (0, ray_count),
            };
            let first_end = (r_start + r_count).min(ray_count);
            let wrap_end = (r_start + r_count).saturating_sub(ray_count);
            let ray_ranges = [r_start..first_end, 0..wrap_end];
            if let Some(half) = candidate.identity_cuboid_half {
                let local_origin = origin_r - candidate.world_pose.translation;
                let dx0 = -half.x - local_origin.x;
                let dx1 = half.x - local_origin.x;
                let dy0 = -half.y - local_origin.y;
                let dy1 = half.y - local_origin.y;
                let inside_x = local_origin.x >= -half.x && local_origin.x <= half.x;
                let inside_y = local_origin.y >= -half.y && local_origin.y <= half.y;
                for range in ray_ranges {
                    for ray_idx in range {
                        let max_toi = best_hits[ray_idx].map_or(self.range, |(_, d, _)| d);
                        if candidate.min_r > max_toi + candidate.cull_pad {
                            continue;
                        }
                        let spec = &self.rays[ray_idx];
                        native_queries += 1;
                        if let Some(toi) = cast_local_cuboid_ray(
                            dx0,
                            dx1,
                            dy0,
                            dy1,
                            inside_x,
                            inside_y,
                            spec.dir,
                            spec.inv_dir,
                            max_toi,
                        ) {
                            let replace = match best_hits[ray_idx] {
                                None => true,
                                Some((best_id, best_d, _)) => toi
                                    .total_cmp(&best_d)
                                    .then_with(|| id.cmp(&best_id))
                                    .is_lt(),
                            };
                            if replace {
                                best_hits[ray_idx] = Some((id, toi, candidate.is_fixed));
                            }
                        }
                    }
                }
            } else {
                for range in ray_ranges {
                    for ray_idx in range {
                        let max_toi = best_hits[ray_idx].map_or(self.range, |(_, d, _)| d);
                        if candidate.min_r > max_toi + candidate.cull_pad {
                            continue;
                        }
                        let (world_dir, local_dir) = if has_precomp_rays {
                            (precomp_world[ray_idx], precomp_local[ray_idx])
                        } else if angle == 0.0 {
                            let spec = &self.rays[ray_idx];
                            (spec.dir, spec.dir)
                        } else {
                            let spec = &self.rays[ray_idx];
                            let a = angle + spec.bearing;
                            let wd = Vector::new(libm::cosf(a), libm::sinf(a));
                            (wd, inv_rot * wd)
                        };
                        let local_ray = Ray::new(Vector::ZERO, local_dir);
                        if candidate
                            .local_aabb
                            .cast_local_ray(&local_ray, max_toi + candidate.cull_pad, true)
                            .is_none()
                        {
                            continue;
                        }
                        native_queries += 1;
                        // Cap at `max_toi + cull_pad` rather than raw `max_toi`:
                        // Parry's composite BVH search uses strict `< max_cost`,
                        // so the extra `cull_pad` preserves equal-distance
                        // compound/polyline ties for ID tie-breaking while still
                        // letting Parry prune sub-shapes well beyond `max_toi`.
                        // Keep `cast_ray_and_get_normal` on the generic path so
                        // touching-boundary signed-zero hits match Parry's `intersect_ray`.
                        if let Some(hit) = candidate.shape.cast_ray_and_get_normal(
                            &candidate.world_pose,
                            &Ray::new(origin_r, world_dir),
                            (max_toi + candidate.cull_pad).min(self.range),
                            true,
                        ) {
                            let toi = hit.time_of_impact;
                            let replace = match best_hits[ray_idx] {
                                None => true,
                                Some((best_id, best_d, _)) => toi
                                    .total_cmp(&best_d)
                                    .then_with(|| id.cmp(&best_id))
                                    .is_lt(),
                            };
                            if replace {
                                best_hits[ray_idx] = Some((id, toi, candidate.is_fixed));
                            }
                        }
                    }
                }
            }
        }

        if let (Some(p), Some(t)) = (profile.as_deref_mut(), t_rays) {
            p.rays_ns += t.elapsed().as_nanos() as u64;
        }

        let t_nearest = profile.as_ref().map(|_| std::time::Instant::now());
        // Exact nearest solid point within `self.range`, deterministic tie-break by ColliderId.
        let mut nearest: Option<(ColliderId, Vec2, f32, bool)> = None;
        for candidate in &candidates {
            let Some(id) = candidate.id else {
                continue;
            };
            let best_dist = nearest.map_or(self.range, |(_, _, d, _)| d);
            if candidate.polyline_empty || candidate.min_r > best_dist + candidate.cull_pad {
                continue;
            }
            native_queries += 1;
            let projected = candidate
                .shape
                .project_point(&candidate.world_pose, origin_r, true);
            let point = from_rapier(projected.point);
            let distance = point.distance_to(origin);
            if distance <= self.range {
                let replace = match nearest {
                    None => true,
                    Some((best_id, _, best_d, _)) => distance
                        .total_cmp(&best_d)
                        .then_with(|| id.cmp(&best_id))
                        .is_lt(),
                };
                if replace {
                    nearest = Some((id, point, distance, candidate.is_fixed));
                }
            }
        }

        if let (Some(p), Some(t)) = (profile.as_deref_mut(), t_nearest) {
            p.nearest_ns += t.elapsed().as_nanos() as u64;
        }

        let results = if use_bitmasks {
            SubcellResults::Bitmasks {
                pts: &pts_buf[..num_ang],
                ovl: &ovl_buf[..num_ang],
                deinterleaved_2x2,
            }
        } else {
            SubcellResults::Bytes(subcell_scratch.as_mut_slice(self.subcell_bounds.len()))
        };
        let t_finish = profile.as_ref().map(|_| std::time::Instant::now());
        let out = finish(results, best_hits, nearest, native_queries);
        if let (Some(p), Some(t)) = (profile, t_finish) {
            p.finish_ns += t.elapsed().as_nanos() as u64;
            p.native_queries += native_queries;
        }
        out
    }

    /// BVH-culled `Polyline` rasterizer: queries `polyline.bvh()` once against
    /// the sensor's rotation-invariant circle AABB in polyline-local space so
    /// distant enclosing boundaries return immediately (and tell ray/nearest
    /// passes to skip them), while nearby boundary rings test only the handful
    /// of intersecting segments against their tight sensor-local AABBs.
    #[allow(clippy::too_many_arguments)]
    fn rasterize_polyline_bitmasks(
        &self,
        candidate: &Candidate<'_>,
        polyline: &rapier2d::parry::shape::Polyline,
        frame: Pose,
        origin_r: Vector,
        inv_rot: rapier2d::math::Rotation,
        pts: &mut [u64],
        ovl: &mut [u64],
        deinterleaved_2x2: bool,
        leaves: &mut Vec<usize>,
        native_queries: &mut usize,
    ) -> bool {
        let pad = candidate.cull_pad;
        let origin_in_parent = candidate.world_pose.inverse_transform_point(origin_r);
        let r_bound = self.outer_bound + 0.01 + pad;
        let sensor_in_parent = Aabb::new(
            origin_in_parent - Vector::splat(r_bound),
            origin_in_parent + Vector::splat(r_bound),
        );
        leaves.clear();
        for leaf in polyline.bvh().intersect_aabb(&sensor_in_parent) {
            leaves.push(leaf as usize);
        }
        if leaves.is_empty() {
            return true;
        }
        let sectors = self.config.sectors;
        let ang_s = self.config.angular_samples;
        let rad_s = self.config.radial_samples;
        let inv_sector_angle = sectors as f32 / TAU;
        for &seg_idx in leaves.iter() {
            let segment = polyline.segment(seg_idx as u32);
            let a_local = inv_rot * (candidate.world_pose * segment.a - origin_r);
            let b_local = inv_rot * (candidate.world_pose * segment.b - origin_r);
            let seg_aabb = Aabb::new(
                Vector::new(a_local.x.min(b_local.x), a_local.y.min(b_local.y)),
                Vector::new(a_local.x.max(b_local.x), a_local.y.max(b_local.y)),
            )
            .loosened(pad);
            let (seg_min_r, seg_max_r) = aabb_radial_bounds(&seg_aabb);
            if seg_min_r > r_bound {
                continue;
            }
            let b_lo = self.bands.partition_point(|b| b.max_r < seg_min_r);
            if b_lo >= self.bands.len() || self.bands[b_lo].min_r > seg_max_r {
                continue;
            }
            let (s_start, s_count) = match aabb_angular_span(&seg_aabb) {
                None => (0, sectors),
                Some((a_lo, a_hi)) => {
                    let lo = (a_lo.rem_euclid(TAU) * inv_sector_angle).floor() as isize - 1;
                    let span_sectors = ((a_hi - a_lo) * inv_sector_angle).ceil() as usize + 3;
                    if span_sectors >= sectors {
                        (0, sectors)
                    } else {
                        (lo.rem_euclid(sectors as isize) as usize, span_sectors)
                    }
                }
            };
            let first_end = (s_start + s_count).min(sectors);
            let wrap_end = (s_start + s_count).saturating_sub(sectors);
            let sector_ranges = [s_start..first_end, 0..wrap_end];
            for (band_idx, band) in self.bands.iter().enumerate().skip(b_lo) {
                if seg_max_r < band.min_r {
                    break;
                }
                if seg_min_r > band.max_r {
                    continue;
                }
                let band_cell_base = band_idx * sectors;
                let band_rb_base = band_idx * rad_s;
                for range in sector_ranges.iter().cloned() {
                    for sector in range {
                        let cell_idx = band_cell_base + sector;
                        if !self.cells[cell_idx].aabb.intersects(&seg_aabb) {
                            continue;
                        }
                        let sub_base = cell_idx * self.per_cell;
                        for r in 0..rad_s {
                            let rb = band_rb_base + r;
                            let bit = 1_u64 << rb;
                            for a in 0..ang_s {
                                let slot = if deinterleaved_2x2 {
                                    a * sectors + sector
                                } else {
                                    sector * ang_s + a
                                };
                                if (pts[slot] & bit) != 0 {
                                    continue;
                                }
                                let sub_idx = sub_base + r * ang_s + a;
                                let sub = self.subcell_bounds[sub_idx];
                                if !sub.aabb.intersects(&seg_aabb) {
                                    continue;
                                }
                                *native_queries += 1;
                                if segment.contains_point(
                                    &candidate.world_pose,
                                    frame * sub.center_rapier,
                                ) {
                                    pts[slot] |= bit;
                                    ovl[slot] |= bit;
                                    continue;
                                }
                                if (ovl[slot] & bit) == 0 {
                                    *native_queries += 1;
                                    let sub_shape = &self.subcell_shapes[sub_idx];
                                    if intersection_test(
                                        &(frame * sub_shape.pose),
                                        sub_shape.shape.as_ref(),
                                        &candidate.world_pose,
                                        &segment,
                                    )
                                    .unwrap_or(false)
                                    {
                                        ovl[slot] |= bit;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        false
    }

    /// Two-pass BVH + analytic SAT `Compound` rasterizer (both axis-aligned and
    /// arbitrarily rotated frames):
    /// 1. Parent-local axis-aligned child `Cuboid`s hit the SIMD cuboid bitmask
    ///    path using rotated `AngularWedge`s cached per planet orientation.
    /// 2. Remaining non-cuboid children (e.g. interpolated slope polygons) use
    ///    `CompoundSummary`'s parent-local 8×8 occupancy mask + `compound.bvh()`
    ///    and analytic half-space + rotated 2D SAT for `ConvexPolygon` leaves.
    #[allow(clippy::too_many_arguments)]
    fn rasterize_compound_bitmasks(
        &self,
        parent: &Candidate<'_>,
        compound: &rapier2d::parry::shape::Compound,
        frame: Pose,
        origin_r: Vector,
        angle: f32,
        inv_rot: rapier2d::math::Rotation,
        origin_scale: f32,
        rotated_wedges: &mut RotatedWedgeCache,
        pts: &mut [u64],
        ovl: &mut [u64],
        deinterleaved_2x2: bool,
        cell_leaves: &mut Vec<usize>,
        native_queries: &mut usize,
    ) {
        let num_rad = self.radial.middle.len();
        let parent_axis_aligned = angle == 0.0 && parent.world_pose.rotation.im == 0.0;
        let identity_rot = parent_axis_aligned && parent.world_pose.rotation.re == 1.0;
        let delta_rot = if identity_rot {
            rapier2d::math::Rotation::IDENTITY
        } else {
            parent.world_pose.rotation.inverse() * frame.rotation
        };
        let (wedges, angle_shift) = if parent_axis_aligned && parent.world_pose.rotation.re == 1.0 {
            (self.wedges.as_slice(), 0.0_f32)
        } else {
            rotated_wedges.get_or_build(&self.wedges, delta_rot)
        };
        let origin_in_parent = if identity_rot {
            origin_r - parent.world_pose.translation
        } else {
            parent.world_pose.inverse_transform_point(origin_r)
        };
        let shapes = compound.shapes();
        let aabbs = compound.aabbs();
        let pad = parent.cull_pad;
        let outer_limit = self.outer_bound + 0.01;
        let mut non_cuboid_aabb: Option<Aabb> = None;

        let mut rasterize_cuboid_child =
            |child_local: &Pose, child_shape: &dyn rapier2d::parry::shape::Shape, half: Vector| {
                let child_world_pose = if identity_rot {
                    Pose {
                        translation: parent.world_pose.translation + child_local.translation,
                        rotation: child_local.rotation,
                    }
                } else {
                    parent.world_pose * *child_local
                };
                // Cuboid center relative to the sensor origin in parent-local axes,
                // where every `child_local.rotation.im == 0` cuboid is strictly axis-aligned.
                let c = child_local.translation - origin_in_parent;
                let local_rect = Aabb::new(c - half, c + half);
                let cand_scale = origin_scale
                    .max(child_world_pose.translation.x.abs())
                    .max(child_world_pose.translation.y.abs());
                let cull_pad = pad.max(1e-4_f32.max(cand_scale * 1e-5));
                let local_aabb = local_rect.loosened(cull_pad);
                let dx = 0.0_f32.max(local_aabb.mins.x).max(-local_aabb.maxs.x);
                let dy = 0.0_f32.max(local_aabb.mins.y).max(-local_aabb.maxs.y);
                let limit = outer_limit + cull_pad;
                let min_r_sq = dx * dx + dy * dy;
                if min_r_sq > limit * limit {
                    return;
                }
                let min_r = min_r_sq.sqrt();
                let max_x = local_aabb.mins.x.abs().max(local_aabb.maxs.x.abs());
                let max_y = local_aabb.mins.y.abs().max(local_aabb.maxs.y.abs());
                let max_r = (max_x * max_x + max_y * max_y).sqrt();
                let child = Candidate {
                    id: parent.id,
                    world_pose: child_world_pose,
                    local_aabb,
                    local_rect: Some(local_rect),
                    identity_cuboid_half: None,
                    shape: child_shape,
                    compound_summary: None,
                    min_r,
                    max_r,
                    cull_pad,
                    angular_span: aabb_angular_span(&local_aabb),
                    is_fixed: parent.is_fixed,
                    polyline_empty: false,
                };
                if deinterleaved_2x2 && num_rad <= 48 {
                    self.rasterize_cuboid_bitmasks_48(
                        &child,
                        local_rect,
                        wedges,
                        delta_rot,
                        angle_shift,
                        frame,
                        pts,
                        ovl,
                        native_queries,
                    );
                } else {
                    self.rasterize_cuboid_bitmasks_generic(
                        &child,
                        local_rect,
                        wedges,
                        delta_rot,
                        angle_shift,
                        frame,
                        pts,
                        ovl,
                        deinterleaved_2x2,
                        native_queries,
                    );
                }
            };

        let summary = parent.compound_summary;
        if let Some(summary) = summary {
            // Fast path (unrotated or rotated): iterate only pre-indexed
            // parent-local axis-aligned cuboids instead of scanning every leaf.
            for &idx_u32 in &summary.axis_aligned_cuboids {
                let (child_local, child_shape) = &shapes[idx_u32 as usize];
                let cuboid = child_shape
                    .as_cuboid()
                    .expect("indexed axis-aligned cuboid child");
                rasterize_cuboid_child(child_local, child_shape.as_ref(), cuboid.half_extents);
            }
            non_cuboid_aabb = summary.non_cuboid_aabb;
        } else {
            for (idx, (child_local, child_shape)) in shapes.iter().enumerate() {
                if child_local.rotation.im == 0.0
                    && let Some(cuboid) = child_shape.as_cuboid()
                {
                    rasterize_cuboid_child(child_local, child_shape.as_ref(), cuboid.half_extents);
                } else {
                    let child_aabb = aabbs[idx];
                    non_cuboid_aabb = Some(match non_cuboid_aabb {
                        Some(acc) => acc.merged(&child_aabb),
                        None => child_aabb,
                    });
                }
            }
        }

        let Some(non_cuboid_parent_aabb) = non_cuboid_aabb else {
            return;
        };

        let shift_to_sensor = parent.world_pose.translation - origin_r;
        let non_cuboid_local_aabb = if identity_rot {
            Aabb::new(
                non_cuboid_parent_aabb.mins + shift_to_sensor,
                non_cuboid_parent_aabb.maxs + shift_to_sensor,
            )
            .loosened(pad)
        } else {
            let parent_local_pose = Pose {
                translation: inv_rot * shift_to_sensor,
                rotation: inv_rot * parent.world_pose.rotation,
            };
            non_cuboid_parent_aabb
                .transform_by(&parent_local_pose)
                .loosened(pad)
        };
        let (min_r, max_r) = aabb_radial_bounds(&non_cuboid_local_aabb);
        if min_r > outer_limit + pad {
            return;
        }
        let b_lo = self.bands.partition_point(|b| b.max_r < min_r);
        if b_lo >= self.bands.len() || self.bands[b_lo].min_r > max_r {
            return;
        }
        let angular_span = aabb_angular_span(&non_cuboid_local_aabb);

        let sectors = self.config.sectors;
        let ang_s = self.config.angular_samples;
        let rad_s = self.config.radial_samples;
        let inv_sector_angle = sectors as f32 / TAU;
        let (s_start, s_count) = match angular_span {
            None => (0, sectors),
            Some((a_lo, a_hi)) => {
                let lo = (a_lo.rem_euclid(TAU) * inv_sector_angle).floor() as isize - 1;
                let span_sectors = ((a_hi - a_lo) * inv_sector_angle).ceil() as usize + 3;
                if span_sectors >= sectors {
                    (0, sectors)
                } else {
                    (lo.rem_euclid(sectors as isize) as usize, span_sectors)
                }
            }
        };
        let first_end = (s_start + s_count).min(sectors);
        let wrap_end = (s_start + s_count).saturating_sub(sectors);
        let sector_ranges = [s_start..first_end, 0..wrap_end];

        let parent_inv = parent.world_pose.inverse();
        let sensor_to_parent = parent_inv * frame;
        let shift_to_parent = origin_r - parent.world_pose.translation;
        let bvh = compound.bvh();
        let sat_tol = 1e-4_f32.max(pad * 4.0);
        let band_pts_mask_base = (1_u64 << rad_s) - 1;

        for (band_idx, band) in self.bands.iter().enumerate().skip(b_lo) {
            if max_r < band.min_r {
                break;
            }
            if min_r > band.max_r {
                continue;
            }
            let band_cell_base = band_idx * sectors;
            let band_rb_base = band_idx * rad_s;
            let band_pts_mask = band_pts_mask_base << band_rb_base;
            for range in sector_ranges.iter().cloned() {
                for sector in range {
                    let cell_idx = band_cell_base + sector;
                    let cell_aabb = self.cells[cell_idx].aabb;
                    if !cell_aabb.intersects(&non_cuboid_local_aabb) {
                        continue;
                    }
                    let all_pts_set = if deinterleaved_2x2 {
                        (pts[sector] & band_pts_mask) == band_pts_mask
                            && (pts[sectors + sector] & band_pts_mask) == band_pts_mask
                    } else {
                        (0..ang_s)
                            .all(|a| (pts[sector * ang_s + a] & band_pts_mask) == band_pts_mask)
                    };
                    if all_pts_set {
                        continue;
                    }
                    let cell_in_parent = if identity_rot {
                        Aabb::new(
                            cell_aabb.mins + shift_to_parent,
                            cell_aabb.maxs + shift_to_parent,
                        )
                        .loosened(pad)
                    } else {
                        cell_aabb.transform_by(&sensor_to_parent).loosened(pad)
                    };
                    if let Some(summary) = summary
                        && !summary.non_cuboid_overlaps_aabb(&cell_in_parent)
                    {
                        continue;
                    }
                    cell_leaves.clear();
                    for leaf in bvh.intersect_aabb(&cell_in_parent) {
                        let idx = leaf as usize;
                        let (child_local, child_shape) = &shapes[idx];
                        if child_local.rotation.im == 0.0 && child_shape.as_cuboid().is_some() {
                            continue;
                        }
                        cell_leaves.push(idx);
                    }
                    if cell_leaves.is_empty() {
                        continue;
                    }
                    let sub_base = cell_idx * self.per_cell;
                    for r in 0..rad_s {
                        let rb = band_rb_base + r;
                        let bit = 1_u64 << rb;
                        for a in 0..ang_s {
                            let slot = if deinterleaved_2x2 {
                                a * sectors + sector
                            } else {
                                sector * ang_s + a
                            };
                            if (pts[slot] & bit) != 0 {
                                continue;
                            }
                            let sub_idx = sub_base + r * ang_s + a;
                            let sub = self.subcell_bounds[sub_idx];
                            if !sub.aabb.intersects(&non_cuboid_local_aabb) {
                                continue;
                            }
                            let (sub_aabb_in_parent, pt_in_parent) = if identity_rot {
                                (
                                    Aabb::new(
                                        sub.aabb.mins + shift_to_parent,
                                        sub.aabb.maxs + shift_to_parent,
                                    )
                                    .loosened(pad),
                                    sub.center_rapier + shift_to_parent,
                                )
                            } else {
                                (
                                    sub.aabb.transform_by(&sensor_to_parent).loosened(pad),
                                    sensor_to_parent * sub.center_rapier,
                                )
                            };
                            let mut hit_pt = false;
                            for &leaf_idx in cell_leaves.iter() {
                                if !aabbs[leaf_idx].contains_local_point(pt_in_parent) {
                                    continue;
                                }
                                let (child_local, child_shape) = &shapes[leaf_idx];
                                *native_queries += 1;
                                let inside = if let Some(poly) = child_shape.as_convex_polygon() {
                                    let lp = if child_local.rotation.re == 1.0
                                        && child_local.rotation.im == 0.0
                                    {
                                        pt_in_parent - child_local.translation
                                    } else {
                                        child_local.inverse_transform_point(pt_in_parent)
                                    };
                                    match convex_polygon_contains_fast(poly, lp, sat_tol) {
                                        Some(res) => res,
                                        None => {
                                            child_shape.contains_point(child_local, pt_in_parent)
                                        }
                                    }
                                } else {
                                    child_shape.contains_point(child_local, pt_in_parent)
                                };
                                if inside {
                                    pts[slot] |= bit;
                                    ovl[slot] |= bit;
                                    hit_pt = true;
                                    break;
                                }
                            }
                            if hit_pt || (ovl[slot] & bit) != 0 {
                                continue;
                            }
                            let edges = &self.subcell_edges[sub_idx];
                            let mut sub_in_parent_cached: Option<Pose> = None;
                            for &leaf_idx in cell_leaves.iter() {
                                if !aabbs[leaf_idx].intersects(&sub_aabb_in_parent) {
                                    continue;
                                }
                                let (child_local, child_shape) = &shapes[leaf_idx];
                                *native_queries += 1;
                                let hit = if child_local.rotation.re == 1.0
                                    && child_local.rotation.im == 0.0
                                    && let Some(poly) = child_shape.as_convex_polygon()
                                {
                                    let fast = if identity_rot {
                                        let child_to_sensor =
                                            shift_to_sensor + child_local.translation;
                                        subcell_intersects_unrotated_poly_fast(
                                            edges,
                                            poly,
                                            child_to_sensor,
                                            sat_tol,
                                        )
                                    } else {
                                        subcell_intersects_rotated_poly_fast(
                                            edges,
                                            delta_rot,
                                            poly,
                                            child_local.translation - origin_in_parent,
                                            sat_tol,
                                        )
                                    };
                                    match fast {
                                        Some(res) => res,
                                        None => {
                                            let sub_in_parent = *sub_in_parent_cached
                                                .get_or_insert_with(|| {
                                                    sensor_to_parent
                                                        * self.subcell_shapes[sub_idx].pose
                                                });
                                            intersection_test(
                                                &sub_in_parent,
                                                self.subcell_shapes[sub_idx].shape.as_ref(),
                                                child_local,
                                                child_shape.as_ref(),
                                            )
                                            .unwrap_or(false)
                                        }
                                    }
                                } else {
                                    let sub_in_parent =
                                        *sub_in_parent_cached.get_or_insert_with(|| {
                                            sensor_to_parent * self.subcell_shapes[sub_idx].pose
                                        });
                                    intersection_test(
                                        &sub_in_parent,
                                        self.subcell_shapes[sub_idx].shape.as_ref(),
                                        child_local,
                                        child_shape.as_ref(),
                                    )
                                    .unwrap_or(false)
                                };
                                if hit {
                                    ovl[slot] |= bit;
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// Hot L1-resident cuboid rasterizer for standard 2×2 sensors with `num_rad <= 48`.
    /// Replaces binary searches with branchless 3×16-wide SIMD radial threshold counts
    /// and updates all 46 radial sub-bands of each angular wedge with a single bitmask OR.
    #[inline]
    #[allow(clippy::too_many_arguments)]
    fn rasterize_cuboid_bitmasks_48(
        &self,
        candidate: &Candidate<'_>,
        rect: Aabb,
        wedges: &[AngularWedge],
        delta_rot: rapier2d::math::Rotation,
        angle_shift: f32,
        frame: Pose,
        pts: &mut [u64],
        ovl: &mut [u64],
        native_queries: &mut usize,
    ) {
        let sectors = self.config.sectors;
        let num_rad = self.radial.middle.len();
        let num_ang = wedges.len();
        let pad = candidate.cull_pad;
        let inv_cos_half = self.radial.inv_cos_half;
        let bound_cap = self.outer_bound + 1.0;

        let (rb_cand_lo, rb_cand_end) = (
            count_lt_48(&self.radial.high_sec_48, candidate.min_r - pad).min(num_rad),
            count_le_48(
                &self.radial.low_r_48,
                ((candidate.max_r + pad) * inv_cos_half).min(bound_cap),
            )
            .min(num_rad),
        );
        if rb_cand_lo >= rb_cand_end {
            return;
        }
        let cand_rad_mask = range_mask(rb_cand_lo, rb_cand_end);
        let inv_ang_angle = num_ang as f32 / TAU;
        let (a_start, a_count) = match candidate.angular_span {
            None => (0, num_ang),
            Some((a_lo, a_hi)) => {
                let lo =
                    ((a_lo - angle_shift).rem_euclid(TAU) * inv_ang_angle).floor() as isize - 1;
                let span = ((a_hi - a_lo) * inv_ang_angle).ceil() as usize + 3;
                if span >= num_ang {
                    (0, num_ang)
                } else {
                    (lo.rem_euclid(num_ang as isize) as usize, span)
                }
            }
        };
        let a_first_end = (a_start + a_count).min(num_ang);
        let a_wrap_end = (a_start + a_count).saturating_sub(num_ang);
        let ang_ranges = [a_start..a_first_end, 0..a_wrap_end];
        let is_rotated = angle_shift != 0.0;

        let rx0 = rect.mins.x;
        let rx1 = rect.maxs.x;
        let ry0 = rect.mins.y;
        let ry1 = rect.maxs.y;
        let inner_x0 = rx0 + pad;
        let inner_x1 = rx1 - pad;
        let inner_y0 = ry0 + pad;
        let inner_y1 = ry1 - pad;
        let outer_x0 = rx0 - pad;
        let outer_x1 = rx1 + pad;
        let outer_y0 = ry0 - pad;
        let outer_y1 = ry1 + pad;
        let has_inner_rect = inner_x0 <= inner_x1 && inner_y0 <= inner_y1;
        let scale = self.outer_bound.max(candidate.max_r);
        let sat_eps = 1e-3_f32.max(scale * 2e-5);
        let t_eps = 1e-5_f32.max(scale * 2e-5);
        let axis_zero_pad = self.outer_bound * 2e-6;

        for range in ang_ranges {
            for ai in range {
                let slot = (ai & 1) * sectors + (ai >> 1);
                if (pts[slot] & cand_rad_mask) == cand_rad_mask {
                    continue;
                }
                let w = &wedges[ai];
                let d_lo = (if w.n_lo.x > 0.0 { rx0 } else { rx1 }) * w.n_lo.x
                    + (if w.n_lo.y > 0.0 { ry0 } else { ry1 }) * w.n_lo.y;
                if d_lo > sat_eps {
                    continue;
                }
                let d_hi = (if w.n_hi.x > 0.0 { rx0 } else { rx1 }) * w.n_hi.x
                    + (if w.n_hi.y > 0.0 { ry0 } else { ry1 }) * w.n_hi.y;
                if d_hi > sat_eps {
                    continue;
                }
                *native_queries += 1;

                // 1. Center-point containment along ray `w.u`: test `outer` slab first
                // so wedges whose center ray misses the cuboid do zero radial scans.
                if let Some((ot0, ot1)) = ray_slab_interval(
                    outer_x0,
                    outer_x1,
                    outer_y0,
                    outer_y1,
                    w.u,
                    w.inv_u,
                    axis_zero_pad,
                    false,
                ) {
                    let o_lo_t = (ot0 - t_eps).max(0.0);
                    let o_hi_t = (ot1 + t_eps).min(bound_cap);
                    let (i_lo_t, i_hi_t) = if has_inner_rect
                        && let Some((it0, it1)) = ray_slab_interval(
                            inner_x0,
                            inner_x1,
                            inner_y0,
                            inner_y1,
                            w.u,
                            w.inv_u,
                            axis_zero_pad,
                            true,
                        ) {
                        let lo = it0 + t_eps;
                        let hi = (it1 - t_eps).min(bound_cap);
                        if lo <= hi {
                            (lo, hi)
                        } else {
                            (bound_cap, -1.0)
                        }
                    } else {
                        (bound_cap, -1.0)
                    };
                    let (p_out_lo, p_out_hi, p_in_lo, p_in_hi) =
                        count_4_middle_48(&self.radial.middle_48, o_lo_t, o_hi_t, i_lo_t, i_hi_t);
                    let in_mask = range_mask(p_in_lo, p_in_hi) & cand_rad_mask;
                    pts[slot] |= in_mask;
                    ovl[slot] |= in_mask;
                    let mut rem = (range_mask(p_out_lo, p_out_hi) & cand_rad_mask) & !pts[slot];
                    while rem != 0 {
                        let rb = rem.trailing_zeros() as usize;
                        rem &= rem - 1;
                        let sub_idx =
                            (((rb >> 1) * sectors + (ai >> 1)) << 2) | ((rb & 1) << 1) | (ai & 1);
                        let pt = self.subcell_bounds[sub_idx].center_rapier;
                        *native_queries += 1;
                        if candidate
                            .shape
                            .contains_point(&candidate.world_pose, frame * pt)
                        {
                            let bit = 1_u64 << rb;
                            pts[slot] |= bit;
                            ovl[slot] |= bit;
                        }
                    }
                }

                if (ovl[slot] & cand_rad_mask) == cand_rad_mask {
                    continue;
                }

                // 2. Tangential + AABB SAT overlap along wedge `ai` using only
                // two branchless 3×16-wide SIMD counts on `high_sec_48` and `low_r_48`.
                let p_min = (if w.u.x > 0.0 { rx0 } else { rx1 }) * w.u.x
                    + (if w.u.y > 0.0 { ry0 } else { ry1 }) * w.u.y;
                let p_max = (if w.u.x > 0.0 { rx1 } else { rx0 }) * w.u.x
                    + (if w.u.y > 0.0 { ry1 } else { ry0 }) * w.u.y;

                let mut min_hs_out = ((p_min - sat_eps) * inv_cos_half).max(0.0);
                let mut max_lr_out = ((p_max + sat_eps) * inv_cos_half).min(bound_cap);
                if max_lr_out < 0.0
                    || !apply_axis_bounds_outer(
                        w.ux_min,
                        w.ux_max,
                        w.inv_ux_min,
                        w.inv_ux_max,
                        rx0,
                        rx1,
                        sat_eps,
                        axis_zero_pad,
                        &mut min_hs_out,
                        &mut max_lr_out,
                    )
                    || !apply_axis_bounds_outer(
                        w.uy_min,
                        w.uy_max,
                        w.inv_uy_min,
                        w.inv_uy_max,
                        ry0,
                        ry1,
                        sat_eps,
                        axis_zero_pad,
                        &mut min_hs_out,
                        &mut max_lr_out,
                    )
                {
                    continue;
                }
                max_lr_out = max_lr_out.min(bound_cap);
                if min_hs_out > bound_cap || max_lr_out < 0.0 {
                    continue;
                }

                let (min_hs_in, max_lr_in) = if d_lo < -sat_eps && d_hi < -sat_eps {
                    let mut hs = ((p_min + sat_eps) * inv_cos_half).max(0.0);
                    let mut lr = ((p_max - sat_eps) * inv_cos_half).min(bound_cap);
                    if lr > 0.0
                        && apply_axis_bounds_inner(
                            w.ux_min,
                            w.ux_max,
                            w.inv_ux_min,
                            w.inv_ux_max,
                            rx0,
                            rx1,
                            sat_eps,
                            axis_zero_pad,
                            &mut hs,
                            &mut lr,
                        )
                        && apply_axis_bounds_inner(
                            w.uy_min,
                            w.uy_max,
                            w.inv_uy_min,
                            w.inv_uy_max,
                            ry0,
                            ry1,
                            sat_eps,
                            axis_zero_pad,
                            &mut hs,
                            &mut lr,
                        )
                    {
                        (hs, lr.min(bound_cap))
                    } else {
                        (bound_cap, -1.0)
                    }
                } else {
                    (bound_cap, -1.0)
                };

                let (o_lo, i_lo) = count_lt_le_48(&self.radial.high_sec_48, min_hs_out, min_hs_in);
                let (i_hi, o_hi) = count_lt_le_48(&self.radial.low_r_48, max_lr_in, max_lr_out);
                let outer_mask = range_mask(o_lo, o_hi) & cand_rad_mask;
                if outer_mask == 0 {
                    continue;
                }
                ovl[slot] |= range_mask(i_lo, i_hi) & outer_mask;

                let mut rem = outer_mask & !ovl[slot];
                while rem != 0 {
                    let rb = rem.trailing_zeros() as usize;
                    rem &= rem - 1;
                    let sub_idx =
                        (((rb >> 1) * sectors + (ai >> 1)) << 2) | ((rb & 1) << 1) | (ai & 1);
                    *native_queries += 1;
                    let hit = if !is_rotated {
                        subcell_intersects_rect(
                            &self.subcell_bounds[sub_idx].aabb,
                            &self.subcell_edges[sub_idx],
                            &rect,
                        )
                    } else {
                        match subcell_intersects_rotated_rect_fast(
                            &self.subcell_edges[sub_idx],
                            delta_rot,
                            &rect,
                            sat_eps,
                        ) {
                            Some(res) => res,
                            None => {
                                let sub_shape = &self.subcell_shapes[sub_idx];
                                intersection_test(
                                    &(frame * sub_shape.pose),
                                    sub_shape.shape.as_ref(),
                                    &candidate.world_pose,
                                    candidate.shape,
                                )
                                .unwrap_or(false)
                            }
                        }
                    };
                    if hit {
                        ovl[slot] |= 1_u64 << rb;
                    }
                }
            }
        }
    }

    #[cold]
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn rasterize_cuboid_bitmasks_generic(
        &self,
        candidate: &Candidate<'_>,
        rect: Aabb,
        wedges: &[AngularWedge],
        delta_rot: rapier2d::math::Rotation,
        angle_shift: f32,
        frame: Pose,
        pts: &mut [u64],
        ovl: &mut [u64],
        deinterleaved_2x2: bool,
        native_queries: &mut usize,
    ) {
        let sectors = self.config.sectors;
        let ang_s = self.config.angular_samples;
        let rad_s = self.config.radial_samples;
        let num_rad = self.radial.middle.len();
        let num_ang = wedges.len();
        let pad = candidate.cull_pad;
        let rb_cand_lo = first_ge(&self.radial.high_sec, 0, num_rad, candidate.min_r - pad);
        let rb_cand_end = first_gt(
            &self.radial.low_cos,
            rb_cand_lo,
            num_rad,
            candidate.max_r + pad,
        );
        if rb_cand_lo >= rb_cand_end {
            return;
        }
        let cand_rad_mask = range_mask(rb_cand_lo, rb_cand_end);
        let inv_ang_angle = num_ang as f32 / TAU;
        let (a_start, a_count) = match candidate.angular_span {
            None => (0, num_ang),
            Some((a_lo, a_hi)) => {
                let lo =
                    ((a_lo - angle_shift).rem_euclid(TAU) * inv_ang_angle).floor() as isize - 1;
                let span = ((a_hi - a_lo) * inv_ang_angle).ceil() as usize + 3;
                if span >= num_ang {
                    (0, num_ang)
                } else {
                    (lo.rem_euclid(num_ang as isize) as usize, span)
                }
            }
        };
        let a_first_end = (a_start + a_count).min(num_ang);
        let a_wrap_end = (a_start + a_count).saturating_sub(num_ang);
        let ang_ranges = [a_start..a_first_end, 0..a_wrap_end];
        let is_rotated = angle_shift != 0.0;

        let rx0 = rect.mins.x;
        let rx1 = rect.maxs.x;
        let ry0 = rect.mins.y;
        let ry1 = rect.maxs.y;
        let inner_x0 = rx0 + pad;
        let inner_x1 = rx1 - pad;
        let inner_y0 = ry0 + pad;
        let inner_y1 = ry1 - pad;
        let outer_x0 = rx0 - pad;
        let outer_x1 = rx1 + pad;
        let outer_y0 = ry0 - pad;
        let outer_y1 = ry1 + pad;
        let has_inner_rect = inner_x0 <= inner_x1 && inner_y0 <= inner_y1;
        let scale = self.outer_bound.max(candidate.max_r);
        let sat_eps = 1e-3_f32.max(scale * 2e-5);
        let t_eps = 1e-5_f32.max(scale * 2e-5);
        let axis_zero_pad = self.outer_bound * 2e-6;

        for range in ang_ranges {
            for ai in range {
                let slot = if deinterleaved_2x2 {
                    (ai & 1) * sectors + (ai >> 1)
                } else {
                    ai
                };
                if (pts[slot] & cand_rad_mask) == cand_rad_mask {
                    continue;
                }
                let w = &wedges[ai];
                let d_lo = (if w.n_lo.x > 0.0 { rx0 } else { rx1 }) * w.n_lo.x
                    + (if w.n_lo.y > 0.0 { ry0 } else { ry1 }) * w.n_lo.y;
                if d_lo > sat_eps {
                    continue;
                }
                let d_hi = (if w.n_hi.x > 0.0 { rx0 } else { rx1 }) * w.n_hi.x
                    + (if w.n_hi.y > 0.0 { ry0 } else { ry1 }) * w.n_hi.y;
                if d_hi > sat_eps {
                    continue;
                }
                *native_queries += 1;

                if let Some((t0, t1)) = ray_slab_interval(
                    outer_x0,
                    outer_x1,
                    outer_y0,
                    outer_y1,
                    w.u,
                    w.inv_u,
                    axis_zero_pad,
                    false,
                ) {
                    if has_inner_rect
                        && let Some((it0, it1)) = ray_slab_interval(
                            inner_x0,
                            inner_x1,
                            inner_y0,
                            inner_y1,
                            w.u,
                            w.inv_u,
                            axis_zero_pad,
                            true,
                        )
                    {
                        let lo_t = it0 + t_eps;
                        let hi_t = it1 - t_eps;
                        if lo_t <= hi_t {
                            let p_lo = first_ge(&self.radial.middle, rb_cand_lo, rb_cand_end, lo_t);
                            let p_hi = first_gt(&self.radial.middle, p_lo, rb_cand_end, hi_t);
                            let m = range_mask(p_lo, p_hi);
                            pts[slot] |= m;
                            ovl[slot] |= m;
                        }
                    }
                    let lo_t = (t0 - t_eps).max(0.0);
                    let hi_t = t1 + t_eps;
                    let p_lo = first_ge(&self.radial.middle, rb_cand_lo, rb_cand_end, lo_t);
                    let p_hi = first_gt(&self.radial.middle, p_lo, rb_cand_end, hi_t);
                    let mut rem = range_mask(p_lo, p_hi) & !pts[slot];
                    while rem != 0 {
                        let rb = rem.trailing_zeros() as usize;
                        rem &= rem - 1;
                        let sub_idx = self.subcell_index(rb, ai, sectors, rad_s, ang_s);
                        let pt = self.subcell_bounds[sub_idx].center_rapier;
                        *native_queries += 1;
                        if candidate
                            .shape
                            .contains_point(&candidate.world_pose, frame * pt)
                        {
                            let bit = 1_u64 << rb;
                            pts[slot] |= bit;
                            ovl[slot] |= bit;
                        }
                    }
                }

                if (ovl[slot] & cand_rad_mask) == cand_rad_mask {
                    continue;
                }

                let p_min = (if w.u.x > 0.0 { rx0 } else { rx1 }) * w.u.x
                    + (if w.u.y > 0.0 { ry0 } else { ry1 }) * w.u.y;
                let p_max = (if w.u.x > 0.0 { rx1 } else { rx0 }) * w.u.x
                    + (if w.u.y > 0.0 { ry1 } else { ry0 }) * w.u.y;
                let mut min_hs_out = 0.0_f32;
                let mut max_lr_out = f32::INFINITY;
                if !apply_axis_bounds_outer(
                    w.ux_min,
                    w.ux_max,
                    w.inv_ux_min,
                    w.inv_ux_max,
                    rx0,
                    rx1,
                    sat_eps,
                    axis_zero_pad,
                    &mut min_hs_out,
                    &mut max_lr_out,
                ) || !apply_axis_bounds_outer(
                    w.uy_min,
                    w.uy_max,
                    w.inv_uy_min,
                    w.inv_uy_max,
                    ry0,
                    ry1,
                    sat_eps,
                    axis_zero_pad,
                    &mut min_hs_out,
                    &mut max_lr_out,
                ) {
                    continue;
                }
                let o_lo1 = first_ge(&self.radial.high, rb_cand_lo, rb_cand_end, p_min - sat_eps);
                let o_lo2 = first_ge(&self.radial.high_sec, o_lo1, rb_cand_end, min_hs_out);
                let o_hi1 = first_gt(&self.radial.low_cos, o_lo2, rb_cand_end, p_max + sat_eps);
                let o_hi2 = first_gt(&self.radial.low_r, o_lo2, o_hi1, max_lr_out);
                if o_lo2 >= o_hi2 {
                    continue;
                }
                let outer_mask = range_mask(o_lo2, o_hi2);

                if d_lo < -sat_eps && d_hi < -sat_eps {
                    let mut min_hs_in = 0.0_f32;
                    let mut max_lr_in = f32::INFINITY;
                    if apply_axis_bounds_inner(
                        w.ux_min,
                        w.ux_max,
                        w.inv_ux_min,
                        w.inv_ux_max,
                        rx0,
                        rx1,
                        sat_eps,
                        axis_zero_pad,
                        &mut min_hs_in,
                        &mut max_lr_in,
                    ) && apply_axis_bounds_inner(
                        w.uy_min,
                        w.uy_max,
                        w.inv_uy_min,
                        w.inv_uy_max,
                        ry0,
                        ry1,
                        sat_eps,
                        axis_zero_pad,
                        &mut min_hs_in,
                        &mut max_lr_in,
                    ) {
                        let i_lo1 = first_gt(&self.radial.high, o_lo2, o_hi2, p_min + sat_eps);
                        let i_lo2 = first_gt(&self.radial.high_sec, i_lo1, o_hi2, min_hs_in);
                        let i_hi1 = first_ge(&self.radial.low_cos, i_lo2, o_hi2, p_max - sat_eps);
                        let i_hi2 = first_ge(&self.radial.low_r, i_lo2, i_hi1, max_lr_in);
                        ovl[slot] |= range_mask(i_lo2, i_hi2);
                    }
                }

                let mut rem = outer_mask & !ovl[slot];
                while rem != 0 {
                    let rb = rem.trailing_zeros() as usize;
                    rem &= rem - 1;
                    let sub_idx = self.subcell_index(rb, ai, sectors, rad_s, ang_s);
                    *native_queries += 1;
                    let hit = if !is_rotated {
                        subcell_intersects_rect(
                            &self.subcell_bounds[sub_idx].aabb,
                            &self.subcell_edges[sub_idx],
                            &rect,
                        )
                    } else {
                        match subcell_intersects_rotated_rect_fast(
                            &self.subcell_edges[sub_idx],
                            delta_rot,
                            &rect,
                            sat_eps,
                        ) {
                            Some(res) => res,
                            None => {
                                let sub_shape = &self.subcell_shapes[sub_idx];
                                intersection_test(
                                    &(frame * sub_shape.pose),
                                    sub_shape.shape.as_ref(),
                                    &candidate.world_pose,
                                    candidate.shape,
                                )
                                .unwrap_or(false)
                            }
                        }
                    };
                    if hit {
                        ovl[slot] |= 1_u64 << rb;
                    }
                }
            }
        }
    }

    #[cold]
    #[inline(never)]
    fn rasterize_general_bitmasks(
        &self,
        candidate: &Candidate<'_>,
        frame: Pose,
        pts: &mut [u64],
        ovl: &mut [u64],
        deinterleaved_2x2: bool,
        native_queries: &mut usize,
    ) {
        let sectors = self.config.sectors;
        let ang_s = self.config.angular_samples;
        let rad_s = self.config.radial_samples;
        let inv_sector_angle = sectors as f32 / TAU;
        let (s_start, s_count) = match candidate.angular_span {
            None => (0, sectors),
            Some((a_lo, a_hi)) => {
                let lo = (a_lo.rem_euclid(TAU) * inv_sector_angle).floor() as isize - 1;
                let span_sectors = ((a_hi - a_lo) * inv_sector_angle).ceil() as usize + 3;
                if span_sectors >= sectors {
                    (0, sectors)
                } else {
                    (lo.rem_euclid(sectors as isize) as usize, span_sectors)
                }
            }
        };
        let first_end = (s_start + s_count).min(sectors);
        let wrap_end = (s_start + s_count).saturating_sub(sectors);
        let sector_ranges = [s_start..first_end, 0..wrap_end];
        for (band_idx, band) in self.bands.iter().enumerate() {
            if candidate.min_r > band.max_r {
                continue;
            }
            if candidate.max_r < band.min_r {
                break;
            }
            let band_cell_base = band_idx * sectors;
            let band_rb_base = band_idx * rad_s;
            for range in sector_ranges.iter().cloned() {
                for sector in range {
                    let cell_idx = band_cell_base + sector;
                    if !self.cells[cell_idx].aabb.intersects(&candidate.local_aabb) {
                        continue;
                    }
                    let sub_base = cell_idx * self.per_cell;
                    for r in 0..rad_s {
                        let rb = band_rb_base + r;
                        let bit = 1_u64 << rb;
                        for a in 0..ang_s {
                            let slot = if deinterleaved_2x2 {
                                a * sectors + sector
                            } else {
                                sector * ang_s + a
                            };
                            if (pts[slot] & bit) != 0 {
                                continue;
                            }
                            let sub_idx = sub_base + r * ang_s + a;
                            let sub = self.subcell_bounds[sub_idx];
                            if !sub.aabb.intersects(&candidate.local_aabb) {
                                continue;
                            }
                            *native_queries += 1;
                            let world_point = frame * sub.center_rapier;
                            if candidate
                                .shape
                                .contains_point(&candidate.world_pose, world_point)
                            {
                                pts[slot] |= bit;
                                ovl[slot] |= bit;
                                continue;
                            }
                            if (ovl[slot] & bit) == 0 {
                                *native_queries += 1;
                                let shape = &self.subcell_shapes[sub_idx];
                                let world_sub_pose = frame * shape.pose;
                                if intersection_test(
                                    &world_sub_pose,
                                    shape.shape.as_ref(),
                                    &candidate.world_pose,
                                    candidate.shape,
                                )
                                .unwrap_or(false)
                                {
                                    ovl[slot] |= bit;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[cold]
    #[inline(never)]
    fn rasterize_bytes_fallback(
        &self,
        candidates: &[Candidate<'_>],
        frame: Pose,
        subcell_state: &mut [u8],
        native_queries: &mut usize,
    ) {
        let sectors = self.config.sectors;
        let inv_sector_angle = sectors as f32 / TAU;

        for candidate in candidates {
            let (s_start, s_count) = match candidate.angular_span {
                None => (0, sectors),
                Some((a_lo, a_hi)) => {
                    let lo = (a_lo.rem_euclid(TAU) * inv_sector_angle).floor() as isize - 1;
                    let span_sectors = ((a_hi - a_lo) * inv_sector_angle).ceil() as usize + 3;
                    if span_sectors >= sectors {
                        (0, sectors)
                    } else {
                        (lo.rem_euclid(sectors as isize) as usize, span_sectors)
                    }
                }
            };
            let first_end = (s_start + s_count).min(sectors);
            let wrap_end = (s_start + s_count).saturating_sub(sectors);
            let sector_ranges = [s_start..first_end, 0..wrap_end];

            if let Some(rect) = candidate.local_rect {
                let pad = candidate.cull_pad;
                let inner_min_x = rect.mins.x + pad;
                let inner_max_x = rect.maxs.x - pad;
                let inner_min_y = rect.mins.y + pad;
                let inner_max_y = rect.maxs.y - pad;
                let outer_min_x = rect.mins.x - pad;
                let outer_max_x = rect.maxs.x + pad;
                let outer_min_y = rect.mins.y - pad;
                let outer_max_y = rect.maxs.y + pad;
                for (band_idx, band) in self.bands.iter().enumerate() {
                    if candidate.min_r > band.max_r {
                        continue;
                    }
                    if candidate.max_r < band.min_r {
                        break;
                    }
                    let band_cell_base = band_idx * sectors;
                    for range in sector_ranges.iter().cloned() {
                        for sector in range {
                            let cell_idx = band_cell_base + sector;
                            let sub_base = cell_idx * self.per_cell;
                            if self.per_cell == 4
                                && subcell_state[sub_base..sub_base + 4] == [2, 2, 2, 2]
                            {
                                continue;
                            }
                            let cell_aabb = self.cells[cell_idx].aabb;
                            if !cell_aabb.intersects(&candidate.local_aabb) {
                                continue;
                            }
                            if cell_aabb.mins.x >= inner_min_x
                                && cell_aabb.maxs.x <= inner_max_x
                                && cell_aabb.mins.y >= inner_min_y
                                && cell_aabb.maxs.y <= inner_max_y
                            {
                                subcell_state[sub_base..sub_base + self.per_cell].fill(2);
                                continue;
                            }
                            for sub_offset in 0..self.per_cell {
                                let sub_idx = sub_base + sub_offset;
                                let state = subcell_state[sub_idx];
                                if state == 2 {
                                    continue;
                                }
                                let sub = self.subcell_bounds[sub_idx];
                                if !sub.aabb.intersects(&candidate.local_aabb) {
                                    continue;
                                }
                                *native_queries += 1;
                                let pt = sub.center_rapier;
                                let pt_inside = if pt.x >= inner_min_x
                                    && pt.x <= inner_max_x
                                    && pt.y >= inner_min_y
                                    && pt.y <= inner_max_y
                                {
                                    true
                                } else if pt.x < outer_min_x
                                    || pt.x > outer_max_x
                                    || pt.y < outer_min_y
                                    || pt.y > outer_max_y
                                {
                                    false
                                } else {
                                    candidate
                                        .shape
                                        .contains_point(&candidate.world_pose, frame * pt)
                                };
                                if pt_inside {
                                    subcell_state[sub_idx] = 2;
                                    continue;
                                }
                                if state == 0 {
                                    *native_queries += 1;
                                    if subcell_intersects_rect(
                                        &sub.aabb,
                                        &self.subcell_edges[sub_idx],
                                        &rect,
                                    ) {
                                        subcell_state[sub_idx] = 1;
                                    }
                                }
                            }
                        }
                    }
                }
            } else {
                for (band_idx, band) in self.bands.iter().enumerate() {
                    if candidate.min_r > band.max_r {
                        continue;
                    }
                    if candidate.max_r < band.min_r {
                        break;
                    }
                    let band_cell_base = band_idx * sectors;
                    for range in sector_ranges.iter().cloned() {
                        for sector in range {
                            let cell_idx = band_cell_base + sector;
                            let sub_base = cell_idx * self.per_cell;
                            if self.per_cell == 4
                                && subcell_state[sub_base..sub_base + 4] == [2, 2, 2, 2]
                            {
                                continue;
                            }
                            if !self.cells[cell_idx].aabb.intersects(&candidate.local_aabb) {
                                continue;
                            }
                            for sub_offset in 0..self.per_cell {
                                let sub_idx = sub_base + sub_offset;
                                let state = subcell_state[sub_idx];
                                if state == 2 {
                                    continue;
                                }
                                let sub = self.subcell_bounds[sub_idx];
                                if !sub.aabb.intersects(&candidate.local_aabb) {
                                    continue;
                                }
                                *native_queries += 1;
                                let world_point = frame * sub.center_rapier;
                                if candidate
                                    .shape
                                    .contains_point(&candidate.world_pose, world_point)
                                {
                                    subcell_state[sub_idx] = 2;
                                    continue;
                                }
                                if state == 0 {
                                    *native_queries += 1;
                                    let shape = &self.subcell_shapes[sub_idx];
                                    let world_sub_pose = frame * shape.pose;
                                    if intersection_test(
                                        &world_sub_pose,
                                        shape.shape.as_ref(),
                                        &candidate.world_pose,
                                        candidate.shape,
                                    )
                                    .unwrap_or(false)
                                    {
                                        subcell_state[sub_idx] = 1;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[inline]
    fn subcell_index(
        &self,
        rb: usize,
        ai: usize,
        sectors: usize,
        rad_s: usize,
        ang_s: usize,
    ) -> usize {
        let band = rb / rad_s;
        let r = rb % rad_s;
        let sector = ai / ang_s;
        let a = ai % ang_s;
        ((band * sectors + sector) * rad_s + r) * ang_s + a
    }
}

#[inline(always)]
fn count_lt_48(vals: &[f32; 48], threshold: f32) -> usize {
    let mut sum = 0_u32;
    for &v in vals {
        sum += u32::from(v < threshold);
    }
    sum as usize
}

#[inline(always)]
fn count_le_48(vals: &[f32; 48], threshold: f32) -> usize {
    let mut sum = 0_u32;
    for &v in vals {
        sum += u32::from(v <= threshold);
    }
    sum as usize
}

/// Branchlessly counts how many entries in `vals[..48]` satisfy `< t_lt` and `<= t_le`.
#[inline(always)]
fn count_lt_le_48(vals: &[f32; 48], t_lt: f32, t_le: f32) -> (usize, usize) {
    let mut s0 = 0_u32;
    let mut s1 = 0_u32;
    for &v in vals {
        s0 += u32::from(v < t_lt);
        s1 += u32::from(v <= t_le);
    }
    (s0 as usize, s1 as usize)
}

/// Branchlessly computes `[out_lo, out_hi)` and `[in_lo, in_hi)` on `middle_48` in one pass.
#[inline(always)]
fn count_4_middle_48(
    vals: &[f32; 48],
    o_lo: f32,
    o_hi: f32,
    i_lo: f32,
    i_hi: f32,
) -> (usize, usize, usize, usize) {
    let mut s0 = 0_u32;
    let mut s1 = 0_u32;
    let mut s2 = 0_u32;
    let mut s3 = 0_u32;
    for &v in vals {
        s0 += u32::from(v < o_lo);
        s1 += u32::from(v <= o_hi);
        s2 += u32::from(v < i_lo);
        s3 += u32::from(v <= i_hi);
    }
    (s0 as usize, s1 as usize, s2 as usize, s3 as usize)
}

#[inline]
fn range_mask(lo: usize, hi: usize) -> u64 {
    if lo >= hi {
        return 0;
    }
    let len = hi - lo;
    let bits = if len >= 64 {
        u64::MAX
    } else {
        (1_u64 << len) - 1
    };
    bits << lo
}

#[inline]
fn first_ge(vals: &[f32], lo: usize, hi: usize, threshold: f32) -> usize {
    lo + vals[lo..hi].partition_point(|&v| v < threshold)
}

#[inline]
fn first_gt(vals: &[f32], lo: usize, hi: usize, threshold: f32) -> usize {
    lo + vals[lo..hi].partition_point(|&v| v <= threshold)
}

/// Ray-slab interval `[t_enter, t_exit]` (`t >= 0`) of ray `t * u` against
/// `[x0, x1] × [y0, y1]`. When `strict_inner` is true, near-zero ray components
/// require strict containment inside the slab; when false, they stay conservative.
#[inline]
#[allow(clippy::too_many_arguments)]
fn ray_slab_interval(
    x0: f32,
    x1: f32,
    y0: f32,
    y1: f32,
    u: Vector,
    inv_u: Vector,
    axis_zero_pad: f32,
    strict_inner: bool,
) -> Option<(f32, f32)> {
    let mut tmin = 0.0_f32;
    let mut tmax = f32::INFINITY;
    if inv_u.x == 0.0 {
        if strict_inner {
            if x0 + axis_zero_pad >= 0.0 || x1 - axis_zero_pad <= 0.0 {
                return None;
            }
        } else if x0 - axis_zero_pad > 0.0 || x1 + axis_zero_pad < 0.0 {
            return None;
        }
    } else {
        let mut a = x0 * inv_u.x;
        let mut b = x1 * inv_u.x;
        if a > b {
            std::mem::swap(&mut a, &mut b);
        }
        tmin = tmin.max(a);
        tmax = tmax.min(b);
        if tmin > tmax {
            return None;
        }
    }
    if inv_u.y == 0.0 {
        if strict_inner {
            if y0 + axis_zero_pad >= 0.0 || y1 - axis_zero_pad <= 0.0 {
                return None;
            }
        } else if y0 - axis_zero_pad > 0.0 || y1 + axis_zero_pad < 0.0 {
            return None;
        }
    } else {
        let mut a = y0 * inv_u.y;
        let mut b = y1 * inv_u.y;
        if a > b {
            std::mem::swap(&mut a, &mut b);
        }
        tmin = tmin.max(a);
        tmax = tmax.min(b);
        if tmin > tmax {
            return None;
        }
    }
    let _ = u;
    Some((tmin, tmax))
}

/// Tightens necessary (`outer`) bounds on `high_sec[rb]` and `low_r[rb]` from
/// one AABB axis (`sub_max >= r_min - eps` and `sub_min <= r_max + eps`).
#[inline]
#[allow(clippy::too_many_arguments)]
fn apply_axis_bounds_outer(
    u_min: f32,
    u_max: f32,
    inv_u_min: f32,
    inv_u_max: f32,
    r_min: f32,
    r_max: f32,
    eps: f32,
    axis_zero_pad: f32,
    min_high_sec: &mut f32,
    max_low_r: &mut f32,
) -> bool {
    if inv_u_max == 0.0 {
        if eps + axis_zero_pad < r_min {
            return false;
        }
    } else if u_max > 0.0 {
        *min_high_sec = min_high_sec.max((r_min - eps) * inv_u_max);
    } else {
        *max_low_r = max_low_r.min((r_min - eps) * inv_u_max);
    }
    if inv_u_min == 0.0 {
        if -(eps + axis_zero_pad) > r_max {
            return false;
        }
    } else if u_min > 0.0 {
        *max_low_r = max_low_r.min((r_max + eps) * inv_u_min);
    } else {
        *min_high_sec = min_high_sec.max((r_max + eps) * inv_u_min);
    }
    true
}

/// Tightens sufficient (`inner`) bounds on `high_sec[rb]` and `low_r[rb]` from
/// one AABB axis (`sub_max > r_min + eps` and `sub_min < r_max - eps`).
#[inline]
#[allow(clippy::too_many_arguments)]
fn apply_axis_bounds_inner(
    u_min: f32,
    u_max: f32,
    inv_u_min: f32,
    inv_u_max: f32,
    r_min: f32,
    r_max: f32,
    eps: f32,
    axis_zero_pad: f32,
    min_high_sec: &mut f32,
    max_low_r: &mut f32,
) -> bool {
    if inv_u_max == 0.0 {
        if r_min >= -(eps + axis_zero_pad) {
            return false;
        }
    } else if u_max > 0.0 {
        *min_high_sec = min_high_sec.max((r_min + eps) * inv_u_max);
    } else {
        *max_low_r = max_low_r.min((r_min + eps) * inv_u_max);
    }
    if inv_u_min == 0.0 {
        if r_max <= eps + axis_zero_pad {
            return false;
        }
    } else if u_min > 0.0 {
        *max_low_r = max_low_r.min((r_max - eps) * inv_u_min);
    } else {
        *min_high_sec = min_high_sec.max((r_max - eps) * inv_u_min);
    }
    true
}

/// Exact solid ray-AABB intersection matching Parry's `clip_aabb_line` +
/// `ray_aabb` (`Cuboid::cast_ray_and_get_normal`) bit-for-bit — including
/// signed-zero (`-0.0`) entry distances on touching cuboid faces — using
/// candidate-hoisted slab offsets (`±half - local_origin`) and precomputed
/// `inv_dir = 1.0 / dir`.
#[inline]
#[allow(clippy::too_many_arguments)]
fn cast_local_cuboid_ray(
    dx0: f32,
    dx1: f32,
    dy0: f32,
    dy1: f32,
    inside_x: bool,
    inside_y: bool,
    dir: Vector,
    inv_dir: Vector,
    max_toi: f32,
) -> Option<f32> {
    let mut tmax = f32::MAX;
    let mut tmin = -f32::MAX;
    if dir.x == 0.0 {
        if !inside_x {
            return None;
        }
    } else {
        let mut near = dx0 * inv_dir.x;
        let mut far = dx1 * inv_dir.x;
        if near > far {
            std::mem::swap(&mut near, &mut far);
        }
        if near > tmin {
            tmin = near;
        }
        if far < tmax {
            tmax = far;
        }
        if tmax < 0.0 || tmin > tmax {
            return None;
        }
    }
    if dir.y == 0.0 {
        if !inside_y {
            return None;
        }
    } else {
        let mut near = dy0 * inv_dir.y;
        let mut far = dy1 * inv_dir.y;
        if near > far {
            std::mem::swap(&mut near, &mut far);
        }
        if near > tmin {
            tmin = near;
        }
        if far < tmax {
            tmax = far;
        }
        if tmax < 0.0 || tmin > tmax {
            return None;
        }
    }
    if tmin < 0.0 {
        Some(0.0)
    } else if tmin <= max_toi {
        Some(tmin)
    } else {
        None
    }
}

/// Half-space containment check against a `ConvexPolygon`'s outward unit
/// normals. Returns `None` within `±tol` of the boundary so the caller falls
/// back to Parry's exact query.
#[inline]
fn convex_polygon_contains_fast(
    poly: &rapier2d::parry::shape::ConvexPolygon,
    local_pt: Vector,
    tol: f32,
) -> Option<bool> {
    let mut max_dist = f32::NEG_INFINITY;
    for (p, n) in poly.points().iter().zip(poly.normals()) {
        let d = (local_pt.x - p.x) * n.x + (local_pt.y - p.y) * n.y;
        if d > tol {
            return Some(false);
        }
        if d > max_dist {
            max_dist = d;
        }
    }
    if max_dist < -tol { Some(true) } else { None }
}

/// 2D SAT intersection test between a precomputed subcell polygon and an
/// unrotated `ConvexPolygon` translated by `poly_to_sensor` into sensor space.
/// Returns `None` within `±tol` of grazing contact so the caller falls back to
/// Parry's exact `intersection_test`.
#[inline]
fn subcell_intersects_unrotated_poly_fast(
    edges: &SubcellEdges,
    poly: &rapier2d::parry::shape::ConvexPolygon,
    poly_to_sensor: Vector,
    tol: f32,
) -> Option<bool> {
    let ec = usize::from(edges.vert_count);
    let pts = poly.points();
    let norms = poly.normals();
    let ox = poly_to_sensor.x;
    let oy = poly_to_sensor.y;
    let mut max_sep = f32::NEG_INFINITY;

    for e in 0..ec {
        let nx = edges.edge_nx[e];
        let ny = edges.edge_ny[e];
        let mut min_proj = f32::INFINITY;
        for p in pts {
            let proj = nx * (p.x + ox) + ny * (p.y + oy);
            if proj < min_proj {
                min_proj = proj;
            }
        }
        let sep = min_proj - edges.edge_d[e];
        if sep > tol {
            return Some(false);
        }
        if sep > max_sep {
            max_sep = sep;
        }
    }

    for (p, n) in pts.iter().zip(norms) {
        let nx = n.x;
        let ny = n.y;
        let d = (p.x + ox) * nx + (p.y + oy) * ny;
        let mut min_proj = f32::INFINITY;
        for v in 0..ec {
            let proj = nx * edges.verts_x[v] + ny * edges.verts_y[v];
            if proj < min_proj {
                min_proj = proj;
            }
        }
        let sep = min_proj - d;
        if sep > tol {
            return Some(false);
        }
        if sep > max_sep {
            max_sep = sep;
        }
    }

    if max_sep < -tol { Some(true) } else { None }
}

/// 2D SAT intersection test between a rotated subcell polygon (rotated by `rot`
/// into parent-local axes around the sensor origin) and an unrotated
/// `ConvexPolygon` translated by `poly_to_origin_in_parent`. Returns `None`
/// within `±tol` of grazing contact so the caller falls back to Parry.
#[inline]
fn subcell_intersects_rotated_poly_fast(
    edges: &SubcellEdges,
    rot: rapier2d::math::Rotation,
    poly: &rapier2d::parry::shape::ConvexPolygon,
    poly_to_origin_in_parent: Vector,
    tol: f32,
) -> Option<bool> {
    let ec = usize::from(edges.vert_count);
    let c = rot.re;
    let s = rot.im;
    let pts = poly.points();
    let norms = poly.normals();
    let ox = poly_to_origin_in_parent.x;
    let oy = poly_to_origin_in_parent.y;
    let mut max_sep = f32::NEG_INFINITY;

    for e in 0..ec {
        let nx = c * edges.edge_nx[e] - s * edges.edge_ny[e];
        let ny = s * edges.edge_nx[e] + c * edges.edge_ny[e];
        let mut min_proj = f32::INFINITY;
        for p in pts {
            let proj = nx * (p.x + ox) + ny * (p.y + oy);
            if proj < min_proj {
                min_proj = proj;
            }
        }
        let sep = min_proj - edges.edge_d[e];
        if sep > tol {
            return Some(false);
        }
        if sep > max_sep {
            max_sep = sep;
        }
    }

    let mut rvx = [0.0_f32; 4];
    let mut rvy = [0.0_f32; 4];
    for v in 0..ec {
        rvx[v] = c * edges.verts_x[v] - s * edges.verts_y[v];
        rvy[v] = s * edges.verts_x[v] + c * edges.verts_y[v];
    }
    for (p, n) in pts.iter().zip(norms) {
        let nx = n.x;
        let ny = n.y;
        let d = (p.x + ox) * nx + (p.y + oy) * ny;
        let mut min_proj = f32::INFINITY;
        for v in 0..ec {
            let proj = nx * rvx[v] + ny * rvy[v];
            if proj < min_proj {
                min_proj = proj;
            }
        }
        let sep = min_proj - d;
        if sep > tol {
            return Some(false);
        }
        if sep > max_sep {
            max_sep = sep;
        }
    }

    if max_sep < -tol { Some(true) } else { None }
}

/// 2D SAT intersection test between a rotated subcell polygon (rotated by `rot`
/// into parent-local axes around the sensor origin) and an axis-aligned
/// rectangle `rect`. Returns `None` within `±tol` of grazing contact so the
/// caller falls back to Parry.
#[inline]
fn subcell_intersects_rotated_rect_fast(
    edges: &SubcellEdges,
    rot: rapier2d::math::Rotation,
    rect: &Aabb,
    tol: f32,
) -> Option<bool> {
    let ec = usize::from(edges.vert_count);
    let c = rot.re;
    let s = rot.im;
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for v in 0..ec {
        let vx = c * edges.verts_x[v] - s * edges.verts_y[v];
        let vy = s * edges.verts_x[v] + c * edges.verts_y[v];
        min_x = min_x.min(vx);
        max_x = max_x.max(vx);
        min_y = min_y.min(vy);
        max_y = max_y.max(vy);
    }
    let sep_x = (min_x - rect.maxs.x).max(rect.mins.x - max_x);
    let sep_y = (min_y - rect.maxs.y).max(rect.mins.y - max_y);
    let mut max_sep = sep_x.max(sep_y);
    if max_sep > tol {
        return Some(false);
    }
    for e in 0..ec {
        let nx = c * edges.edge_nx[e] - s * edges.edge_ny[e];
        let ny = s * edges.edge_nx[e] + c * edges.edge_ny[e];
        let rx = if nx > 0.0 { rect.mins.x } else { rect.maxs.x };
        let ry = if ny > 0.0 { rect.mins.y } else { rect.maxs.y };
        let sep = nx * rx + ny * ry - edges.edge_d[e];
        if sep > tol {
            return Some(false);
        }
        max_sep = max_sep.max(sep);
    }
    if max_sep < -tol { Some(true) } else { None }
}

/// Exact 2D Separating Axis Theorem test between a precomputed convex subcell
/// polygon and an axis-aligned rectangle in sensor-local space.
#[inline]
fn subcell_intersects_rect(sub_aabb: &Aabb, edges: &SubcellEdges, rect: &Aabb) -> bool {
    if sub_aabb.mins.x > rect.maxs.x
        || sub_aabb.maxs.x < rect.mins.x
        || sub_aabb.mins.y > rect.maxs.y
        || sub_aabb.maxs.y < rect.mins.y
    {
        return false;
    }
    for e in 0..4 {
        let nx = edges.edge_nx[e];
        let ny = edges.edge_ny[e];
        let min_x = if nx > 0.0 { rect.mins.x } else { rect.maxs.x };
        let min_y = if ny > 0.0 { rect.mins.y } else { rect.maxs.y };
        if nx * min_x + ny * min_y > edges.edge_d[e] {
            return false;
        }
    }
    true
}

/// Minimum and maximum distances from the origin to any point in `aabb`.
#[inline]
fn aabb_radial_bounds(aabb: &Aabb) -> (f32, f32) {
    let dx = 0.0_f32.max(aabb.mins.x).max(-aabb.maxs.x);
    let dy = 0.0_f32.max(aabb.mins.y).max(-aabb.maxs.y);
    let max_x = aabb.mins.x.abs().max(aabb.maxs.x.abs());
    let max_y = aabb.mins.y.abs().max(aabb.maxs.y.abs());
    (
        (dx * dx + dy * dy).sqrt(),
        (max_x * max_x + max_y * max_y).sqrt(),
    )
}

/// Fast `atan2(y, x)` approximation accurate to `< 0.004 rad` everywhere,
/// used only for conservative angular culling windows (padded by `0.006 rad`).
#[inline]
fn fast_atan2(y: f32, x: f32) -> f32 {
    let ax = x.abs();
    let ay = y.abs();
    if ax >= ay {
        if ax == 0.0 {
            return 0.0;
        }
        let z = y / x;
        let a = z * (std::f32::consts::FRAC_PI_4 + 0.273 * (1.0 - z.abs()));
        if x < 0.0 {
            if y >= 0.0 { a + PI } else { a - PI }
        } else {
            a
        }
    } else {
        let z = x / y;
        let a = z * (std::f32::consts::FRAC_PI_4 + 0.273 * (1.0 - z.abs()));
        if y > 0.0 {
            std::f32::consts::FRAC_PI_2 - a
        } else {
            -std::f32::consts::FRAC_PI_2 - a
        }
    }
}

/// Conservative angular interval `(a_lo, a_hi)` around the origin covering `aabb`,
/// or `None` when the origin lies inside (or nearly inside) `aabb` and all angles apply.
#[inline]
fn aabb_angular_span(aabb: &Aabb) -> Option<(f32, f32)> {
    const EPS: f32 = 1e-4;
    const SPAN_PAD: f32 = 0.006;
    let x0 = aabb.mins.x;
    let x1 = aabb.maxs.x;
    let y0 = aabb.mins.y;
    let y1 = aabb.maxs.y;
    if x0 <= EPS && x1 >= -EPS && y0 <= EPS && y1 >= -EPS {
        return None;
    }
    let (a_lo, a_hi) = if x0 > EPS {
        let lo_x = if y0 >= 0.0 { x1 } else { x0 };
        let hi_x = if y1 <= 0.0 { x1 } else { x0 };
        (fast_atan2(y0, lo_x), fast_atan2(y1, hi_x))
    } else if x1 < -EPS {
        // Rotate by π into the right half-plane so angles never cross ±π.
        let rx0 = -x1;
        let rx1 = -x0;
        let ry0 = -y1;
        let ry1 = -y0;
        let lo_x = if ry0 >= 0.0 { rx1 } else { rx0 };
        let hi_x = if ry1 <= 0.0 { rx1 } else { rx0 };
        (fast_atan2(ry0, lo_x) + PI, fast_atan2(ry1, hi_x) + PI)
    } else if y0 > EPS {
        (fast_atan2(y0, x1), fast_atan2(y0, x0))
    } else {
        (fast_atan2(y1, x0), fast_atan2(y1, x1))
    };
    if a_hi - a_lo >= PI - 0.02 {
        return None;
    }
    Some((a_lo - SPAN_PAD, a_hi + SPAN_PAD))
}

/// Read-only diagnostic outlines from the actual collider shapes. Curved
/// outlines are tessellated for display only; observations query native shapes.
#[derive(Debug, Clone, Serialize)]
pub struct GeometryOutline {
    pub collider: ColliderId,
    pub points: Vec<Vec2>,
    pub closed: bool,
    pub sensor: bool,
}

impl PhysicsWorld {
    pub fn polar_geometry_outlines(
        &self,
        options: PolarFilter<'_>,
    ) -> Result<Vec<GeometryOutline>, &'static str> {
        use rapier2d::parry::shape::Shape;
        fn visit(
            shape: &dyn Shape,
            pose: Pose,
            id: ColliderId,
            sensor: bool,
            out: &mut Vec<GeometryOutline>,
        ) -> Result<(), &'static str> {
            if let Some(compound) = shape.as_compound() {
                for (local, child) in compound.shapes() {
                    visit(child.as_ref(), pose * *local, id, sensor, out)?;
                }
                return Ok(());
            }
            let (points, closed) = if let Some(s) = shape.as_ball() {
                (
                    (0..96)
                        .map(|i| {
                            let a = i as f32 * TAU / 96.;
                            Vector::new(libm::cosf(a), libm::sinf(a)) * s.radius
                        })
                        .collect(),
                    true,
                )
            } else if let Some(s) = shape.as_cuboid() {
                let h = s.half_extents;
                (
                    vec![
                        Vector::new(-h.x, -h.y),
                        Vector::new(h.x, -h.y),
                        Vector::new(h.x, h.y),
                        Vector::new(-h.x, h.y),
                    ],
                    true,
                )
            } else if let Some(s) = shape.as_convex_polygon() {
                (s.points().to_vec(), true)
            } else if let Some(s) = shape.as_polyline() {
                // Preserve disconnected polyline segment topology as well.
                for edge in s.indices() {
                    out.push(GeometryOutline {
                        collider: id,
                        sensor,
                        closed: false,
                        points: edge
                            .iter()
                            .map(|i| from_rapier(pose * s.vertices()[*i as usize]))
                            .collect(),
                    });
                }
                return Ok(());
            } else if let Some(s) = shape.as_capsule() {
                (s.to_polyline(32), true)
            } else {
                return Err("unsupported collider outline shape");
            };
            out.push(GeometryOutline {
                collider: id,
                sensor,
                closed,
                points: points.into_iter().map(|p| from_rapier(pose * p)).collect(),
            });
            Ok(())
        }
        let mut outlines = Vec::new();
        for entry in &self.colliders {
            let c = self
                .raw
                .colliders
                .get(entry.handle)
                .ok_or("missing collider")?;
            if !c.is_enabled()
                || (!options.include_sensors && c.is_sensor())
                || !c.collision_groups().test(options.groups.to_rapier())
                || options.excluded.contains(&entry.id.entity)
            {
                continue;
            }
            visit(
                c.shape(),
                *c.position(),
                entry.id,
                c.is_sensor(),
                &mut outlines,
            )?;
        }
        Ok(outlines)
    }
}

#[cfg(test)]
mod tests;
