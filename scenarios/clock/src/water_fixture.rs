//! Deterministic presentation test bed, not another launcher scenario. The
//! headless client tests capture this through the production raster/vector paths.
use engine_common::{
    Camera2, RenderColor, RenderFrame, RenderPoint, RenderPolygon, RenderPrimitive,
};
use engine_water::{Boundary, PoolSpec, WaterConfig, WaterProfile, WaterWorld};

pub mod comparison;
mod digit_rain;
pub use digit_rain::DigitRainFixture;
mod drain;
pub use drain::{
    DRAIN_SPLASH_CASES, DRAIN_SPLASH_SEEDS, DrainFixture, DrainSplashCase, SplashTreatment,
};
mod impact;
pub use impact::ImpactFixture;
mod responsive;
pub use responsive::ResponsiveFloorFixture;
mod retained;
pub use retained::{RETAINED_DEPTHS, RetainedDrainFixture};

/// The test beds' ceiling: a parcel falls 2.17 times as long at the world's
/// pull as at the room's old one, so this is 2.17 times the old 256.
const BED_PARCELS: usize = 556;

/// The water of the test beds and benchmarks: the cabinet's room at the
/// world's pull, as Clock's water events have theirs.
pub fn bed_water() -> WaterConfig {
    crate::floor::responsive::water_config(crate::layout::Layout::new(4.0 / 3.0))
}

/// The test beds' scenes are laid out in the cabinet's room units, as the
/// cabinet's room once was: this is one of them, a 480th of its room's
/// height, in meters.
pub fn scene_unit() -> f64 {
    f64::from(crate::layout::Layout::new(4.0 / 3.0).room_unit())
}

/// `length` of the cabinet's room units, in meters.
fn units(length: f64) -> f64 {
    length * scene_unit()
}

/// `volume` of the cabinet's room units squared, in square meters.
fn area(volume: f64) -> f64 {
    volume * scene_unit().powi(2)
}

#[derive(Clone, Copy, Debug)]
pub enum Profile {
    Ledge,
    Steps,
    Ramp,
}

impl Profile {
    pub fn name(self) -> &'static str {
        match self {
            Self::Ledge => "ledge",
            Self::Steps => "steps",
            Self::Ramp => "ramp",
        }
    }
}

pub struct WaterFixture {
    pub water: WaterWorld,
    depth: f64,
    mirrored: bool,
}

impl WaterFixture {
    /// A ledge, steps or a ramp holding water `depth` deep, in the cabinet's
    /// room units, over a collector.
    pub fn new(depth: f64, mirrored: bool, profile: Profile) -> Self {
        Self::with_profile(
            depth,
            mirrored,
            profile,
            crate::floor::responsive::WATER_PROFILE,
        )
    }

    pub fn with_profile(
        depth: f64,
        mirrored: bool,
        profile: Profile,
        water_profile: WaterProfile,
    ) -> Self {
        assert!(depth.is_finite() && depth > 0.0 && depth <= 30.0);
        let depth = units(depth);
        let mut bed: Vec<f64> = match profile {
            Profile::Ledge => vec![0.0],
            Profile::Steps => vec![9.0, 6.0, 3.0, 0.0],
            Profile::Ramp => vec![0.0; 16],
        }
        .into_iter()
        .map(units)
        .collect();
        let boundaries = if mirrored {
            bed.reverse();
            [Boundary::Spill { lip: 0.0 }, Boundary::Closed]
        } else {
            [Boundary::Closed, Boundary::Spill { lip: 0.0 }]
        };
        let dx = units(40.0) / bed.len() as f64;
        let left = if mirrored { 0.0 } else { units(-40.0) };
        let mut water = WaterWorld::new(
            water_profile.apply(WaterConfig {
                exit_y: units(-100.0),
                max_parcels: BED_PARCELS,
                ..bed_water()
            }),
            vec![
                PoolSpec {
                    left,
                    column_width: dx,
                    bed,
                    boundaries,
                },
                PoolSpec {
                    left: if mirrored { units(-160.0) } else { 0.0 },
                    column_width: units(5.0),
                    bed: vec![units(-60.0); 32],
                    boundaries: [Boundary::Closed; 2],
                },
            ],
        )
        .unwrap();
        if matches!(profile, Profile::Ramp) {
            let at = |i: usize| {
                if mirrored {
                    i as f64 * units(0.4)
                } else {
                    (16 - i) as f64 * units(0.4)
                }
            };
            let edges: Vec<_> = (0..16).map(|i| [at(i), at(i + 1)]).collect();
            water.configure_sloped_bed(0, &edges).unwrap();
        }
        for i in 0..water.pools()[0].spec().bed.len() {
            water
                .add_to_pool(0, left + (i as f64 + 0.5) * dx, depth * dx)
                .unwrap();
        }
        Self {
            water,
            depth,
            mirrored,
        }
    }

    pub fn step(&mut self, dt: f64, feeding: bool) {
        if feeding {
            // Hold the upstream reservoir head. Water farther downstream is
            // transported by the solver; no prescribed falling stream shape.
            let column = {
                let mut columns = self.water.pools()[0].columns();
                if self.mirrored {
                    columns.last().unwrap()
                } else {
                    columns.next().unwrap()
                }
            };
            let missing = self.depth * column.width - column.volume;
            if missing > 0.0 {
                self.water
                    .add_to_pool(0, column.left + column.width * 0.5, missing)
                    .unwrap();
            }
        }
        self.water.step(dt).unwrap();
    }

    pub fn frame(&self) -> RenderFrame {
        let center_x = if self.mirrored { -50.0 } else { 50.0 };
        frame(&self.water, scene_unit(), center_x, -25.0, 110.0)
    }
}

/// Opposing ledges feeding a lower collector. `mix_spills = false` is the
/// ballistic pass-through control, using exactly the same source geometry.
pub struct OpposedFixture {
    pub water: WaterWorld,
    depths: [f64; 2],
}

impl OpposedFixture {
    /// Two ledges holding water `depths` deep, in the cabinet's room units.
    pub fn new(depths: [f64; 2], mix_spills: bool, channel: bool) -> Self {
        assert!(
            depths
                .iter()
                .all(|d| d.is_finite() && *d > 0.0 && *d <= 30.0)
        );
        let depths = depths.map(units);
        let mut water = WaterWorld::new(
            WaterConfig {
                mix_spills,
                max_parcels: BED_PARCELS,
                exit_y: units(-130.0),
                spill_channel: channel.then_some([units(-18.0), units(18.0)]),
                ..bed_water()
            },
            vec![
                PoolSpec {
                    left: units(-58.0),
                    column_width: units(40.0),
                    bed: vec![0.0],
                    boundaries: [Boundary::Closed, Boundary::Spill { lip: 0.0 }],
                },
                PoolSpec {
                    left: units(18.0),
                    column_width: units(40.0),
                    bed: vec![0.0],
                    boundaries: [Boundary::Spill { lip: 0.0 }, Boundary::Closed],
                },
                PoolSpec {
                    left: units(-110.0),
                    column_width: units(5.0),
                    bed: vec![units(-90.0); 44],
                    boundaries: [Boundary::Closed; 2],
                },
            ],
        )
        .unwrap();
        water
            .add_to_pool(0, units(-38.0), depths[0] * units(40.0))
            .unwrap();
        water
            .add_to_pool(1, units(38.0), depths[1] * units(40.0))
            .unwrap();
        Self { water, depths }
    }

    pub fn step(&mut self, dt: f64, feeding: [bool; 2]) {
        for (i, feed) in feeding.into_iter().enumerate() {
            if feed {
                let c = self.water.pools()[i].columns().next().unwrap();
                let missing = (self.depths[i] * c.width - c.volume).max(0.0);
                if missing > 0.0 {
                    self.water
                        .add_to_pool(i, c.left + c.width * 0.5, missing)
                        .unwrap();
                }
            }
        }
        self.water.step(dt).unwrap();
    }

    pub fn frame(&self) -> RenderFrame {
        frame(&self.water, scene_unit(), 0.0, -35.0, 140.0)
    }
}

/// `water` and the beds it lies on, through a camera at `x` and `y` and
/// `height` tall, in room units of `unit` meters.
fn frame(water: &WaterWorld, unit: f64, x: f64, y: f64, height: f64) -> RenderFrame {
    let mut frame = RenderFrame::new(Camera2::new(
        RenderPoint::new((x * unit) as f32, (y * unit) as f32),
        (height * unit) as f32,
    ));
    for pool in water.pools() {
        for c in pool.columns() {
            let thickness = 4.0 * unit * libm::hypot(c.bed_slope(), 1.0);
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
                    RenderColor::rgb(0.28, 0.38, 0.44),
                )),
            );
        }
    }
    crate::render::water_fixture(&mut frame, water, unit as f32);
    frame
}
