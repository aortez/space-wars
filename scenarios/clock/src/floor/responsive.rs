//! Volume-driven floor actuators shared by Clock water events and the test bed.
//! This is kinematic scenery, not a simulated pressure/hinge mechanism.
use engine_common::ClockWaterProfile;
use engine_core::Vec2;
use engine_rapier::world::{
    BodyId, BodyKind, BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec, PhysicsId,
    PhysicsWorld,
};
use engine_water::{
    Boundary, PoolGeometry, PoolSpec, SolidBox, SplashConfig, SplashVariation, WaterConfig,
    WaterError, WaterProfile, WaterWorld,
};

use crate::layout::Layout;

mod retained;

pub(crate) const MAX_COLUMNS: usize = 64;

/// Varied Lively, selected in the drain testbed. An event seed changes the fan
/// without consuming Rain's source RNG or Meltdown's material RNG. At the
/// room's old pull it needed water at 24 of the room's units a second and came
/// every 0.25 to 0.55 s; both are slowed by 2.17 as the water is on the
/// cabinet, and go with the room's pace at `layout`.
pub(crate) fn drain_splash(seed: u64, layout: Layout) -> SplashConfig {
    let pace = f64::from(layout.room_pace());
    let unit = f64::from(layout.room_unit());
    SplashConfig {
        min_speed: 11.1 * pace * unit,
        interval: 0.54 / pace,
        variation: Some(SplashVariation {
            seed,
            max_interval: 1.19 / pace,
        }),
        ..SplashConfig::default()
    }
}

/// Selected default water physics profile adopted across Clock events,
/// responsive floors, and water fixtures (#446). Historical `BaselineV1`
/// remains available via `WaterProfile::BaselineV1` in comparison tooling.
pub(crate) const WATER_PROFILE: WaterProfile = WaterProfile::CandidateV1;

/// Reports the active profile of a live `WaterWorld` honestly from its actual
/// solver configuration.
pub(crate) fn reported_water_profile(config: WaterConfig) -> ClockWaterProfile {
    if config.lateral_viscosity > 0.0
        || config.surface_tension > 0.0
        || config.stream_breakup.is_some()
    {
        ClockWaterProfile::CandidateV1
    } else {
        ClockWaterProfile::BaselineV1
    }
}

/// Water that falls at the room's pull, tuned with [`WATER_PROFILE`]. The
/// engine's damping and speed limit were set for the room's old pull of 400 of
/// its units a second squared, 85 m/s² on the cabinet; they are 0.8 and 1000
/// slowed by sqrt(85 / 18), 2.17, so that the water keeps its shape at the
/// world's 18 m/s², and go with the room's pace on another display.
pub(crate) fn water_config(layout: Layout) -> WaterConfig {
    let pace = f64::from(layout.room_pace());
    WATER_PROFILE.apply(WaterConfig {
        gravity: f64::from(crate::arena::gravity(layout)),
        damping: 0.369 * pace,
        exit_y: f64::from(layout.bounds_min.y),
        max_speed: 461.0 * pace * f64::from(layout.room_unit()),
        ..WaterConfig::default()
    })
}

#[derive(Clone, Copy)]
pub(crate) struct FloorShape {
    pub half_width: f64,
    pub floor_y: f64,
    pub max_gap: f64,
    pub max_drop: f64,
    pub thickness: f64,
    pub columns: usize,
    pub load_depth: f64,
}

/// Clearance around a moving panel in meters.
const PANEL_CLEARANCE: f64 = 0.213;

impl FloorShape {
    pub fn clock(layout: Layout) -> Self {
        Self {
            half_width: f64::from(layout.bounds_max.x),
            floor_y: f64::from(layout.floor_y),
            max_gap: f64::from(layout.drain_half_width()),
            max_drop: f64::from(layout.pitch * 0.35),
            thickness: f64::from(layout.floor_y - layout.bounds_min.y) + 4.25,
            columns: MAX_COLUMNS,
            load_depth: f64::from(layout.pitch),
        }
    }

    pub fn pools(self) -> [PoolSpec; 2] {
        self.pools_at(0.0)
    }

    /// Initialize a new shower at the retained panels' actual pose. This is
    /// empty-water construction, not an instantaneous move of occupied pools.
    pub fn pools_at(self, opening: f64) -> [PoolSpec; 2] {
        assert!((1..=MAX_COLUMNS).contains(&self.columns));
        let gap = opening * self.max_gap;
        let outlet = self.outlet(opening);
        std::array::from_fn(|side| PoolSpec {
            left: if side == 0 { -self.half_width } else { gap },
            column_width: (self.half_width - gap) / self.columns as f64,
            bed: self.bed_edges(side, opening)[..self.columns]
                .iter()
                .map(|e| e[0].min(e[1]))
                .collect(),
            boundaries: if side == 0 {
                [Boundary::Closed, outlet]
            } else {
                [outlet, Boundary::Closed]
            },
        })
    }

    pub fn configure(self, water: &mut WaterWorld) {
        self.configure_at(water, 0.0);
    }

    pub fn configure_at(self, water: &mut WaterWorld, opening: f64) {
        for side in 0..2 {
            water
                .configure_sloped_bed(side, &self.bed_edges(side, opening)[..self.columns])
                .unwrap();
            // Free outfalls follow the moving lip. Moving outlet channels
            // every tick would detach material history and open seams.
            water.set_outlet_channel(side, 1 - side, None).unwrap();
        }
        self.configure_solids(water, opening);
    }

    fn configure_solids(self, water: &mut WaterWorld, opening: f64) {
        water.set_solid_boxes(&self.panel_solids(opening)).unwrap();
    }

    pub fn panel_solids(self, opening: f64) -> [SolidBox; 2] {
        std::array::from_fn(|side| {
            let (center, angle) = self.panel_pose(side, opening);
            SolidBox::new(center, self.panel_half_extents(), angle).unwrap()
        })
    }

    fn bed_edges(self, side: usize, opening: f64) -> [[f64; 2]; MAX_COLUMNS] {
        let drop = opening * self.max_drop;
        std::array::from_fn(|i| {
            std::array::from_fn(|edge| {
                let fraction = (i + edge) as f64 / self.columns as f64;
                self.floor_y - drop * if side == 0 { fraction } else { 1.0 - fraction }
            })
        })
    }

    fn outlet(self, opening: f64) -> Boundary {
        if opening * self.max_gap > 0.001 {
            Boundary::Spill {
                lip: self.floor_y - opening * self.max_drop,
            }
        } else {
            Boundary::Closed
        }
    }

    pub fn panel_half_extents(self) -> Vec2 {
        Vec2::new(
            (self.half_width * 0.6) as f32,
            (self.thickness * 0.5) as f32,
        )
    }

    /// Top of a panel, also used by lightweight solid-block contact. Callers
    /// must restrict X to a panel: the gap itself has no supporting surface.
    pub fn surface_y(self, x: f64, opening: f64) -> f64 {
        let gap = opening * self.max_gap;
        self.floor_y
            - opening * self.max_drop * (self.half_width - x.abs()) / (self.half_width - gap)
    }

    pub fn panel_pose(self, side: usize, opening: f64) -> (Vec2, f32) {
        let sign = if side == 0 { -1.0 } else { 1.0 };
        let angle = libm::atan(opening * self.max_drop / (self.half_width - opening * self.max_gap))
            as f32
            * sign;
        let endpoint = Vec2::new(
            (opening * self.max_gap) as f32 * sign,
            (self.floor_y - opening * self.max_drop) as f32,
        );
        let half = self.panel_half_extents();
        (
            endpoint + Vec2::new(sign * half.x, -half.y).rotate_radians(angle),
            angle,
        )
    }

    pub fn panel_points(self, side: usize, opening: f64) -> [Vec2; 4] {
        let (center, angle) = self.panel_pose(side, opening);
        let half = self.panel_half_extents();
        [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
            .map(|(x, y)| center + Vec2::new(x * half.x, y * half.y).rotate_radians(angle))
    }

    pub(crate) fn apply(
        self,
        water: &mut WaterWorld,
        opening: f64,
        dt: f64,
    ) -> Result<(), WaterError> {
        self.move_water(water, opening, dt, false)
    }

    fn move_water(
        self,
        water: &mut WaterWorld,
        opening: f64,
        dt: f64,
        actuated: bool,
    ) -> Result<(), WaterError> {
        let gap = opening * self.max_gap;
        let left = self.bed_edges(0, opening);
        let right = self.bed_edges(1, opening);
        let outlet = self.outlet(opening);
        let changes = [
            PoolGeometry {
                pool: 0,
                left: -self.half_width,
                column_width: (self.half_width - gap) / self.columns as f64,
                bed_edges: &left[..self.columns],
                boundaries: [Boundary::Closed, outlet],
            },
            PoolGeometry {
                pool: 1,
                left: gap,
                column_width: (self.half_width - gap) / self.columns as f64,
                bed_edges: &right[..self.columns],
                boundaries: [outlet, Boundary::Closed],
            },
        ];
        if actuated {
            water.actuate_sloped_pools(&changes, dt)?;
        } else {
            water.move_sloped_pools(&changes, dt)?;
        }
        // A capacity deferral must retain both the old pools and old solids.
        self.configure_solids(water, opening);
        Ok(())
    }
}

#[derive(Clone)]
pub(crate) struct ResponsiveFloor {
    pub shape: FloorShape,
    pub opening: f64,
    pub load: f64,
    pub deferrals: u64,
    pub clearance_holds: u64,
    filtered_load: f64,
    hold: f64,
    opening_speed: f64,
}

impl ResponsiveFloor {
    pub fn new(shape: FloorShape, initial_depth: f64) -> Self {
        Self {
            shape,
            opening: 0.0,
            load: initial_depth,
            deferrals: 0,
            clearance_holds: 0,
            filtered_load: initial_depth,
            hold: 0.0,
            opening_speed: 0.0,
        }
    }

    /// Call once per simulation step, before stepping water and moving the
    /// persistent colliders. A rejected update keeps all three in the old pose.
    pub fn step(&mut self, water: &mut WaterWorld, dt: f64, hull: Option<(Vec2, f64)>) {
        let s = self.shape;
        self.load = water.pools()[..2]
            .iter()
            .flat_map(|p| p.columns())
            .map(|c| c.volume)
            .sum::<f64>()
            / (s.half_width * 2.0);
        let incoming_volume: f64 = water
            .parcels()
            .iter()
            .enumerate()
            .filter(|(i, p)| {
                // The floor's own departing stream is not incoming rain. Counting
                // it would latch the hatch open while arbitrarily thin films drain.
                let outgoing = match water.spill_source(*i) {
                    Some(engine_water::SpillSource::Outlet { pool, .. }) => pool < 2,
                    Some(engine_water::SpillSource::Junction { outlets }) => {
                        outlets.iter().all(|id| *id < 4)
                    }
                    _ => false,
                };
                !outgoing
                    && (p.position.x as f64).abs() < s.max_gap + s.load_depth
                    && p.position.y as f64 > s.floor_y - self.opening * s.max_drop
                    && (p.position.y as f64) < s.floor_y + 2.0 * s.load_depth
            })
            .map(|(_, p)| p.volume)
            .sum();
        // Stay below the engine's quasi-static movement bound, including the
        // change in slope caused by horizontal retraction of the inner edge.
        let safe_step =
            water.gravity() * dt * dt * 0.4 / s.max_drop * (1.0 - s.max_gap / s.half_width);
        let next = self.next_opening(dt, hull, incoming_volume, safe_step);
        if (next - self.opening).abs() > 1e-9 {
            match s.apply(water, next, dt) {
                Ok(()) => self.opening = next,
                Err(WaterError::Capacity) => self.deferrals += 1,
                Err(e) => panic!("bounded responsive floor: {e}"),
            }
        }
    }

    /// After an event releases its water, the live player retains the panels.
    /// Close at the same bounded speed and keep the passage clear of its hull.
    pub fn step_dry(&mut self, dt: f64, hull: Option<(Vec2, f64)>) {
        self.load = 0.0;
        // No water rides the panels, so only their own speeds bound them.
        self.opening = self.next_opening(dt, hull, 0.0, f64::INFINITY);
    }

    /// The opening after this step, which moves it by at most `safe_step`.
    fn next_opening(
        &mut self,
        dt: f64,
        hull: Option<(Vec2, f64)>,
        incoming_volume: f64,
        safe_step: f64,
    ) -> f64 {
        let s = self.shape;
        self.filtered_load += (self.load - self.filtered_load) * dt / (0.35 + dt);
        let mut target = if self.load < 1e-6 && self.filtered_load < 1e-4 {
            0.0
        } else {
            (self.filtered_load / s.load_depth).clamp(0.0, 1.0).sqrt()
        };
        let clearance = hull.filter(|(p, radius)| {
            // A closed seam is a supporting floor, not an occupied passage.
            // Standing there must not open the hatch in an otherwise dry room.
            self.opening > 1e-6
                && (p.x as f64).abs() < self.opening * s.max_gap + radius + 2.0 * PANEL_CLEARANCE
                && p.y as f64 - radius < s.floor_y + 2.0 * PANEL_CLEARANCE
                && p.y as f64 + radius
                    > s.floor_y - self.opening * s.max_drop - s.thickness - 2.0 * PANEL_CLEARANCE
        });
        // A handful of vanishing residual films must not repeatedly extend the
        // delay at the storm's peak opening. Measurable nearby runoff still
        // delays closing; it is never included in the floor-weight signal.
        if clearance.is_some() || incoming_volume > s.load_depth.powi(2) * 0.02 {
            self.hold = 0.5;
        }
        if self.hold > 0.0 {
            self.hold = (self.hold - dt).max(0.0);
            target = target.max(self.opening);
            if let Some((_, radius)) = clearance {
                target = target.max(((radius + PANEL_CLEARANCE) / s.max_gap).min(1.0));
                self.clearance_holds += 1;
            }
        }
        let speed = if target > self.opening { 0.16 } else { 0.06 };
        let limit = (speed * dt).min(safe_step);
        let next = self.opening + (target - self.opening).clamp(-limit, limit);
        // The panels move only by more than 1e-9: land on the target rather
        // than stop a rounding residue short of it, which they then keep.
        if (target - next).abs() <= 1e-9 {
            target
        } else {
            next
        }
    }

    /// The passive and player duck use identical panel poses and persistent IDs.
    pub fn insert_panels(&self, world: &mut PhysicsWorld) {
        self.insert_panels_at(world, crate::arena::ids::canonical::RESPONSIVE_PANELS.start);
    }

    pub fn insert_panels_at(&self, world: &mut PhysicsWorld, first_id: u64) {
        for side in 0..2 {
            let id = PhysicsId::new(first_id + side as u64);
            let (position, angle) = self.shape.panel_pose(side, self.opening);
            let half = self.shape.panel_half_extents();
            assert!(world.insert_body(
                BodyId::new(id, BodyRole::PRIMARY),
                BodySpec {
                    kind: BodyKind::KinematicPosition,
                    position,
                    angle,
                    ..BodySpec::default()
                },
                &[ColliderSpec::cuboid(
                    ColliderId::new(id, ColliderRole::PRIMARY, 0),
                    half.x,
                    half.y
                )]
            ));
        }
    }

    pub fn move_panels(&self, world: &mut PhysicsWorld) {
        self.move_panels_at(world, crate::arena::ids::canonical::RESPONSIVE_PANELS.start);
    }

    pub fn move_panels_at(&self, world: &mut PhysicsWorld, first_id: u64) {
        for side in 0..2 {
            let (position, angle) = self.shape.panel_pose(side, self.opening);
            assert!(world.set_next_kinematic_pose(
                BodyId::new(PhysicsId::new(first_id + side as u64), BodyRole::PRIMARY),
                position,
                angle
            ));
        }
    }
}
