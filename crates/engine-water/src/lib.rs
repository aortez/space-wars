//! Fixed-down, unit-depth pools and ballistic spills. No clock, renderer, or
//! rigid-body dependency. Bounded column fluxes approximate surface motion;
//! this is not a general fluid/pressure solver.

use engine_core::Vec2;

pub mod displacement;
mod drips;
pub use drips::DripConfig;
mod channels;
mod flow;
pub use flow::{DropletShape, ParcelForm, StreamBreakupConfig};
pub mod immersion;
mod impact;
mod mixing;
mod moving_bed;
pub mod planetary;
mod settling;
mod slopes;
mod solids;
mod splash;
pub use moving_bed::PoolGeometry;
pub use solids::{MAX_SOLID_BOXES, SolidBox};
pub use splash::{SplashConfig, SplashVariation};
#[cfg(test)]
mod deep_drain_tests;
mod spill;
mod supports;
mod terrain;
use spill::{Section, Spill};
pub use spill::{SpillRibbon, SpillSource};
pub use terrain::{TerrainFlow, TerrainLayer};

// Many small separated ledges share the SAME column/parcel budgets; this is not
// 128 full-sized water grids. Scratch is sized to actual pools at construction.
// A sampled Clock face can expose 216 small ledges plus its floor. Allocation
// still follows actual specs; these are validation ceilings, not preallocation.
// Clock's Rain keeps 1100 parcels: its drops fall 2.17 times as long at the
// world's 18 m/s² as at the room's old pull, so more are in flight at once.
pub const MAX_POOLS: usize = 256;
pub const MAX_COLUMNS: usize = 1024;
pub const MAX_PARCELS: usize = 2048;
pub const MAX_STEP: f64 = 1.0 / 30.0;
pub const SUBSTEP: f64 = 1.0 / 240.0;
const MAX_AMOUNT: f64 = 1.0e12;

/// Versioned physical parameter profile for reproducible A/B comparisons and
/// scenario adoption.
///
/// `BaselineV1` preserves the pre-#362 solver configuration (`WaterConfig::default()`
/// keeps settling terms at zero and `stream_breakup: None` so isolated engine
/// tests and historical comparison runs stay explicit). `CandidateV1` is the
/// selected tuned profile adopted by Clock water events and fixtures (#446),
/// enabling the #443 scale-selective pool-settling terms (`lateral_viscosity`
/// and `surface_tension`) and #444 compact droplets + conservative
/// connected-stream breakup (`stream_breakup`), scaled smoothly with caller
/// gravity anchored at 18 m/s².
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WaterProfile {
    BaselineV1,
    CandidateV1,
}

impl WaterProfile {
    pub const ALL: [Self; 2] = [Self::BaselineV1, Self::CandidateV1];

    pub const fn id(self) -> &'static str {
        match self {
            Self::BaselineV1 => "baseline-v1",
            Self::CandidateV1 => "candidate-v1",
        }
    }

    /// Applies this profile's physical tuning onto a caller's geometry/budget
    /// `config` without altering bounds, capacities, or gravity.
    pub fn apply(self, config: WaterConfig) -> WaterConfig {
        match self {
            Self::BaselineV1 => WaterConfig {
                lateral_viscosity: 0.0,
                surface_tension: 0.0,
                stream_breakup: None,
                ..config
            },
            Self::CandidateV1 => {
                // Scale time-dependent rates smoothly if a caller runs at a
                // non-default gravity pace, anchored at world gravity 18 m/s².
                let pace = (config.gravity / 18.0).sqrt();
                WaterConfig {
                    lateral_viscosity: 2.2 * pace,
                    surface_tension: 4.0 * (config.gravity / 18.0),
                    stream_breakup: Some(StreamBreakupConfig::default()),
                    ..config
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Boundary {
    Closed,
    /// Absolute elevation, at or above the edge bed.
    Spill {
        lip: f64,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct PoolSpec {
    pub left: f64,
    pub column_width: f64,
    pub bed: Vec<f64>,
    pub boundaries: [Boundary; 2],
}

#[derive(Debug, Clone, Copy)]
pub struct WaterConfig {
    /// Bounded spray from colliding automatic outfalls. Off by default.
    pub splash: Option<SplashConfig>,
    /// Conservative local mixing between colliding, opposing automatic
    /// outfalls. Disable for an A/B control; not a general particle solver.
    pub mix_spills: bool,
    /// Retain material footprints for uncovered strips and deep mixed outfalls.
    /// Outlets keep their vertical wet face and mix on their convex pieces.
    /// Off by default for the original shallow-stream representation.
    pub retain_spill_shapes: bool,
    /// Positive downward acceleration, in m/s²; all pools share this gravity
    /// direction.
    pub gravity: f64,
    /// How fast pool surface velocities decay, per second: each substep
    /// divides a face's velocity by 1 + damping * dt.
    pub damping: f64,
    /// Lateral kinematic viscosity (m²/s) diffusing face velocities across
    /// connected wet interior faces (`nu * d²v/dx²`). Damps grid-scale (`2*dx`)
    /// spikes strongly while leaving uniform bulk drainage intact. Zero keeps
    /// the original inviscid flux path.
    pub lateral_viscosity: f64,
    /// Kinematic capillary surface tension (m³/s²), adding restoring pressure
    /// `p_cap = -surface_tension * d²eta/dx²` across contiguous connected wet
    /// columns with continuous beds, CFL-bounded per substep.
    pub surface_tension: f64,
    /// Optional compact droplet deformation and Rayleigh-Plateau capillary
    /// connected-stream breakup (#444). Off (`None`) by default so existing
    /// scenarios keep their original falling-water behavior until adopted.
    pub stream_breakup: Option<StreamBreakupConfig>,
    /// Optional fraction of downward parcel speed redirected into local
    /// outward surface motion. Scaled by incoming/receiving liquid volume;
    /// also limited by the receiving surface's gravity/depth speed scale.
    /// Bounded to [0, 1]. Zero (default) preserves volume-only deposition.
    /// This is a damped impact approximation, not full momentum coupling.
    pub impact_response: f64,
    /// Height, in meters, at or below which falling water leaves as drained.
    /// Every pool bed lies above it.
    pub exit_y: f64,
    /// Pool horizontal-speed and parcel downward-speed cap, in meters a
    /// second. Incoming source velocity magnitude is also checked against
    /// this limit.
    pub max_speed: f64,
    pub max_parcels: usize,
    /// Slots withheld from ordinary sources/outlets for atomic support removal.
    /// Included in, not additional to, `max_parcels`. Zero preserves the normal
    /// pool-only budget. Size for the maximum simultaneous wet-column release.
    pub reserved_release_parcels: usize,
    /// Default vertical channel for automatically emitted spills, [left, right].
    /// Individual outlets can override it with `set_outlet_channel`.
    /// Explicit sources carry their own horizontal bounds.
    pub spill_channel: Option<[f64; 2]>,
}

/// Water in meters and seconds at the world scale's surface pull, 18 m/s²,
/// which is `engine_rapier::SURFACE_GRAVITY`; this crate can't name it. See
/// docs/design/world-scale.md. The damping, speed cap and exit are those of
/// the water tuned for Clock's room on the cabinet, 102 m tall at 85.2 m/s²,
/// with its times slowed by sqrt(85.2 / 18), 2.18, so that the water keeps its
/// shape at 18 m/s².
impl Default for WaterConfig {
    fn default() -> Self {
        Self {
            splash: None,
            mix_spills: true,
            retain_spill_shapes: false,
            gravity: 18.0,
            // 0.8 a second at 85.2 m/s², slowed by 2.18.
            damping: 0.368,
            lateral_viscosity: 0.0,
            surface_tension: 0.0,
            stream_breakup: None,
            impact_response: 0.0,
            // The bottom of that room, centered on the origin.
            exit_y: -51.1,
            // 213 m/s at 85.2 m/s², slowed by 2.18.
            max_speed: 97.9,
            max_parcels: 128,
            reserved_release_parcels: 0,
            spill_channel: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaterError {
    InvalidGeometry,
    InvalidInput,
    Capacity,
}

impl std::fmt::Display for WaterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidGeometry => "invalid or out-of-bounds water geometry/configuration",
            Self::InvalidInput => "invalid or out-of-bounds water input",
            Self::Capacity => "water resource capacity exhausted",
        })
    }
}

impl std::error::Error for WaterError {}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Column {
    pub left: f64,
    pub width: f64,
    pub bed: f64,
    /// Actual left/right bed elevations. `bed` is their minimum. Ordinary
    /// stepped pools have equal endpoints within each column.
    pub bed_edges: [f64; 2],
    pub surface: f64,
    pub volume: f64,
    /// Occupied space, not liquid; excluded from the water-volume ledger.
    pub displaced: f64,
    pub velocity: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pool {
    enabled: bool,
    terrain: bool,
    spec: PoolSpec,
    // Opt-in, fixed piecewise-linear beds. Keep the old flat/stepped hot path.
    slopes: Option<Vec<[f64; 2]>>,
    geometry_scratch: Vec<f64>,
    volume: Vec<f64>,
    velocity: Vec<f64>,
    flux: Vec<f64>,
    donor_scale: Vec<f64>,
    displaced: Vec<f64>,
    terrain_layers: Vec<terrain::PressureLayer>,
    surface_scratch: Vec<f64>,
    curvature_scratch: Vec<f64>,
    velocity_scratch: Vec<f64>,
    wet_face_scratch: Vec<bool>,
    displacement: displacement::Displacement,
    drip_config: Option<DripConfig>,
    outlet_credit: [drips::Credit; 2],
    outlet_channels: [Option<[f64; 2]>; 2],
    /// Downward bed speed at the current sloped grid's endpoints. Used only by
    /// explicitly actuated floors; ordinary quasi-static moves keep their limit.
    bed_down_speed: Vec<[f64; 2]>,
    bed_motion_tick: Option<u64>,
}

impl Pool {
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn spec(&self) -> &PoolSpec {
        &self.spec
    }

    pub fn has_sloped_bed(&self) -> bool {
        self.slopes.is_some()
    }

    /// World-space bounding box `[min_x, max_x, min_y, max_y]` enclosing every
    /// wet column of this pool (`volume > 0.0`), padded slightly outward so
    /// `f32` AABB rejection never drops a boundary point that
    /// [`Self::contains_point`] accepts. Returns `None` when disabled or dry.
    pub fn wet_bounds(&self) -> Option<[f32; 4]> {
        if !self.enabled {
            return None;
        }
        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        let dx = self.spec.column_width;
        for i in 0..self.volume.len() {
            if self.volume[i] <= 0.0 {
                continue;
            }
            let x0 = self.spec.left + i as f64 * dx;
            let x1 = x0 + dx;
            let bed_lo = match &self.slopes {
                Some(edges) => edges[i][0].min(edges[i][1]),
                None => self.spec.bed[i],
            };
            let surf = self.surface(i);
            min_x = min_x.min(x0);
            max_x = max_x.max(x1);
            min_y = min_y.min(bed_lo);
            max_y = max_y.max(surf);
        }
        if !min_x.is_finite() {
            return None;
        }
        const PAD: f64 = 1.0e-4;
        Some([
            (min_x - PAD) as f32,
            (max_x + PAD) as f32,
            (min_y - PAD) as f32,
            (max_y + PAD) as f32,
        ])
    }

    /// Exact point membership test matching [`WaterWorld::sample_pools`]
    /// without constructing a full [`Column`] or flow velocity.
    pub fn contains_point(&self, point: Vec2) -> bool {
        let x = point.x as f64;
        let Some(i) = self.index(x) else {
            return false;
        };
        if self.volume[i] <= 0.0 {
            return false;
        }
        let y = point.y as f64;
        if y > self.surface(i) {
            return false;
        }
        let bed = match &self.slopes {
            Some(edges) => {
                let left = self.spec.left + i as f64 * self.spec.column_width;
                let t = ((x - left) / self.spec.column_width).clamp(0.0, 1.0);
                edges[i][0] + (edges[i][1] - edges[i][0]) * t
            }
            None => self.spec.bed[i],
        };
        if y < bed {
            return false;
        }
        self.displacement.is_empty() || !self.displacement.contains(point)
    }

    pub fn columns(&self) -> impl Iterator<Item = Column> + '_ {
        (0..if self.enabled { self.volume.len() } else { 0 }).map(|i| self.column(i))
    }

    /// Candidate columns overlapping a horizontal body footprint. No allocation.
    pub fn columns_in_range(&self, left: f64, right: f64) -> impl Iterator<Item = Column> + '_ {
        let start = ((left - self.spec.left) / self.spec.column_width)
            .floor()
            .clamp(0.0, self.volume.len() as f64) as usize;
        let end = ((right - self.spec.left) / self.spec.column_width)
            .ceil()
            .clamp(start as f64, self.volume.len() as f64) as usize;
        (start..if self.enabled { end } else { start }).map(|i| self.column(i))
    }

    fn column(&self, i: usize) -> Column {
        Column {
            left: self.spec.left + i as f64 * self.spec.column_width,
            width: self.spec.column_width,
            bed: self.spec.bed[i],
            bed_edges: self.bed_edges(i),
            surface: self.surface(i),
            volume: self.volume[i],
            displaced: self.displaced[i],
            velocity: (self.velocity[i] + self.velocity[i + 1]) * 0.5,
        }
    }

    fn surface(&self, i: usize) -> f64 {
        let area = self.volume[i] + self.displaced[i];
        match &self.slopes {
            Some(bed) => slopes::level(bed[i], self.spec.column_width, area),
            None => self.spec.bed[i] + area / self.spec.column_width,
        }
    }

    fn index(&self, x: f64) -> Option<usize> {
        let local = (x - self.spec.left) / self.spec.column_width;
        (self.enabled && local >= 0.0 && local < self.volume.len() as f64).then_some(local as usize)
    }

    fn step(
        &mut self,
        config: WaterConfig,
        dt: f64,
        reserved: &mut [bool; 2],
        free: &mut usize,
    ) -> [Emission; 2] {
        let n = self.volume.len();
        let dx = self.spec.column_width;
        let speed_limit = config.max_speed.min(dx * 0.45 / dt);
        self.flux.fill(0.0);
        let mut emitted = [Emission::default(); 2];
        // Traverse equal-length slices directly. Besides expressing adjacent
        // columns, this avoids bounds checks on every indexed field access in
        // the hot solver loop when optional outlet logic changes codegen.
        if config.lateral_viscosity > 0.0 || config.surface_tension > 0.0 {
            self.settling_interior_flux(config, dt, speed_limit);
        } else if self.slopes.is_some() {
            self.slope_flux(config, dt, speed_limit);
        } else {
            for ((((velocity, flux), bed), volume), displaced) in self.velocity[1..n]
                .iter_mut()
                .zip(&mut self.flux[1..n])
                .zip(self.spec.bed.windows(2))
                .zip(self.volume.windows(2))
                .zip(self.displaced.windows(2))
            {
                let left = bed[0] + (volume[0] + displaced[0]) / dx;
                let right = bed[1] + (volume[1] + displaced[1]) / dx;
                let barrier = bed[0].max(bed[1]);
                let next = ((*velocity + config.gravity * (left - right) / dx * dt)
                    / (1.0 + config.damping * dt))
                    .clamp(-speed_limit, speed_limit);
                let depth = ((if next > 0.0 { left } else { right }) - barrier).max(0.0);
                *velocity = if depth > 0.0 { next } else { 0.0 };
                *flux = *velocity * depth * dt;
            }
        }
        for edge in 0..2 {
            let (i, face, sign) = if edge == 0 {
                (0, 0, -1.0)
            } else {
                (n - 1, n, 1.0)
            };
            self.velocity[face] = 0.0;
            if let Boundary::Spill { lip } = self.spec.boundaries[edge] {
                let depth = (self.surface(i) - lip).max(0.0);
                // Free outfall approximation, limited by the donor like all
                // other fluxes. It cannot empty a pool through a raised lip.
                let speed = (2.0 * config.gravity * depth).sqrt().min(speed_limit) * 0.65;
                let available = if self.slopes.is_some() {
                    (self.volume[i] - self.column(i).area_below(lip)).max(0.0)
                } else {
                    self.volume[i].min(depth * dx)
                };
                let flow = (speed * depth * dt).min(available);
                let (requested, batched) = self.drip_config.map_or((flow, false), |config| {
                    // Raised lips retain their water even when releasing a
                    // previously accumulated request after a level change.
                    self.outlet_credit[edge].request(config, dt, flow, available)
                });
                if requested > 0.0 {
                    // Reserve only when a slice is actually due. A dry or
                    // still-accumulating left edge must not starve the right
                    // edge when only one parcel slot remains. Each edge keeps
                    // its reservation for the rest of this caller step.
                    if !reserved[edge] && *free > 0 {
                        reserved[edge] = true;
                        *free -= 1;
                    }
                    if reserved[edge] {
                        self.velocity[face] = sign * speed;
                        self.flux[face] = sign * requested;
                        emitted[edge].batched = batched;
                    } else {
                        emitted[edge].blocked = true;
                    }
                }
                emitted[edge].height = lip + depth * 0.5;
                emitted[edge].speed = sign * speed;
            }
        }
        // A one-column basin can release two accumulated requests at once.
        // Share its above-lip water, not the retained liquid below BOTH lips.
        if n == 1
            && self.drip_config.is_some()
            && let [Boundary::Spill { lip: a }, Boundary::Spill { lip: b }] = self.spec.boundaries
        {
            let available = ((self.surface(0) - a.min(b)).max(0.0) * dx).min(self.volume[0]);
            let requested = -self.flux[0] + self.flux[1];
            if requested > available {
                let scale = available / requested;
                self.flux[0] *= scale;
                self.flux[1] *= scale;
            }
        }
        // Scale all simultaneous withdrawals from each donor together. No
        // traversal-order bias and no negative depth after a concentrated input.
        for ((scale, volume), faces) in self
            .donor_scale
            .iter_mut()
            .zip(&self.volume)
            .zip(self.flux.windows(2))
        {
            let requested = (-faces[0]).max(0.0) + faces[1].max(0.0);
            *scale = if requested > 0.0 {
                (*volume / requested).min(1.0)
            } else {
                1.0
            };
        }
        // Boundary faces only flow outwards; interior faces choose their donor.
        for (face, donor) in [(0, 0), (n, n - 1)] {
            self.flux[face] *= self.donor_scale[donor];
            self.velocity[face] *= self.donor_scale[donor];
        }
        for ((flux, velocity), donors) in self.flux[1..n]
            .iter_mut()
            .zip(&mut self.velocity[1..n])
            .zip(self.donor_scale.windows(2))
        {
            let scale = if *flux > 0.0 { donors[0] } else { donors[1] };
            *flux *= scale;
            *velocity *= scale;
        }
        for (volume, faces) in self.volume.iter_mut().zip(self.flux.windows(2)) {
            *volume = (*volume + faces[0] - faces[1]).max(0.0);
        }
        emitted[0].volume = -self.flux[0];
        emitted[1].volume = self.flux[n];
        for (edge, emission) in emitted.iter().enumerate() {
            if emission.volume > 0.0 {
                // Unfulfilled credit is only a request, not detached water.
                // Re-evaluate the remaining actual donor on the next substep.
                self.outlet_credit[edge] = drips::Credit::default();
            }
        }
        // An open basin's reference occupancy depends on REMAINING liquid.
        // Refresh after every emitting substep, including the final one, so
        // neither the next flux calculation nor callers see stale pressure
        // heads. Stepped terrain resolves occupancy against *local* water,
        // which changes even when the basin as a whole is closed.
        if !self.terrain_layers.is_empty() || emitted.iter().any(|e| e.volume > 0.0) {
            self.refresh_displacement();
        }
        emitted
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Emission {
    batched: bool,
    blocked: bool,
    volume: f64,
    height: f64,
    speed: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Parcel {
    pub position: Vec2,
    pub velocity: Vec2,
    pub volume: f64,
    /// Time slice carried by this parcel. Prefer `WaterWorld::spill_ribbon` for
    /// attached outfalls; detached sources can use speed * duration for length.
    pub duration: f64,
    /// Optional vertical walls, [left, right]. Wall contact removes horizontal
    /// motion without deleting volume. None permits unrestricted free flight.
    pub horizontal_bounds: Option<[f64; 2]>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WaterSample {
    pub surface_y: f64,
    pub bed_y: f64,
    pub velocity: Vec2,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct WaterStats {
    pub splash_bursts: u64,
    pub splash_volume: f64,
    pub splash_capacity_suppressed: u64,
    pub injected: f64,
    pub pooled: f64,
    pub in_flight: f64,
    pub drained: f64,
    pub reclaimed: f64,
    /// Solid occupancy at the pool reference level. Never counts as water.
    pub displaced: f64,
    pub wet_columns: usize,
    pub parcels: usize,
    pub capacity_limited_ticks: u64,
    /// Cumulative colliding parcel pairs, not unique water molecules.
    pub spill_merges: u64,
    pub mixed_volume: f64,
    /// Broad-phase candidates that reached the swept footprint check.
    pub mixing_pair_checks: u64,
    /// Batched outfalls emitted, including those collected during their birth step.
    pub drip_parcels_emitted: u64,
    /// Collected parcels that imparted an optional wet-surface impulse.
    pub impact_transfers: u64,
    /// Connected outfall slices separated into compact droplets (#444).
    pub stream_breakups: u64,
    /// Total compact droplets produced by connected-stream breakup (#444).
    pub stream_breakup_drops: u64,
}

#[derive(Clone)]
pub struct WaterWorld {
    config: WaterConfig,
    pools: Vec<Pool>,
    solids: Vec<SolidBox>,
    parcels: Vec<Parcel>,
    /// Parallel, preallocated presentation history. Explicit rain/splash sources
    /// have no attached stream, and retain the ordinary parcel representation.
    spills: Vec<Option<Spill>>,
    heads: Vec<[Option<Section>; 2]>,
    origins: Vec<[Vec2; 2]>,
    emitted_this_tick: Vec<[bool; 2]>,
    breakup_scratch: Vec<usize>,
    tick: u64,
    mixing: mixing::Scratch,
    mix_stats: mixing::Stats,
    splash: splash::State,
    injected: f64,
    drained: f64,
    reclaimed: f64,
    capacity_limited_ticks: u64,
    drip_parcels_emitted: u64,
    impact_transfers: u64,
    stream_breakups: u64,
    stream_breakup_drops: u64,
}

impl WaterWorld {
    pub fn new(config: WaterConfig, specs: Vec<PoolSpec>) -> Result<Self, WaterError> {
        if specs.is_empty()
            || specs.len() > MAX_POOLS
            || specs.iter().map(|p| p.bed.len()).sum::<usize>() > MAX_COLUMNS
            || config.max_parcels == 0
            || config.max_parcels > MAX_PARCELS
            || config.reserved_release_parcels >= config.max_parcels
            || config.splash.is_some_and(|s| !s.valid())
            || config.stream_breakup.is_some_and(|s| !s.valid())
            || ![config.gravity, config.max_speed]
                .iter()
                .all(|v| v.is_finite() && *v > 0.0 && *v <= 1.0e6)
            || !config.damping.is_finite()
            || config.damping < 0.0
            || !config.lateral_viscosity.is_finite()
            || !(0.0..=1.0e4).contains(&config.lateral_viscosity)
            || !config.surface_tension.is_finite()
            || !(0.0..=1.0e4).contains(&config.surface_tension)
            || !config.impact_response.is_finite()
            || !(0.0..=1.0).contains(&config.impact_response)
            || !finite_coordinate(config.exit_y)
        {
            return Err(WaterError::InvalidGeometry);
        }
        for spec in &specs {
            if spec.bed.is_empty()
                || !finite_coordinate(spec.left)
                || !spec.column_width.is_finite()
                || spec.column_width < 0.001
                || !finite_coordinate(spec.left + spec.column_width * spec.bed.len() as f64)
                || spec
                    .bed
                    .iter()
                    .any(|bed| !finite_coordinate(*bed) || *bed <= config.exit_y)
            {
                return Err(WaterError::InvalidGeometry);
            }
            for edge in 0..2 {
                let bed = spec.bed[if edge == 0 { 0 } else { spec.bed.len() - 1 }];
                if let Boundary::Spill { lip } = spec.boundaries[edge]
                    && (!finite_coordinate(lip) || lip < bed)
                {
                    return Err(WaterError::InvalidGeometry);
                }
            }
        }
        if let Some([left, right]) = config.spill_channel {
            if !finite_coordinate(left) || !finite_coordinate(right) || left >= right {
                return Err(WaterError::InvalidGeometry);
            }
            for spec in &specs {
                for edge in 0..2 {
                    if matches!(spec.boundaries[edge], Boundary::Spill { .. }) {
                        let x = spec.left
                            + spec.column_width
                                * if edge == 0 {
                                    0.0
                                } else {
                                    spec.bed.len() as f64
                                };
                        if x < left || x > right {
                            return Err(WaterError::InvalidGeometry);
                        }
                    }
                }
            }
        }
        Ok(Self {
            solids: Vec::with_capacity(MAX_SOLID_BOXES),
            heads: vec![[None; 2]; specs.len()],
            origins: vec![[Vec2::ZERO; 2]; specs.len()],
            emitted_this_tick: vec![[false; 2]; specs.len()],
            breakup_scratch: Vec::with_capacity(config.max_parcels),
            pools: specs
                .into_iter()
                .map(|spec| {
                    let n = spec.bed.len();
                    Pool {
                        enabled: true,
                        terrain: false,
                        slopes: None,
                        geometry_scratch: Vec::new(),
                        spec,
                        volume: vec![0.0; n],
                        velocity: vec![0.0; n + 1],
                        flux: vec![0.0; n + 1],
                        donor_scale: vec![0.0; n],
                        displaced: vec![0.0; n],
                        terrain_layers: Vec::new(),
                        surface_scratch: vec![0.0; n],
                        curvature_scratch: vec![0.0; n],
                        velocity_scratch: vec![0.0; n + 1],
                        wet_face_scratch: vec![false; n + 1],
                        displacement: displacement::Displacement::default(),
                        drip_config: None,
                        outlet_credit: [drips::Credit::default(); 2],
                        outlet_channels: [config.spill_channel; 2],
                        bed_down_speed: Vec::new(),
                        bed_motion_tick: None,
                    }
                })
                .collect(),
            parcels: Vec::with_capacity(config.max_parcels),
            spills: Vec::with_capacity(config.max_parcels),
            tick: 0,
            mixing: mixing::Scratch::new(config.max_parcels),
            mix_stats: mixing::Stats::default(),
            splash: splash::State::default(),
            config,
            injected: 0.0,
            drained: 0.0,
            reclaimed: 0.0,
            capacity_limited_ticks: 0,
            drip_parcels_emitted: 0,
            impact_transfers: 0,
            stream_breakups: 0,
            stream_breakup_drops: 0,
        })
    }

    /// Active configuration used by this water world.
    pub fn config(&self) -> WaterConfig {
        self.config
    }

    /// How hard the pools and parcels are pulled down.
    pub fn gravity(&self) -> f64 {
        self.config.gravity
    }

    pub fn pools(&self) -> &[Pool] {
        &self.pools
    }
    pub fn parcels(&self) -> &[Parcel] {
        &self.parcels
    }

    /// Material geometry for a parcel index, if positive-area pieces are
    /// available. May contain disconnected pieces after mixing. Independent
    /// sources and sharply broken streams return None.
    pub fn spill_ribbon(&self, index: usize) -> Option<SpillRibbon> {
        self.spills
            .get(index)?
            .as_ref()?
            .ribbon(&self.parcels[index])
    }

    pub fn spill_source(&self, index: usize) -> Option<SpillSource> {
        self.spills.get(index)?.as_ref().map(|s| s.source)
    }

    pub fn add_to_pool(&mut self, pool: usize, x: f64, volume: f64) -> Result<(), WaterError> {
        self.validate_amount(volume)?;
        let pool = self.pools.get_mut(pool).ok_or(WaterError::InvalidInput)?;
        let i = pool.index(x).ok_or(WaterError::InvalidInput)?;
        pool.volume[i] += volume;
        pool.refresh_displacement();
        self.injected += volume;
        Ok(())
    }

    pub fn add_falling(&mut self, parcel: Parcel) -> Result<(), WaterError> {
        self.validate_amount(parcel.volume)?;
        if ![parcel.position.x, parcel.position.y]
            .iter()
            .all(|v| finite_coordinate(*v as f64))
            || ![parcel.velocity.x, parcel.velocity.y]
                .iter()
                .all(|v| v.is_finite())
            || !parcel.duration.is_finite()
            || parcel.duration <= 0.0
            || parcel.duration > 1.0
            || parcel.velocity.length() as f64 > self.config.max_speed
            || parcel.horizontal_bounds.is_some_and(|[left, right]| {
                !finite_coordinate(left)
                    || !finite_coordinate(right)
                    || left >= right
                    || (parcel.position.x as f64) < left
                    || parcel.position.x as f64 > right
            })
        {
            return Err(WaterError::InvalidInput);
        }
        if self.parcels.len() >= self.config.max_parcels - self.config.reserved_release_parcels {
            return Err(WaterError::Capacity);
        }
        self.injected += parcel.volume;
        self.parcels.push(parcel);
        self.spills.push(None);
        Ok(())
    }

    fn validate_amount(&self, volume: f64) -> Result<(), WaterError> {
        if !volume.is_finite() || volume <= 0.0 || self.injected + volume > MAX_AMOUNT {
            Err(WaterError::InvalidInput)
        } else {
            Ok(())
        }
    }

    /// Sample only occupied water, including separately defined lower basins.
    /// This is a fluid query, not a solid-water collider.
    pub fn sample(&self, point: Vec2) -> Option<WaterSample> {
        Self::sample_pools(&self.pools, point)
    }

    /// Limit the query to the pools the body can enter, as in
    /// [`immersion::WaterHull::measure_pools`].
    pub fn sample_pools(pools: &[Pool], point: Vec2) -> Option<WaterSample> {
        pools
            .iter()
            .filter_map(|pool| {
                let i = pool.index(point.x as f64)?;
                if pool.displacement.contains(point) {
                    return None;
                }
                let surface = pool.surface(i);
                let column = pool.column(i);
                let bed = column.bed_at(point.x as f64);
                (pool.volume[i] > 0.0 && point.y as f64 >= bed && point.y as f64 <= surface)
                    .then_some(WaterSample {
                        surface_y: surface,
                        bed_y: bed,
                        velocity: column.flow_velocity(),
                    })
            })
            .max_by(|a, b| a.surface_y.total_cmp(&b.surface_y))
    }

    pub fn step(&mut self, dt: f64) -> Result<(), WaterError> {
        self.step_with_terrain_flow(dt, &mut |_| {})
    }

    /// Observe the actual, donor-limited transfers after each substep of
    /// each enabled terrain pool. A tracer can follow those transfers even
    /// when the flow reverses within one frame. Other pools stay private.
    pub fn step_with_terrain_flow(
        &mut self,
        dt: f64,
        observe: &mut dyn FnMut(TerrainFlow<'_>),
    ) -> Result<(), WaterError> {
        if !dt.is_finite() || dt <= 0.0 || dt > MAX_STEP {
            return Err(WaterError::InvalidInput);
        }
        let previous_tick = self.tick;
        self.tick = self.tick.wrapping_add(1);
        self.splash.begin_step(dt);
        if self.config.mix_spills {
            mixing::step(
                &mut self.parcels,
                &mut self.spills,
                &mut self.mixing,
                &mut self.mix_stats,
                &mut self.splash,
                &self.solids,
                self.config,
                dt,
                previous_tick,
                mixing::Phase::InFlight,
            );
        }
        self.heads.fill([None; 2]);
        let mut i = 0;
        while i < self.parcels.len() {
            let mut parcel = self.parcels[i];
            let from = parcel.position;
            parcel.position += parcel.velocity * dt as f32
                + Vec2::new(0.0, (-0.5 * self.config.gravity * dt * dt) as f32);
            parcel.velocity.y = (parcel.velocity.y - (self.config.gravity * dt) as f32)
                .max(-self.config.max_speed as f32);
            if let Some([left, right]) = parcel.horizontal_bounds {
                let x = parcel.position.x.clamp(left as f32, right as f32);
                if x != parcel.position.x {
                    parcel.position.x = x;
                    parcel.velocity.x = 0.0;
                }
            }
            let motion = self.collide(from, parcel.position, parcel.velocity, None, true);
            parcel.position = motion.position;
            parcel.velocity = motion.velocity;
            if let Some((pool, column)) = motion.caught {
                self.deposit(pool, column, parcel);
                self.parcels.swap_remove(i);
                self.spills.swap_remove(i);
            } else if parcel.position.y as f64 <= self.config.exit_y {
                self.drained += parcel.volume;
                self.parcels.swap_remove(i);
                self.spills.swap_remove(i);
            } else {
                self.splash_wall(i, &mut parcel, motion.impact);
                self.parcels[i] = parcel;
                if let Some(mut spill) = self.spills[i] {
                    if self.solids.is_empty() {
                        spill.advance(dt, self.config, parcel.horizontal_bounds);
                    } else {
                        self.advance_section(&mut spill.tail, dt, parcel.horizontal_bounds);
                        self.advance_section(&mut spill.head, dt, parcel.horizontal_bounds);
                    }
                    if spill.tick == previous_tick
                        && let SpillSource::Outlet { pool, edge } = spill.source
                    {
                        self.heads[pool][edge] = Some(spill.tail);
                    }
                    self.spills[i] = Some(spill);
                }
                i += 1;
            }
        }
        let substeps = (dt / SUBSTEP).ceil() as usize;
        let subdt = dt / substeps as f64;
        let mut limited = false;
        self.emitted_this_tick.fill([false; 2]);
        let first_emitted = self.parcels.len();
        for (pool_index, pool) in self.pools.iter_mut().enumerate() {
            if !pool.enabled {
                continue;
            }
            pool.refresh_displacement();
            let mut free = (self.config.max_parcels - self.config.reserved_release_parcels)
                .saturating_sub(self.parcels.len() + self.splash.pending_count());
            let mut reserved = [false; 2];
            let mut total = [Emission::default(); 2];
            for _ in 0..substeps {
                for (sum, emission) in
                    total
                        .iter_mut()
                        .zip(pool.step(self.config, subdt, &mut reserved, &mut free))
                {
                    limited |= emission.blocked;
                    sum.batched |= emission.batched;
                    sum.volume += emission.volume;
                    sum.height += emission.height * emission.volume;
                    sum.speed += emission.speed * emission.volume;
                }
                if pool.terrain {
                    observe(TerrainFlow {
                        pool: pool_index,
                        dt: subdt,
                        volumes: &pool.volume,
                        transfers: &pool.flux,
                    });
                }
            }
            for (edge, emission) in total.into_iter().enumerate() {
                if emission.volume > 0.0 {
                    self.emitted_this_tick[pool_index][edge] = !emission.batched;
                    let bounds = pool.outlet_channels[edge];
                    let dx = pool.spec.column_width;
                    let x = pool.spec.left
                        + if edge == 0 {
                            0.0
                        } else {
                            pool.volume.len() as f64 * dx
                        };
                    let i = if edge == 0 { 0 } else { pool.volume.len() - 1 };
                    let Boundary::Spill { lip } = pool.spec.boundaries[edge] else {
                        unreachable!()
                    };
                    let depth = (pool.surface(i) - lip).max(0.0);
                    // Instantaneous end-of-slice outfall, using the SAME speed
                    // law as the solver. Dividing average flux by remaining
                    // depth would launch nearly emptied columns at huge speeds.
                    let speed = (2.0 * self.config.gravity * depth)
                        .sqrt()
                        .min(self.config.max_speed.min(dx * 0.45 / subdt))
                        * 0.65;
                    let velocity = pool.outlet_velocity(
                        edge,
                        speed * if edge == 0 { -1.0 } else { 1.0 },
                        self.config.max_speed,
                    );
                    let tail = Section {
                        position: Vec2::new(x as f32, (lip + depth * 0.5) as f32),
                        velocity,
                        flow: speed * depth,
                        material_offset: self.config.retain_spill_shapes.then_some(Vec2::new(
                            0.0,
                            (depth * 0.5 * if edge == 0 { -1.0 } else { 1.0 }) as f32,
                        )),
                    };
                    let mut head = tail;
                    head.advance(dt, self.config, bounds);
                    let head = self.heads[pool_index][edge].unwrap_or(head);
                    let spill = Spill {
                        sheet: None,
                        upstream_end: None,
                        source: if emission.batched {
                            self.drip_parcels_emitted += 1;
                            SpillSource::Drip {
                                pool: pool_index,
                                edge,
                            }
                        } else {
                            SpillSource::Outlet {
                                pool: pool_index,
                                edge,
                            }
                        },
                        tick: self.tick,
                        tail,
                        head,
                        breakup_age: 0.0,
                    };
                    // A parcel represents the entire emitted time interval, not
                    // a point born at the end of it. Place its center half a
                    // slice downstream; the youngest cross-section stays at lip.
                    let mut center = Section {
                        position: Vec2::new(x as f32, (emission.height / emission.volume) as f32),
                        velocity: pool.outlet_velocity(
                            edge,
                            emission.speed / emission.volume,
                            self.config.max_speed,
                        ),
                        flow: emission.volume / dt,
                        material_offset: None,
                    };
                    self.origins[pool_index][edge] = center.position;
                    center.advance(dt * 0.5, self.config, bounds);
                    self.parcels.push(Parcel {
                        position: center.position,
                        velocity: center.velocity,
                        volume: emission.volume,
                        duration: dt,
                        horizontal_bounds: bounds,
                    });
                    self.spills.push(Some(spill));
                }
            }
        }
        // Resolve opposed newborn streams BEFORE either can cross a narrow gap
        // into the opposite reservoir. Once deposited there, its local height
        // surge cannot be undone by mixing on the following frame.
        if self.config.mix_spills {
            mixing::step(
                &mut self.parcels,
                &mut self.spills,
                &mut self.mixing,
                &mut self.mix_stats,
                &mut self.splash,
                &self.solids,
                self.config,
                dt,
                self.tick,
                mixing::Phase::Newborn {
                    first: first_emitted,
                },
            );
        }
        // The half-slice birth advance must use the same swept collection as
        // later motion, or a narrow/nearby collector could be skipped at birth.
        // Reverse order keeps swap_remove aligned with unprocessed new parcels.
        for i in (first_emitted..self.parcels.len()).rev() {
            let mut parcel = self.parcels[i];
            let (leaving_pool, origin) = match self.spills[i].map(|spill| spill.source) {
                Some(SpillSource::Outlet { pool, edge } | SpillSource::Drip { pool, edge }) => {
                    (Some(pool), self.origins[pool][edge])
                }
                Some(SpillSource::Junction { .. } | SpillSource::Release { .. }) | None => {
                    let half = dt as f32 * 0.5;
                    (
                        None,
                        parcel.position
                            - parcel.velocity * half
                            - Vec2::new(
                                0.0,
                                (self.config.gravity * f64::from(half).powi(2) * 0.5) as f32,
                            ),
                    )
                }
            };
            let motion = self.collide(origin, parcel.position, parcel.velocity, leaving_pool, true);
            parcel.position = motion.position;
            parcel.velocity = motion.velocity;
            if let Some((pool, column)) = motion.caught {
                self.deposit(pool, column, parcel);
                self.pools[pool].refresh_displacement();
                self.parcels.swap_remove(i);
                self.spills.swap_remove(i);
            } else if parcel.position.y as f64 <= self.config.exit_y {
                self.drained += parcel.volume;
                self.parcels.swap_remove(i);
                self.spills.swap_remove(i);
            } else {
                if self.splash_wall(i, &mut parcel, motion.impact) {
                    self.parcels[i] = parcel;
                    continue;
                }
                self.parcels[i] = parcel;
                if let Some(mut spill) = self.spills[i] {
                    let head = self.collide(
                        spill.tail.position,
                        spill.head.position,
                        spill.head.velocity,
                        None,
                        false,
                    );
                    spill.head.position = head.position;
                    spill.head.velocity = head.velocity;
                    self.spills[i] = Some(spill);
                }
            }
        }
        // New spray starts at the contact, at most one frame after it. Keeping
        // it pending avoids order-dependent double stepping and reserves slots
        // before automatic outlets run. Spray never participates in mixing.
        if let Some(drops) = self.splash.take() {
            self.parcels.extend(drops);
            self.spills.extend([None; 3]);
        }
        self.step_stream_breakup(dt);
        self.capacity_limited_ticks += u64::from(limited);
        Ok(())
    }

    /// Earliest swept intersection, including narrow columns crossed in one
    /// tick. Ledges only collect descending parcels and allow paths underneath.
    /// Terrain is solid, so even a rising jet can hit a step.
    fn catch(&self, from: Vec2, to: Vec2, leaving_pool: Option<usize>) -> Option<(usize, usize)> {
        let mut hit = None;
        let mut earliest = f64::INFINITY;
        let min_x = from.x.min(to.x) as f64;
        let max_x = from.x.max(to.x) as f64;
        for (p, pool) in self.pools.iter().enumerate() {
            if !pool.enabled || leaving_pool == Some(p) || (!pool.terrain && to.y > from.y) {
                continue;
            }
            let dx = pool.spec.column_width;
            // Most digit ledges are nowhere near this swept path. Reject
            // their whole x interval before division/column surface queries.
            // Match the narrow-phase edge tolerance, including corner hits.
            if max_x < pool.spec.left - 1.0e-8
                || min_x > pool.spec.left + dx * pool.volume.len() as f64 + 1.0e-8
            {
                continue;
            }
            let first = ((min_x - pool.spec.left) / dx)
                .floor()
                .clamp(0.0, (pool.volume.len() - 1) as f64) as usize;
            let last = ((max_x - pool.spec.left) / dx).floor().max(0.0) as usize;
            for i in first..=last.min(pool.volume.len() - 1) {
                if pool.terrain {
                    if let Some((t, column)) = pool.terrain_entry(i, from, to)
                        && t < earliest
                    {
                        earliest = t;
                        hit = Some((p, column));
                    }
                    continue;
                }
                if pool.slopes.is_some() {
                    if let Some(t) = pool.column(i).swept_entry(from, to)
                        && t < earliest
                    {
                        earliest = t;
                        hit = Some((p, i));
                    }
                    continue;
                }
                let surface = pool.surface(i);
                if (from.y as f64) < pool.spec.bed[i] || to.y as f64 > surface {
                    continue;
                }
                let surface_entry = if from.y as f64 <= surface {
                    0.0
                } else {
                    (from.y as f64 - surface) / (from.y - to.y) as f64
                };
                let left = pool.spec.left + i as f64 * dx;
                // A parcel may enter sideways below the surface (e.g. a
                // neighboring column rose since emission). Intersect the
                // occupied column, not just its horizontal top edge.
                let horizontal_entry = if (from.x as f64) < left - 1.0e-8 {
                    (left - from.x as f64) / (to.x - from.x) as f64
                } else if from.x as f64 > left + dx + 1.0e-8 {
                    (left + dx - from.x as f64) / (to.x - from.x) as f64
                } else {
                    0.0
                };
                let t = surface_entry.max(horizontal_entry);
                let x = from.x as f64 + (to.x - from.x) as f64 * t;
                let y = from.y as f64 + (to.y - from.y) as f64 * t;
                if t < earliest
                    && (0.0..=1.0).contains(&t)
                    && x >= left - 1.0e-8
                    && x <= left + dx + 1.0e-8
                    && y >= pool.spec.bed[i] - 1.0e-8
                {
                    earliest = t;
                    hit = Some((p, i));
                }
            }
        }
        hit
    }

    /// Explicit lifecycle cleanup, not an outlet. Historical accounting stays.
    pub fn reclaim(&mut self) {
        self.reclaim_fraction(1.0).expect("complete reclamation");
    }

    /// A caller-owned teardown effect, never reported as physical drainage.
    /// Removing a fraction lets timed scenes wind down without a visible pop.
    pub fn reclaim_fraction(&mut self, fraction: f64) -> Result<(), WaterError> {
        if !fraction.is_finite() || !(0.0..=1.0).contains(&fraction) {
            return Err(WaterError::InvalidInput);
        }
        if fraction == 0.0 {
            return Ok(());
        }
        for pool in &mut self.pools {
            for volume in &mut pool.volume {
                let removed = *volume * fraction;
                *volume -= removed;
                self.reclaimed += removed;
            }
            if fraction == 1.0 {
                pool.velocity.fill(0.0);
                pool.flux.fill(0.0);
                pool.donor_scale.fill(0.0);
            }
            // Credits are not conserved water; clear rather than release old
            // requests after explicit cleanup changes the available donor.
            pool.outlet_credit = [drips::Credit::default(); 2];
            pool.refresh_displacement();
        }
        for (parcel, spill) in self.parcels.iter_mut().zip(&mut self.spills) {
            let removed = parcel.volume * fraction;
            parcel.volume -= removed;
            self.reclaimed += removed;
            if let Some(spill) = spill {
                spill.tail.flow *= 1.0 - fraction;
                spill.head.flow *= 1.0 - fraction;
                for section in [&mut spill.tail, &mut spill.head] {
                    if let Some(offset) = &mut section.material_offset {
                        *offset *= (1.0 - fraction) as f32;
                    }
                }
            }
        }
        let mut i = 0;
        while i < self.parcels.len() {
            if self.parcels[i].volume == 0.0 {
                self.parcels.swap_remove(i);
                self.spills.swap_remove(i);
            } else {
                i += 1;
            }
        }
        Ok(())
    }

    pub fn stats(&self) -> WaterStats {
        WaterStats {
            splash_bursts: self.splash.bursts,
            splash_volume: self.splash.volume,
            splash_capacity_suppressed: self.splash.suppressed,
            injected: self.injected,
            pooled: self.pools.iter().flat_map(|p| &p.volume).sum(),
            in_flight: self.parcels.iter().map(|p| p.volume).sum(),
            drained: self.drained,
            reclaimed: self.reclaimed,
            displaced: self.pools.iter().flat_map(|p| &p.displaced).sum(),
            wet_columns: self
                .pools
                .iter()
                .flat_map(|p| &p.volume)
                .filter(|v| **v > 1.0e-8)
                .count(),
            parcels: self.parcels.len(),
            capacity_limited_ticks: self.capacity_limited_ticks,
            spill_merges: self.mix_stats.pairs,
            mixed_volume: self.mix_stats.volume,
            mixing_pair_checks: self.mix_stats.checks,
            drip_parcels_emitted: self.drip_parcels_emitted,
            impact_transfers: self.impact_transfers,
            stream_breakups: self.stream_breakups,
            stream_breakup_drops: self.stream_breakup_drops,
        }
    }
}

fn finite_coordinate(value: f64) -> bool {
    value.is_finite() && value.abs() <= 1.0e6
}

#[cfg(test)]
mod tests;
