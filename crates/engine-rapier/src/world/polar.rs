//! Experimental polar observations of completed-step collision geometry.
//!
//! Area samples estimate occupied fraction; overlapping circumscribed subcells
//! supply a separate conservative signal. Neither is a movement permission.
//! Shapes are prepared once. Every observation reads the current query index,
//! so edits and additions become visible after the ordinary physics step.

use super::*;
use rapier2d::parry::{
    bounding_volume::{Aabb, BoundingVolume},
    query::{RayCast, intersection_test},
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
    max_arc_overreach: f32,
}

const STACK_SUBCELLS: usize = 5_888;
const STACK_RAYS: usize = 128;

type RayHit = (ColliderId, f32, bool);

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

const FRAC4: [f32; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];

#[inline]
pub(super) fn all_finite(values: &[f32]) -> bool {
    let mut acc = [0.0_f32; 4];
    let chunks = values.chunks_exact(4);
    let rem = chunks.remainder();
    for chunk in chunks {
        acc[0] += chunk[0] * 0.0;
        acc[1] += chunk[1] * 0.0;
        acc[2] += chunk[2] * 0.0;
        acc[3] += chunk[3] * 0.0;
    }
    let mut ok = (acc[0] + acc[1]) + (acc[2] + acc[3]);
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
        let max_arc_overreach = range * (1. / half.cos() - 1.) + margin / half.cos();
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
            let band_min_r = (band[0] - margin).max(0.) * half.cos();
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
                        let high_y = high * half.tan();
                        let corner_r = high.hypot(high_y);
                        band_max_r = band_max_r.max(corner_r);
                        outer_bound = outer_bound.max(corner_r);
                        let mut vertices = vec![
                            Vector::new(low * half.cos(), -low * half.sin()),
                            Vector::new(high, -high_y),
                            Vector::new(high, high_y),
                        ];
                        if low > 0. {
                            vertices.push(Vector::new(low * half.cos(), low * half.sin()));
                        }
                        let shape = SharedShape::convex_hull(&vertices)
                            .ok_or("degenerate polar subcell")?;
                        let poly = shape
                            .as_convex_polygon()
                            .ok_or("degenerate polar subcell")?;
                        if poly.points().len() != vertices.len() {
                            return Err("degenerate polar subcell");
                        }
                        let center = Vec2::new(bearing.cos(), bearing.sin()) * middle;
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
                            let len = ex.hypot(ey);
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
                        subcell_edges.push(SubcellEdges {
                            edge_nx,
                            edge_ny,
                            edge_d,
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
                let dir = Vector::new(bearing.cos(), bearing.sin());
                RaySpec {
                    bearing,
                    dir,
                    inv_dir: Vector::new(1.0 / dir.x, 1.0 / dir.y),
                }
            })
            .collect();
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
            |subcell_state, best_hits, nearest, native_queries| {
                let cells = if self.per_cell == 4 {
                    subcell_state
                        .chunks_exact(4)
                        .map(|chunk| {
                            let [s0, s1, s2, s3] = [chunk[0], chunk[1], chunk[2], chunk[3]];
                            let points = usize::from(s0 == 2)
                                + usize::from(s1 == 2)
                                + usize::from(s2 == 2)
                                + usize::from(s3 == 2);
                            let overlaps = usize::from(s0 > 0)
                                + usize::from(s1 > 0)
                                + usize::from(s2 > 0)
                                + usize::from(s3 > 0);
                            PolarCell {
                                sampled_occupancy: FRAC4[points],
                                overlap_coverage: FRAC4[overlaps],
                            }
                        })
                        .collect()
                } else {
                    let inv_per_cell = 1.0 / self.per_cell as f32;
                    subcell_state
                        .chunks_exact(self.per_cell)
                        .map(|states| {
                            let mut points = 0_u32;
                            let mut overlaps = 0_u32;
                            for &s in states {
                                points += u32::from(s == 2);
                                overlaps += u32::from(s > 0);
                            }
                            PolarCell {
                                sampled_occupancy: points as f32 * inv_per_cell,
                                overlap_coverage: overlaps as f32 * inv_per_cell,
                            }
                        })
                        .collect()
                };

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
                                Vec2::new(a.cos(), a.sin())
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

    pub(crate) fn observe_policy_into(
        &self,
        world: &PhysicsWorld,
        observer: policy::Observer,
        options: PolarFilter<'_>,
        out: &mut policy::PolicyGeometry,
    ) -> Result<(), &'static str> {
        let origin = observer.origin;
        let angle = observer.angle;
        let distance_scale = policy::DISTANCE_SCALE * observer.body_length;
        self.observe_core(
            world,
            origin,
            angle,
            options,
            |subcell_state, best_hits, nearest, _native_queries| {
                if out.cells.len() != self.cells.len() {
                    out.cells.resize(self.cells.len(), [0.0; 2]);
                }
                if self.per_cell == 4 {
                    for (dst, chunk) in out.cells.iter_mut().zip(subcell_state.chunks_exact(4)) {
                        let [s0, s1, s2, s3] = [chunk[0], chunk[1], chunk[2], chunk[3]];
                        let points = usize::from(s0 == 2)
                            + usize::from(s1 == 2)
                            + usize::from(s2 == 2)
                            + usize::from(s3 == 2);
                        let overlaps = usize::from(s0 > 0)
                            + usize::from(s1 > 0)
                            + usize::from(s2 > 0)
                            + usize::from(s3 > 0);
                        *dst = [FRAC4[points], FRAC4[overlaps]];
                    }
                } else {
                    let inv_per_cell = 1.0 / self.per_cell as f32;
                    for (dst, states) in out
                        .cells
                        .iter_mut()
                        .zip(subcell_state.chunks_exact(self.per_cell))
                    {
                        let mut points = 0_u32;
                        let mut overlaps = 0_u32;
                        for &s in states {
                            points += u32::from(s == 2);
                            overlaps += u32::from(s > 0);
                        }
                        *dst = [points as f32 * inv_per_cell, overlaps as f32 * inv_per_cell];
                    }
                }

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
                                Vec2::new(a.cos(), a.sin())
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

    fn observe_core<R>(
        &self,
        world: &PhysicsWorld,
        origin: Vec2,
        angle: f32,
        options: PolarFilter<'_>,
        finish: impl FnOnce(
            &[u8],
            &[Option<RayHit>],
            Option<(ColliderId, Vec2, f32, bool)>,
            usize,
        ) -> Result<R, &'static str>,
    ) -> Result<R, &'static str> {
        if !finite_vec2(origin) || !angle.is_finite() {
            return Err("non-finite polar pose");
        }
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
            min_r: f32,
            max_r: f32,
            cull_pad: f32,
            angular_span: Option<(f32, f32)>,
            is_fixed: bool,
        }

        let mut candidates = Vec::with_capacity(16);
        for (_, collider) in query.intersect_aabb_conservative(sensor_aabb) {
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
            candidates.push(Candidate {
                id,
                world_pose,
                local_aabb,
                local_rect,
                identity_cuboid_half,
                shape,
                min_r,
                max_r,
                cull_pad,
                angular_span,
                is_fixed,
            });
        }
        // Nearest-first ordering tightens ray `max_toi` and nearest-point bounds
        // immediately while explicit `(distance, ColliderId)` tie-breaking keeps
        // results order-independent.
        candidates.sort_unstable_by(|a, b| a.min_r.total_cmp(&b.min_r));

        let mut native_queries = 1_usize; // broad-phase AABB pre-query
        // 0 = clear, 1 = overlap only, 2 = center point inside (implies overlap).
        let subcell_count = self.subcell_bounds.len();
        let mut subcell_scratch = SubcellScratch::zeroed(subcell_count);
        let subcell_state = subcell_scratch.as_mut_slice(subcell_count);
        let sectors = self.config.sectors;
        let inv_sector_angle = sectors as f32 / TAU;

        for candidate in &candidates {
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
            // Split the circular sector window into at most two contiguous ranges
            // to eliminate integer modulo divisions inside the hot band×sector loop.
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
                                native_queries += 1;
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
                                    native_queries += 1;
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
                                native_queries += 1;
                                let world_point = frame * sub.center_rapier;
                                if candidate
                                    .shape
                                    .contains_point(&candidate.world_pose, world_point)
                                {
                                    subcell_state[sub_idx] = 2;
                                    continue;
                                }
                                if state == 0 {
                                    native_queries += 1;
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

        let ray_count = self.rays.len();
        let inv_ray_angle = ray_count as f32 / TAU;
        let use_angular_ray_window = angle.abs() <= 16.0;
        let mut ray_scratch = RayScratch::empty(ray_count);
        let best_hits = ray_scratch.as_mut_slice(ray_count);
        for candidate in &candidates {
            let Some(id) = candidate.id else {
                continue;
            };
            if candidate.min_r > self.range + candidate.cull_pad {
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
                        let spec = &self.rays[ray_idx];
                        let (world_dir, local_dir) = if angle == 0.0 {
                            (spec.dir, spec.dir)
                        } else {
                            let a = angle + spec.bearing;
                            let wd = Vector::new(a.cos(), a.sin());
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
                        // Cast to `self.range` rather than `max_toi`: Parry's composite
                        // BVH search uses strict `< max_cost`, which would drop
                        // equal-distance compound/polyline ties before ID tie-breaking.
                        // Keep `cast_ray_and_get_normal` on the generic path so
                        // touching-boundary signed-zero hits match Parry's `intersect_ray`.
                        if let Some(hit) = candidate.shape.cast_ray_and_get_normal(
                            &candidate.world_pose,
                            &Ray::new(origin_r, world_dir),
                            self.range,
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

        // Exact nearest solid point within `self.range`, deterministic tie-break by ColliderId.
        let mut nearest: Option<(ColliderId, Vec2, f32, bool)> = None;
        for candidate in &candidates {
            let Some(id) = candidate.id else {
                continue;
            };
            let best_dist = nearest.map_or(self.range, |(_, _, d, _)| d);
            if candidate.min_r > best_dist + candidate.cull_pad {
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

        finish(subcell_state, best_hits, nearest, native_queries)
    }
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
fn aabb_radial_bounds(aabb: &Aabb) -> (f32, f32) {
    let dx = 0.0_f32.max(aabb.mins.x).max(-aabb.maxs.x);
    let dy = 0.0_f32.max(aabb.mins.y).max(-aabb.maxs.y);
    let min_r = dx.hypot(dy);
    let max_x = aabb.mins.x.abs().max(aabb.maxs.x.abs());
    let max_y = aabb.mins.y.abs().max(aabb.maxs.y.abs());
    (min_r, max_x.hypot(max_y))
}

/// Conservative angular interval `(a_lo, a_hi)` around the origin covering `aabb`,
/// or `None` when the origin lies inside (or nearly inside) `aabb` and all angles apply.
fn aabb_angular_span(aabb: &Aabb) -> Option<(f32, f32)> {
    const EPS: f32 = 1e-4;
    if aabb.mins.x <= EPS && aabb.maxs.x >= -EPS && aabb.mins.y <= EPS && aabb.maxs.y >= -EPS {
        return None;
    }
    let cx = 0.5 * (aabb.mins.x + aabb.maxs.x);
    let cy = 0.5 * (aabb.mins.y + aabb.maxs.y);
    let base = cy.atan2(cx);
    let corners = [
        (aabb.mins.x, aabb.mins.y),
        (aabb.mins.x, aabb.maxs.y),
        (aabb.maxs.x, aabb.mins.y),
        (aabb.maxs.x, aabb.maxs.y),
    ];
    let mut min_delta = f32::INFINITY;
    let mut max_delta = f32::NEG_INFINITY;
    for (x, y) in corners {
        let cross = cx * y - cy * x;
        let dot = cx * x + cy * y;
        let delta = cross.atan2(dot);
        min_delta = min_delta.min(delta);
        max_delta = max_delta.max(delta);
    }
    if max_delta - min_delta >= PI - 1e-3 {
        return None;
    }
    Some((base + min_delta - EPS, base + max_delta + EPS))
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
                            Vector::new(a.cos(), a.sin()) * s.radius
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
