//! A held cutter weakens one exposed cell per pulse and pays for
//! subdivision before the host releases the cell.
use super::{
    Vec2,
    fines::{CELL_SIZE, DIVISIONS},
    pulse::{self, HARDNESS},
};
use engine_terrain::{Cell, TerrainError};
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum LaserStop {
    Clear,
    Blocked,
    Scored,
    Cut,
    LowCharge,
    Full,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct BeamTrace {
    pub tick: u64,
    pub from: Vec2,
    pub to: Vec2,
    pub stop: LaserStop,
    pub durability: Option<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Laser {
    pub enabled: bool,
    pub charge_kj: f32,
    pub cuts: u32,
    pub detached: u32,
    pub detached_tonnes: f32,
    pub fracture_kj: f32,
    pub ejection_kj: f32,
    pub beam: Option<BeamTrace>,
}
impl Laser {
    /// Six intact cells if every pulse lands. No recharge before reset.
    pub const CAPACITY_KJ: f32 = 78.;
    pub const RANGE: f32 = 52.;
    // Each pulse can damage five points of rock. A separate discharge
    // on breakthrough pays for subdivision and the ejection of the grains.
    pub const PULSE: f32 = 0.125;
    // Six extra fracture planes cost 9 kJ. Launching 0.25 t of
    // material at 3 m/s costs 1.125 kJ. The balance is dissipated.
    const BREAK: f32 = 10.5;
    const DAMAGE: u8 = 5;
    pub fn new() -> Self {
        Self {
            enabled: true,
            charge_kj: Self::CAPACITY_KJ,
            cuts: 0,
            detached: 0,
            detached_tonnes: 0.,
            fracture_kj: 0.,
            ejection_kj: 0.,
            beam: None,
        }
    }
    pub fn audit(&self) -> Result<(), TerrainError> {
        let spent = Self::CAPACITY_KJ - self.charge_kj;
        if !(0.0..=Self::CAPACITY_KJ).contains(&spent)
            || !(0.0..=spent + 0.001).contains(&(self.fracture_kj + self.ejection_kj))
        {
            return Err(TerrainError("cutting laser energy out of balance"));
        }
        Ok(())
    }

    /// Last pulse through the end of its simulation tick, including pause.
    pub fn active_beam(&self, tick: u64) -> Option<BeamTrace> {
        self.beam.filter(|b| tick.saturating_sub(b.tick) <= 1)
    }
}

impl Default for Laser {
    fn default() -> Self {
        Self::new()
    }
}

/// A successful surface edit. The host admits any fragments and packets
/// before debiting the breakthrough. A refused edit only costs the pulse.
pub struct Abrasion {
    pub detached: u32,
    pub tonnes: f32,
    pub kinetic: f32,
}
impl Laser {
    pub fn discharge(&mut self) -> bool {
        if self.charge_kj < Self::PULSE {
            return false;
        }
        self.charge_kj -= Self::PULSE;
        true
    }
    /// Resolve one paid pulse on one exposed face of half-metre rock.
    pub fn burn_cell(
        &mut self,
        cell: Cell,
        hardness: u8,
        normal: Vec2,
        durability: &mut Option<u8>,
        abrade: impl FnOnce(u8, Vec2) -> Option<Abrasion>,
    ) -> LaserStop {
        let percent = |points: u8| (u16::from(points) * 100).div_ceil(u16::from(hardness)) as u8;
        *durability = Some(percent(cell.durability));
        let damage = Self::DAMAGE.min(cell.durability);
        let cut = damage == cell.durability;
        if cut && self.charge_kj < Self::BREAK {
            return LaserStop::LowCharge;
        }
        let Some(result) = abrade(damage, normal * 3.) else {
            return LaserStop::Full;
        };
        *durability = Some(percent(cell.durability - damage));
        let work = engine_material::ROCK.toughness * CELL_SIZE * CELL_SIZE * pulse::DEPTH;
        self.fracture_kj += work * f32::from(damage) / f32::from(HARDNESS);
        if !cut {
            return LaserStop::Scored;
        }
        self.charge_kj -= Self::BREAK;
        self.cuts += 1;
        self.detached += result.detached;
        self.detached_tonnes += result.tonnes;
        self.fracture_kj += work * (2 * (DIVISIONS - 1)) as f32;
        self.ejection_kj += result.kinetic;
        LaserStop::Cut
    }
}
