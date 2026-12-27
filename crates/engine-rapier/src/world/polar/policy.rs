//! Polar inputs measured in body lengths and seconds, in the observing actor's frame.
use super::*;

mod creature;
pub use creature::{
    BUBBLE_BOBBLE_EXTRA_FEATURES, CONTRA_EXTRA_FEATURES, CREATURE_OBJECT_WIDTH,
    CREATURE_SELF_FEATURES, CROW_EXTRA_FEATURES, CreatureBody, CreatureContext, CreatureLandmark,
    CreatureObservation, LIFE_FORCE_EXTRA_FEATURES, SHIP_EXTRA_FEATURES, SMB2_EXTRA_FEATURES,
    SMB3_EXTRA_FEATURES, SPACELING_EXTRA_FEATURES, TANK_EXTRA_FEATURES,
};

pub const BAND_EDGES_BODY_LENGTHS: [f32; 24] = [
    0., 0.25, 0.5, 0.75, 1., 1.375, 1.75, 2.25, 2.875, 3.625, 4.5, 5.5, 6.75, 8.25, 10., 12.,
    14.25, 16.75, 19.5, 22.5, 25.75, 29.25, 33.25, 37.5,
];
/// Local distance, speed and acceleration scales in body lengths and seconds.
pub const DISTANCE_SCALE: f32 = BAND_EDGES_BODY_LENGTHS[23];
pub const SPEED_SCALE: f32 = 8.75;
pub const ACCELERATION_SCALE: f32 = 5.625;
pub const SPIN_SCALE: f32 = 1.8;
pub const TIME_SCALE: f32 = 30.;
pub const OBJECT_CAPACITY: usize = 32;

/// Columns 1 through 4 also occur in the saved flight schema. New kinds
/// extend the creature vocabulary after them. Column zero is presence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum ObjectKind {
    Planet = 1,
    Sun,
    EnclosingEdge,
    OtherSolid,
    ClockEntrance,
    ClockExit,
}

impl PolarConfig {
    pub fn body_relative(body_length: f32) -> Self {
        Self {
            sectors: 64,
            radial_edges: BAND_EDGES_BODY_LENGTHS
                .iter()
                .map(|edge| edge * body_length)
                .collect(),
            angular_samples: 2,
            radial_samples: 2,
        }
    }
}

impl PolarSensor {
    /// Prepare once per body size. The conservative overlap margin scales with
    /// the geometry, too. At an eight-unit hull it is the original 0.001.
    pub fn for_body_length(body_length: f32) -> Result<Self, &'static str> {
        Self::with_margin(
            PolarConfig::body_relative(body_length),
            body_length * 0.000125,
        )
    }

    /// Returns a cached, immutable `Arc<PolarSensor>` for `body_length`,
    /// avoiding repeated construction of 5,888 convex hull subcells across
    /// training episodes of the same body size.
    pub fn shared_for_body_length(body_length: f32) -> Result<std::sync::Arc<Self>, &'static str> {
        use std::{
            cell::RefCell,
            sync::{Arc, Mutex, OnceLock},
        };

        if !body_length.is_finite() || body_length <= 0.0 {
            return Err("invalid or excessive polar configuration");
        }
        let key = body_length.to_bits();
        thread_local! {
            static LOCAL: RefCell<Option<(u32, Arc<PolarSensor>)>> = const { RefCell::new(None) };
        }
        if let Some(hit) = LOCAL.with(|slot| {
            slot.borrow()
                .as_ref()
                .filter(|(k, _)| *k == key)
                .map(|(_, sensor)| Arc::clone(sensor))
        }) {
            return Ok(hit);
        }

        type SensorCache = Vec<(u32, Arc<PolarSensor>)>;
        const MAX_CACHED: usize = 16;
        static GLOBAL: OnceLock<Mutex<SensorCache>> = OnceLock::new();
        let cache = GLOBAL.get_or_init(|| Mutex::new(Vec::new()));
        if let Some(hit) = cache
            .lock()
            .unwrap()
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, sensor)| Arc::clone(sensor))
        {
            LOCAL.with(|slot| *slot.borrow_mut() = Some((key, Arc::clone(&hit))));
            return Ok(hit);
        }

        let built = Arc::new(Self::for_body_length(body_length)?);
        let shared = {
            let mut guard = cache.lock().unwrap();
            if let Some((_, existing)) = guard.iter().find(|(k, _)| *k == key) {
                Arc::clone(existing)
            } else {
                if guard.len() >= MAX_CACHED {
                    guard.remove(0);
                }
                guard.push((key, Arc::clone(&built)));
                built
            }
        };
        LOCAL.with(|slot| *slot.borrow_mut() = Some((key, Arc::clone(&shared))));
        Ok(shared)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Observer {
    pub origin: Vec2,
    pub origin_velocity: Vec2,
    /// Rotation taking local +x to world space.
    pub angle: f32,
    pub body_length: f32,
}

impl Observer {
    pub fn upright_angle(gravity: Vec2) -> f32 {
        if gravity == Vec2::ZERO {
            0.0
        } else {
            libm::atan2f(gravity.x, -gravity.y)
        }
    }

    #[inline]
    pub fn local(self, vector: Vec2) -> Vec2 {
        if self.angle == 0.0 {
            vector
        } else {
            vector.rotate_radians(-self.angle)
        }
    }

    pub fn displacement(self, delta: Vec2) -> Vec2 {
        self.local(delta) / (DISTANCE_SCALE * self.body_length)
    }

    pub fn speed(self, velocity: Vec2) -> Vec2 {
        self.local(velocity) / (SPEED_SCALE * self.body_length)
    }

    pub fn motion_inputs(self, motion: PolicyMotion) -> [f32; 16] {
        let goal = self.displacement(motion.goal - motion.center);
        let approach = self.speed(motion.goal_velocity - motion.center_velocity);
        let velocity = self.speed(motion.center_velocity);
        let origin_velocity = self.speed(self.origin_velocity);
        let offset = self.displacement(motion.center - self.origin);
        let gravity = self.local(motion.gravity) / (ACCELERATION_SCALE * self.body_length);
        let frame_velocity = self.speed(motion.frame_velocity);
        [
            goal.x,
            goal.y,
            approach.x,
            approach.y,
            velocity.x,
            velocity.y,
            origin_velocity.x,
            origin_velocity.y,
            offset.x,
            offset.y,
            motion.spin / SPIN_SCALE,
            gravity.x,
            gravity.y,
            frame_velocity.x,
            frame_velocity.y,
            motion.frame_spin / SPIN_SCALE,
        ]
    }

    pub fn object_inputs(
        self,
        world: &PhysicsWorld,
        record: BodyMotionRecord,
        extent: ObjectExtent,
    ) -> Result<[f32; 11], &'static str> {
        let is_fixed = world.body_kind(record.id) == Some(BodyKind::Fixed);
        self.object_inputs_with_kind(world, record, is_fixed, extent)
    }

    pub(super) fn object_inputs_with_kind(
        self,
        world: &PhysicsWorld,
        record: BodyMotionRecord,
        is_fixed: bool,
        extent: ObjectExtent,
    ) -> Result<[f32; 11], &'static str> {
        let motion = record.motion;
        let position = self.local(motion.position - self.origin) / extent.distance_scale;
        let velocity = if is_fixed {
            Vec2::ZERO
        } else {
            world
                .velocity_at_point(record.id, motion.position)
                .ok_or("missing object origin velocity")?
        };
        let velocity = self.speed(velocity - self.origin_velocity);
        let angle = motion.angle - self.angle;
        let (sin_a, cos_a) = if angle == 0.0 {
            (0.0, 1.0)
        } else {
            libm::sincosf(angle)
        };
        Ok([
            position.x,
            position.y,
            velocity.x,
            velocity.y,
            sin_a,
            cos_a,
            motion.angular_velocity / SPIN_SCALE,
            extent.radius / extent.distance_scale,
            extent.hazard_radius / extent.distance_scale,
            f32::from(extent.hazard_enabled),
            f32::from(extent.active_frame),
        ])
    }

    pub fn observe(
        self,
        world: &PhysicsWorld,
        sensor: &PolarSensor,
        filter: PolarFilter<'_>,
    ) -> Result<PolicyGeometry, &'static str> {
        let mut out = PolicyGeometry::default();
        self.observe_into(world, sensor, filter, &mut out)?;
        Ok(out)
    }

    pub fn observe_into(
        self,
        world: &PhysicsWorld,
        sensor: &PolarSensor,
        filter: PolarFilter<'_>,
        out: &mut PolicyGeometry,
    ) -> Result<(), &'static str> {
        if !finite_vec2(self.origin_velocity) || !sensor.matches_body_length(self.body_length) {
            return Err("incompatible observer or polar sensor scale");
        }
        sensor.observe_policy_into(world, self, filter, out)
    }
}

/// World-space facts at one completed step. Frame motion is the motion of
/// the support or control frame at the actor, including its angular velocity.
pub struct PolicyMotion {
    pub center: Vec2,
    pub center_velocity: Vec2,
    pub spin: f32,
    pub gravity: Vec2,
    pub frame_velocity: Vec2,
    pub frame_spin: f32,
    pub goal: Vec2,
    pub goal_velocity: Vec2,
}

pub struct ObjectExtent {
    /// The legacy flight export uses the world radius for object positions
    /// and extents. Creatures use the same scale as their local geometry.
    pub distance_scale: f32,
    pub radius: f32,
    pub hazard_radius: f32,
    pub hazard_enabled: bool,
    pub active_frame: bool,
}

/// Total cells in the canonical 23-band × 64-sector polar grid.
pub const POLAR_CELL_COUNT: usize = (BAND_EDGES_BODY_LENGTHS.len() - 1) * 64;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PolicyGeometry {
    pub cells: Vec<[f32; 2]>,
    /// Optional 23×64 polar hazard occupancy channel (`[0.0, 1.0]`, empty when
    /// no active spatial hazards are present). Kept separate from `cells` so
    /// Rapier solid geometry and legacy `learned_flight` stay unchanged.
    pub hazard_cells: Vec<f32>,
    pub rays: Vec<[f32; 4]>,
    pub nearest: [f32; 6],
    /// Source identities for replay diagnostics, outside the network inputs.
    pub ray_sources: Vec<Option<ColliderId>>,
    pub nearest_source: Option<ColliderId>,
}

#[derive(Clone, Copy)]
struct HazardAngleSlice {
    a0: f32,
    a1: f32,
    c0: f32,
    s0: f32,
    c1: f32,
    s1: f32,
}

struct HazardPolarTable {
    band_edges_norm: [f32; BAND_EDGES_BODY_LENGTHS.len()],
    /// Equal-area `(inner, outer)` normalized radii for each `(band, radial_sub)`.
    sub_radii: [[(f32, f32); 2]; BAND_EDGES_BODY_LENGTHS.len() - 1],
    /// Exact angular bounds and unit edge rays for all 128 angular subcells.
    sub_angles: [HazardAngleSlice; 128],
}

fn hazard_polar_table() -> &'static HazardPolarTable {
    static TABLE: std::sync::OnceLock<HazardPolarTable> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let inv_scale = 1.0 / DISTANCE_SCALE;
        let band_edges_norm = std::array::from_fn(|i| BAND_EDGES_BODY_LENGTHS[i] * inv_scale);
        let sub_radii = std::array::from_fn(|b| {
            let e0 = f64::from(band_edges_norm[b]);
            let e1 = f64::from(band_edges_norm[b + 1]);
            let mid = libm::sqrt(e0 * e0 + 0.5 * (e1 * e1 - e0 * e0)) as f32;
            [(band_edges_norm[b], mid), (mid, band_edges_norm[b + 1])]
        });
        let sub_angle = TAU / 128.0;
        let sub_angles = std::array::from_fn(|ang_idx| {
            let a0 = ang_idx as f32 * sub_angle;
            let a1 = (ang_idx + 1) as f32 * sub_angle;
            let (s0, c0) = libm::sincosf(a0);
            let (s1, c1) = libm::sincosf(a1);
            HazardAngleSlice {
                a0,
                a1,
                c0,
                s0,
                c1,
                s1,
            }
        });
        HazardPolarTable {
            band_edges_norm,
            sub_radii,
            sub_angles,
        }
    })
}

/// Exact squared distance from point `(hx, hy)` (with radius `hd` and bearing
/// `ang` in `[0, TAU)`) to the annular wedge `[inner, outer] × [a0, a1]`.
#[inline]
fn point_to_annular_wedge_dist_sq(
    hx: f32,
    hy: f32,
    hd: f32,
    ang: f32,
    inner: f32,
    outer: f32,
    slice: HazardAngleSlice,
) -> f32 {
    if ang >= slice.a0 && ang <= slice.a1 {
        let rc = hd.clamp(inner, outer);
        let dr = hd - rc;
        return dr * dr;
    }
    let p0 = (hx * slice.c0 + hy * slice.s0).clamp(inner, outer);
    let dx0 = hx - p0 * slice.c0;
    let dy0 = hy - p0 * slice.s0;
    let d0 = dx0 * dx0 + dy0 * dy0;
    let p1 = (hx * slice.c1 + hy * slice.s1).clamp(inner, outer);
    let dx1 = hx - p1 * slice.c1;
    let dy1 = hy - p1 * slice.s1;
    let d1 = dx1 * dx1 + dy1 * dy1;
    d0.min(d1)
}

/// Rasterizes ego-centric hazard disks `(rel_x, rel_y, radius)` normalized by
/// the active polar sensor horizon (`[0.0, 1.0]` radial range) into the 23×64
/// `hazard_cells` channel (`[0.0, 1.0]` exact fraction of overlapping
/// equal-area annular subcells). Clears `out` when no hazard intersects the
/// sensor disk.
pub fn stamp_polar_hazards(hazards: impl IntoIterator<Item = (f32, f32, f32)>, out: &mut Vec<f32>) {
    const SECTORS: usize = 64;
    const BANDS: usize = BAND_EDGES_BODY_LENGTHS.len() - 1;
    const SECTOR_STEP: f32 = TAU / SECTORS as f32;
    let tbl = hazard_polar_table();
    let mut masks = [0_u8; POLAR_CELL_COUNT];
    let mut any_hit = false;

    for (hx, hy, hr) in hazards {
        if !hx.is_finite() || !hy.is_finite() || !hr.is_finite() || hr < 0.0 {
            continue;
        }
        let hd = libm::hypotf(hx, hy);
        if hd - hr > 1.0 {
            continue;
        }
        let r_lo = (hd - hr).max(0.0);
        let r_hi = (hd + hr).min(1.0);
        let band_lo = tbl.band_edges_norm[1..]
            .partition_point(|&outer| outer < r_lo)
            .min(BANDS - 1);
        let band_hi = tbl.band_edges_norm[..BANDS]
            .partition_point(|&inner| inner <= r_hi)
            .saturating_sub(1)
            .min(BANDS - 1);
        if band_lo > band_hi {
            continue;
        }
        let hr_sq = hr * hr;
        let full_circle = hd <= hr + 1.0e-5;
        let mut center_ang = libm::atan2f(hy, hx);
        if center_ang < 0.0 {
            center_ang += TAU;
        }
        if center_ang >= TAU {
            center_ang = 0.0;
        }
        let (sec_start, sec_count) = if full_circle {
            (0_usize, SECTORS)
        } else {
            let half_span = libm::asinf((hr / hd).min(1.0)) + SECTOR_STEP;
            let lo = libm::floorf((center_ang - half_span) / SECTOR_STEP) as i32;
            let hi = libm::floorf((center_ang + half_span) / SECTOR_STEP) as i32;
            let span = (hi - lo + 1).clamp(1, SECTORS as i32) as usize;
            (lo.rem_euclid(SECTORS as i32) as usize, span)
        };

        for band in band_lo..=band_hi {
            let row_base = band * SECTORS;
            let radii = tbl.sub_radii[band];
            for offset in 0..sec_count {
                let sector = (sec_start + offset) & (SECTORS - 1);
                let cell = row_base + sector;
                let mut mask = masks[cell];
                if mask == 0x0f {
                    continue;
                }
                for r_sub in 0..2 {
                    let (inner, outer) = radii[r_sub];
                    if hd + hr < inner || hd - hr > outer {
                        continue;
                    }
                    for a_sub in 0..2 {
                        let sub = r_sub * 2 + a_sub;
                        if (mask & (1 << sub)) != 0 {
                            continue;
                        }
                        let slice = tbl.sub_angles[sector * 2 + a_sub];
                        if point_to_annular_wedge_dist_sq(
                            hx, hy, hd, center_ang, inner, outer, slice,
                        ) <= hr_sq
                        {
                            mask |= 1 << sub;
                            any_hit = true;
                        }
                    }
                }
                masks[cell] = mask;
            }
        }
    }

    if any_hit {
        out.resize(POLAR_CELL_COUNT, 0.0);
        for (dst, &mask) in out.iter_mut().zip(&masks) {
            *dst = mask.count_ones() as f32 * 0.25;
        }
    } else {
        out.clear();
    }
}

/// Stamps all active hazard rows (`present > 0.5 && hazard_enabled > 0.5`) from
/// a normalized [`CreatureObservation::objects`] table into `out`, honoring
/// explicit positive `hazard_radius` and falling back to bounding `radius` only
/// when `hazard_radius <= 0`.
pub fn stamp_polar_hazards_from_objects(
    objects: &[[f32; CREATURE_OBJECT_WIDTH]; OBJECT_CAPACITY],
    out: &mut Vec<f32>,
) {
    const MOTION: usize = 1 + ObjectKind::ClockExit as usize;
    stamp_polar_hazards(
        objects.iter().filter_map(|row| {
            if row[0] > 0.5 && row[MOTION + 9] > 0.5 {
                let r = if row[MOTION + 8] > 0.0 {
                    row[MOTION + 8]
                } else {
                    row[MOTION + 7]
                }
                .max(0.0);
                Some((row[MOTION], row[MOTION + 1], r))
            } else {
                None
            }
        }),
        out,
    );
}
