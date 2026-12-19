//! Finite jets, stepped terrain and a lower basin exposed by an actual cut.
use super::*;
use crate::material::Ground;
use engine_rapier::buoyancy::{BuoyancyConfig, BuoyantBody};
use engine_rapier::terrain::{MaterialEdit, PreparedRelease};
use engine_terrain::{Brush, CellCoord, EditMode, TerrainEdit, TerrainError};
use engine_water::immersion::{HullShape, WaterHull};
use engine_water::{Boundary, Parcel, PoolSpec, WaterConfig, WaterProfile, WaterWorld};

mod debris;
mod reservoir;
use reservoir::Reservoir;
pub(super) use reservoir::quarry_floor;
pub use reservoir::{ReservoirMode, ReservoirReport};
mod sediment;
mod soil;
use sediment::Sediment;
pub use sediment::{MudReport, SedimentReport};
pub use soil::SoilReport;

const STEP: f64 = 1. / FIXED_HZ as f64;
const WIDTH: f64 = CELL_SIZE as f64;
const DOWNSTREAM: f64 = 2.75;
const CAPACITY: usize = 256;

fn remove(at: CellCoord) -> TerrainEdit {
    TerrainEdit {
        brush: Brush::Circle {
            center: at,
            radius: 0,
        },
        mode: EditMode::Remove,
    }
}

// A wheel or a current transfers one whole cell to a different soil pool.
// Any islands disconnected by the cut still become rigid bodies.
fn take_cell(
    physics: &mut PhysicsWorld,
    ground: &mut Ground<'_>,
    dust: &mut dust::Dust,
    at: CellCoord,
    packets: usize,
) -> bool {
    let plan = PreparedRelease::from_edits(
        &ground.terrain[0].terrain,
        [MaterialEdit::Discard(remove(at))],
    )
    .expect("exposed cell");
    plan.discarded_cells() == 1 && ground.commit_cut(physics, 0, plan, dust, packets).is_ok()
}

/// Cell centres relative to the field origin.
pub(super) fn floor(x: i32) -> i32 {
    match x {
        ..=-20 => 2,
        -19..=-9 => 2 - (x + 20) * 2 / 3,
        -8..=1 => -6,
        2..=5 => 3,
        6..=27 => -12,
        _ => (x - 27 - 12).min(2),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct WaterGun {
    pub water: bool,
    pub remaining: u16,
    pub blocked: bool,
}

impl WaterGun {
    pub const STOCK: u16 = 192;
    pub const VOLUME: f64 = 0.125;

    fn new(water: bool) -> Self {
        Self {
            water,
            remaining: Self::STOCK,
            blocked: false,
        }
    }
    pub(super) fn switch(&mut self) {
        self.water = !self.water;
        self.blocked = false;
    }
}

#[derive(Clone)]
pub(crate) struct Flood {
    pub guns: [WaterGun; 2],
    pub(super) world: WaterWorld,
    reservoir: Option<Reservoir>,
    seam: bool,
    last_hash: u64,
    immersed: [f64; 2],
    sediment: Option<Sediment>,
    wheels: Option<sediment::Wheels>,
    pub(super) debris: bool,
    soil: Option<soil::Soil>,
}

/// Volumes are in cubic metres. Downstream is the part of the current pool
/// beyond the dam. Immersion is the last force sample for each chassis.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct FloodReport {
    pub stored: f64,
    pub in_flight: f64,
    pub pooled: f64,
    pub downstream: f64,
    pub drained: f64,
    pub immersed: [f64; 2],
}

impl FloodReport {
    pub fn audit(&self) -> Result<(), TerrainError> {
        let total = self.stored + self.in_flight + self.pooled + self.drained;
        let expected = 2. * f64::from(WaterGun::STOCK) * WaterGun::VOLUME;
        if [
            self.stored,
            self.in_flight,
            self.pooled,
            self.downstream,
            self.drained,
        ]
        .iter()
        .any(|v| !v.is_finite() || *v < 0.)
            || self.immersed.iter().any(|f| !(0.0..=1.0).contains(f))
            || (total - expected).abs() > 1e-8
            || self.downstream > self.pooled + 1e-8
        {
            return Err(TerrainError("water balance failed"));
        }
        Ok(())
    }
}

fn bed(field: &Terrain, quarry: bool) -> [f64; FIELD_WIDTH as usize] {
    let mut bed = [-(FIELD_HEIGHT as f64) * WIDTH * 0.5; FIELD_WIDTH as usize];
    let (rows, remainder) = field.cells().as_chunks::<{ FIELD_WIDTH as usize }>();
    debug_assert!(remainder.is_empty());
    for (y, row) in rows.iter().enumerate() {
        let top = (y as f64 + 1. - FIELD_HEIGHT as f64 * 0.5) * WIDTH;
        for (i, cell) in row.iter().enumerate() {
            // The hanging shelf is a roof above the water, not the bed.
            if quarry && i >= FIELD_WIDTH as usize / 2 && y as i32 > FIELD_HEIGHT as i32 / 2 + ROAD
            {
                continue;
            }
            if cell.material != MaterialId::VOID {
                bed[i] = top;
            }
        }
    }
    bed
}

impl Flood {
    pub(super) fn new(ground: &TerrainFragment) -> Self {
        Self::with_profile(ground, bed(&ground.terrain, false))
    }
    fn with_profile(ground: &TerrainFragment, profile: [f64; FIELD_WIDTH as usize]) -> Self {
        let config = WaterProfile::CandidateV1.apply(WaterConfig {
            gravity: GRAVITY as f64,
            max_parcels: CAPACITY,
            impact_response: 0.45,
            ..Default::default()
        });
        let mut world = WaterWorld::new(
            config,
            vec![PoolSpec {
                left: -WIDTH * FIELD_WIDTH as f64 / 2.,
                column_width: WIDTH,
                bed: profile.to_vec(),
                boundaries: [Boundary::Closed; 2],
            }],
        )
        .unwrap();
        world.set_terrain_bed(0, &profile).unwrap();
        Self {
            world,
            guns: [WaterGun::new(true), WaterGun::new(false)],
            reservoir: None,
            seam: false,
            last_hash: ground.hash,
            immersed: [0.; 2],
            sediment: None,
            wheels: None,
            debris: false,
            soil: None,
        }
    }

    pub(super) fn seam(ground: &TerrainFragment, formation: Formation) -> Self {
        let profile = seam::bed(&ground.terrain);
        let mut flood = Self::with_profile(ground, profile);
        flood.seam = true;
        flood.debris = true;
        flood.reservoir = Some(Reservoir::default());
        if formation != Formation::Dry {
            let first = FIELD_WIDTH as usize / 2 - seam::POOL_WIDTH;
            let volume = WaterGun::VOLUME * f64::from(WaterGun::STOCK) / seam::POOL_WIDTH as f64;
            for i in first..first + seam::POOL_WIDTH {
                flood
                    .world
                    .add_to_pool(
                        0,
                        (i as i32 - FIELD_WIDTH as i32 / 2) as f64 * WIDTH,
                        volume,
                    )
                    .unwrap();
            }
            flood.guns[0].remaining = 0;
        }
        for gun in &mut flood.guns {
            gun.water = false;
        }
        flood
    }

    pub(super) fn enable_erosion(&mut self) {
        self.sediment = Some(Sediment::new());
    }

    pub(super) fn enable_mud(&mut self) {
        self.wheels = Some(sediment::Wheels::default());
    }

    pub(super) fn enable_soil(&mut self, ruts: bool, slides: bool) {
        self.soil = Some(soil::Soil::new(ruts, slides));
    }
    fn refresh(&mut self, ground: &TerrainFragment) {
        if self.last_hash != ground.hash {
            let next = if self.seam {
                seam::bed(&ground.terrain)
            } else {
                bed(&ground.terrain, self.reservoir.is_some())
            };
            if let Some(soil) = &mut self.soil {
                soil.refresh(&self.world.pools()[0].spec().bed, &next, &ground.terrain);
            }
            if let Some(silt) = &mut self.sediment {
                silt.bed_changed(&self.world.pools()[0], &next, &ground.terrain);
            }
            self.world
                .set_terrain_bed(0, &next)
                .expect("bounded Scorched field");
            self.last_hash = ground.hash;
        }
    }
    fn past_bank(world: &WaterWorld, boundary: f64) -> f64 {
        world.pools()[0]
            .columns()
            .filter(|c| c.left >= boundary)
            .map(|c| c.volume)
            .sum()
    }

    fn report(&self) -> FloodReport {
        let s = self.world.stats();
        let boundary = if self.seam {
            -WIDTH / 2.
        } else if self.reservoir.is_some() {
            reservoir::OUTLET
        } else {
            DOWNSTREAM
        };
        FloodReport {
            stored: self
                .guns
                .iter()
                .map(|g| f64::from(g.remaining) * WaterGun::VOLUME)
                .sum(),
            pooled: s.pooled,
            in_flight: s.in_flight,
            drained: s.drained,
            downstream: Self::past_bank(&self.world, boundary),
            immersed: self.immersed,
        }
    }

    pub(crate) fn observe(&self) -> serde_json::Value {
        let columns: Vec<_> = self.world.pools()[0]
            .columns()
            .map(|c| [c.bed, c.volume, c.velocity])
            .collect();
        let jets: Vec<_> = self
            .world
            .parcels()
            .iter()
            .map(|d| (d.position, d.velocity, d.volume))
            .collect();
        let mut value = serde_json::json!({"guns":self.guns,"balance":self.report(),"columns":columns,"jets":jets});
        if let Some(r) = &self.reservoir {
            value["reservoir"] = serde_json::json!(r.report);
        }
        if let Some(silt) = &self.sediment {
            value["sediment"] = serde_json::json!(silt);
        }
        if let Some(soil) = &self.soil {
            value["soil"] = serde_json::json!(soil);
        }
        if let Some(wheels) = &self.wheels {
            value["wheels"] = serde_json::json!(wheels);
        }
        if self.debris {
            value["displaced"] = serde_json::json!(
                self.world.pools()[0]
                    .columns()
                    .map(|c| c.displaced)
                    .collect::<Vec<_>>()
            );
        }
        value
    }
}

impl Duel {
    fn sediment(&self) -> Option<&Sediment> {
        self.response.as_ref()?.flood.as_ref()?.sediment.as_ref()
    }
    pub fn mud_report(&self) -> Option<MudReport> {
        Some(
            self.response
                .as_ref()?
                .flood
                .as_ref()?
                .wheels
                .as_ref()?
                .report,
        )
    }

    /// Submerged volume of rigid debris in cubic metres when enabled.
    pub fn debris_displaced(&self) -> Option<f64> {
        let flood = self.response.as_ref()?.flood.as_ref()?;
        flood.debris.then(|| flood.world.stats().displaced)
    }

    /// Bottom left and top right of the saturated, loose soil in each column.
    pub fn mud_patches(&self) -> impl Iterator<Item = (Vec2, Vec2)> + '_ {
        self.sediment().into_iter().flat_map(|s| {
            let pool = &self.water().unwrap().pools()[0];
            pool.columns()
                .zip(s.mud_depths(pool))
                .filter(|(_, h)| *h > 0.)
                .map(|(c, h)| {
                    (
                        Vec2::new(c.left as f32, c.bed as f32),
                        Vec2::new((c.left + c.width) as f32, (c.bed + h) as f32),
                    )
                })
        })
    }
    pub fn sediment_report(&self) -> Option<SedimentReport> {
        Some(self.sediment()?.report())
    }
    /// Positions of suspended and resting samples, and whether each is at rest.
    pub fn sediment_grains(&self) -> impl Iterator<Item = (Vec2, bool)> + '_ {
        self.sediment()
            .into_iter()
            .flat_map(|s| s.points(&self.water().unwrap().pools()[0]))
    }
    pub fn sediment_deposits(&self) -> impl Iterator<Item = Vec2> + '_ {
        self.sediment().into_iter().flat_map(|s| {
            s.deposits
                .iter()
                .map(|&c| self.terrain[0].terrain.cell_center(c))
        })
    }
    pub(crate) fn sediment_cells(&self) -> usize {
        self.sediment().map_or(0, Sediment::cells)
    }
    pub(crate) fn audit_sediment(&self) -> Result<(), TerrainError> {
        if let Some(silt) = self.sediment() {
            silt.audit(&self.terrain[0].terrain)?;
        }
        Ok(())
    }
    pub(crate) fn settle_water(&mut self, physics: &mut PhysicsWorld) {
        let tick = self.tick;
        let wheels = self.soil_report().is_some_and(|r| r.ruts).then(|| {
            self.running_gear
                .each_ref()
                .map(|a| (a.bodies(), a.wheel_colliders()))
        });
        let (mut ground, Some(trial)) = self.materials() else {
            return;
        };
        let Some(flood) = trial.flood.as_mut() else {
            return;
        };
        // Contacts describe the previous solver step. A blast may already
        // have removed their support before the water step.
        let same_bed = flood.last_hash == ground.terrain[0].hash;
        flood.refresh(&ground.terrain[0]);
        if let Some(silt) = &mut flood.sediment {
            let pool = &flood.world.pools()[0];
            let changed = flood.soil.as_mut().is_some_and(|soil| {
                soil.step(
                    physics,
                    &mut ground,
                    &mut trial.dust,
                    silt,
                    pool,
                    wheels.filter(|_| same_bed),
                )
            });
            if !changed
                && !flood
                    .reservoir
                    .as_ref()
                    .is_some_and(|r| r.report.mode == ReservoirMode::NoScour)
            {
                silt.exchange(physics, &mut ground, &mut trial.dust, pool, tick);
            }
            flood.refresh(&ground.terrain[0]);
        }
        if flood.debris || flood.reservoir.is_some() {
            flood.sync_debris(physics, &ground, &trial.dust);
        }
        if let Some(reservoir) = &mut flood.reservoir {
            let r = &mut reservoir.report;
            let past = Flood::past_bank(
                &flood.world,
                if flood.seam {
                    -WIDTH / 2.
                } else {
                    reservoir::OUTLET
                },
            );
            r.peak_immersed = r.peak_immersed.max(flood.immersed[1]);
            r.peak_downstream_m3 = r.peak_downstream_m3.max(past);
            r.peak_displaced_m3 = r.peak_displaced_m3.max(flood.world.stats().displaced);
        }
    }
    pub(super) fn flood_mut(&mut self) -> Option<&mut Flood> {
        self.response.as_mut()?.flood.as_deref_mut()
    }
    pub fn water_guns(&self) -> Option<&[WaterGun; 2]> {
        let flood = self.response.as_ref()?.flood.as_ref()?;
        flood.reservoir.is_none().then_some(&flood.guns)
    }
    pub fn flood_report(&self) -> Option<FloodReport> {
        Some(self.response.as_ref()?.flood.as_ref()?.report())
    }
    pub fn water(&self) -> Option<&WaterWorld> {
        Some(&self.response.as_ref()?.flood.as_ref()?.world)
    }
    pub(crate) fn fire_water(&mut self, physics: &PhysicsWorld, player: usize) {
        if self.water_guns().unwrap()[player].remaining == 0 {
            return;
        }
        let tank = self.tanks[player];
        let barrel = self.barrel(physics, player);
        let blocked = self
            .barrel_sweep(physics, tank.body.entity, barrel)
            .is_some();
        let carriage = self.carriage(physics, tank.body).unwrap();
        let jet = Parcel {
            position: barrel.muzzle,
            velocity: cannon::launch_velocity(tank.direction(), tank.speed, barrel.pivot, carriage),
            volume: WaterGun::VOLUME,
            duration: STEP,
            horizontal_bounds: None,
        };
        let flood = self.flood_mut().unwrap();
        let gun = &mut flood.guns[player];
        gun.blocked = blocked || flood.world.add_falling(jet).is_err();
        if !gun.blocked {
            gun.remaining -= 1;
            self.tanks[player].next_shot = self.tick + 1;
        }
    }

    pub(crate) fn step_water(&mut self, physics: &mut PhysicsWorld) {
        let Some(trial) = self.response.as_mut() else {
            return;
        };
        let Some(flood) = trial.flood.as_mut() else {
            return;
        };
        // Only standalone water trials own this world and its force pass.
        physics.clear_forces();
        if let Some(silt) = &mut flood.sediment {
            flood
                .world
                .step_with_terrain_flow(STEP, &mut |flow| silt.transport(flow))
                .unwrap();
            if let Some(wheels) = &mut flood.wheels {
                silt.stir(
                    physics,
                    &flood.world.pools()[0],
                    wheels,
                    &self.running_gear,
                    self.config.wheel_tuning.radius,
                );
            }
        } else {
            flood.world.step(STEP).unwrap();
        }
        if let Some(r) = &mut flood.reservoir {
            r.apply(physics, &flood.world.pools()[0], &self.terrain);
        }
        let circle = |radius| WaterHull::new(HullShape::Circle { radius }).unwrap();
        let wheel = circle(self.config.wheel_tuning.radius);
        let clod = circle(CELL_SIZE * 0.5);
        let fine = circle(CELL_SIZE * 0.5 / dust::DIVISIONS as f32);
        let shell = circle(cannon::ROUND_RADIUS);
        let apply = |world: &mut PhysicsWorld, body, hull: &WaterHull| {
            BuoyantBody::apply_hull_forces(
                world,
                body,
                hull,
                flood.world.pools(),
                BuoyancyConfig::default(),
                STEP,
            )
        };
        for (i, tank) in self.tanks.iter().enumerate() {
            let forces = BuoyantBody::apply_box_forces(
                physics,
                tank.body,
                &flood.world,
                BuoyancyConfig::default(),
                STEP,
            );
            flood.immersed[i] = forces.expect("stock tank chassis").submerged_fraction;
            for body in &self.running_gear[i].bodies()[1..] {
                apply(physics, *body, &wheel);
            }
        }
        for g in self.loose.iter() {
            apply(physics, g.body(), &clod);
        }
        for p in &trial.dust.packets {
            apply(physics, p.grain.body(), &fine);
        }
        for s in &self.shells {
            apply(physics, s.body, &shell);
        }
    }
}
