//! Fast 2D polar observation encoder for NES game adapters.
//!
//! Produces the exact [`CreatureObservation`] tensor layout (`creature_polar_v2`)
//! used by `C3Genome`—23 radial bands × 64 angular sectors (`1,472` cells),
//! `128` depth rays, `nearest` surface readout, `32` ego-centric object slots,
//! and `31` self/goal features—without instantiating a Rapier physics world.

use engine_common::brain_controls::CreatureControls;
use engine_core::Vec2;
use engine_rapier::world::polar::policy::{
    ACCELERATION_SCALE, BAND_EDGES_BODY_LENGTHS, CREATURE_OBJECT_WIDTH, CREATURE_SELF_FEATURES,
    CreatureObservation, DISTANCE_SCALE, OBJECT_CAPACITY, ObjectKind, POLAR_CELL_COUNT,
    SPEED_SCALE, TIME_SCALE, stamp_polar_hazards,
};
use std::{f32::consts::TAU, sync::OnceLock};

/// Screen-matched polar sensor horizon for 256×240 NES games (`18` 16 px tiles):
/// spans the full live viewport horizontally and diagonally while keeping all
/// three C3 polar CNN radial bins active and preserving 2–3× finer scalar
/// dynamic range than the 37.5-body-length Spacewars horizon.
pub const NES_SENSOR_RANGE_PX: f32 = 288.0;

const SECTORS: usize = 64;
const BANDS: usize = BAND_EDGES_BODY_LENGTHS.len() - 1;
const CELLS: usize = BANDS * SECTORS;
const ANGULAR_SAMPLES: usize = 2;
const RADIAL_SAMPLES: usize = 2;
const RAYS: usize = SECTORS * ANGULAR_SAMPLES;
const OBJECT_MOTION_START: usize = 1 + ObjectKind::ClockExit as usize;
const MAX_STACK_BOXES: usize = 128;
const MAX_DYNAMIC_BOXES: usize = 16;
pub const MAX_TILE_GRID_ROWS: usize = 26;

/// Axis-aligned solid obstacle in world Y-up coordinates (e.g. pixels).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SolidBox {
    pub min_x: f32,
    pub min_y: f32,
    pub max_x: f32,
    pub max_y: f32,
    pub vx: f32,
    pub vy: f32,
}

/// Compact static bitmask tile grid (up to 64 columns × `MAX_TILE_GRID_ROWS` rows)
/// in world Y-up coordinates for O(1)-per-subcell occupancy and DDA raycasting.
#[derive(Debug, Clone, Copy)]
pub struct TileGrid {
    pub origin_x: f32,
    pub origin_y: f32,
    pub tile_size: f32,
    pub cols: usize,
    pub rows: usize,
    /// `solid_rows[r]` has bit `c` set iff tile `(c, r)` is solid (`r = 0` is bottom row).
    pub solid_rows: [u64; MAX_TILE_GRID_ROWS],
}

/// Ego-centric non-static entity or landmark surfaced in `CreatureObservation::objects`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NesObject {
    pub kind: ObjectKind,
    pub position: Vec2,
    pub velocity: Vec2,
    pub radius: f32,
    pub hazard_radius: f32,
    pub hazard_enabled: bool,
    pub active_frame: bool,
}

/// Self kinematics, body measurements, goal, and previous controls in world Y-up units.
#[derive(Debug, Clone, Copy)]
pub struct NesSelfState {
    pub origin: Vec2,
    pub velocity: Vec2,
    pub goal: Vec2,
    pub goal_velocity: Vec2,
    pub gravity: Vec2,
    pub remaining_seconds: f32,
    pub health_fraction: f32,
    pub grounded: bool,
    pub energy_fraction: f32,
    pub body_length: f32,
    /// Optional polar sensor horizon in world units (pixels). When `<= 0.0`,
    /// defaults to `DISTANCE_SCALE * body_length` (`37.5` body lengths).
    pub sensor_range: f32,
    pub width: f32,
    pub height: f32,
    pub top_speed: f32,
    pub jump_height: f32,
    pub can_run: bool,
    pub can_dive: bool,
    pub prev_controls: CreatureControls,
}

#[derive(Clone, Copy)]
struct SubcellSpec {
    dx: f32,
    dy: f32,
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
}

#[derive(Clone, Copy)]
struct CellAabb {
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
}

#[derive(Clone, Copy)]
struct BandRange {
    min_r: f32,
    max_r: f32,
}

struct PolarLookup {
    ray_dir: [(f32, f32); RAYS],
    ray_inv: [(f32, f32); RAYS],
    bands: [BandRange; BANDS],
    cell_aabbs: Vec<CellAabb>,
    /// Indexed as `((band * SECTORS + sector) * 4) + sub`.
    subcells: Vec<SubcellSpec>,
}

fn lookup() -> &'static PolarLookup {
    static TABLE: OnceLock<PolarLookup> = OnceLock::new();
    TABLE.get_or_init(|| {
        let delta = TAU / RAYS as f32;
        let ray_dir: [(f32, f32); RAYS] = std::array::from_fn(|i| {
            let bearing = (i as f32 + 0.5) * delta;
            (libm::cosf(bearing), libm::sinf(bearing))
        });
        let ray_inv = std::array::from_fn(|i| {
            let (dx, dy) = ray_dir[i];
            (1.0 / dx, 1.0 / dy)
        });

        let mut bands = [BandRange {
            min_r: 0.0,
            max_r: 0.0,
        }; BANDS];
        let mut cell_aabbs = Vec::with_capacity(CELLS);
        let mut subcells = Vec::with_capacity(CELLS * ANGULAR_SAMPLES * RADIAL_SAMPLES);
        for (band_idx, edge) in BAND_EDGES_BODY_LENGTHS.windows(2).enumerate() {
            let b0 = f64::from(edge[0]);
            let b1 = f64::from(edge[1]);
            let radius = |frac: f64| libm::sqrt(b0 * b0 + frac * (b1 * b1 - b0 * b0)) as f32;
            let mut max_r = edge[1];
            let mut min_r = edge[0];
            for sector in 0..SECTORS {
                let mut c_min_x = f32::INFINITY;
                let mut c_min_y = f32::INFINITY;
                let mut c_max_x = f32::NEG_INFINITY;
                let mut c_max_y = f32::NEG_INFINITY;
                for r in 0..RADIAL_SAMPLES {
                    let inner = radius(r as f64 / RADIAL_SAMPLES as f64);
                    let outer = radius((r + 1) as f64 / RADIAL_SAMPLES as f64);
                    let middle = radius((r as f64 + 0.5) / RADIAL_SAMPLES as f64);
                    for a in 0..ANGULAR_SAMPLES {
                        let ang_idx = sector * ANGULAR_SAMPLES + a;
                        let (cx, cy) = ray_dir[ang_idx];
                        let dx = cx * middle;
                        let dy = cy * middle;
                        // Because 128 angular subcells divide each quadrant cleanly
                        // (32 per 90°), every curved polar wedge is monotone in x and y,
                        // so its 4 corners give its exact tight AABB without isotropic
                        // tangential overreach.
                        let a0 = ang_idx as f32 * delta;
                        let a1 = (ang_idx + 1) as f32 * delta;
                        let (s0, c0) = libm::sincosf(a0);
                        let (s1, c1) = libm::sincosf(a1);
                        let xs = [inner * c0, inner * c1, outer * c0, outer * c1];
                        let ys = [inner * s0, inner * s1, outer * s0, outer * s1];
                        let mut s_min_x = xs[0];
                        let mut s_max_x = xs[0];
                        let mut s_min_y = ys[0];
                        let mut s_max_y = ys[0];
                        for &x in &xs[1..] {
                            s_min_x = s_min_x.min(x);
                            s_max_x = s_max_x.max(x);
                        }
                        for &y in &ys[1..] {
                            s_min_y = s_min_y.min(y);
                            s_max_y = s_max_y.max(y);
                        }
                        let sub_cx = 0.0_f32.clamp(s_min_x, s_max_x);
                        let sub_cy = 0.0_f32.clamp(s_min_y, s_max_y);
                        let sub_fx = s_min_x.abs().max(s_max_x.abs());
                        let sub_fy = s_min_y.abs().max(s_max_y.abs());
                        min_r = min_r.min(libm::hypotf(sub_cx, sub_cy));
                        max_r = max_r.max(libm::hypotf(sub_fx, sub_fy));
                        c_min_x = c_min_x.min(s_min_x);
                        c_min_y = c_min_y.min(s_min_y);
                        c_max_x = c_max_x.max(s_max_x);
                        c_max_y = c_max_y.max(s_max_y);
                        subcells.push(SubcellSpec {
                            dx,
                            dy,
                            min_x: s_min_x,
                            min_y: s_min_y,
                            max_x: s_max_x,
                            max_y: s_max_y,
                        });
                    }
                }
                cell_aabbs.push(CellAabb {
                    min_x: c_min_x,
                    min_y: c_min_y,
                    max_x: c_max_x,
                    max_y: c_max_y,
                });
            }
            bands[band_idx] = BandRange { min_r, max_r };
        }
        PolarLookup {
            ray_dir,
            ray_inv,
            bands,
            cell_aabbs,
            subcells,
        }
    })
}

#[derive(Clone, Copy)]
struct LocalBox {
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
    min_r: f32,
    max_r: f32,
    rel_vx: f32,
    rel_vy: f32,
}

#[inline]
fn ray_aabb_distance(inv_x: f32, inv_y: f32, b: &LocalBox, max_t: f32) -> Option<f32> {
    let tx1 = b.min_x * inv_x;
    let tx2 = b.max_x * inv_x;
    let tmin = tx1.min(tx2).max(0.0);
    let tmax = tx1.max(tx2).min(max_t);
    if tmax < tmin {
        return None;
    }
    let ty1 = b.min_y * inv_y;
    let ty2 = b.max_y * inv_y;
    let tmin = tmin.max(ty1.min(ty2));
    let tmax = tmax.min(ty1.max(ty2));
    (tmax >= tmin).then_some(tmin)
}

#[inline]
fn all_finite(values: &[f32]) -> bool {
    values.iter().all(|v| v.is_finite())
}

#[inline]
fn encode_self_and_objects(
    self_state: &NesSelfState,
    objects: &[NesObject],
    out: &mut CreatureObservation,
) -> Result<(f32, f32, f32), &'static str> {
    let bl = self_state.body_length;
    if !bl.is_finite() || bl <= 0.0 {
        return Err("invalid NES body length");
    }
    if !self_state.sensor_range.is_finite() {
        return Err("invalid NES sensor range");
    }
    let inv_bl = 1.0 / bl;
    let dist_scale = if self_state.sensor_range > 0.0 {
        self_state.sensor_range
    } else {
        DISTANCE_SCALE * bl
    };
    let radial_unit = dist_scale / DISTANCE_SCALE;
    let inv_radial_unit = 1.0 / radial_unit;
    let inv_dist_scale = 1.0 / dist_scale;
    let inv_speed_scale = 1.0 / (SPEED_SCALE * bl);
    let inv_accel_scale = 1.0 / (ACCELERATION_SCALE * bl);

    let goal_rel = (self_state.goal - self_state.origin) * inv_dist_scale;
    let approach = (self_state.goal_velocity - self_state.velocity) * inv_speed_scale;
    let vel = self_state.velocity * inv_speed_scale;
    let gravity = self_state.gravity * inv_accel_scale;
    let mut self_goal = [0.0_f32; CREATURE_SELF_FEATURES.len()];
    self_goal[0] = goal_rel.x;
    self_goal[1] = goal_rel.y;
    self_goal[2] = approach.x;
    self_goal[3] = approach.y;
    self_goal[4] = vel.x;
    self_goal[5] = vel.y;
    self_goal[6] = vel.x;
    self_goal[7] = vel.y;
    self_goal[11] = gravity.x;
    self_goal[12] = gravity.y;
    self_goal[16] = self_state.remaining_seconds.max(0.0) / TIME_SCALE;
    self_goal[17] = self_state.health_fraction.clamp(0.0, 1.0);
    self_goal[18] = f32::from(self_state.grounded);
    self_goal[19] = self_state.energy_fraction.clamp(0.0, 1.0);
    self_goal[20] = self_state.width * inv_bl;
    self_goal[21] = self_state.height * inv_bl;
    self_goal[22] = self_state.top_speed * inv_speed_scale;
    self_goal[23] = self_state.jump_height * inv_bl;
    self_goal[24] = self_state.gravity.length() * inv_accel_scale;
    self_goal[25] = f32::from(self_state.can_run);
    self_goal[26] = f32::from(self_state.can_dive);
    self_goal[27] = (f32::from(self_state.prev_controls.move_milli) / 1000.0).clamp(-1.0, 1.0);
    self_goal[28] = f32::from(self_state.prev_controls.jump);
    self_goal[29] = f32::from(self_state.can_run && self_state.prev_controls.run);
    self_goal[30] = f32::from(self_state.can_dive && self_state.prev_controls.dive);
    out.self_goal = self_goal;

    // Ego-centric object list: select the top 32 rows across the ENTIRE
    // candidate slice (active hazards first, then exit/portal landmarks,
    // then passive collectibles/entrances, then non-hazard OtherSolid,
    // then nearest clearance, then index) using a zero-allocation stack buffer.
    let obj_tier = |obj: &NesObject| -> u8 {
        if obj.hazard_enabled {
            0
        } else if obj.kind == ObjectKind::ClockExit {
            1
        } else if obj.kind != ObjectKind::OtherSolid {
            2
        } else {
            3
        }
    };
    let cmp_obj = |ia: usize, ca: f32, ib: usize, cb: f32| {
        obj_tier(&objects[ia])
            .cmp(&obj_tier(&objects[ib]))
            .then_with(|| ca.total_cmp(&cb))
            .then_with(|| ia.cmp(&ib))
    };
    let mut top = [(0_usize, 0.0_f32); OBJECT_CAPACITY];
    let mut top_len = 0_usize;
    for (idx, obj) in objects.iter().enumerate() {
        let clearance = (obj.position - self_state.origin).length() - obj.radius;
        if top_len == OBJECT_CAPACITY {
            let (last_idx, last_c) = top[OBJECT_CAPACITY - 1];
            if cmp_obj(idx, clearance, last_idx, last_c).is_ge() {
                continue;
            }
        }
        let mut pos = top_len.min(OBJECT_CAPACITY - 1);
        if top_len < OBJECT_CAPACITY {
            top_len += 1;
        }
        while pos > 0 {
            let (prev_idx, prev_c) = top[pos - 1];
            if cmp_obj(idx, clearance, prev_idx, prev_c).is_lt() {
                top[pos] = (prev_idx, prev_c);
                pos -= 1;
            } else {
                break;
            }
        }
        top[pos] = (idx, clearance);
    }

    // Rasterize all active hazards (even when >32 objects exist on screen) onto
    // the dedicated 23×64 spatial hazard channel aligned with the polar map,
    // honoring explicit positive `hazard_radius` and falling back to `radius`.
    stamp_polar_hazards(
        objects.iter().filter(|o| o.hazard_enabled).map(|o| {
            let rel = (o.position - self_state.origin) * inv_dist_scale;
            let raw_r = if o.hazard_radius > 0.0 {
                o.hazard_radius
            } else {
                o.radius
            };
            let r = raw_r.max(0.0) * inv_dist_scale;
            (rel.x, rel.y, r)
        }),
        &mut out.geometry.hazard_cells,
    );

    out.objects = [[0.0; CREATURE_OBJECT_WIDTH]; OBJECT_CAPACITY];
    out.object_sources = [None; OBJECT_CAPACITY];
    for (slot, &(idx, _)) in top[..top_len].iter().enumerate() {
        let obj = objects[idx];
        let rel_pos = (obj.position - self_state.origin) * inv_dist_scale;
        let rel_vel = (obj.velocity - self_state.velocity) * inv_speed_scale;
        let row = &mut out.objects[slot];
        row[0] = 1.0;
        row[obj.kind as usize] = 1.0;
        row[OBJECT_MOTION_START..].copy_from_slice(&[
            rel_pos.x,
            rel_pos.y,
            rel_vel.x,
            rel_vel.y,
            0.0,
            1.0,
            0.0,
            obj.radius * inv_dist_scale,
            obj.hazard_radius * inv_dist_scale,
            f32::from(obj.hazard_enabled),
            f32::from(obj.active_frame),
        ]);
    }
    Ok((inv_radial_unit, radial_unit, inv_speed_scale))
}

#[inline]
fn validate_finite(out: &CreatureObservation) -> Result<(), &'static str> {
    if !(all_finite(&out.self_goal)
        && all_finite(out.geometry.cells.as_flattened())
        && (out.geometry.hazard_cells.is_empty()
            || (out.geometry.hazard_cells.len() == POLAR_CELL_COUNT
                && all_finite(&out.geometry.hazard_cells)))
        && all_finite(out.geometry.rays.as_flattened())
        && all_finite(&out.geometry.nearest)
        && all_finite(out.objects.as_flattened()))
    {
        return Err("non-finite NES creature observation");
    }
    Ok(())
}

/// Populates `out` with a complete `creature_polar_v2` observation from arbitrary
/// moving/static solid AABBs (used by Falling and general sprite/box adapters).
pub fn encode_observation(
    self_state: &NesSelfState,
    solids: &[SolidBox],
    objects: &[NesObject],
    out: &mut CreatureObservation,
) -> Result<(), &'static str> {
    let (inv_bl, _, inv_speed_scale) = encode_self_and_objects(self_state, objects, out)?;

    // Transform and range-cull solid AABBs into local body-length coordinates on the stack.
    let cull_r = DISTANCE_SCALE + 2.0;
    let mut local_buf = [LocalBox {
        min_x: 0.0,
        min_y: 0.0,
        max_x: 0.0,
        max_y: 0.0,
        min_r: 0.0,
        max_r: 0.0,
        rel_vx: 0.0,
        rel_vy: 0.0,
    }; MAX_STACK_BOXES];
    let mut local_len = 0_usize;
    for s in solids {
        if local_len >= MAX_STACK_BOXES {
            break;
        }
        let min_x = (s.min_x - self_state.origin.x) * inv_bl;
        let max_x = (s.max_x - self_state.origin.x) * inv_bl;
        let min_y = (s.min_y - self_state.origin.y) * inv_bl;
        let max_y = (s.max_y - self_state.origin.y) * inv_bl;
        if max_x < -cull_r || min_x > cull_r || max_y < -cull_r || min_y > cull_r {
            continue;
        }
        let cx = 0.0_f32.clamp(min_x, max_x);
        let cy = 0.0_f32.clamp(min_y, max_y);
        let min_r = libm::hypotf(cx, cy);
        if min_r > cull_r {
            continue;
        }
        let fx = min_x.abs().max(max_x.abs());
        let fy = min_y.abs().max(max_y.abs());
        let max_r = libm::hypotf(fx, fy);
        local_buf[local_len] = LocalBox {
            min_x,
            min_y,
            max_x,
            max_y,
            min_r,
            max_r,
            rel_vx: (s.vx - self_state.velocity.x) * inv_speed_scale,
            rel_vy: (s.vy - self_state.velocity.y) * inv_speed_scale,
        };
        local_len += 1;
    }
    let local_boxes = &local_buf[..local_len];
    let tbl = lookup();

    // Polar cells (23 × 64): band cull -> per-cell AABB cull -> 4 subcells.
    if out.geometry.cells.len() != CELLS {
        out.geometry.cells.resize(CELLS, [0.0; 2]);
    }
    let mut band_idx_buf = [0_usize; MAX_STACK_BOXES];
    for (band_idx, br) in tbl.bands.iter().enumerate() {
        let mut band_len = 0_usize;
        let mut b_min_x = f32::INFINITY;
        let mut b_min_y = f32::INFINITY;
        let mut b_max_x = f32::NEG_INFINITY;
        let mut b_max_y = f32::NEG_INFINITY;
        for (i, b) in local_boxes.iter().enumerate() {
            if b.max_r >= br.min_r && b.min_r <= br.max_r {
                band_idx_buf[band_len] = i;
                band_len += 1;
                b_min_x = b_min_x.min(b.min_x);
                b_min_y = b_min_y.min(b.min_y);
                b_max_x = b_max_x.max(b.max_x);
                b_max_y = b_max_y.max(b.max_y);
            }
        }
        let cell_base = band_idx * SECTORS;
        let row = &mut out.geometry.cells[cell_base..cell_base + SECTORS];
        if band_len == 0 {
            row.fill([0.0; 2]);
            continue;
        }
        let active = &band_idx_buf[..band_len];
        let sub_base = cell_base * 4;
        for (sector, dst) in row.iter_mut().enumerate() {
            let ca = tbl.cell_aabbs[cell_base + sector];
            if ca.max_x < b_min_x || ca.min_x > b_max_x || ca.max_y < b_min_y || ca.min_y > b_max_y
            {
                *dst = [0.0; 2];
                continue;
            }
            let mut pts = 0_u32;
            let mut ovl = 0_u32;
            let base = sub_base + sector * 4;
            for sub in 0..4 {
                let sc = tbl.subcells[base + sub];
                let mut hit_pt = false;
                let mut hit_ovl = false;
                for &bi in active {
                    let b = &local_boxes[bi];
                    if !(sc.max_x < b.min_x
                        || sc.min_x > b.max_x
                        || sc.max_y < b.min_y
                        || sc.min_y > b.max_y)
                    {
                        hit_ovl = true;
                        if sc.dx >= b.min_x
                            && sc.dx <= b.max_x
                            && sc.dy >= b.min_y
                            && sc.dy <= b.max_y
                        {
                            hit_pt = true;
                            break;
                        }
                    }
                }
                pts += u32::from(hit_pt);
                ovl += u32::from(hit_ovl);
            }
            *dst = [pts as f32 * 0.25, ovl as f32 * 0.25];
        }
    }

    // Depth rays (128): exact first slab hit up to DISTANCE_SCALE body lengths.
    if out.geometry.rays.len() != RAYS {
        out.geometry.rays.resize(RAYS, [0.0; 4]);
    }
    if out.geometry.ray_sources.len() != RAYS {
        out.geometry.ray_sources.resize(RAYS, None);
    }
    let inv_range = 1.0 / DISTANCE_SCALE;
    for i in 0..RAYS {
        let (inv_x, inv_y) = tbl.ray_inv[i];
        let mut best_t = DISTANCE_SCALE;
        let mut best_vel = (0.0_f32, 0.0_f32);
        let mut hit = false;
        for b in local_boxes {
            if b.min_r > best_t {
                continue;
            }
            if let Some(t) = ray_aabb_distance(inv_x, inv_y, b, best_t) {
                best_t = t;
                best_vel = (b.rel_vx, b.rel_vy);
                hit = true;
            }
        }
        out.geometry.rays[i] = if hit {
            [1.0, best_t * inv_range, best_vel.0, best_vel.1]
        } else {
            [0.0; 4]
        };
        out.geometry.ray_sources[i] = None;
    }

    // Nearest solid point within sensor range.
    let mut best_nearest: Option<(f32, f32, f32, f32, f32)> = None;
    for b in local_boxes {
        let cx = 0.0_f32.clamp(b.min_x, b.max_x);
        let cy = 0.0_f32.clamp(b.min_y, b.max_y);
        let d = libm::hypotf(cx, cy);
        if d <= DISTANCE_SCALE && best_nearest.is_none_or(|(prev_d, ..)| d < prev_d) {
            best_nearest = Some((d, cx, cy, b.rel_vx, b.rel_vy));
        }
    }
    out.geometry.nearest = match best_nearest {
        Some((d, cx, cy, rvx, rvy)) => {
            [1.0, d * inv_range, cx * inv_range, cy * inv_range, rvx, rvy]
        }
        None => [0.0; 6],
    };
    out.geometry.nearest_source = None;
    validate_finite(out)
}

/// Fast O(1)-per-subcell + DDA raycast encoder for static tile-grid NES worlds
/// (such as SMB1's 2-screen 32×13 metatile buffer). Produces mathematically
/// equivalent polar cells, depth rays, and nearest-surface readouts to
/// [`encode_observation`] without building boxes or heap-allocating.
pub fn encode_tile_grid_observation(
    self_state: &NesSelfState,
    grid: &TileGrid,
    objects: &[NesObject],
    out: &mut CreatureObservation,
) -> Result<(), &'static str> {
    encode_tile_grid_with_boxes_observation(self_state, grid, &[], objects, out)
}

/// Extends [`encode_tile_grid_observation`] with up to `MAX_DYNAMIC_BOXES`
/// dynamic moving/static solid AABBs (such as SMB1 moving platforms and
/// elevators) so polar cells, depth rays, and nearest-surface readouts include
/// dynamic platforms with their true relative velocities without allocating.
pub fn encode_tile_grid_with_boxes_observation(
    self_state: &NesSelfState,
    grid: &TileGrid,
    dynamic_solids: &[SolidBox],
    objects: &[NesObject],
    out: &mut CreatureObservation,
) -> Result<(), &'static str> {
    if !grid.tile_size.is_finite()
        || grid.tile_size <= 0.0
        || grid.cols == 0
        || grid.cols > 64
        || grid.rows == 0
        || grid.rows > MAX_TILE_GRID_ROWS
    {
        return Err("invalid NES tile grid");
    }
    let (inv_radial_unit, radial_unit, inv_speed_scale) =
        encode_self_and_objects(self_state, objects, out)?;

    let tbl = lookup();
    let tile_size = grid.tile_size;
    let inv_tile = 1.0 / tile_size;
    let radial_in_tiles = radial_unit * inv_tile;
    let tiles_to_radial = tile_size * inv_radial_unit;
    let gx0 = (self_state.origin.x - grid.origin_x) * inv_tile;
    let gy0 = (self_state.origin.y - grid.origin_y) * inv_tile;
    let cols_f = grid.cols as f32;
    let rows_f = grid.rows as f32;
    let max_col = grid.cols - 1;
    let max_row = grid.rows - 1;
    let static_rel_vx = -self_state.velocity.x * inv_speed_scale;
    let static_rel_vy = -self_state.velocity.y * inv_speed_scale;

    // Transform and range-cull dynamic solid boxes into local radial-unit coordinates.
    let cull_r = DISTANCE_SCALE + 2.0;
    let mut dyn_buf = [LocalBox {
        min_x: 0.0,
        min_y: 0.0,
        max_x: 0.0,
        max_y: 0.0,
        min_r: 0.0,
        max_r: 0.0,
        rel_vx: 0.0,
        rel_vy: 0.0,
    }; MAX_DYNAMIC_BOXES];
    let mut dyn_len = 0_usize;
    for s in dynamic_solids {
        if dyn_len >= MAX_DYNAMIC_BOXES {
            break;
        }
        let min_x = (s.min_x - self_state.origin.x) * inv_radial_unit;
        let max_x = (s.max_x - self_state.origin.x) * inv_radial_unit;
        let min_y = (s.min_y - self_state.origin.y) * inv_radial_unit;
        let max_y = (s.max_y - self_state.origin.y) * inv_radial_unit;
        if max_x < -cull_r || min_x > cull_r || max_y < -cull_r || min_y > cull_r {
            continue;
        }
        let cx = 0.0_f32.clamp(min_x, max_x);
        let cy = 0.0_f32.clamp(min_y, max_y);
        let min_r = libm::hypotf(cx, cy);
        if min_r > cull_r {
            continue;
        }
        let fx = min_x.abs().max(max_x.abs());
        let fy = min_y.abs().max(max_y.abs());
        let max_r = libm::hypotf(fx, fy);
        dyn_buf[dyn_len] = LocalBox {
            min_x,
            min_y,
            max_x,
            max_y,
            min_r,
            max_r,
            rel_vx: (s.vx - self_state.velocity.x) * inv_speed_scale,
            rel_vy: (s.vy - self_state.velocity.y) * inv_speed_scale,
        };
        dyn_len += 1;
    }
    let dyn_boxes = &dyn_buf[..dyn_len];

    // Tight solid-tile bounds padded by one tile (clamped to the original grid)
    // in local radial-unit coordinates for rapid band/cell culling.
    // - Inside the grid, 1-tile padding absorbs floating-point reciprocal rounding
    //   between `tiles_to_radial` and `radial_in_tiles` plus inclusive `[c, c+1]`
    //   tile boundaries.
    // - At the grid edges (`0` / `cols` / `rows`), clamping reproduces the exact
    //   full-grid `f32` expressions bit-for-bit.
    // - Multiplying the padded solid radius by `1.06` (> `1 / sqrt(1 - sin(2π/64))`)
    //   prevents 45° sector AABBs from being culled when their inner corners overlap
    //   a solid tile while clamping `<= orig_grid_max_r_bl` preserves full-grid parity.
    let orig_min_x_bl = -gx0 * tiles_to_radial;
    let orig_max_x_bl = (cols_f - gx0) * tiles_to_radial;
    let orig_min_y_bl = -gy0 * tiles_to_radial;
    let orig_max_y_bl = (rows_f - gy0) * tiles_to_radial;
    let orig_grid_max_r_bl = libm::hypotf(
        orig_min_x_bl.abs().max(orig_max_x_bl.abs()),
        orig_min_y_bl.abs().max(orig_max_y_bl.abs()),
    );
    let valid_col_mask: u64 = if grid.cols >= 64 {
        u64::MAX
    } else {
        (1_u64 << grid.cols) - 1
    };
    let mut union_cols = 0_u64;
    let mut solid_r_min = grid.rows;
    let mut solid_r_max = 0_usize;
    for (r, &raw_mask) in grid.solid_rows.iter().take(grid.rows).enumerate() {
        let mask = raw_mask & valid_col_mask;
        if mask != 0 {
            union_cols |= mask;
            if solid_r_min == grid.rows {
                solid_r_min = r;
            }
            solid_r_max = r;
        }
    }
    let has_solid_tiles = union_cols != 0;
    let (g_min_x_bl, g_max_x_bl, g_min_y_bl, g_max_y_bl, grid_max_r_bl) = if has_solid_tiles {
        let pad_c_min = (union_cols.trailing_zeros() as usize).saturating_sub(1);
        let pad_c_max = (63 - union_cols.leading_zeros() as usize + 1).min(max_col);
        let pad_r_min = solid_r_min.saturating_sub(1);
        let pad_r_max = (solid_r_max + 1).min(max_row);
        let min_x = if pad_c_min == 0 {
            orig_min_x_bl
        } else {
            (pad_c_min as f32 - gx0) * tiles_to_radial
        };
        let max_x = if pad_c_max == max_col {
            orig_max_x_bl
        } else {
            ((pad_c_max + 1) as f32 - gx0) * tiles_to_radial
        };
        let min_y = if pad_r_min == 0 {
            orig_min_y_bl
        } else {
            (pad_r_min as f32 - gy0) * tiles_to_radial
        };
        let max_y = if pad_r_max == max_row {
            orig_max_y_bl
        } else {
            ((pad_r_max + 1) as f32 - gy0) * tiles_to_radial
        };
        let pad_max_r = libm::hypotf(min_x.abs().max(max_x.abs()), min_y.abs().max(max_y.abs()));
        let max_r = (pad_max_r * 1.06).min(orig_grid_max_r_bl);
        (min_x, max_x, min_y, max_y, max_r)
    } else {
        (0.0, 0.0, 0.0, 0.0, -1.0)
    };
    let mut all_max_r_bl = grid_max_r_bl;
    for b in dyn_boxes {
        all_max_r_bl = all_max_r_bl.max(b.max_r);
    }

    // 1. Polar cells (23 × 64): O(1) bitmask overlap & point lookup per subcell,
    //    unioned with any dynamic solid boxes in the band.
    if out.geometry.cells.len() != CELLS {
        out.geometry.cells.resize(CELLS, [0.0; 2]);
    }
    let mut dyn_band_idx = [0_usize; MAX_DYNAMIC_BOXES];
    for (band_idx, br) in tbl.bands.iter().enumerate() {
        let cell_base = band_idx * SECTORS;
        let row = &mut out.geometry.cells[cell_base..cell_base + SECTORS];
        if br.min_r > all_max_r_bl {
            row.fill([0.0; 2]);
            continue;
        }
        let mut dyn_band_len = 0_usize;
        let mut d_min_x = f32::INFINITY;
        let mut d_min_y = f32::INFINITY;
        let mut d_max_x = f32::NEG_INFINITY;
        let mut d_max_y = f32::NEG_INFINITY;
        for (i, b) in dyn_boxes.iter().enumerate() {
            if b.max_r >= br.min_r && b.min_r <= br.max_r {
                dyn_band_idx[dyn_band_len] = i;
                dyn_band_len += 1;
                d_min_x = d_min_x.min(b.min_x);
                d_min_y = d_min_y.min(b.min_y);
                d_max_x = d_max_x.max(b.max_x);
                d_max_y = d_max_y.max(b.max_y);
            }
        }
        let dyn_active = &dyn_band_idx[..dyn_band_len];
        let grid_in_band = has_solid_tiles && br.min_r <= grid_max_r_bl;
        let sub_base = cell_base * 4;
        for (sector, dst) in row.iter_mut().enumerate() {
            let ca = tbl.cell_aabbs[cell_base + sector];
            let cell_hits_grid = grid_in_band
                && !(ca.max_x < g_min_x_bl
                    || ca.min_x > g_max_x_bl
                    || ca.max_y < g_min_y_bl
                    || ca.min_y > g_max_y_bl);
            let cell_hits_dyn = !dyn_active.is_empty()
                && !(ca.max_x < d_min_x
                    || ca.min_x > d_max_x
                    || ca.max_y < d_min_y
                    || ca.min_y > d_max_y);
            if !cell_hits_grid && !cell_hits_dyn {
                *dst = [0.0; 2];
                continue;
            }
            let mut pts = 0_u32;
            let mut ovl = 0_u32;
            let base = sub_base + sector * 4;
            for sub in 0..4 {
                let sc = tbl.subcells[base + sub];
                let mut hit_pt = false;
                let mut hit_ovl = false;
                if cell_hits_grid {
                    let x0 = gx0 + sc.min_x * radial_in_tiles;
                    let x1 = gx0 + sc.max_x * radial_in_tiles;
                    let y0 = gy0 + sc.min_y * radial_in_tiles;
                    let y1 = gy0 + sc.max_y * radial_in_tiles;
                    // Inclusive closed-interval tile overlap matching `encode_observation`:
                    // tile `c` spans `[c, c+1]` so `c` overlaps `[x0, x1]` iff `c + 1 >= x0`
                    // (`c >= ceil(x0) - 1`) and `c <= x1` (`c <= floor(x1)`).
                    if x1 >= 0.0 && x0 <= cols_f && y1 >= 0.0 && y0 <= rows_f {
                        // IEEE-754 `f32::ceil`/`f32::floor` are exact hardware rounding ops
                        // (bit-identical to `libm::ceilf`/`libm::floorf` across architectures).
                        let c0 = if x0 <= 0.0 {
                            0
                        } else {
                            (x0.ceil() as i32 - 1).clamp(0, max_col as i32) as usize
                        };
                        let c1 = (x1.floor() as i32).clamp(0, max_col as i32) as usize;
                        let r0 = if y0 <= 0.0 {
                            0
                        } else {
                            (y0.ceil() as i32 - 1).clamp(0, max_row as i32) as usize
                        };
                        let r1 = (y1.floor() as i32).clamp(0, max_row as i32) as usize;
                        let span = c1 - c0 + 1;
                        let col_mask: u64 = if span >= 64 {
                            u64::MAX
                        } else {
                            ((1_u64 << span) - 1) << c0
                        };
                        if grid.solid_rows[r0..=r1]
                            .iter()
                            .any(|&row_mask| (row_mask & col_mask) != 0)
                        {
                            hit_ovl = true;
                            let px = gx0 + sc.dx * radial_in_tiles;
                            let py = gy0 + sc.dy * radial_in_tiles;
                            if px >= 0.0 && px <= cols_f && py >= 0.0 && py <= rows_f {
                                let pc0 = if px <= 0.0 {
                                    0
                                } else {
                                    (px.ceil() as i32 - 1).clamp(0, max_col as i32) as usize
                                };
                                let pc1 = (px.floor() as i32).clamp(0, max_col as i32) as usize;
                                let pr0 = if py <= 0.0 {
                                    0
                                } else {
                                    (py.ceil() as i32 - 1).clamp(0, max_row as i32) as usize
                                };
                                let pr1 = (py.floor() as i32).clamp(0, max_row as i32) as usize;
                                let pt_mask = ((1_u64 << (pc1 - pc0 + 1)) - 1) << pc0;
                                if grid.solid_rows[pr0..=pr1]
                                    .iter()
                                    .any(|&row_mask| (row_mask & pt_mask) != 0)
                                {
                                    hit_pt = true;
                                }
                            }
                        }
                    }
                }
                if !hit_pt && cell_hits_dyn {
                    for &bi in dyn_active {
                        let b = &dyn_boxes[bi];
                        if !(sc.max_x < b.min_x
                            || sc.min_x > b.max_x
                            || sc.max_y < b.min_y
                            || sc.min_y > b.max_y)
                        {
                            hit_ovl = true;
                            if sc.dx >= b.min_x
                                && sc.dx <= b.max_x
                                && sc.dy >= b.min_y
                                && sc.dy <= b.max_y
                            {
                                hit_pt = true;
                                break;
                            }
                        }
                    }
                }
                pts += u32::from(hit_pt);
                ovl += u32::from(hit_ovl);
            }
            *dst = [pts as f32 * 0.25, ovl as f32 * 0.25];
        }
    }

    // 2. Depth rays (128): exact 2D DDA over the tile grid intersected with any
    //    dynamic solid boxes up to DISTANCE_SCALE body lengths.
    if out.geometry.rays.len() != RAYS {
        out.geometry.rays.resize(RAYS, [0.0; 4]);
    }
    if out.geometry.ray_sources.len() != RAYS {
        out.geometry.ray_sources.resize(RAYS, None);
    }
    let max_t_tiles = DISTANCE_SCALE * radial_in_tiles;
    let inv_range_bl = 1.0 / DISTANCE_SCALE;
    for i in 0..RAYS {
        let (dx, dy) = tbl.ray_dir[i];
        let (inv_x, inv_y) = tbl.ray_inv[i];
        let mut best_t_bl = DISTANCE_SCALE;
        let mut best_vel = (static_rel_vx, static_rel_vy);
        let mut hit = false;

        let tx1 = (0.0 - gx0) * inv_x;
        let tx2 = (cols_f - gx0) * inv_x;
        let t_enter = tx1.min(tx2).max(0.0);
        let t_exit = tx1.max(tx2).min(max_t_tiles);
        if t_exit >= t_enter {
            let ty1 = (0.0 - gy0) * inv_y;
            let ty2 = (rows_f - gy0) * inv_y;
            let t_enter = t_enter.max(ty1.min(ty2));
            let t_exit = t_exit.min(ty1.max(ty2));
            if t_exit >= t_enter {
                // Start point clipped onto or just inside the grid AABB.
                let sx = (gx0 + dx * t_enter).clamp(0.0, cols_f - 1e-4);
                let sy = (gy0 + dy * t_enter).clamp(0.0, rows_f - 1e-4);
                let mut c = sx as i32;
                let mut r = sy as i32;
                let step_c: i32 = if dx > 0.0 { 1 } else { -1 };
                let step_r: i32 = if dy > 0.0 { 1 } else { -1 };
                let t_delta_x = inv_x.abs();
                let t_delta_y = inv_y.abs();
                let mut t_max_x = if dx > 0.0 {
                    ((c + 1) as f32 - gx0) * inv_x
                } else {
                    (c as f32 - gx0) * inv_x
                };
                let mut t_max_y = if dy > 0.0 {
                    ((r + 1) as f32 - gy0) * inv_y
                } else {
                    (r as f32 - gy0) * inv_y
                };
                if t_max_x < t_enter {
                    t_max_x = t_enter;
                }
                if t_max_y < t_enter {
                    t_max_y = t_enter;
                }

                let mut t_cur = t_enter;
                while c >= 0 && (c as usize) < grid.cols && r >= 0 && (r as usize) < grid.rows {
                    if ((grid.solid_rows[r as usize] >> (c as usize)) & 1) != 0 {
                        // Compute exact slab distance to the winning static tile using the same
                        // local-space arithmetic as `encode_observation` so shared edges with
                        // dynamic lifts resolve ties deterministically in favor of dynamic lifts.
                        let tile_box = LocalBox {
                            min_x: (c as f32 - gx0) * tiles_to_radial,
                            min_y: (r as f32 - gy0) * tiles_to_radial,
                            max_x: ((c + 1) as f32 - gx0) * tiles_to_radial,
                            max_y: ((r + 1) as f32 - gy0) * tiles_to_radial,
                            min_r: 0.0,
                            max_r: DISTANCE_SCALE,
                            rel_vx: static_rel_vx,
                            rel_vy: static_rel_vy,
                        };
                        best_t_bl = ray_aabb_distance(inv_x, inv_y, &tile_box, DISTANCE_SCALE)
                            .unwrap_or(t_cur * tiles_to_radial);
                        hit = true;
                        break;
                    }
                    if t_max_x < t_max_y {
                        t_cur = t_max_x;
                        t_max_x += t_delta_x;
                        c += step_c;
                    } else {
                        t_cur = t_max_y;
                        t_max_y += t_delta_y;
                        r += step_r;
                    }
                    if t_cur > t_exit {
                        break;
                    }
                }
            }
        }

        for b in dyn_boxes {
            if b.min_r > best_t_bl {
                continue;
            }
            if let Some(t) = ray_aabb_distance(inv_x, inv_y, b, best_t_bl) {
                best_t_bl = t;
                best_vel = (b.rel_vx, b.rel_vy);
                hit = true;
            }
        }

        out.geometry.rays[i] = if hit {
            [1.0, best_t_bl * inv_range_bl, best_vel.0, best_vel.1]
        } else {
            [0.0; 4]
        };
        out.geometry.ray_sources[i] = None;
    }

    // 3. Nearest solid point: at most 2 candidate solid columns per row (left & right of gx0),
    //    then checked against dynamic boxes keeping the closer surface and its velocity.
    let max_d2 = max_t_tiles * max_t_tiles;
    let mut best_d2 = f32::INFINITY;
    let mut best_pt: Option<(f32, f32)> = None;
    let c_clamped = (gx0.floor() as i32).clamp(0, max_col as i32) as usize;
    for (r, &mask) in grid.solid_rows.iter().take(grid.rows).enumerate() {
        if mask == 0 {
            continue;
        }
        let ry_min = r as f32;
        let ry_max = (r + 1) as f32;
        let cy = gy0.clamp(ry_min, ry_max);
        let dy = cy - gy0;
        let dy2 = dy * dy;
        if dy2 > max_d2 || dy2 >= best_d2 {
            continue;
        }
        let left_mask = if c_clamped == 63 {
            mask
        } else {
            mask & ((1_u64 << (c_clamped + 1)) - 1)
        };
        if left_mask != 0 {
            let lc = 63 - left_mask.leading_zeros() as usize;
            let cx = gx0.clamp(lc as f32, (lc + 1) as f32);
            let dx = cx - gx0;
            let d2 = dx * dx + dy2;
            if d2 <= max_d2 && d2 < best_d2 {
                best_d2 = d2;
                best_pt = Some((dx, dy));
            }
        }
        let right_mask = mask & (u64::MAX << c_clamped);
        if right_mask != 0 {
            let rc = right_mask.trailing_zeros() as usize;
            let cx = gx0.clamp(rc as f32, (rc + 1) as f32);
            let dx = cx - gx0;
            let d2 = dx * dx + dy2;
            if d2 <= max_d2 && d2 < best_d2 {
                best_d2 = d2;
                best_pt = Some((dx, dy));
            }
        }
    }
    let mut best_nearest: Option<(f32, f32, f32, f32, f32)> = best_pt.and_then(|(dx, dy)| {
        let d_bl = libm::hypotf(dx, dy) * tiles_to_radial;
        (d_bl <= DISTANCE_SCALE).then_some((
            d_bl,
            dx * tiles_to_radial,
            dy * tiles_to_radial,
            static_rel_vx,
            static_rel_vy,
        ))
    });
    for b in dyn_boxes {
        let cx = 0.0_f32.clamp(b.min_x, b.max_x);
        let cy = 0.0_f32.clamp(b.min_y, b.max_y);
        let d = libm::hypotf(cx, cy);
        if d <= DISTANCE_SCALE && best_nearest.is_none_or(|(prev_d, ..)| d < prev_d) {
            best_nearest = Some((d, cx, cy, b.rel_vx, b.rel_vy));
        }
    }
    out.geometry.nearest = match best_nearest {
        Some((d, cx, cy, rvx, rvy)) => [
            1.0,
            d * inv_range_bl,
            cx * inv_range_bl,
            cy * inv_range_bl,
            rvx,
            rvy,
        ],
        None => [0.0; 6],
    };
    out.geometry.nearest_source = None;
    validate_finite(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Exact pre-optimization `libm` + full-grid-bounds reference for polar cell
    /// occupancy, used to assert bit-identical output across adversarial grids.
    fn reference_polar_cells(
        self_state: &NesSelfState,
        grid: &TileGrid,
        dynamic_solids: &[SolidBox],
    ) -> Vec<[f32; 2]> {
        let mut scratch = CreatureObservation::default();
        let (inv_radial_unit, radial_unit, _) =
            encode_self_and_objects(self_state, &[], &mut scratch).unwrap();
        let tbl = lookup();
        let tile_size = grid.tile_size;
        let inv_tile = 1.0 / tile_size;
        let radial_in_tiles = radial_unit * inv_tile;
        let tiles_to_radial = tile_size * inv_radial_unit;
        let gx0 = (self_state.origin.x - grid.origin_x) * inv_tile;
        let gy0 = (self_state.origin.y - grid.origin_y) * inv_tile;
        let cols_f = grid.cols as f32;
        let rows_f = grid.rows as f32;
        let max_col = grid.cols - 1;
        let max_row = grid.rows - 1;

        let mut dyn_boxes = Vec::new();
        for b in dynamic_solids.iter().take(MAX_DYNAMIC_BOXES) {
            let min_x = (b.min_x - self_state.origin.x) * inv_radial_unit;
            let max_x = (b.max_x - self_state.origin.x) * inv_radial_unit;
            let min_y = (b.min_y - self_state.origin.y) * inv_radial_unit;
            let max_y = (b.max_y - self_state.origin.y) * inv_radial_unit;
            let cx = 0.0_f32.clamp(min_x, max_x);
            let cy = 0.0_f32.clamp(min_y, max_y);
            let min_r = libm::hypotf(cx, cy);
            if min_r > DISTANCE_SCALE {
                continue;
            }
            let max_r = libm::hypotf(min_x.abs().max(max_x.abs()), min_y.abs().max(max_y.abs()));
            dyn_boxes.push(LocalBox {
                min_x,
                min_y,
                max_x,
                max_y,
                min_r,
                max_r,
                rel_vx: 0.0,
                rel_vy: 0.0,
            });
        }

        let g_min_x_bl = -gx0 * tiles_to_radial;
        let g_max_x_bl = (cols_f - gx0) * tiles_to_radial;
        let g_min_y_bl = -gy0 * tiles_to_radial;
        let g_max_y_bl = (rows_f - gy0) * tiles_to_radial;
        let grid_max_r_bl = libm::hypotf(
            g_min_x_bl.abs().max(g_max_x_bl.abs()),
            g_min_y_bl.abs().max(g_max_y_bl.abs()),
        );
        let mut all_max_r_bl = grid_max_r_bl;
        for b in &dyn_boxes {
            all_max_r_bl = all_max_r_bl.max(b.max_r);
        }

        let mut cells = vec![[0.0; 2]; CELLS];
        for (band_idx, br) in tbl.bands.iter().enumerate() {
            let cell_base = band_idx * SECTORS;
            let row = &mut cells[cell_base..cell_base + SECTORS];
            if br.min_r > all_max_r_bl {
                row.fill([0.0; 2]);
                continue;
            }
            let mut dyn_band_idx = Vec::new();
            let mut d_min_x = f32::INFINITY;
            let mut d_min_y = f32::INFINITY;
            let mut d_max_x = f32::NEG_INFINITY;
            let mut d_max_y = f32::NEG_INFINITY;
            for (i, b) in dyn_boxes.iter().enumerate() {
                if b.max_r >= br.min_r && b.min_r <= br.max_r {
                    dyn_band_idx.push(i);
                    d_min_x = d_min_x.min(b.min_x);
                    d_min_y = d_min_y.min(b.min_y);
                    d_max_x = d_max_x.max(b.max_x);
                    d_max_y = d_max_y.max(b.max_y);
                }
            }
            let grid_in_band = br.min_r <= grid_max_r_bl;
            let sub_base = cell_base * 4;
            for (sector, dst) in row.iter_mut().enumerate() {
                let ca = tbl.cell_aabbs[cell_base + sector];
                let cell_hits_grid = grid_in_band
                    && !(ca.max_x < g_min_x_bl
                        || ca.min_x > g_max_x_bl
                        || ca.max_y < g_min_y_bl
                        || ca.min_y > g_max_y_bl);
                let cell_hits_dyn = !dyn_band_idx.is_empty()
                    && !(ca.max_x < d_min_x
                        || ca.min_x > d_max_x
                        || ca.max_y < d_min_y
                        || ca.min_y > d_max_y);
                if !cell_hits_grid && !cell_hits_dyn {
                    *dst = [0.0; 2];
                    continue;
                }
                let mut pts = 0_u32;
                let mut ovl = 0_u32;
                let base = sub_base + sector * 4;
                for sub in 0..4 {
                    let sc = tbl.subcells[base + sub];
                    let mut hit_pt = false;
                    let mut hit_ovl = false;
                    if cell_hits_grid {
                        let x0 = gx0 + sc.min_x * radial_in_tiles;
                        let x1 = gx0 + sc.max_x * radial_in_tiles;
                        let y0 = gy0 + sc.min_y * radial_in_tiles;
                        let y1 = gy0 + sc.max_y * radial_in_tiles;
                        if x1 >= 0.0 && x0 <= cols_f && y1 >= 0.0 && y0 <= rows_f {
                            let c0 = if x0 <= 0.0 {
                                0
                            } else {
                                (libm::ceilf(x0) as i32 - 1).clamp(0, max_col as i32) as usize
                            };
                            let c1 = (libm::floorf(x1) as i32).clamp(0, max_col as i32) as usize;
                            let r0 = if y0 <= 0.0 {
                                0
                            } else {
                                (libm::ceilf(y0) as i32 - 1).clamp(0, max_row as i32) as usize
                            };
                            let r1 = (libm::floorf(y1) as i32).clamp(0, max_row as i32) as usize;
                            let span = c1 - c0 + 1;
                            let col_mask: u64 = if span >= 64 {
                                u64::MAX
                            } else {
                                ((1_u64 << span) - 1) << c0
                            };
                            if grid.solid_rows[r0..=r1]
                                .iter()
                                .any(|&row_mask| (row_mask & col_mask) != 0)
                            {
                                hit_ovl = true;
                                let px = gx0 + sc.dx * radial_in_tiles;
                                let py = gy0 + sc.dy * radial_in_tiles;
                                if px >= 0.0 && px <= cols_f && py >= 0.0 && py <= rows_f {
                                    let pc0 = if px <= 0.0 {
                                        0
                                    } else {
                                        (libm::ceilf(px) as i32 - 1).clamp(0, max_col as i32)
                                            as usize
                                    };
                                    let pc1 =
                                        (libm::floorf(px) as i32).clamp(0, max_col as i32) as usize;
                                    let pr0 = if py <= 0.0 {
                                        0
                                    } else {
                                        (libm::ceilf(py) as i32 - 1).clamp(0, max_row as i32)
                                            as usize
                                    };
                                    let pr1 =
                                        (libm::floorf(py) as i32).clamp(0, max_row as i32) as usize;
                                    let pt_mask = ((1_u64 << (pc1 - pc0 + 1)) - 1) << pc0;
                                    if grid.solid_rows[pr0..=pr1]
                                        .iter()
                                        .any(|&row_mask| (row_mask & pt_mask) != 0)
                                    {
                                        hit_pt = true;
                                    }
                                }
                            }
                        }
                    }
                    if !hit_pt && cell_hits_dyn {
                        for &bi in &dyn_band_idx {
                            let b = &dyn_boxes[bi];
                            if !(sc.max_x < b.min_x
                                || sc.min_x > b.max_x
                                || sc.max_y < b.min_y
                                || sc.min_y > b.max_y)
                            {
                                hit_ovl = true;
                                if sc.dx >= b.min_x
                                    && sc.dx <= b.max_x
                                    && sc.dy >= b.min_y
                                    && sc.dy <= b.max_y
                                {
                                    hit_pt = true;
                                    break;
                                }
                            }
                        }
                    }
                    pts += u32::from(hit_pt);
                    ovl += u32::from(hit_ovl);
                }
                *dst = [pts as f32 * 0.25, ovl as f32 * 0.25];
            }
        }
        cells
    }

    #[test]
    fn tile_grid_polar_matches_unoptimized_reference_on_boundary_grids() {
        // Deterministic SplitMix64 suite covering 4,000 deliberately
        // boundary-heavy synthetic grids: empty grids, single isolated
        // interior/edge tiles, 45° corners, sparse islands, SMB-like rooms,
        // exact tile-edge player positions, ±1e-6 jitter, exterior player
        // positions, dynamic boxes, and varied `tile_size / sensor_range` scales.
        let mut rng = 0x5EED_CAFE_1315_u64;
        let mut next_u64 = || {
            rng = rng.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = rng;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        };
        let mut out = CreatureObservation::default();
        let tile_sizes = [16.0_f32, 8.0, 12.0, 2.0, 32.0];
        let sensor_ranges = [NES_SENSOR_RANGE_PX, 0.0, 128.0, 512.0];
        let body_lengths = [16.0_f32, 24.0, 32.0, 10.0];

        for case in 0..4_000usize {
            let cols = match case % 5 {
                0 => 16,
                1 => 17,
                2 => 1,
                3 => 32,
                _ => 6 + (next_u64() % 24) as usize,
            };
            let rows = match (case / 5) % 4 {
                0 => 13,
                1 => 1,
                2 => 15,
                _ => 2 + (next_u64() % (MAX_TILE_GRID_ROWS as u64 - 2)) as usize,
            };
            let tile_size = tile_sizes[case % tile_sizes.len()];
            let sensor_range = sensor_ranges[(case / 3) % sensor_ranges.len()];
            let body_length = body_lengths[(case / 7) % body_lengths.len()];
            let origin_x = ((next_u64() % 5) as f32 - 2.0) * tile_size;
            let origin_y = ((next_u64() % 5) as f32 - 2.0) * tile_size;

            let mut solid_rows = [0_u64; MAX_TILE_GRID_ROWS];
            let col_mask = if cols >= 64 {
                u64::MAX
            } else {
                (1_u64 << cols) - 1
            };
            match case % 6 {
                0 => {}
                1 => {
                    let r = (next_u64() as usize) % rows;
                    let c = (next_u64() as usize) % cols;
                    solid_rows[r] = 1_u64 << c;
                }
                2 => {
                    let r0 = (next_u64() as usize) % rows;
                    let c0 = (next_u64() as usize) % cols;
                    solid_rows[r0] |= 1_u64 << c0;
                    let r1 = (next_u64() as usize) % rows;
                    let c1 = (next_u64() as usize) % cols;
                    solid_rows[r1] |= 1_u64 << c1;
                }
                3 => {
                    let r0 = (next_u64() as usize) % rows;
                    let r1 = (r0 + (next_u64() as usize % 3)).min(rows - 1);
                    let c0 = (next_u64() as usize) % cols;
                    let c1 = (c0 + (next_u64() as usize % 4)).min(cols - 1);
                    let mask = ((1_u64 << (c1 - c0 + 1)) - 1) << c0;
                    for slot in &mut solid_rows[r0..=r1] {
                        *slot = mask;
                    }
                }
                4 => {
                    solid_rows[0] = col_mask;
                    if rows > 1 {
                        solid_rows[1] = col_mask & next_u64();
                    }
                    let mid = (next_u64() as usize) % rows;
                    solid_rows[mid] |= (next_u64() & next_u64()) & col_mask;
                }
                _ => {
                    for slot in &mut solid_rows[..rows] {
                        *slot = next_u64() & col_mask;
                    }
                }
            }

            let frac_x = match case % 4 {
                0 => (next_u64() % (cols as u64 + 1)) as f32,
                1 => {
                    let base = (next_u64() % (cols as u64 + 1)) as f32;
                    base + if (next_u64() & 1) == 0 { 1e-6 } else { -1e-6 }
                }
                2 => -2.5 + ((next_u64() % 1000) as f32 / 1000.0) * (cols as f32 + 5.0),
                _ => ((next_u64() % 1000) as f32 / 1000.0) * cols as f32,
            };
            let frac_y = match (case / 4) % 4 {
                0 => (next_u64() % (rows as u64 + 1)) as f32,
                1 => {
                    let base = (next_u64() % (rows as u64 + 1)) as f32;
                    base + if (next_u64() & 1) == 0 { 1e-6 } else { -1e-6 }
                }
                2 => -2.5 + ((next_u64() % 1000) as f32 / 1000.0) * (rows as f32 + 5.0),
                _ => ((next_u64() % 1000) as f32 / 1000.0) * rows as f32,
            };
            let origin = Vec2::new(origin_x + frac_x * tile_size, origin_y + frac_y * tile_size);

            let grid = TileGrid {
                origin_x,
                origin_y,
                tile_size,
                cols,
                rows,
                solid_rows,
            };
            let dyn_solids = if case % 9 == 0 {
                vec![SolidBox {
                    min_x: origin.x + tile_size * 1.25,
                    min_y: origin.y - tile_size * 0.5,
                    max_x: origin.x + tile_size * 3.0,
                    max_y: origin.y + tile_size * 0.5,
                    vx: 0.0,
                    vy: 0.0,
                }]
            } else {
                Vec::new()
            };
            let self_state = NesSelfState {
                origin,
                velocity: Vec2::ZERO,
                goal: Vec2::new(origin_x + tile_size * cols as f32, origin_y),
                goal_velocity: Vec2::ZERO,
                gravity: Vec2::new(0.0, -900.0),
                remaining_seconds: 20.0,
                health_fraction: 1.0,
                grounded: true,
                energy_fraction: 1.0,
                body_length,
                sensor_range,
                width: 12.0,
                height: 16.0,
                top_speed: 150.0,
                jump_height: 64.0,
                can_run: true,
                can_dive: true,
                prev_controls: CreatureControls::default(),
            };

            let expected = reference_polar_cells(&self_state, &grid, &dyn_solids);
            encode_tile_grid_with_boxes_observation(&self_state, &grid, &dyn_solids, &[], &mut out)
                .unwrap();
            for (idx, (&got, &want)) in out.geometry.cells.iter().zip(expected.iter()).enumerate() {
                assert_eq!(
                    [got[0].to_bits(), got[1].to_bits()],
                    [want[0].to_bits(), want[1].to_bits()],
                    "case={case} cell={idx} (cols={cols} rows={rows} tile={tile_size} range={sensor_range} bl={body_length} pos={origin:?}): got {got:?} != ref {want:?}"
                );
            }
        }
    }
}
