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
    CreatureObservation, DISTANCE_SCALE, OBJECT_CAPACITY, ObjectKind, SPEED_SCALE, TIME_SCALE,
};
use std::{f32::consts::TAU, sync::OnceLock};

const SECTORS: usize = 64;
const BANDS: usize = BAND_EDGES_BODY_LENGTHS.len() - 1;
const CELLS: usize = BANDS * SECTORS;
const ANGULAR_SAMPLES: usize = 2;
const RADIAL_SAMPLES: usize = 2;
const RAYS: usize = SECTORS * ANGULAR_SAMPLES;
const OBJECT_MOTION_START: usize = 1 + ObjectKind::ClockExit as usize;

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
    half_ext: f32,
}

#[derive(Clone, Copy)]
struct BandRange {
    min_r: f32,
    max_r: f32,
}

struct PolarLookup {
    ray_inv: [(f32, f32); RAYS],
    bands: [BandRange; BANDS],
    /// Indexed as `((band * SECTORS + sector) * 4) + sub`.
    subcells: Vec<SubcellSpec>,
}

fn lookup() -> &'static PolarLookup {
    static TABLE: OnceLock<PolarLookup> = OnceLock::new();
    TABLE.get_or_init(|| {
        let delta = TAU / RAYS as f32;
        let half = delta * 0.5;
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
        let mut subcells = Vec::with_capacity(CELLS * ANGULAR_SAMPLES * RADIAL_SAMPLES);
        for (band_idx, edge) in BAND_EDGES_BODY_LENGTHS.windows(2).enumerate() {
            let b0 = f64::from(edge[0]);
            let b1 = f64::from(edge[1]);
            let radius = |frac: f64| (b0 * b0 + frac * (b1 * b1 - b0 * b0)).sqrt() as f32;
            let mut max_r = edge[1];
            let mut min_r = edge[0];
            for sector in 0..SECTORS {
                for r in 0..RADIAL_SAMPLES {
                    let inner = radius(r as f64 / RADIAL_SAMPLES as f64);
                    let outer = radius((r + 1) as f64 / RADIAL_SAMPLES as f64);
                    let middle = radius((r as f64 + 0.5) / RADIAL_SAMPLES as f64);
                    // Half-extent covering both radial thickness and angular arc width.
                    let half_ext = ((outer - inner) * 0.5).max(middle * half);
                    min_r = min_r.min((inner - half_ext).max(0.0));
                    max_r = max_r.max(outer + half_ext);
                    for a in 0..ANGULAR_SAMPLES {
                        let (cx, cy) = ray_dir[sector * ANGULAR_SAMPLES + a];
                        subcells.push(SubcellSpec {
                            dx: cx * middle,
                            dy: cy * middle,
                            half_ext,
                        });
                    }
                }
            }
            bands[band_idx] = BandRange { min_r, max_r };
        }
        PolarLookup {
            ray_inv,
            bands,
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

/// Populates `out` with a complete `creature_polar_v2` observation.
pub fn encode_observation(
    self_state: &NesSelfState,
    solids: &[SolidBox],
    objects: &[NesObject],
    out: &mut CreatureObservation,
) -> Result<(), &'static str> {
    let bl = self_state.body_length;
    if !bl.is_finite() || bl <= 0.0 {
        return Err("invalid NES body length");
    }
    let inv_bl = 1.0 / bl;
    let dist_scale = DISTANCE_SCALE * bl;
    let inv_dist_scale = 1.0 / dist_scale;
    let inv_speed_scale = 1.0 / (SPEED_SCALE * bl);
    let inv_accel_scale = 1.0 / (ACCELERATION_SCALE * bl);

    // 1. Self & goal vector (31 features matching CREATURE_SELF_FEATURES).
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
    // com_offset (8,9), spin (10) = 0
    self_goal[11] = gravity.x;
    self_goal[12] = gravity.y;
    // control_frame_velocity (13,14), control_frame_spin (15) = 0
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

    // 2. Transform and range-cull solid AABBs into local body-length coordinates.
    let cull_r = DISTANCE_SCALE + 2.0;
    let mut local_boxes: Vec<LocalBox> = Vec::with_capacity(solids.len());
    for s in solids {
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
        local_boxes.push(LocalBox {
            min_x,
            min_y,
            max_x,
            max_y,
            min_r,
            max_r,
            rel_vx: (s.vx - self_state.velocity.x) * inv_speed_scale,
            rel_vy: (s.vy - self_state.velocity.y) * inv_speed_scale,
        });
    }

    let tbl = lookup();

    // 3. Polar cells (23 × 64): point occupancy + conservative overlap coverage.
    if out.geometry.cells.len() != CELLS {
        out.geometry.cells.resize(CELLS, [0.0; 2]);
    }
    let mut band_boxes: Vec<&LocalBox> = Vec::with_capacity(local_boxes.len());
    for (band_idx, br) in tbl.bands.iter().enumerate() {
        band_boxes.clear();
        for b in &local_boxes {
            if b.max_r >= br.min_r && b.min_r <= br.max_r {
                band_boxes.push(b);
            }
        }
        let row = &mut out.geometry.cells[band_idx * SECTORS..(band_idx + 1) * SECTORS];
        if band_boxes.is_empty() {
            row.fill([0.0; 2]);
            continue;
        }
        let sub_base = band_idx * SECTORS * 4;
        for (sector, dst) in row.iter_mut().enumerate() {
            let mut pts = 0_u32;
            let mut ovl = 0_u32;
            let base = sub_base + sector * 4;
            for sub in 0..4 {
                let sc = tbl.subcells[base + sub];
                let mut hit_pt = false;
                let mut hit_ovl = false;
                for b in &band_boxes {
                    if sc.dx >= b.min_x - sc.half_ext
                        && sc.dx <= b.max_x + sc.half_ext
                        && sc.dy >= b.min_y - sc.half_ext
                        && sc.dy <= b.max_y + sc.half_ext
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

    // 4. Depth rays (128): exact first slab hit up to DISTANCE_SCALE body lengths.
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
        for b in &local_boxes {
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

    // 5. Nearest solid point within sensor range.
    let mut best_nearest: Option<(f32, f32, f32, f32, f32)> = None;
    for b in &local_boxes {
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

    // 6. Ego-centric object list (up to 32 rows, prioritizing non-OtherSolid landmarks first).
    let mut ranked: Vec<(usize, f32)> = objects
        .iter()
        .enumerate()
        .map(|(idx, obj)| {
            let clearance = (obj.position - self_state.origin).length() - obj.radius;
            (idx, clearance)
        })
        .collect();
    ranked.sort_by(|&(ia, ca), &(ib, cb)| {
        (objects[ia].kind == ObjectKind::OtherSolid)
            .cmp(&(objects[ib].kind == ObjectKind::OtherSolid))
            .then_with(|| ca.total_cmp(&cb))
            .then_with(|| ia.cmp(&ib))
    });

    out.objects = [[0.0; CREATURE_OBJECT_WIDTH]; OBJECT_CAPACITY];
    out.object_sources = [None; OBJECT_CAPACITY];
    for (slot, (idx, _)) in ranked.into_iter().take(OBJECT_CAPACITY).enumerate() {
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
            0.0, // sin(angle)
            1.0, // cos(angle)
            0.0, // angular_velocity
            obj.radius * inv_dist_scale,
            obj.hazard_radius * inv_dist_scale,
            f32::from(obj.hazard_enabled),
            f32::from(obj.active_frame),
        ]);
    }
    out.self_goal = self_goal;

    if !(all_finite(&out.self_goal)
        && all_finite(out.geometry.cells.as_flattened())
        && all_finite(out.geometry.rays.as_flattened())
        && all_finite(&out.geometry.nearest)
        && all_finite(out.objects.as_flattened()))
    {
        return Err("non-finite NES creature observation");
    }
    Ok(())
}
