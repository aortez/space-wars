//! Repeatable settling, impact, droplet, stream, deep-drain, and wet-support
//! comparison fixtures for #442 (feeding #443–#447).
//!
//! Each case freezes geometry, column widths, fixed timestep/substep bounds,
//! seeds, source schedules, and budgets, then records synchronized physical
//! traces and paired raw-geometry vs. production-rendered frames.

use super::{
    BED_PARCELS, DigitRainFixture, Profile, RetainedDrainFixture, WaterFixture, area, bed_water,
    frame as production_bed_frame, scene_unit, units,
};
use engine_common::{
    Camera2, RenderColor, RenderFrame, RenderLine, RenderPoint, RenderPolygon, RenderPrimitive,
    Stroke,
};
use engine_core::Vec2;
pub use engine_water::WaterProfile;
use engine_water::{Boundary, ParcelForm, PoolSpec, SUBSTEP, SpillSource, WaterConfig, WaterWorld};
use serde::Serialize;

/// Fixed caller step used across all comparison fixtures (60 Hz).
pub const COMPARISON_DT: f64 = 1.0 / 60.0;

/// Matches `render::meltdown::visible`: wet columns thinner than this height
/// (in meters) remain in the solver ledger but are not painted by the
/// production water renderer.
pub const PRODUCTION_MIN_VISIBLE_DEPTH: f64 = 0.25;

/// Named tolerances and initial engineering targets established from the
/// #442 baseline measurements for #443 (pool settling) and #444/#445
/// (compact drops and connected-stream breakup).
#[derive(Debug, Clone, Copy, Serialize)]
pub struct ComparisonContract {
    /// Maximum allowed relative conservation residual `|admitted - accounted| / admitted.max(1)`.
    pub max_relative_conservation_error: f64,
    /// Maximum allowed wave amplitude and roughness on the undisturbed closed basin.
    pub still_water_tolerance_m: f64,
    /// Target minimum reduction in late-window short-scale roughness for
    /// small-impulse shallow pools and quiet digit-rain tails (#443).
    pub target_small_roughness_reduction: f64,
    /// Target minimum retention of initial peak wave amplitude on the
    /// large-impulse shallow basin so big hits stay lively (#443).
    pub min_large_impact_peak_retention: f64,
    /// Target fraction of isolated rain and upward-splash droplets that remain
    /// compact rather than popping into long thin streaks (#444/#445).
    pub target_isolated_compact_fraction: f64,
}

pub const COMPARISON_CONTRACT: ComparisonContract = ComparisonContract {
    max_relative_conservation_error: 1e-6,
    still_water_tolerance_m: 1e-9,
    target_small_roughness_reduction: 0.50,
    min_large_impact_peak_retention: 0.75,
    target_isolated_compact_fraction: 1.0,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ComparisonCase {
    BasinStill,
    BasinSmallImpulse,
    BasinLargeImpulse,
    DigitRainTail,
    OutfallShutoff,
    IsolatedRainAndSplash,
    DeepAquariumDrain,
    ChangingWetSupport,
    ClockFloorWave,
}

impl ComparisonCase {
    pub const ALL: [Self; 9] = [
        Self::BasinStill,
        Self::BasinSmallImpulse,
        Self::BasinLargeImpulse,
        Self::DigitRainTail,
        Self::OutfallShutoff,
        Self::IsolatedRainAndSplash,
        Self::DeepAquariumDrain,
        Self::ChangingWetSupport,
        Self::ClockFloorWave,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::BasinStill => "basin-still",
            Self::BasinSmallImpulse => "basin-small-impulse",
            Self::BasinLargeImpulse => "basin-large-impulse",
            Self::DigitRainTail => "digit-rain-tail",
            Self::OutfallShutoff => "outfall-shutoff",
            Self::IsolatedRainAndSplash => "isolated-rain-and-splash",
            Self::DeepAquariumDrain => "deep-aquarium-drain",
            Self::ChangingWetSupport => "changing-wet-support",
            Self::ClockFloorWave => "clock-floor-wave",
        }
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::BasinStill => "Closed shallow basin (still control)",
            Self::BasinSmallImpulse => "Closed shallow basin (small raindrop impulse)",
            Self::BasinLargeImpulse => "Closed shallow basin (large heavy impulse)",
            Self::DigitRainTail => "Digit ledge rain then quiet settling tail",
            Self::OutfallShutoff => "Steady ledge outfall then source shutoff",
            Self::IsolatedRainAndSplash => "Isolated rain and upward splash droplets",
            Self::DeepAquariumDrain => "Deep aquarium drainage (half-full tank)",
            Self::ChangingWetSupport => "Changing wet digit support (8 -> 1 release)",
            Self::ClockFloorWave => "Clock-scale 64-col open floor wave burst",
        }
    }

    pub const fn total_ticks(self) -> u64 {
        match self {
            Self::BasinStill | Self::BasinSmallImpulse | Self::BasinLargeImpulse => 240,
            Self::DigitRainTail => 300,
            Self::OutfallShutoff => 270,
            Self::IsolatedRainAndSplash => 180,
            Self::DeepAquariumDrain => 180,
            Self::ChangingWetSupport => 210,
            Self::ClockFloorWave => 240,
        }
    }

    /// Representative capture ticks (early excitation, active response, late tail).
    pub const fn capture_ticks(self) -> &'static [u64] {
        match self {
            Self::BasinStill => &[1, 60, 240],
            Self::BasinSmallImpulse | Self::BasinLargeImpulse => &[18, 36, 90, 180, 240],
            Self::DigitRainTail => &[60, 120, 150, 210, 300],
            Self::OutfallShutoff => &[60, 120, 150, 210, 270],
            Self::IsolatedRainAndSplash => &[8, 24, 48, 72, 120],
            Self::DeepAquariumDrain => &[30, 75, 120, 180],
            Self::ChangingWetSupport => &[85, 92, 110, 150, 210],
            Self::ClockFloorWave => &[30, 60, 120, 180, 240],
        }
    }

    /// Inclusive `[start, end]` tick range used as the late-settling window.
    pub const fn late_window(self) -> (u64, u64) {
        match self {
            Self::BasinStill | Self::BasinSmallImpulse | Self::BasinLargeImpulse => (150, 240),
            Self::DigitRainTail => (180, 300),
            Self::OutfallShutoff => (180, 270),
            Self::IsolatedRainAndSplash => (90, 180),
            Self::DeepAquariumDrain => (120, 180),
            Self::ChangingWetSupport => (150, 210),
            Self::ClockFloorWave => (150, 240),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct FrozenConfig {
    pub case: &'static str,
    pub profile: &'static str,
    pub seed: Option<u64>,
    pub dt_s: f64,
    pub substep_limit_s: f64,
    pub total_ticks: u64,
    pub pool_count: usize,
    pub total_columns: usize,
    pub column_width_range_m: [f64; 2],
    pub gravity: f64,
    pub damping: f64,
    pub lateral_viscosity: f64,
    pub surface_tension: f64,
    pub stream_breakup_enabled: bool,
    pub impact_response: f64,
    pub max_speed: f64,
    pub max_parcels: usize,
    pub reserved_release_parcels: usize,
    pub mix_spills: bool,
    pub retain_spill_shapes: bool,
    pub has_drips: bool,
}

#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct TickSample {
    pub tick: u64,
    pub time_s: f64,
    pub wet_columns: usize,
    pub subpixel_wet_columns: usize,
    pub subpixel_volume: f64,
    pub mean_wet_depth: f64,
    pub peak_wave_amplitude: f64,
    pub rms_wave_amplitude: f64,
    pub relative_amplitude: f64,
    pub short_scale_roughness: f64,
    pub floor_short_scale_roughness: f64,
    pub max_column_jump: f64,
    pub max_face_speed: f64,
    pub digit_ledge_wet_columns: usize,
    pub digit_ledge_mean_depth: f64,
    pub digit_ledge_roughness: f64,
    pub digit_ledge_amplitude: f64,
    pub parcels: usize,
    pub attached_streams: usize,
    pub released_sheets: usize,
    pub batched_drips: usize,
    pub detached_compact_rendered: usize,
    pub detached_streak_rendered: usize,
    pub detached_culled_rendered: usize,
    pub scheduled: f64,
    pub admitted: f64,
    pub pooled: f64,
    pub in_flight: f64,
    pub drained: f64,
    pub reclaimed: f64,
    pub conservation_error: f64,
    pub capacity_limited_ticks: u64,
    pub source_limited_ticks: u64,
    pub drip_parcels_emitted: u64,
    pub impact_transfers: u64,
    pub stream_breakups: u64,
    pub stream_breakup_drops: u64,
    pub substeps: usize,
    pub raw_primitives: usize,
    pub rendered_primitives: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct CaseSummary {
    pub config: FrozenConfig,
    pub peak_wave_amplitude: f64,
    pub peak_wave_tick: u64,
    pub peak_short_scale_roughness: f64,
    pub late_mean_wave_amplitude: f64,
    pub late_mean_relative_amplitude: f64,
    pub late_mean_short_scale_roughness: f64,
    pub late_mean_floor_roughness: f64,
    pub late_mean_wet_depth: f64,
    pub late_mean_digit_roughness: f64,
    pub late_mean_digit_depth: f64,
    pub max_conservation_error: f64,
    pub final_scheduled: f64,
    pub final_admitted: f64,
    pub final_pooled: f64,
    pub final_in_flight: f64,
    pub final_drained: f64,
    pub final_reclaimed: f64,
    pub final_subpixel_volume: f64,
    pub max_parcels: usize,
    pub total_detached_compact_samples: u64,
    pub total_detached_streak_samples: u64,
    pub total_detached_culled_samples: u64,
    pub total_attached_stream_samples: u64,
    pub total_released_sheet_samples: u64,
    pub total_batched_drip_samples: u64,
    pub max_raw_primitives: usize,
    pub max_rendered_primitives: usize,
    pub final_capacity_limited_ticks: u64,
    pub final_source_limited_ticks: u64,
    pub final_drip_parcels_emitted: u64,
    pub final_impact_transfers: u64,
    pub final_stream_breakups: u64,
    pub final_stream_breakup_drops: u64,
}

#[derive(Debug, Clone)]
pub struct CaseRun {
    pub summary: CaseSummary,
    pub trace: Vec<TickSample>,
}

enum FixtureKind {
    Basin {
        water: WaterWorld,
        scheduled: f64,
        camera: Camera2,
        unit: f64,
    },
    DigitRain {
        fixture: Box<DigitRainFixture>,
        rain_ticks: u64,
        switch_digit_at: Option<(u64, u8)>,
    },
    Outfall {
        fixture: WaterFixture,
        feed_ticks: u64,
        scheduled: f64,
    },
    Aquarium {
        fixture: RetainedDrainFixture,
        scheduled: f64,
    },
}

pub struct ComparisonRunner {
    case: ComparisonCase,
    profile: WaterProfile,
    kind: FixtureKind,
    tick: u64,
    seed: Option<u64>,
    has_drips: bool,
}

impl ComparisonRunner {
    pub fn new(case: ComparisonCase, profile: WaterProfile) -> Self {
        let unit = scene_unit();
        let (kind, seed, has_drips) = match case {
            ComparisonCase::BasinStill
            | ComparisonCase::BasinSmallImpulse
            | ComparisonCase::BasinLargeImpulse => {
                let mut water = WaterWorld::new(
                    profile.apply(WaterConfig {
                        impact_response: 0.25,
                        ..bed_water()
                    }),
                    vec![PoolSpec {
                        left: units(-62.5),
                        column_width: units(5.0),
                        bed: vec![0.0; 25],
                        boundaries: [Boundary::Closed; 2],
                    }],
                )
                .unwrap();
                let mut scheduled = 0.0;
                for i in 0..25 {
                    let v = area(30.0);
                    water
                        .add_to_pool(0, units(-60.0 + i as f64 * 5.0), v)
                        .unwrap();
                    scheduled += v;
                }
                match case {
                    ComparisonCase::BasinSmallImpulse => {
                        let drop = area(3.0);
                        water
                            .add_falling(engine_water::Parcel {
                                position: Vec2::new(0.0, units(24.0) as f32),
                                velocity: Vec2::new(0.0, units(-32.3) as f32),
                                volume: drop,
                                duration: 0.087,
                                horizontal_bounds: None,
                            })
                            .unwrap();
                        scheduled += drop;
                    }
                    ComparisonCase::BasinLargeImpulse => {
                        let drop = area(18.0);
                        water
                            .add_falling(engine_water::Parcel {
                                position: Vec2::new(0.0, units(34.0) as f32),
                                velocity: Vec2::new(0.0, units(-83.0) as f32),
                                volume: drop,
                                duration: 1.0 / 60.0,
                                horizontal_bounds: None,
                            })
                            .unwrap();
                        scheduled += drop;
                    }
                    _ => {}
                }
                (
                    FixtureKind::Basin {
                        water,
                        scheduled,
                        camera: Camera2::new(
                            RenderPoint::new(0.0, units(14.0) as f32),
                            units(56.0) as f32,
                        ),
                        unit,
                    },
                    None,
                    false,
                )
            }
            ComparisonCase::DigitRainTail => (
                FixtureKind::DigitRain {
                    fixture: Box::new(DigitRainFixture::with_profile(8, 7, true, profile)),
                    rain_ticks: 120,
                    switch_digit_at: None,
                },
                Some(7),
                true,
            ),
            ComparisonCase::OutfallShutoff => {
                let fixture = WaterFixture::with_profile(10.0, false, Profile::Ledge, profile);
                let scheduled = fixture.water.stats().injected;
                (
                    FixtureKind::Outfall {
                        fixture,
                        feed_ticks: 120,
                        scheduled,
                    },
                    None,
                    false,
                )
            }
            ComparisonCase::IsolatedRainAndSplash => {
                let mut water = WaterWorld::new(
                    profile.apply(WaterConfig {
                        impact_response: 0.20,
                        max_parcels: BED_PARCELS,
                        exit_y: units(-60.0),
                        ..bed_water()
                    }),
                    vec![PoolSpec {
                        left: units(-80.0),
                        column_width: units(5.0),
                        bed: vec![units(-20.0); 32],
                        boundaries: [Boundary::Closed; 2],
                    }],
                )
                .unwrap();
                let mut scheduled = 0.0;
                for i in 0..32 {
                    let v = area(25.0);
                    water
                        .add_to_pool(0, units(-77.5 + i as f64 * 5.0), v)
                        .unwrap();
                    scheduled += v;
                }
                // Three isolated raindrops (small, medium, large) falling from
                // the canopy at Clock's rain speed and duration.
                for (x_units, vol_units) in [(-55.0, 1.5), (-35.0, 5.0), (-15.0, 12.0)] {
                    let v = area(vol_units);
                    water
                        .add_falling(engine_water::Parcel {
                            position: Vec2::new(units(x_units) as f32, units(44.0) as f32),
                            velocity: Vec2::new(0.0, units(-32.3) as f32),
                            volume: v,
                            duration: 0.087,
                            horizontal_bounds: None,
                        })
                        .unwrap();
                    scheduled += v;
                }
                // Three upward splash droplets rising through their apex and
                // descending back into the receiving basin.
                for (x_units, vx_units, vy_units, vol_units) in [
                    (12.0, -4.0, 34.0, 2.0),
                    (32.0, 3.0, 44.0, 5.0),
                    (54.0, 5.0, 54.0, 10.0),
                ] {
                    let v = area(vol_units);
                    water
                        .add_falling(engine_water::Parcel {
                            position: Vec2::new(units(x_units) as f32, units(-12.0) as f32),
                            velocity: Vec2::new(units(vx_units) as f32, units(vy_units) as f32),
                            volume: v,
                            duration: 0.087,
                            horizontal_bounds: None,
                        })
                        .unwrap();
                    scheduled += v;
                }
                (
                    FixtureKind::Basin {
                        water,
                        scheduled,
                        camera: Camera2::new(
                            RenderPoint::new(0.0, units(10.0) as f32),
                            units(88.0) as f32,
                        ),
                        unit,
                    },
                    None,
                    false,
                )
            }
            ComparisonCase::DeepAquariumDrain => {
                let fixture = RetainedDrainFixture::with_profile(177.5, profile);
                let scheduled = fixture.water.stats().injected;
                (FixtureKind::Aquarium { fixture, scheduled }, None, false)
            }
            ComparisonCase::ChangingWetSupport => (
                FixtureKind::DigitRain {
                    fixture: Box::new(DigitRainFixture::with_profile(8, 7, true, profile)),
                    rain_ticks: 90,
                    switch_digit_at: Some((90, 1)),
                },
                Some(7),
                true,
            ),
            ComparisonCase::ClockFloorWave => {
                // Live Clock 800x480 responsive-floor scale: two 64-column
                // pools (dx ~ 1.3 m) draining over a central gap, struck by
                // deterministic Meltdown/Rain-scale impacts then settling.
                let layout = crate::layout::Layout::new(800.0 / 480.0);
                let floor_unit = f64::from(layout.room_unit());
                let shape = crate::floor::responsive::FloorShape::clock(layout);
                let mut water = WaterWorld::new(
                    profile.apply(WaterConfig {
                        impact_response: 0.12,
                        max_parcels: BED_PARCELS,
                        exit_y: f64::from(layout.bounds_min.y),
                        ..crate::floor::responsive::water_config(layout)
                    }),
                    shape.pools_at(0.35).into(),
                )
                .unwrap();
                shape.configure_at(&mut water, 0.35);
                let mut scheduled = 0.0;
                for side in 0..2 {
                    let spec = water.pools()[side].spec().clone();
                    for i in 0..spec.bed.len() {
                        let vol = 4.5 * spec.column_width;
                        water
                            .add_to_pool(
                                side,
                                spec.left + (i as f64 + 0.5) * spec.column_width,
                                vol,
                            )
                            .unwrap();
                        scheduled += vol;
                    }
                }
                // Ten staggered Meltdown-scale drops landing across both halves.
                for (k, frac) in [
                    -0.82_f64, -0.64, -0.47, -0.31, -0.18, 0.16, 0.34, 0.51, 0.68, 0.85,
                ]
                .into_iter()
                .enumerate()
                {
                    let x = frac * shape.half_width;
                    let y = shape.floor_y + 14.0 + (k % 4) as f64 * 8.0;
                    let vol = 6.5;
                    water
                        .add_falling(engine_water::Parcel {
                            position: Vec2::new(x as f32, y as f32),
                            velocity: Vec2::new(0.0, -24.0),
                            volume: vol,
                            duration: 1.0 / 60.0,
                            horizontal_bounds: None,
                        })
                        .unwrap();
                    scheduled += vol;
                }
                (
                    FixtureKind::Basin {
                        water,
                        scheduled,
                        camera: Camera2::new(
                            RenderPoint::new(0.0, (shape.floor_y + 18.0) as f32),
                            64.0,
                        ),
                        unit: floor_unit,
                    },
                    None,
                    false,
                )
            }
        };
        Self {
            case,
            profile,
            kind,
            tick: 0,
            seed,
            has_drips,
        }
    }

    pub fn case(&self) -> ComparisonCase {
        self.case
    }

    pub fn profile(&self) -> WaterProfile {
        self.profile
    }

    pub fn tick(&self) -> u64 {
        self.tick
    }

    pub fn water(&self) -> &WaterWorld {
        match &self.kind {
            FixtureKind::Basin { water, .. } => water,
            FixtureKind::DigitRain { fixture, .. } => &fixture.water,
            FixtureKind::Outfall { fixture, .. } => &fixture.water,
            FixtureKind::Aquarium { fixture, .. } => &fixture.water,
        }
    }

    pub fn unit(&self) -> f64 {
        match &self.kind {
            FixtureKind::Basin { unit, .. } => *unit,
            FixtureKind::DigitRain { .. } | FixtureKind::Outfall { .. } => scene_unit(),
            FixtureKind::Aquarium { .. } => {
                f64::from(crate::layout::Layout::new(800.0 / 480.0).room_unit())
            }
        }
    }

    pub fn frozen_config(&self) -> FrozenConfig {
        let water = self.water();
        let cfg = water.config();
        let mut min_dx = f64::INFINITY;
        let mut max_dx = 0.0_f64;
        let mut total_columns = 0usize;
        for pool in water.pools() {
            let spec = pool.spec();
            min_dx = min_dx.min(spec.column_width);
            max_dx = max_dx.max(spec.column_width);
            total_columns += spec.bed.len();
        }
        FrozenConfig {
            case: self.case.id(),
            profile: self.profile.id(),
            seed: self.seed,
            dt_s: COMPARISON_DT,
            substep_limit_s: SUBSTEP,
            total_ticks: self.case.total_ticks(),
            pool_count: water.pools().len(),
            total_columns,
            column_width_range_m: [min_dx, max_dx],
            gravity: cfg.gravity,
            damping: cfg.damping,
            lateral_viscosity: cfg.lateral_viscosity,
            surface_tension: cfg.surface_tension,
            stream_breakup_enabled: cfg.stream_breakup.is_some(),
            impact_response: cfg.impact_response,
            max_speed: cfg.max_speed,
            max_parcels: cfg.max_parcels,
            reserved_release_parcels: cfg.reserved_release_parcels,
            mix_spills: cfg.mix_spills,
            retain_spill_shapes: cfg.retain_spill_shapes,
            has_drips: self.has_drips,
        }
    }

    pub fn step(&mut self) -> TickSample {
        self.tick += 1;
        match &mut self.kind {
            FixtureKind::Basin { water, .. } => {
                water.step(COMPARISON_DT).unwrap();
            }
            FixtureKind::DigitRain {
                fixture,
                rain_ticks,
                switch_digit_at,
            } => {
                if let Some((at, digit)) = *switch_digit_at
                    && self.tick == at
                {
                    fixture.set_digit(digit).unwrap();
                }
                fixture.step(self.tick <= *rain_ticks);
            }
            FixtureKind::Outfall {
                fixture,
                feed_ticks,
                scheduled,
            } => {
                let before = fixture.water.stats().injected;
                fixture.step(COMPARISON_DT, self.tick <= *feed_ticks);
                *scheduled += (fixture.water.stats().injected - before).max(0.0);
            }
            FixtureKind::Aquarium { fixture, .. } => {
                fixture.step(COMPARISON_DT);
            }
        }
        self.sample()
    }

    pub fn production_frame(&self) -> RenderFrame {
        match &self.kind {
            FixtureKind::Basin {
                water,
                camera,
                unit,
                ..
            } => {
                let mut frame = production_bed_frame(
                    water,
                    *unit,
                    f64::from(camera.center.x) / *unit,
                    f64::from(camera.center.y) / *unit,
                    f64::from(camera.height) / *unit,
                );
                frame.camera = *camera;
                frame
            }
            FixtureKind::DigitRain { fixture, .. } => fixture.frame(),
            FixtureKind::Outfall { fixture, .. } => fixture.frame(),
            FixtureKind::Aquarium { fixture, .. } => fixture.frame(),
        }
    }

    /// Raw solver geometry frame using the exact same camera and supports as
    /// `production_frame()`, without trapezoidal edge smoothing or renderer
    /// drop/ribbon heuristics. Subpixel wet columns (< `PRODUCTION_MIN_VISIBLE_DEPTH`)
    /// are painted in amber so subpixel liquid stays visibly distinct from drainage.
    pub fn raw_frame(&self) -> RenderFrame {
        let production = self.production_frame();
        raw_water_frame(self.water(), production.camera, self.unit() as f32)
    }

    pub fn sample(&self) -> TickSample {
        let scheduled = match &self.kind {
            FixtureKind::Basin { scheduled, .. }
            | FixtureKind::Outfall { scheduled, .. }
            | FixtureKind::Aquarium { scheduled, .. } => *scheduled,
            FixtureKind::DigitRain { fixture, .. } => fixture.scheduled_volume(),
        };
        let source_limited = match &self.kind {
            FixtureKind::DigitRain { fixture, .. } => fixture.source_limited_ticks(),
            _ => 0,
        };
        let digit_pool_start = match &self.kind {
            FixtureKind::DigitRain { .. } => Some(2),
            _ => None,
        };
        let rendered_primitives = count_primitives(&self.production_frame());
        let raw_primitives = count_primitives(&self.raw_frame());
        measure_world(
            self.water(),
            self.tick,
            COMPARISON_DT,
            self.unit() as f32,
            scheduled,
            source_limited,
            digit_pool_start,
            raw_primitives,
            rendered_primitives,
        )
    }

    pub fn run_all(case: ComparisonCase, profile: WaterProfile) -> CaseRun {
        let mut runner = Self::new(case, profile);
        let config = runner.frozen_config();
        let total = case.total_ticks();
        let mut trace = Vec::with_capacity(total as usize);
        for _ in 0..total {
            trace.push(runner.step());
        }
        let summary = summarize(config, case.late_window(), &trace);
        CaseRun { summary, trace }
    }
}

pub fn count_primitives(frame: &RenderFrame) -> usize {
    frame
        .layers
        .iter()
        .map(|layer| layer.primitives.len())
        .sum()
}

/// Renders raw represented water geometry directly from `WaterWorld`:
/// - Unsmoothed flat-top column rectangles (blue for visible depth, amber for
///   wet subpixel films `< PRODUCTION_MIN_VISIBLE_DEPTH`).
/// - Raw `SpillRibbon` quads in cyan outline + fill.
/// - Detached parcels as square centroid markers with velocity vector arrows
///   (`position -> position + velocity * duration`).
pub fn raw_water_frame(water: &WaterWorld, camera: Camera2, unit: f32) -> RenderFrame {
    let mut frame = RenderFrame::new(camera);
    let bed_color = RenderColor::rgb(0.28, 0.38, 0.44);
    let raw_col_fill = RenderColor::rgba(0.10, 0.56, 0.88, 0.90);
    let raw_col_edge = RenderColor::rgb(0.68, 0.94, 1.0);
    let subpixel_fill = RenderColor::rgb(0.96, 0.72, 0.20);
    let ribbon_fill = RenderColor::rgba(0.18, 0.76, 0.94, 0.72);
    let ribbon_edge = RenderColor::rgb(0.85, 0.98, 1.0);
    let sheet_fill = RenderColor::rgba(0.16, 0.84, 0.66, 0.76);
    let sheet_edge = RenderColor::rgb(0.75, 1.0, 0.92);
    let parcel_fill = RenderColor::rgb(0.98, 0.42, 0.34);
    let velocity_color = RenderColor::rgb(1.0, 0.88, 0.32);

    let line_width = (0.6 * unit).max(0.05);
    let min_subpixel_height = (0.45 * unit) as f64;

    for pool in water.pools() {
        if !pool.enabled() {
            continue;
        }
        for c in pool.columns() {
            let thickness = 4.0 * f64::from(unit) * libm::hypot(c.bed_slope(), 1.0);
            frame.push_primitive(
                -1,
                RenderPrimitive::Polygon(RenderPolygon::filled(
                    vec![
                        RenderPoint::new(c.left as f32, (c.bed_edges[0] - thickness) as f32),
                        RenderPoint::new(
                            (c.left + c.width) as f32,
                            (c.bed_edges[1] - thickness) as f32,
                        ),
                        RenderPoint::new((c.left + c.width) as f32, c.bed_edges[1] as f32),
                        RenderPoint::new(c.left as f32, c.bed_edges[0] as f32),
                    ],
                    bed_color,
                )),
            );
            if c.volume <= 0.0 {
                continue;
            }
            let depth = c.surface - c.bed;
            let is_subpixel = depth < PRODUCTION_MIN_VISIBLE_DEPTH;
            let top = if is_subpixel {
                c.bed + depth.max(min_subpixel_height)
            } else {
                c.surface
            };
            let fill = if is_subpixel {
                subpixel_fill
            } else {
                raw_col_fill
            };
            let rect = vec![
                RenderPoint::new(c.left as f32, c.bed as f32),
                RenderPoint::new((c.left + c.width) as f32, c.bed as f32),
                RenderPoint::new((c.left + c.width) as f32, top as f32),
                RenderPoint::new(c.left as f32, top as f32),
            ];
            frame.push_primitive(
                1,
                RenderPrimitive::Polygon(RenderPolygon {
                    points: rect,
                    fill: Some(engine_common::Fill::new(fill)),
                    stroke: Some(Stroke::new(raw_col_edge, line_width * 0.6)),
                }),
            );
        }
    }

    let use_authoritative = water.config().stream_breakup.is_some();
    for (index, parcel) in water.parcels().iter().enumerate() {
        if use_authoritative {
            match water.parcel_form(index) {
                Some(ParcelForm::Stream(ribbon)) => {
                    for quad in ribbon.quads() {
                        let points = quad.iter().map(|p| RenderPoint::new(p.x, p.y)).collect();
                        frame.push_primitive(
                            2,
                            RenderPrimitive::Polygon(RenderPolygon {
                                points,
                                fill: Some(engine_common::Fill::new(ribbon_fill)),
                                stroke: Some(Stroke::new(ribbon_edge, line_width * 0.6)),
                            }),
                        );
                    }
                    continue;
                }
                Some(ParcelForm::Sheet(ribbon)) => {
                    for quad in ribbon.quads() {
                        let points = quad.iter().map(|p| RenderPoint::new(p.x, p.y)).collect();
                        frame.push_primitive(
                            2,
                            RenderPrimitive::Polygon(RenderPolygon {
                                points,
                                fill: Some(engine_common::Fill::new(sheet_fill)),
                                stroke: Some(Stroke::new(sheet_edge, line_width * 0.6)),
                            }),
                        );
                    }
                    continue;
                }
                Some(ParcelForm::Droplet(drop)) => {
                    let points = drop
                        .outline()
                        .iter()
                        .map(|p| RenderPoint::new(p.x, p.y))
                        .collect();
                    frame.push_primitive(
                        2,
                        RenderPrimitive::Polygon(RenderPolygon {
                            points,
                            fill: Some(engine_common::Fill::new(parcel_fill)),
                            stroke: Some(Stroke::new(velocity_color, line_width * 0.4)),
                        }),
                    );
                    let tip = drop.center + parcel.velocity * parcel.duration as f32;
                    frame.push_primitive(
                        3,
                        RenderPrimitive::Line(RenderLine::new(
                            RenderPoint::new(drop.center.x, drop.center.y),
                            RenderPoint::new(tip.x, tip.y),
                            Stroke::new(velocity_color, line_width),
                        )),
                    );
                    continue;
                }
                None => continue,
            }
        }
        if let Some(ribbon) = water.spill_ribbon(index) {
            for quad in ribbon.quads() {
                let points = quad
                    .iter()
                    .map(|p| RenderPoint::new(p.x, p.y))
                    .collect::<Vec<_>>();
                frame.push_primitive(
                    2,
                    RenderPrimitive::Polygon(RenderPolygon {
                        points,
                        fill: Some(engine_common::Fill::new(ribbon_fill)),
                        stroke: Some(Stroke::new(ribbon_edge, line_width * 0.6)),
                    }),
                );
            }
            continue;
        }
        let half = ((parcel.volume as f32).sqrt() * 0.5).max(0.5 * unit);
        let p = parcel.position;
        frame.push_primitive(
            2,
            RenderPrimitive::Polygon(RenderPolygon::filled(
                vec![
                    RenderPoint::new(p.x - half, p.y - half),
                    RenderPoint::new(p.x + half, p.y - half),
                    RenderPoint::new(p.x + half, p.y + half),
                    RenderPoint::new(p.x - half, p.y + half),
                ],
                parcel_fill,
            )),
        );
        let tip = p + parcel.velocity * parcel.duration as f32;
        frame.push_primitive(
            3,
            RenderPrimitive::Line(RenderLine::new(
                RenderPoint::new(p.x, p.y),
                RenderPoint::new(tip.x, tip.y),
                Stroke::new(velocity_color, line_width),
            )),
        );
    }

    frame
}

#[allow(clippy::too_many_arguments)]
pub fn measure_world(
    water: &WaterWorld,
    tick: u64,
    dt: f64,
    unit: f32,
    scheduled: f64,
    source_limited_ticks: u64,
    digit_pool_start: Option<usize>,
    raw_primitives: usize,
    rendered_primitives: usize,
) -> TickSample {
    let stats = water.stats();
    let mut wet_columns = 0usize;
    let mut subpixel_wet_columns = 0usize;
    let mut subpixel_volume = 0.0_f64;
    let mut depth_sum = 0.0_f64;
    let mut peak_wave_amplitude = 0.0_f64;
    let mut sq_amp_sum = 0.0_f64;
    let mut amp_count = 0usize;
    let mut sq_rough_sum = 0.0_f64;
    let mut rough_count = 0usize;
    let mut floor_sq_rough = 0.0_f64;
    let mut floor_rough_count = 0usize;
    let mut max_column_jump = 0.0_f64;
    let mut max_face_speed = 0.0_f64;

    let mut digit_wet = 0usize;
    let mut digit_depth_sum = 0.0_f64;
    let mut digit_sq_rough = 0.0_f64;
    let mut digit_rough_count = 0usize;
    let mut digit_peak_amp = 0.0_f64;

    for (pool_idx, pool) in water.pools().iter().enumerate() {
        if !pool.enabled() {
            continue;
        }
        let is_digit = digit_pool_start.is_some_and(|start| pool_idx >= start);
        let cols: Vec<_> = pool.columns().collect();
        for c in &cols {
            if c.volume > 0.0 {
                let d = (c.surface - c.bed).max(0.0);
                wet_columns += 1;
                depth_sum += d;
                if d < PRODUCTION_MIN_VISIBLE_DEPTH {
                    subpixel_wet_columns += 1;
                    subpixel_volume += c.volume;
                }
                max_face_speed = max_face_speed.max(c.velocity.abs());
                if is_digit {
                    digit_wet += 1;
                    digit_depth_sum += d;
                }
            }
        }
        // Contiguous wet runs with continuous beds (matching pool surface continuity
        // on flat and sloped beds while splitting across discrete bed steps).
        let mut run_start = 0usize;
        while run_start < cols.len() {
            if cols[run_start].volume <= 0.0 {
                run_start += 1;
                continue;
            }
            let mut run_end = run_start + 1;
            while run_end < cols.len()
                && cols[run_end].volume > 0.0
                && (cols[run_end - 1].bed_edges[1] - cols[run_end].bed_edges[0]).abs() <= 1e-9
            {
                run_end += 1;
            }
            let run = &cols[run_start..run_end];
            if run.len() >= 2 {
                let mean_surface = run.iter().map(|c| c.surface).sum::<f64>() / run.len() as f64;
                for c in run {
                    let dev = (c.surface - mean_surface).abs();
                    peak_wave_amplitude = peak_wave_amplitude.max(dev);
                    sq_amp_sum += dev * dev;
                    amp_count += 1;
                    if is_digit {
                        digit_peak_amp = digit_peak_amp.max(dev);
                    }
                }
                for pair in run.windows(2) {
                    let jump = (pair[1].surface - pair[0].surface).abs();
                    max_column_jump = max_column_jump.max(jump);
                }
                if run.len() == 2 {
                    let jump = (run[1].surface - run[0].surface).abs();
                    sq_rough_sum += jump * jump;
                    rough_count += 1;
                    if is_digit {
                        digit_sq_rough += jump * jump;
                        digit_rough_count += 1;
                    } else {
                        floor_sq_rough += jump * jump;
                        floor_rough_count += 1;
                    }
                } else {
                    for tri in run.windows(3) {
                        let curv =
                            0.5 * (tri[0].surface - 2.0 * tri[1].surface + tri[2].surface).abs();
                        sq_rough_sum += curv * curv;
                        rough_count += 1;
                        if is_digit {
                            digit_sq_rough += curv * curv;
                            digit_rough_count += 1;
                        } else {
                            floor_sq_rough += curv * curv;
                            floor_rough_count += 1;
                        }
                    }
                }
            }
            run_start = run_end;
        }
    }

    let mut attached_streams = 0usize;
    let mut released_sheets = 0usize;
    let mut batched_drips = 0usize;
    let mut detached_compact_rendered = 0usize;
    let mut detached_streak_rendered = 0usize;
    let mut detached_culled_rendered = 0usize;

    let use_authoritative = water.config().stream_breakup.is_some();
    for (index, parcel) in water.parcels().iter().enumerate() {
        let source = water.spill_source(index);
        if matches!(source, Some(SpillSource::Drip { .. })) {
            batched_drips += 1;
        }
        if use_authoritative {
            match water.parcel_form(index) {
                Some(ParcelForm::Stream(_)) => attached_streams += 1,
                Some(ParcelForm::Sheet(_)) => released_sheets += 1,
                Some(ParcelForm::Droplet(drop)) => {
                    if drop.half_width < 0.05 * unit {
                        detached_culled_rendered += 1;
                    } else {
                        detached_compact_rendered += 1;
                    }
                }
                None => {}
            }
            continue;
        }
        if water.spill_ribbon(index).is_some() {
            match source {
                Some(SpillSource::Release { .. }) => released_sheets += 1,
                _ => attached_streams += 1,
            }
            continue;
        }
        // Mirror `render::meltdown::render_water_colors` exact detached branch.
        let travel = parcel.velocity.length() * parcel.duration as f32;
        if (parcel.volume as f32) < 0.05 * unit * travel.max(0.5 * unit) {
            detached_culled_rendered += 1;
        } else if travel < (parcel.volume as f32).sqrt() {
            detached_compact_rendered += 1;
        } else {
            detached_streak_rendered += 1;
        }
    }

    let mean_wet_depth = if wet_columns > 0 {
        depth_sum / wet_columns as f64
    } else {
        0.0
    };
    let rms_wave_amplitude = if amp_count > 0 {
        (sq_amp_sum / amp_count as f64).sqrt()
    } else {
        0.0
    };
    let short_scale_roughness = if rough_count > 0 {
        (sq_rough_sum / rough_count as f64).sqrt()
    } else {
        0.0
    };
    let floor_short_scale_roughness = if floor_rough_count > 0 {
        (floor_sq_rough / floor_rough_count as f64).sqrt()
    } else {
        0.0
    };
    let relative_amplitude = if mean_wet_depth > 1e-9 {
        peak_wave_amplitude / mean_wet_depth
    } else {
        0.0
    };
    let digit_ledge_mean_depth = if digit_wet > 0 {
        digit_depth_sum / digit_wet as f64
    } else {
        0.0
    };
    let digit_ledge_roughness = if digit_rough_count > 0 {
        (digit_sq_rough / digit_rough_count as f64).sqrt()
    } else {
        0.0
    };
    let accounted = stats.pooled + stats.in_flight + stats.drained + stats.reclaimed;
    let conservation_error = (stats.injected - accounted).abs();

    TickSample {
        tick,
        time_s: tick as f64 * dt,
        wet_columns,
        subpixel_wet_columns,
        subpixel_volume,
        mean_wet_depth,
        peak_wave_amplitude,
        rms_wave_amplitude,
        relative_amplitude,
        short_scale_roughness,
        floor_short_scale_roughness,
        max_column_jump,
        max_face_speed,
        digit_ledge_wet_columns: digit_wet,
        digit_ledge_mean_depth,
        digit_ledge_roughness,
        digit_ledge_amplitude: digit_peak_amp,
        parcels: stats.parcels,
        attached_streams,
        released_sheets,
        batched_drips,
        detached_compact_rendered,
        detached_streak_rendered,
        detached_culled_rendered,
        scheduled,
        admitted: stats.injected,
        pooled: stats.pooled,
        in_flight: stats.in_flight,
        drained: stats.drained,
        reclaimed: stats.reclaimed,
        conservation_error,
        capacity_limited_ticks: stats.capacity_limited_ticks,
        source_limited_ticks,
        drip_parcels_emitted: stats.drip_parcels_emitted,
        impact_transfers: stats.impact_transfers,
        stream_breakups: stats.stream_breakups,
        stream_breakup_drops: stats.stream_breakup_drops,
        substeps: (dt / SUBSTEP).ceil().max(1.0) as usize,
        raw_primitives,
        rendered_primitives,
    }
}

fn summarize(config: FrozenConfig, late_window: (u64, u64), trace: &[TickSample]) -> CaseSummary {
    let mut peak_wave_amplitude = 0.0_f64;
    let mut peak_wave_tick = 0u64;
    let mut peak_short_scale_roughness = 0.0_f64;
    let mut max_conservation_error = 0.0_f64;
    let mut max_parcels = 0usize;
    let mut max_raw_primitives = 0usize;
    let mut max_rendered_primitives = 0usize;

    let mut late_count = 0usize;
    let mut late_amp = 0.0_f64;
    let mut late_rel_amp = 0.0_f64;
    let mut late_rough = 0.0_f64;
    let mut late_floor_rough = 0.0_f64;
    let mut late_depth = 0.0_f64;
    let mut late_digit_rough = 0.0_f64;
    let mut late_digit_depth = 0.0_f64;

    let mut total_detached_compact_samples = 0u64;
    let mut total_detached_streak_samples = 0u64;
    let mut total_detached_culled_samples = 0u64;
    let mut total_attached_stream_samples = 0u64;
    let mut total_released_sheet_samples = 0u64;
    let mut total_batched_drip_samples = 0u64;

    for s in trace {
        if s.peak_wave_amplitude > peak_wave_amplitude {
            peak_wave_amplitude = s.peak_wave_amplitude;
            peak_wave_tick = s.tick;
        }
        peak_short_scale_roughness = peak_short_scale_roughness.max(s.short_scale_roughness);
        max_conservation_error = max_conservation_error.max(s.conservation_error);
        max_parcels = max_parcels.max(s.parcels);
        max_raw_primitives = max_raw_primitives.max(s.raw_primitives);
        max_rendered_primitives = max_rendered_primitives.max(s.rendered_primitives);

        total_detached_compact_samples += s.detached_compact_rendered as u64;
        total_detached_streak_samples += s.detached_streak_rendered as u64;
        total_detached_culled_samples += s.detached_culled_rendered as u64;
        total_attached_stream_samples += s.attached_streams as u64;
        total_released_sheet_samples += s.released_sheets as u64;
        total_batched_drip_samples += s.batched_drips as u64;

        if s.tick >= late_window.0 && s.tick <= late_window.1 {
            late_count += 1;
            late_amp += s.peak_wave_amplitude;
            late_rel_amp += s.relative_amplitude;
            late_rough += s.short_scale_roughness;
            late_floor_rough += s.floor_short_scale_roughness;
            late_depth += s.mean_wet_depth;
            late_digit_rough += s.digit_ledge_roughness;
            late_digit_depth += s.digit_ledge_mean_depth;
        }
    }
    let inv_late = if late_count > 0 {
        1.0 / late_count as f64
    } else {
        0.0
    };
    let last = trace.last().copied().unwrap_or_default();
    CaseSummary {
        config,
        peak_wave_amplitude,
        peak_wave_tick,
        peak_short_scale_roughness,
        late_mean_wave_amplitude: late_amp * inv_late,
        late_mean_relative_amplitude: late_rel_amp * inv_late,
        late_mean_short_scale_roughness: late_rough * inv_late,
        late_mean_floor_roughness: late_floor_rough * inv_late,
        late_mean_wet_depth: late_depth * inv_late,
        late_mean_digit_roughness: late_digit_rough * inv_late,
        late_mean_digit_depth: late_digit_depth * inv_late,
        max_conservation_error,
        final_scheduled: last.scheduled,
        final_admitted: last.admitted,
        final_pooled: last.pooled,
        final_in_flight: last.in_flight,
        final_drained: last.drained,
        final_reclaimed: last.reclaimed,
        final_subpixel_volume: last.subpixel_volume,
        max_parcels,
        total_detached_compact_samples,
        total_detached_streak_samples,
        total_detached_culled_samples,
        total_attached_stream_samples,
        total_released_sheet_samples,
        total_batched_drip_samples,
        max_raw_primitives,
        max_rendered_primitives,
        final_capacity_limited_ticks: last.capacity_limited_ticks,
        final_source_limited_ticks: last.source_limited_ticks,
        final_drip_parcels_emitted: last.drip_parcels_emitted,
        final_impact_transfers: last.impact_transfers,
        final_stream_breakups: last.stream_breakups,
        final_stream_breakup_drops: last.stream_breakup_drops,
    }
}

pub fn trace_to_csv(trace: &[TickSample]) -> String {
    use std::fmt::Write;
    let mut out = String::from(
        "tick,time_s,wet_columns,subpixel_wet_columns,subpixel_volume,mean_wet_depth,peak_wave_amplitude,rms_wave_amplitude,relative_amplitude,short_scale_roughness,floor_short_scale_roughness,max_column_jump,max_face_speed,digit_ledge_wet_columns,digit_ledge_mean_depth,digit_ledge_roughness,digit_ledge_amplitude,parcels,attached_streams,released_sheets,batched_drips,detached_compact_rendered,detached_streak_rendered,detached_culled_rendered,scheduled,admitted,pooled,in_flight,drained,reclaimed,conservation_error,capacity_limited_ticks,source_limited_ticks,drip_parcels_emitted,impact_transfers,stream_breakups,stream_breakup_drops,substeps,raw_primitives,rendered_primitives\n",
    );
    for s in trace {
        writeln!(
            out,
            "{},{:.6},{},{},{:.6},{:.6},{:.6},{:.6},{:.6},{:.6},{:.6},{:.6},{:.6},{},{:.6},{:.6},{:.6},{},{},{},{},{},{},{},{:.6},{:.6},{:.6},{:.6},{:.6},{:.6},{:.9},{},{},{},{},{},{},{},{},{}",
            s.tick,
            s.time_s,
            s.wet_columns,
            s.subpixel_wet_columns,
            s.subpixel_volume,
            s.mean_wet_depth,
            s.peak_wave_amplitude,
            s.rms_wave_amplitude,
            s.relative_amplitude,
            s.short_scale_roughness,
            s.floor_short_scale_roughness,
            s.max_column_jump,
            s.max_face_speed,
            s.digit_ledge_wet_columns,
            s.digit_ledge_mean_depth,
            s.digit_ledge_roughness,
            s.digit_ledge_amplitude,
            s.parcels,
            s.attached_streams,
            s.released_sheets,
            s.batched_drips,
            s.detached_compact_rendered,
            s.detached_streak_rendered,
            s.detached_culled_rendered,
            s.scheduled,
            s.admitted,
            s.pooled,
            s.in_flight,
            s.drained,
            s.reclaimed,
            s.conservation_error,
            s.capacity_limited_ticks,
            s.source_limited_ticks,
            s.drip_parcels_emitted,
            s.impact_transfers,
            s.stream_breakups,
            s.stream_breakup_drops,
            s.substeps,
            s.raw_primitives,
            s.rendered_primitives,
        )
        .unwrap();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comparison_fixtures_are_deterministic_conservative_and_separate_forcing() {
        let mut summaries = std::collections::HashMap::new();
        for case in ComparisonCase::ALL {
            let run_a = ComparisonRunner::run_all(case, WaterProfile::BaselineV1);
            let run_b = ComparisonRunner::run_all(case, WaterProfile::BaselineV1);
            assert_eq!(run_a.trace.len(), case.total_ticks() as usize);
            assert_eq!(
                trace_to_csv(&run_a.trace),
                trace_to_csv(&run_b.trace),
                "deterministic replay for {}",
                case.id()
            );
            for sample in &run_a.trace {
                let bound =
                    COMPARISON_CONTRACT.max_relative_conservation_error * sample.admitted.max(1.0);
                assert!(
                    sample.conservation_error <= bound,
                    "{} tick {} conservation error {} > {bound}",
                    case.id(),
                    sample.tick,
                    sample.conservation_error
                );
                assert!(
                    sample.scheduled + 1e-6 >= sample.admitted,
                    "{} tick {} admitted {} > scheduled {}",
                    case.id(),
                    sample.tick,
                    sample.admitted,
                    sample.scheduled
                );
            }
            summaries.insert(case, run_a.summary);
        }

        // Disturbance-free, small-impact, and large-impact basins are clearly ordered.
        let still = &summaries[&ComparisonCase::BasinStill];
        let small = &summaries[&ComparisonCase::BasinSmallImpulse];
        let large = &summaries[&ComparisonCase::BasinLargeImpulse];
        assert!(still.peak_wave_amplitude <= COMPARISON_CONTRACT.still_water_tolerance_m);
        assert!(still.peak_short_scale_roughness <= COMPARISON_CONTRACT.still_water_tolerance_m);
        assert!(small.peak_wave_amplitude > 0.01);
        assert!(large.peak_wave_amplitude > small.peak_wave_amplitude * 2.0);
        assert!(large.peak_short_scale_roughness > small.peak_short_scale_roughness);

        // Baseline isolated rain + upward splash exhibits the renderer's
        // compact-vs-streak switch (`speed * duration < volume.sqrt()`).
        let drops = &summaries[&ComparisonCase::IsolatedRainAndSplash];
        assert!(drops.total_detached_compact_samples > 0);
        assert!(drops.total_detached_streak_samples > 0);

        // Steady outfall builds attached ribbons and drains substantially after shutoff.
        let outfall = &summaries[&ComparisonCase::OutfallShutoff];
        assert!(outfall.total_attached_stream_samples > 0);

        // Deep aquarium produces released sheets and drains without reclamation.
        let aquarium = &summaries[&ComparisonCase::DeepAquariumDrain];
        assert!(aquarium.total_released_sheet_samples > 0);
        assert!(aquarium.final_drained > 0.0);
        assert_eq!(aquarium.final_reclaimed, 0.0);

        // Changing wet support (`8 -> 1` at tick 90) releases wet ledge columns
        // conservatively into detached parcels (set_pool_supports pushes None spills).
        let support = &summaries[&ComparisonCase::ChangingWetSupport];
        assert!(support.final_admitted > 0.0);
        assert_eq!(support.final_reclaimed, 0.0);
        assert!(support.max_parcels > 0);
        assert!(support.total_detached_compact_samples + support.total_detached_streak_samples > 0);
    }

    #[test]
    fn candidate_profile_meets_443_pool_settling_targets_while_preserving_waves_and_drainage() {
        for case in ComparisonCase::ALL {
            let base = ComparisonRunner::run_all(case, WaterProfile::BaselineV1);
            let cand = ComparisonRunner::run_all(case, WaterProfile::CandidateV1);
            assert_eq!(base.summary.config.profile, "baseline-v1");
            assert_eq!(cand.summary.config.profile, "candidate-v1");
            for s in &cand.trace {
                let bound =
                    COMPARISON_CONTRACT.max_relative_conservation_error * s.admitted.max(1.0);
                assert!(
                    s.conservation_error <= bound,
                    "{} candidate tick {} conservation error {}",
                    case.id(),
                    s.tick,
                    s.conservation_error
                );
            }
            eprintln!(
                "{:<26} peakAmp {:6.4}->{:6.4} ({:5.1}%) | lateAmp {:6.4}->{:6.4} | flrRgh {:6.4}->{:6.4} ({:5.1}%) | digRgh {:6.4}->{:6.4} | depth {:6.3}->{:6.3} | drain {:6.2}->{:6.2}",
                case.id(),
                base.summary.peak_wave_amplitude,
                cand.summary.peak_wave_amplitude,
                if base.summary.peak_wave_amplitude > 1e-9 {
                    100.0 * cand.summary.peak_wave_amplitude / base.summary.peak_wave_amplitude
                } else {
                    100.0
                },
                base.summary.late_mean_wave_amplitude,
                cand.summary.late_mean_wave_amplitude,
                base.summary.late_mean_floor_roughness,
                cand.summary.late_mean_floor_roughness,
                if base.summary.late_mean_floor_roughness > 1e-9 {
                    100.0
                        * (1.0
                            - cand.summary.late_mean_floor_roughness
                                / base.summary.late_mean_floor_roughness)
                } else {
                    0.0
                },
                base.summary.late_mean_digit_roughness,
                cand.summary.late_mean_digit_roughness,
                base.summary.late_mean_wet_depth,
                cand.summary.late_mean_wet_depth,
                base.summary.final_drained,
                cand.summary.final_drained,
            );
        }

        // Still water remains exact.
        let still =
            ComparisonRunner::run_all(ComparisonCase::BasinStill, WaterProfile::CandidateV1);
        assert!(still.summary.peak_wave_amplitude <= COMPARISON_CONTRACT.still_water_tolerance_m);
        assert!(
            still.summary.peak_short_scale_roughness <= COMPARISON_CONTRACT.still_water_tolerance_m
        );

        // Small impulse: >= 50% late short-scale roughness reduction at identical remaining depth.
        let small_b =
            ComparisonRunner::run_all(ComparisonCase::BasinSmallImpulse, WaterProfile::BaselineV1);
        let small_c =
            ComparisonRunner::run_all(ComparisonCase::BasinSmallImpulse, WaterProfile::CandidateV1);
        assert!(
            (small_b.summary.late_mean_wet_depth - small_c.summary.late_mean_wet_depth).abs()
                < 1e-6
        );
        let small_rough_reduction = 1.0
            - small_c.summary.late_mean_short_scale_roughness
                / small_b.summary.late_mean_short_scale_roughness;
        assert!(
            small_rough_reduction >= COMPARISON_CONTRACT.target_small_roughness_reduction,
            "small-impulse roughness reduction {:.1}% < {:.1}%",
            small_rough_reduction * 100.0,
            COMPARISON_CONTRACT.target_small_roughness_reduction * 100.0
        );

        // Large impulse: retains >= 75% of initial peak wave amplitude while still calming late roughness.
        let large_b =
            ComparisonRunner::run_all(ComparisonCase::BasinLargeImpulse, WaterProfile::BaselineV1);
        let large_c =
            ComparisonRunner::run_all(ComparisonCase::BasinLargeImpulse, WaterProfile::CandidateV1);
        let peak_retention =
            large_c.summary.peak_wave_amplitude / large_b.summary.peak_wave_amplitude;
        assert!(
            peak_retention >= COMPARISON_CONTRACT.min_large_impact_peak_retention,
            "large-impulse peak retention {:.1}% < {:.1}%",
            peak_retention * 100.0,
            COMPARISON_CONTRACT.min_large_impact_peak_retention * 100.0
        );
        assert!(
            large_c.summary.late_mean_short_scale_roughness
                < large_b.summary.late_mean_short_scale_roughness * 0.5,
            "large-impulse late roughness should also drop sharply"
        );

        // Digit rain tail: even while delayed drip cascades continue down the
        // 7-row digit during ticks 180..300, the floor pools calm substantially
        // without artificially shifting drainage.
        let digit_b =
            ComparisonRunner::run_all(ComparisonCase::DigitRainTail, WaterProfile::BaselineV1);
        let digit_c =
            ComparisonRunner::run_all(ComparisonCase::DigitRainTail, WaterProfile::CandidateV1);
        let floor_rough_reduction = 1.0
            - digit_c.summary.late_mean_floor_roughness / digit_b.summary.late_mean_floor_roughness;
        assert!(
            floor_rough_reduction >= 0.40,
            "digit-rain-tail floor roughness reduction {:.1}% < 40.0%",
            floor_rough_reduction * 100.0,
        );
        let digit_drain_rel = ((digit_c.summary.final_drained - digit_b.summary.final_drained)
            / digit_b.summary.final_drained.max(1e-6))
        .abs();
        assert!(
            digit_drain_rel < 0.08,
            "digit-rain-tail drainage shifted too much: base={:.3} cand={:.3} ({:.1}%)",
            digit_b.summary.final_drained,
            digit_c.summary.final_drained,
            digit_drain_rel * 100.0
        );

        // Outfall shutoff: receiver pool also calms >= 50% in late roughness
        // while keeping >= 75% of the initial impact peak.
        let out_b =
            ComparisonRunner::run_all(ComparisonCase::OutfallShutoff, WaterProfile::BaselineV1);
        let out_c =
            ComparisonRunner::run_all(ComparisonCase::OutfallShutoff, WaterProfile::CandidateV1);
        let out_rough_reduction = 1.0
            - out_c.summary.late_mean_short_scale_roughness
                / out_b.summary.late_mean_short_scale_roughness;
        assert!(
            out_rough_reduction >= COMPARISON_CONTRACT.target_small_roughness_reduction,
            "outfall-shutoff roughness reduction {:.1}% < {:.1}%",
            out_rough_reduction * 100.0,
            COMPARISON_CONTRACT.target_small_roughness_reduction * 100.0
        );
        assert!(
            out_c.summary.peak_wave_amplitude
                >= out_b.summary.peak_wave_amplitude
                    * COMPARISON_CONTRACT.min_large_impact_peak_retention
        );

        // Isolated rain and splash: receiver pool calms sharply (>= 50%) while
        // keeping impact peak height intact.
        let iso_b = ComparisonRunner::run_all(
            ComparisonCase::IsolatedRainAndSplash,
            WaterProfile::BaselineV1,
        );
        let iso_c = ComparisonRunner::run_all(
            ComparisonCase::IsolatedRainAndSplash,
            WaterProfile::CandidateV1,
        );
        let iso_rough_reduction = 1.0
            - iso_c.summary.late_mean_short_scale_roughness
                / iso_b.summary.late_mean_short_scale_roughness;
        assert!(
            iso_rough_reduction >= COMPARISON_CONTRACT.target_small_roughness_reduction,
            "isolated-rain-and-splash roughness reduction {:.1}% < {:.1}%",
            iso_rough_reduction * 100.0,
            COMPARISON_CONTRACT.target_small_roughness_reduction * 100.0
        );
        assert!(
            iso_c.summary.peak_wave_amplitude
                >= iso_b.summary.peak_wave_amplitude
                    * COMPARISON_CONTRACT.min_large_impact_peak_retention
        );

        // Clock-scale 64-col open sloped floor: strong late roughness calming
        // while keeping big waves and drainage nearly identical.
        let flr_b =
            ComparisonRunner::run_all(ComparisonCase::ClockFloorWave, WaterProfile::BaselineV1);
        let flr_c =
            ComparisonRunner::run_all(ComparisonCase::ClockFloorWave, WaterProfile::CandidateV1);
        let flr_rough_reduction = 1.0
            - flr_c.summary.late_mean_short_scale_roughness
                / flr_b.summary.late_mean_short_scale_roughness;
        assert!(
            flr_rough_reduction >= COMPARISON_CONTRACT.target_small_roughness_reduction,
            "clock-floor-wave roughness reduction {:.1}% < {:.1}%",
            flr_rough_reduction * 100.0,
            COMPARISON_CONTRACT.target_small_roughness_reduction * 100.0
        );
        assert!(
            flr_c.summary.peak_wave_amplitude
                >= flr_b.summary.peak_wave_amplitude
                    * COMPARISON_CONTRACT.min_large_impact_peak_retention
        );
        let flr_drain_rel = ((flr_c.summary.final_drained - flr_b.summary.final_drained)
            / flr_b.summary.final_drained.max(1e-6))
        .abs();
        assert!(
            flr_drain_rel < 0.05,
            "clock-floor-wave drain shifted by {:.1}%",
            flr_drain_rel * 100.0
        );

        // Deep aquarium drainage remains within 5% of baseline with zero reclamation.
        let aq_b =
            ComparisonRunner::run_all(ComparisonCase::DeepAquariumDrain, WaterProfile::BaselineV1);
        let aq_c =
            ComparisonRunner::run_all(ComparisonCase::DeepAquariumDrain, WaterProfile::CandidateV1);
        assert_eq!(aq_c.summary.final_reclaimed, 0.0);
        let aq_rel = ((aq_c.summary.final_drained - aq_b.summary.final_drained)
            / aq_b.summary.final_drained)
            .abs();
        assert!(
            aq_rel < 0.05,
            "aquarium drain shifted by {:.1}%",
            aq_rel * 100.0
        );
    }

    #[test]
    fn controlled_ablation_proves_viscosity_and_capillary_both_contribute_without_choking_drain() {
        let run_basin = |drop_vol: f64, vy: f64, nu: f64, sigma: f64| -> (f64, f64, f64) {
            let mut water = WaterWorld::new(
                WaterConfig {
                    impact_response: 0.25,
                    lateral_viscosity: nu,
                    surface_tension: sigma,
                    ..WaterProfile::BaselineV1.apply(bed_water())
                },
                vec![PoolSpec {
                    left: units(-62.5),
                    column_width: units(5.0),
                    bed: vec![0.0; 25],
                    boundaries: [Boundary::Closed; 2],
                }],
            )
            .unwrap();
            for i in 0..25 {
                water
                    .add_to_pool(0, units(-60.0 + i as f64 * 5.0), area(30.0))
                    .unwrap();
            }
            water
                .add_falling(engine_water::Parcel {
                    position: Vec2::new(0.0, units(28.0) as f32),
                    velocity: Vec2::new(0.0, units(vy) as f32),
                    volume: area(drop_vol),
                    duration: 1.0 / 60.0,
                    horizontal_bounds: None,
                })
                .unwrap();
            let mut peak_amp = 0.0_f64;
            let mut late_rgh = 0.0_f64;
            let mut late_amp = 0.0_f64;
            for tick in 1..=240 {
                water.step(COMPARISON_DT).unwrap();
                let s = measure_world(
                    &water,
                    tick,
                    COMPARISON_DT,
                    scene_unit() as f32,
                    0.0,
                    0,
                    None,
                    0,
                    0,
                );
                peak_amp = peak_amp.max(s.peak_wave_amplitude);
                if tick >= 150 {
                    late_rgh += s.short_scale_roughness;
                    late_amp += s.peak_wave_amplitude;
                }
            }
            (peak_amp, late_amp / 91.0, late_rgh / 91.0)
        };

        let run_open_floor = |nu: f64, sigma: f64| -> (f64, f64) {
            let mut water = WaterWorld::new(
                WaterConfig {
                    impact_response: 0.12,
                    lateral_viscosity: nu,
                    surface_tension: sigma,
                    ..WaterProfile::BaselineV1.apply(bed_water())
                },
                vec![PoolSpec {
                    left: 0.0,
                    column_width: units(3.0),
                    bed: vec![0.0; 22],
                    boundaries: [Boundary::Closed, Boundary::Spill { lip: 0.0 }],
                }],
            )
            .unwrap();
            for i in 0..22 {
                water
                    .add_to_pool(0, (i as f64 + 0.5) * units(3.0), units(3.0) * 0.45)
                    .unwrap();
            }
            for tick in 1..=120 {
                if tick % 4 == 0 {
                    let col = (tick as usize * 7) % 20;
                    water
                        .add_falling(engine_water::Parcel {
                            position: Vec2::new(
                                ((col as f64 + 0.5) * units(3.0)) as f32,
                                units(18.0) as f32,
                            ),
                            velocity: Vec2::new(0.0, units(-32.3) as f32),
                            volume: area(2.0),
                            duration: 0.087,
                            horizontal_bounds: None,
                        })
                        .unwrap();
                }
                water.step(COMPARISON_DT).unwrap();
            }
            let mut floor_late_rgh = 0.0;
            for tick in 121..=240 {
                water.step(COMPARISON_DT).unwrap();
                if tick >= 150 {
                    let s = measure_world(
                        &water,
                        tick,
                        COMPARISON_DT,
                        scene_unit() as f32,
                        0.0,
                        0,
                        None,
                        0,
                        0,
                    );
                    floor_late_rgh += s.short_scale_roughness;
                }
            }
            (floor_late_rgh / 91.0, water.stats().drained)
        };

        let base_sm = run_basin(3.0, -32.3, 0.0, 0.0);
        let visc_sm = run_basin(3.0, -32.3, 2.2, 0.0);
        let both_sm = run_basin(3.0, -32.3, 2.2, 4.0);
        let base_lg = run_basin(18.0, -83.0, 0.0, 0.0);
        let both_lg = run_basin(18.0, -83.0, 2.2, 4.0);
        let (flr_rgh_base, flr_drain_base) = run_open_floor(0.0, 0.0);
        let (flr_rgh_visc, flr_drain_visc) = run_open_floor(2.2, 0.0);
        let (flr_rgh_both, flr_drain_both) = run_open_floor(2.2, 4.0);

        // Lateral viscosity provides the bulk of short-scale spike damping.
        assert!(visc_sm.2 < base_sm.2 * 0.15);
        // Capillary surface tension reduces late roughness further without killing impact peaks.
        assert!(both_sm.2 < visc_sm.2);
        assert!(both_lg.0 >= base_lg.0 * 0.90);
        // Open draining floor stays calm and preserves bulk drainage (stress-free lip BC).
        assert!(flr_rgh_visc < flr_rgh_base * 0.40);
        assert!(flr_rgh_both < flr_rgh_base * 0.35);
        assert!(
            ((flr_drain_visc - flr_drain_base) / flr_drain_base).abs() < 0.05,
            "visc shifted open drain: {flr_drain_base:.3} -> {flr_drain_visc:.3}"
        );
        assert!(
            ((flr_drain_both - flr_drain_base) / flr_drain_base).abs() < 0.05,
            "visc+cap shifted open drain: {flr_drain_base:.3} -> {flr_drain_both:.3}"
        );
    }

    #[test]
    fn candidate_profile_meets_444_droplet_and_stream_breakup_targets() {
        for case in ComparisonCase::ALL {
            let b = ComparisonRunner::run_all(case, WaterProfile::BaselineV1);
            let c = ComparisonRunner::run_all(case, WaterProfile::CandidateV1);
            eprintln!(
                "{:<26} streams {:5}->{:5} | sheets {:5}->{:5} | compact {:5}->{:5} | streak {:5}->{:5} | breakups {:4} (drops {:4}) | drain {:6.2}->{:6.2}",
                case.id(),
                b.summary.total_attached_stream_samples,
                c.summary.total_attached_stream_samples,
                b.summary.total_released_sheet_samples,
                c.summary.total_released_sheet_samples,
                b.summary.total_detached_compact_samples,
                c.summary.total_detached_compact_samples,
                b.summary.total_detached_streak_samples,
                c.summary.total_detached_streak_samples,
                c.summary.final_stream_breakups,
                c.summary.final_stream_breakup_drops,
                b.summary.final_drained,
                c.summary.final_drained,
            );
            // Under CandidateV1, detached parcels never pop into speed*duration streaks.
            assert_eq!(
                c.summary.total_detached_streak_samples,
                0,
                "{}: candidate must not emit detached speed*duration streaks",
                case.id()
            );
        }

        // Isolated rain and upward splash: 100% compact droplets across flight.
        let iso = ComparisonRunner::run_all(
            ComparisonCase::IsolatedRainAndSplash,
            WaterProfile::CandidateV1,
        );
        assert!(iso.summary.total_detached_compact_samples > 0);
        assert_eq!(iso.summary.total_detached_streak_samples, 0);
        let compact_fraction = iso.summary.total_detached_compact_samples as f64
            / (iso.summary.total_detached_compact_samples
                + iso.summary.total_detached_streak_samples) as f64;
        assert!(compact_fraction >= COMPARISON_CONTRACT.target_isolated_compact_fraction);

        // Outfall shutoff: connected stream while fed (ticks 1..=120), then
        // conservative breakup into finite drops as the outfall narrows.
        let out =
            ComparisonRunner::run_all(ComparisonCase::OutfallShutoff, WaterProfile::CandidateV1);
        let fed_breakups = out.trace[119].stream_breakups;
        assert_eq!(
            fed_breakups, 0,
            "actively fed waterfall must stay connected without spurious breakup"
        );
        assert!(out.summary.total_attached_stream_samples > 0);
        assert!(
            out.summary.final_stream_breakups > 0,
            "narrowing shutoff stream should separate into drops"
        );
        assert!(out.summary.total_detached_compact_samples > 0);

        // Changing wet support (`8 -> 1`): released wet digit strips keep Sheet form.
        let sup = ComparisonRunner::run_all(
            ComparisonCase::ChangingWetSupport,
            WaterProfile::CandidateV1,
        );
        assert!(
            sup.summary.total_released_sheet_samples > 0,
            "released wet digit strips should retain Sheet form"
        );
        assert_eq!(sup.summary.final_reclaimed, 0.0);

        // Deep aquarium: thick attached waterfalls and deep sheets stay intact.
        let aq =
            ComparisonRunner::run_all(ComparisonCase::DeepAquariumDrain, WaterProfile::CandidateV1);
        assert!(aq.summary.total_attached_stream_samples > 0);
        assert!(aq.summary.total_released_sheet_samples > 0);
        assert_eq!(aq.summary.final_stream_breakups, 0);
    }
}
