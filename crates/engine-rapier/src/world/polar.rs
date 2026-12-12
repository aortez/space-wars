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

struct Subcell {
    center_rapier: Vector,
    pose: Pose,
    aabb: Aabb,
    /// Precomputed outward-pointing edge half-spaces (`nx * x + ny * y <= d`)
    /// in sensor-local space for exact 2D SAT against axis-aligned cuboids.
    edge_count: u8,
    edge_nx: [f32; 4],
    edge_ny: [f32; 4],
    edge_d: [f32; 4],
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
}

pub struct PolarSensor {
    config: PolarConfig,
    per_cell: usize,
    range: f32,
    outer_bound: f32,
    subcells: Vec<Subcell>,
    cells: Vec<CellBounds>,
    bands: Vec<BandBounds>,
    rays: Vec<RaySpec>,
    max_arc_overreach: f32,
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
        let mut subcells = Vec::with_capacity(band_count * config.sectors * per_cell);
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
                        subcells.push(Subcell {
                            center_rapier,
                            pose,
                            aabb,
                            edge_count: edge_count as u8,
                            edge_nx,
                            edge_ny,
                            edge_d,
                            shape,
                        });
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
                RaySpec {
                    bearing,
                    dir: Vector::new(bearing.cos(), bearing.sin()),
                }
            })
            .collect();
        Ok(Self {
            config,
            per_cell,
            range,
            outer_bound,
            subcells,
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
        self.observe_inner(world, origin, angle, options, true)
    }

    pub(crate) fn observe_without_config(
        &self,
        world: &PhysicsWorld,
        origin: Vec2,
        angle: f32,
        options: PolarFilter<'_>,
    ) -> Result<PolarObservation, &'static str> {
        self.observe_inner(world, origin, angle, options, false)
    }

    fn observe_inner(
        &self,
        world: &PhysicsWorld,
        origin: Vec2,
        angle: f32,
        options: PolarFilter<'_>,
        include_config: bool,
    ) -> Result<PolarObservation, &'static str> {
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
            shape: &'a dyn rapier2d::parry::shape::Shape,
            min_r: f32,
            max_r: f32,
            cull_pad: f32,
            angular_span: Option<(f32, f32)>,
            is_fixed: bool,
        }

        let mut candidates = Vec::new();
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
            let local_rect = if angle == 0.0 && world_pose.rotation.im == 0.0 {
                shape.as_cuboid().map(|cuboid| {
                    let c = local_pose.translation;
                    let h = cuboid.half_extents;
                    Aabb::new(c - h, c + h)
                })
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
            let is_fixed = id
                .and_then(|cid| world.collider_body(cid))
                .is_some_and(|body| world.body_kind(body) == Some(BodyKind::Fixed));
            candidates.push(Candidate {
                id,
                world_pose,
                local_aabb,
                local_rect,
                shape,
                min_r,
                max_r,
                cull_pad,
                angular_span,
                is_fixed,
            });
        }

        let mut native_queries = 1_usize; // broad-phase AABB pre-query
        // 0 = clear, 1 = overlap only, 2 = center point inside (implies overlap).
        let mut subcell_state = vec![0_u8; self.subcells.len()];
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

            for (band_idx, band) in self.bands.iter().enumerate() {
                if candidate.max_r < band.min_r || candidate.min_r > band.max_r {
                    continue;
                }
                let band_cell_base = band_idx * sectors;
                for offset in 0..s_count {
                    let sector = (s_start + offset) % sectors;
                    let cell_idx = band_cell_base + sector;
                    if !self.cells[cell_idx].aabb.intersects(&candidate.local_aabb) {
                        continue;
                    }
                    let sub_base = cell_idx * self.per_cell;
                    for sub_offset in 0..self.per_cell {
                        let sub_idx = sub_base + sub_offset;
                        let state = subcell_state[sub_idx];
                        if state == 2 {
                            continue;
                        }
                        let sub = &self.subcells[sub_idx];
                        if !sub.aabb.intersects(&candidate.local_aabb) {
                            continue;
                        }
                        native_queries += 1;
                        if let Some(rect) = candidate.local_rect {
                            let pt = sub.center_rapier;
                            let pad = candidate.cull_pad;
                            let pt_inside = if pt.x >= rect.mins.x + pad
                                && pt.x <= rect.maxs.x - pad
                                && pt.y >= rect.mins.y + pad
                                && pt.y <= rect.maxs.y - pad
                            {
                                true
                            } else if pt.x < rect.mins.x - pad
                                || pt.x > rect.maxs.x + pad
                                || pt.y < rect.mins.y - pad
                                || pt.y > rect.maxs.y + pad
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
                                if subcell_intersects_rect(sub, &rect) {
                                    subcell_state[sub_idx] = 1;
                                }
                            }
                        } else {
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
                                let world_sub_pose = frame * sub.pose;
                                if intersection_test(
                                    &world_sub_pose,
                                    sub.shape.as_ref(),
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

        let inv_per_cell = 1.0 / self.per_cell as f32;
        let mut cells = Vec::with_capacity(self.cells.len());
        for states in subcell_state.chunks_exact(self.per_cell) {
            let mut points = 0_u32;
            let mut overlaps = 0_u32;
            for &s in states {
                points += u32::from(s == 2);
                overlaps += u32::from(s > 0);
            }
            cells.push(PolarCell {
                sampled_occupancy: points as f32 * inv_per_cell,
                overlap_coverage: overlaps as f32 * inv_per_cell,
            });
        }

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

        let ray_count = self.rays.len();
        let inv_ray_angle = ray_count as f32 / TAU;
        let use_angular_ray_window = angle.abs() <= 16.0;
        let mut best_hits: Vec<Option<(ColliderId, f32, bool)>> = vec![None; ray_count];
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
            for offset in 0..r_count {
                let ray_idx = (r_start + offset) % ray_count;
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

        let mut rays = Vec::with_capacity(ray_count);
        for (spec, hit) in self.rays.iter().zip(best_hits) {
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

        let nearest_point = nearest.map(|(_, point, _, _)| point);
        let nearest_surface_velocity = nearest
            .map(|(id, point, _, is_fixed)| velocity_at(id, is_fixed, point))
            .transpose()?;
        Ok(PolarObservation {
            version: 2,
            config: if include_config {
                self.config.clone()
            } else {
                PolarConfig {
                    sectors: self.config.sectors,
                    radial_edges: Vec::new(),
                    angular_samples: self.config.angular_samples,
                    radial_samples: self.config.radial_samples,
                }
            },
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
    }
}

/// Exact 2D Separating Axis Theorem test between a precomputed convex subcell
/// polygon and an axis-aligned rectangle in sensor-local space.
#[inline]
fn subcell_intersects_rect(sub: &Subcell, rect: &Aabb) -> bool {
    if sub.aabb.mins.x > rect.maxs.x
        || sub.aabb.maxs.x < rect.mins.x
        || sub.aabb.mins.y > rect.maxs.y
        || sub.aabb.maxs.y < rect.mins.y
    {
        return false;
    }
    for e in 0..usize::from(sub.edge_count) {
        let nx = sub.edge_nx[e];
        let ny = sub.edge_ny[e];
        let min_x = if nx > 0.0 { rect.mins.x } else { rect.maxs.x };
        let min_y = if ny > 0.0 { rect.mins.y } else { rect.maxs.y };
        if nx * min_x + ny * min_y > sub.edge_d[e] {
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
