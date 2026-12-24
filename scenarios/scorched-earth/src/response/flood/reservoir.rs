//! A finite pool below the Quarry cantilever. All four setups start with
//! the same water line, upper pillar, parked tanks and intact bank.
use super::*;
use engine_water::{Pool, immersion::Immersion};

const CREST: i32 = 25;
pub(super) const OUTLET: f64 = (CREST as f64 + 1.5) * WIDTH;

pub(in crate::response) fn quarry_floor(x: i32) -> i32 {
    match x {
        ..=-1 => ROAD,
        0..=2 => PIT_FLOOR + 3 - x,
        3..=16 => PIT_FLOOR,
        17..=24 => PIT_FLOOR + x - 16,
        25..=26 => PIT_FLOOR + 10,
        27..=44 => PIT_FLOOR,
        _ => PIT_FLOOR + 10,
    }
}

#[derive(Clone, Copy, Debug, Serialize, Default, PartialEq, Eq)]
pub enum ReservoirMode {
    #[default]
    /// Debris displacement, lift, drag, erosion and wet slides.
    Coupled,
    /// Slabs displace water but receive no water forces.
    OneWay,
    /// Disable debris displacement and slab forces.
    Still,
    /// Keep wet failure, disable current-driven bed exchange.
    NoScour,
}
impl ReservoirMode {
    pub(in crate::response) fn next(self) -> Self {
        match self {
            Self::Coupled => Self::OneWay,
            Self::OneWay => Self::Still,
            Self::Still => Self::NoScour,
            Self::NoScour => Self::Coupled,
        }
    }
}

#[derive(Clone, Copy, Default, Debug, Serialize)]
pub struct ReservoirReport {
    pub mode: ReservoirMode,
    /// Submerged volume of detached slabs at the last force sample.
    pub wet_m3: f64,
    pub peak_wet_m3: f64,
    pub lift_kn: f64,
    pub peak_lift_kn: f64,
    pub peak_torque_kn_m: f32,
    /// Motion of the heaviest detached slab.
    pub mass_t: f32,
    pub x: f32,
    pub y: f32,
    pub speed_y: f32,
    pub angle: f32,
    pub spin: f32,
    /// Location of the lift on that slab, if any.
    pub lift_center: Option<[f32; 2]>,
    pub peak_sink_mps: f32,
    pub rejected: u32,
    pub peak_displaced_m3: f64,
    pub peak_downstream_m3: f64,
    pub peak_immersed: f64,
}

#[derive(Clone, Default)]
pub(super) struct Reservoir {
    pub report: ReservoirReport,
    pub bodies: Vec<(BodyId, u64)>,
    pub spans: Vec<debris::Span>,
}

impl Flood {
    pub(in crate::response) fn reservoir(ground: &TerrainFragment, mode: ReservoirMode) -> Self {
        let profile = bed(&ground.terrain, true);
        let mut flood = Self::with_profile(ground, profile);
        // Empty the two standard water stores into a level pool between
        // the cliff and crest. Solve for the common surface above the ramp.
        let stock = 2. * f64::from(WaterGun::STOCK) * WaterGun::VOLUME;
        for gun in &mut flood.guns {
            gun.remaining = 0;
            gun.water = false;
        }
        let start = FIELD_WIDTH as usize / 2;
        let bed = &profile[start..start + CREST as usize];
        let level = (stock / WIDTH + bed.iter().sum::<f64>()) / bed.len() as f64;
        for (i, &height) in bed.iter().enumerate() {
            flood
                .world
                .add_to_pool(0, i as f64 * WIDTH, (level - height) * WIDTH)
                .expect("submerged ramp");
        }
        flood.reservoir = Some(Reservoir {
            report: ReservoirReport {
                mode,
                ..Default::default()
            },
            ..Default::default()
        });
        flood.debris = mode != ReservoirMode::Still;
        flood.enable_erosion();
        flood.enable_mud();
        flood.enable_soil(false, true);
        flood
    }
}
impl Duel {
    pub fn reservoir_report(&self) -> Option<ReservoirReport> {
        Some(
            self.response
                .as_ref()?
                .flood
                .as_ref()?
                .reservoir
                .as_ref()?
                .report,
        )
    }
}

impl Reservoir {
    pub(super) fn apply(
        &mut self,
        world: &mut PhysicsWorld,
        pool: &Pool,
        terrain: &[TerrainFragment],
    ) {
        let r = &mut self.report;
        r.wet_m3 = 0.;
        r.lift_kn = 0.;
        r.mass_t = 0.;
        r.speed_y = 0.;
        r.angle = 0.;
        r.spin = 0.;
        r.x = 0.;
        r.y = 0.;
        r.lift_center = None;
        let mut samples = Vec::with_capacity(self.bodies.len());
        for &(id, revision) in &self.bodies {
            // A laser can recut an island between the last projection
            // and this force pass. Never reuse its old pressure footprint.
            let current = terrain
                .iter()
                .skip(1)
                .any(|f| f.assembly.body() == id && f.terrain.revision() == revision);
            samples
                .push(current.then(|| (world.center_of_mass(id).unwrap(), Immersion::default())));
        }
        if !self.spans.is_empty() {
            let columns: Vec<_> = pool.columns().collect();
            for s in &self.spans {
                if let Some((center, m)) = &mut samples[s.index] {
                    s.integrate(&columns[s.column], *center, m);
                }
            }
        }
        for (sample, &(id, _)) in samples.into_iter().zip(&self.bodies) {
            let Some((center, m)) = sample else { continue };
            let mass = world.body_mass(id).unwrap();
            let heaviest = mass > r.mass_t;
            if heaviest {
                r.lift_center = None;
                let pose = world.motion(id).unwrap();
                r.mass_t = mass;
                r.x = center.x;
                r.y = center.y;
                r.angle = pose.angle;
                r.speed_y = pose.linear_velocity.y;
                r.spin = pose.angular_velocity;
            }
            r.wet_m3 += m.area;
            if m.area > 0. && matches!(r.mode, ReservoirMode::Coupled | ReservoirMode::NoScour) {
                let config = BuoyancyConfig::default();
                // Trial terrain has unit density and a porous projection.
                let Some(force) = BuoyantBody::apply_immersion_forces(
                    world,
                    id,
                    m,
                    f64::from(mass),
                    config,
                    STEP,
                ) else {
                    r.rejected += 1;
                    continue;
                };
                if heaviest {
                    r.lift_center = force.center_of_buoyancy.map(|c| [c.x, c.y]);
                }
                r.lift_kn += m.area * f64::from(config.density * GRAVITY);
                r.peak_torque_kn_m = r.peak_torque_kn_m.max(force.torque.abs());
            }
        }
        r.peak_sink_mps = r.peak_sink_mps.max(-r.speed_y);
        r.peak_wet_m3 = r.peak_wet_m3.max(r.wet_m3);
        r.peak_lift_kn = r.peak_lift_kn.max(r.lift_kn);
    }
}
