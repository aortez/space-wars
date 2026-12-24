//! A loaded sandstone shelf. Impact and sustained load both consume
//! durability. Only exposed clay can soften when the pool reaches it.
use super::*;
use engine_terrain::{CellCoord, TerrainError};

pub(crate) const CLAY: MaterialId = MaterialId(2);
pub(crate) const SANDSTONE: MaterialId = MaterialId(3);
pub(crate) const BEDROCK: MaterialId = MaterialId(4);
pub(super) const POOL_WIDTH: usize = 24;
pub(super) const MATERIALS: [MaterialId; 3] = [CLAY, SANDSTONE, BEDROCK];

pub(crate) fn hardness(id: MaterialId) -> u8 {
    match id {
        CLAY => 55,
        BEDROCK => 240,
        _ => HARDNESS,
    }
}

// A weak clay joint also has lower tensile capacity per durability point.
pub(super) fn compliance(id: MaterialId) -> f32 {
    if id == CLAY { 1.45 } else { 1. }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize)]
pub enum Formation {
    #[default]
    Clay,
    Dry,
    Sandstone,
    Bedrock,
}

impl Formation {
    pub(super) fn next(self) -> Self {
        match self {
            Self::Clay => Self::Dry,
            Self::Dry => Self::Sandstone,
            Self::Sandstone => Self::Bedrock,
            Self::Bedrock => Self::Clay,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Clay => "Wet clay",
            Self::Dry => "Dry clay",
            Self::Sandstone => "Sandstone",
            Self::Bedrock => "Bedrock",
        }
    }
    pub(super) fn terrain(self) -> Terrain {
        let joint = match self {
            Self::Clay | Self::Dry => CLAY,
            Self::Sandstone => SANDSTONE,
            Self::Bedrock => BEDROCK,
        };
        Terrain::generate(
            FIELD_WIDTH,
            FIELD_HEIGHT,
            CELL_SIZE,
            MATERIALS
                .map(|id| Material {
                    id,
                    hardness: hardness(id),
                })
                .to_vec(),
            |at| {
                let x = at.x - FIELD_WIDTH as i32 / 2;
                let y = at.y - FIELD_HEIGHT as i32 / 2;
                let base = match x {
                    ..=-25 => -1,
                    -24..=11 => -6,
                    _ => (-6 - (x - 11) * 2).max(PIT_FLOOR),
                };
                if y <= base {
                    BEDROCK
                } else if (0..=28).contains(&x) && (0..=4).contains(&y) {
                    SANDSTONE
                } else if (0..=11).contains(&x) && (-5..=-1).contains(&y) {
                    // A one-cell facing keeps the pool off the weak layer.
                    if x == 0 { SANDSTONE } else { joint }
                } else {
                    MaterialId::VOID
                }
            },
        )
        .expect("bounded strata")
    }
}

/// The pool fills the lowest opening connected to the bottom of each
/// column. A roof above a notch must not raise the bed to the roof top.
pub(super) fn bed(field: &Terrain) -> [f64; FIELD_WIDTH as usize] {
    let width = field.width() as usize;
    std::array::from_fn(|x| {
        let rows = field.cells()[x..]
            .iter()
            .step_by(width)
            .take_while(|c| c.material != MaterialId::VOID)
            .count();
        (rows as f64 - f64::from(field.height()) / 2.) * f64::from(CELL_SIZE)
    })
}

#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct SeamReport {
    pub formation: Formation,
    /// Initial whole cells, ordered clay, sandstone, bedrock.
    pub initial: [u64; 3],
    pub wet_faces: u32,
    pub wet_damage: u32,
    pub washed: u32,
    pub detached_tonnes: f32,
    /// A weathering edit could not reserve its debris on this tick.
    pub refused: bool,
}

#[derive(Clone, Serialize)]
pub(crate) struct Seam {
    pub report: SeamReport,
    // Only cells touched by water keep a fractional wear budget.
    wear: Vec<(CellCoord, f32)>,
}

impl ScorchedState {
    pub(super) fn enable_seam(&mut self, formation: Formation) {
        self.tanks[0].elevation = 6f32.to_radians();
        self.tanks[0].speed = 22.;
        let flood = flood::Flood::seam(&self.terrain[0], formation);
        let initial = MATERIALS.map(|id| {
            self.terrain[0]
                .terrain
                .cells()
                .iter()
                .filter(|c| c.material == id)
                .count() as u64
        });
        let trial = self.response.as_mut().unwrap();
        for laser in trial.lasers.as_mut().unwrap() {
            laser.enabled = false;
        }
        trial.flood = Some(Box::new(flood));
        trial.seam = Some(Box::new(Seam {
            report: SeamReport {
                formation,
                initial,
                ..Default::default()
            },
            wear: Vec::new(),
        }));
    }
}

impl Duel {
    pub fn seam_report(&self) -> Option<SeamReport> {
        Some(self.response.as_ref()?.seam.as_ref()?.report)
    }

    /// Fixed clay cells with at least one exposed wet face. Use actual
    /// cell centres so the overlay can follow an advancing wet front.
    pub fn wet_clay(&self) -> impl Iterator<Item = Vec2> + '_ {
        self.response
            .as_ref()
            .and_then(|t| t.seam.as_ref())
            .into_iter()
            .flat_map(|s| &s.wear)
            .filter_map(|&(at, _)| {
                let field = &self.terrain[0].terrain;
                (field.cell(at)?.material == CLAY).then(|| field.cell_center(at))
            })
    }

    /// Count whole grains and individual fine packets with their original
    /// material. Replacing clay with a harder cell cannot pass this audit.
    pub(crate) fn audit_seam(&self) -> Result<(), TerrainError> {
        let Some(initial) = self
            .seam_report()
            .map(|r| r.initial)
            .or_else(|| self.fault_report().map(|r| r.initial))
            .or_else(|| self.crossing_report().map(|r| r.initial))
            .or_else(|| self.demolition_report().map(|r| r.initial))
        else {
            return Ok(());
        };
        audit_materials(
            initial,
            &self.terrain,
            &self.loose,
            &self.response.as_ref().unwrap().dust,
        )
    }

    // Slaking in water consumes real durability. A current accelerates
    // wear. Sum the wetted faces before admitting a single terrain edit.
    pub(crate) fn weather_seam(&mut self, physics: &mut PhysicsWorld) {
        if self.seam_report().is_none() {
            return;
        }
        let (mut ground, Some(trial)) = self.materials() else {
            return;
        };
        let seam = trial.seam.as_mut().unwrap();
        let water = trial.flood.as_ref().unwrap();
        let field = &ground.terrain[0].terrain;
        let pool = &water.world.pools()[0];
        let mut next = Vec::new();
        let mut strongest = None;
        seam.report.wet_faces = 0;
        seam.report.refused = false;
        for (x, c) in pool.columns().enumerate().filter(|(_, c)| c.volume > 1e-6) {
            let y0 = (c.bed / f64::from(CELL_SIZE) + f64::from(field.height()) / 2.).round() as i32;
            let y1 =
                (c.surface / f64::from(CELL_SIZE) + f64::from(field.height()) / 2.).ceil() as i32;
            for y in y0..y1.min(field.height() as i32) {
                if field
                    .cell(CellCoord::new(x as i32, y))
                    .is_none_or(|c| c.material != MaterialId::VOID)
                {
                    break;
                }
                let bottom =
                    f64::from(field.cell_center(CellCoord::new(x as i32, y)).y - CELL_SIZE * 0.5);
                for at in [
                    CellCoord::new(x as i32 - 1, y),
                    CellCoord::new(x as i32 + 1, y),
                    CellCoord::new(x as i32, y - 1),
                ] {
                    if field.cell(at).is_none_or(|c| c.material != CLAY) {
                        continue;
                    }
                    let depth = (c.surface - bottom) as f32;
                    let fraction = (depth / CELL_SIZE).clamp(0., 1.);
                    if fraction == 0. {
                        continue;
                    }
                    seam.report.wet_faces += 1;
                    let rate = fraction * (8. + 4. * (c.velocity.abs() as f32).min(3.));
                    if let Some((_, amount)) = next.iter_mut().find(|(a, _)| *a == at) {
                        *amount += rate * DT;
                    } else {
                        let previous = seam.wear.iter().find(|(a, _)| *a == at).map_or(0., |v| v.1);
                        next.push((at, previous + rate * DT));
                    }
                }
            }
        }
        seam.wear = next;
        for (i, &(at, wear)) in seam.wear.iter().enumerate() {
            let damage = field.cell(at).unwrap().durability.min(4);
            if wear >= f32::from(damage) && strongest.is_none_or(|(_, _, w)| wear > w) {
                strongest = Some((i, damage, wear));
            }
        }
        if let Some((i, damage, _)) = strongest {
            let at = seam.wear[i].0;
            let washed = field.cell(at).unwrap().durability == damage;
            if let Some(release) =
                ground.abrade(physics, &mut trial.dust, 0, at, damage, Vec2::ZERO)
            {
                seam.wear[i].1 -= f32::from(damage);
                seam.report.wet_damage += u32::from(damage);
                seam.report.washed += u32::from(washed);
                seam.report.detached_tonnes += release.tonnes;
            } else {
                seam.report.refused = true;
            }
        }
    }
}

pub(super) fn audit_materials(
    initial: [u64; 3],
    terrain: &[TerrainFragment],
    loose: &LooseTerrain,
    dust: &dust::Dust,
) -> Result<(), TerrainError> {
    let mut counts = [0u64; 3];
    let mut add = |id: MaterialId, n: u64| -> Result<(), TerrainError> {
        let i = MATERIALS
            .iter()
            .position(|m| *m == id)
            .ok_or(TerrainError("unknown stratum"))?;
        counts[i] += n;
        Ok(())
    };
    let packets = dust::PER_CELL as u64;
    for f in terrain {
        for c in f
            .terrain
            .cells()
            .iter()
            .filter(|c| c.material != MaterialId::VOID)
        {
            add(c.material, packets)?;
        }
    }
    for g in loose.iter() {
        add(g.cell().material, packets)?;
    }
    for p in &dust.packets {
        add(p.grain.cell().material, 1)?;
    }
    if counts != initial.map(|n| n * packets) {
        return Err(TerrainError("stratum lost or converted"));
    }
    Ok(())
}
