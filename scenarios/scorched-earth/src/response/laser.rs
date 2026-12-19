//! A finite, held cutting beam for the standalone Quarry. Each pulse
//! traces the current physics world. Reaching a new face takes a new pulse.
use super::*;
use crate::material::Ground;
use engine_rapier::{
    terrain::{GrainSeed, MaterialEdit, PreparedRelease},
    world::RayHit,
};
use engine_terrain::{Brush, EditMode, TerrainEdit, TerrainError};

pub(super) fn rock(x: i32, y: i32) -> bool {
    // A flared foot, narrow waist and broad cantilever over the lower road.
    match y {
        ..=-5 => (-9..=-1).contains(&x),
        -4..=1 => (-7..=-4).contains(&x),
        2..=3 => (-8..=-2).contains(&x),
        4..=10 => (-8..=21).contains(&x),
        _ => false,
    }
}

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
    const RANGE: f32 = 52.;
    // Each pulse can damage five points of rock. A separate discharge
    // on breakthrough pays for subdivision and the ejection of the grains.
    const PULSE: f32 = 0.125;
    // Six extra fracture planes cost 9 kJ. Launching 0.25 t of
    // material at 3 m/s costs 1.125 kJ. The balance is dissipated.
    const BREAK: f32 = 10.5;
    const DAMAGE: u8 = 5;
    pub(super) fn new() -> Self {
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
    pub(crate) fn audit(&self) -> Result<(), TerrainError> {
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

impl Duel {
    pub fn lasers(&self) -> Option<&[Laser; 2]> {
        self.response.as_ref()?.lasers.as_ref()
    }
    pub(crate) fn fire_laser(&mut self, physics: &mut PhysicsWorld, seat: usize) {
        let mut gun = self.lasers().unwrap()[seat];
        if gun.charge_kj < Laser::PULSE {
            return;
        }
        // A shell and a beam cannot fire on the same tick, even with two
        // input sources. Switching weapons never refills the capacitor.
        self.tanks[seat].next_shot = self.tick + 1;
        let barrel = self.barrel(physics, seat);
        let dir = self.tanks[seat].direction();
        // A sight line through the barrel stops at the first solid face,
        // including one inside the barrel. Flying shells and fines are
        // transparent. A tank or an ordinary clod occludes the beam.
        let mut groups = host::SHELL_QUERY;
        groups.filter &= !FINES;
        let hit = physics.cast_ray(
            barrel.pivot,
            dir,
            RayCastOptions {
                max_distance: Laser::RANGE,
                collision_groups: groups,
                exclude_entity: Some(self.tanks[seat].body.entity),
                ..Default::default()
            },
        );
        gun.charge_kj -= Laser::PULSE;
        let mut beam = BeamTrace {
            tick: self.tick,
            from: barrel.muzzle,
            to: barrel.pivot + dir * Laser::RANGE,
            stop: LaserStop::Clear,
            durability: None,
        };
        let (mut ground, Some(trial)) = self.materials() else {
            unreachable!()
        };
        if let Some(hit) = hit {
            beam.to = hit.point;
            if hit.distance < (barrel.muzzle - barrel.pivot).length() {
                beam.from = barrel.pivot;
            }
            beam.stop = gun.burn(
                physics,
                &mut ground,
                &mut trial.dust,
                hit,
                &mut beam.durability,
            );
        }
        gun.beam = Some(beam);
        trial.lasers.as_mut().unwrap()[seat] = gun;
    }
}

impl Laser {
    fn burn(
        &mut self,
        physics: &mut PhysicsWorld,
        ground: &mut Ground<'_>,
        dust: &mut dust::Dust,
        hit: RayHit,
        durability: &mut Option<u8>,
    ) -> LaserStop {
        let Some(index) = ground
            .terrain
            .iter()
            .position(|part| part.id == hit.collider.entity)
        else {
            return LaserStop::Blocked;
        };
        let part = &ground.terrain[index];
        let body = part.assembly.body();
        let pose = physics.motion(body).unwrap();
        let point = (hit.point - pose.position).rotate_radians(-pose.angle);
        let normal = hit.normal.rotate_radians(-pose.angle);
        let Some(at) = part.geometry.contact_cell(&part.terrain, point, normal) else {
            return LaserStop::Blocked;
        };
        let cell = part.terrain.cell(at).unwrap();
        *durability = Some(cell.durability);
        let damage = Self::DAMAGE.min(cell.durability);
        let cut = damage == cell.durability;
        if cut && self.charge_kj < Self::BREAK {
            return LaserStop::LowCharge;
        }
        if cut && dust.room().unwrap_or_default() == 0 {
            return LaserStop::Full;
        }
        let op = TerrainEdit {
            brush: Brush::Circle {
                center: at,
                radius: 0,
            },
            mode: EditMode::Damage(damage),
        };
        let plan = PreparedRelease::from_edits(&part.terrain, [MaterialEdit::Discard(op)])
            .expect("beam surface");
        let detached = plan.fragment_count();
        let packets = if cut { dust::PER_CELL } else { 0 };
        let seed = GrainSeed {
            cell,
            cell_size: CELL_SIZE,
            parent_offset: part.terrain.cell_center(at),
        };
        let center = physics.center_of_mass(body).unwrap();
        if plan.discarded_cells() != u64::from(cut)
            || ground
                .commit_cut(physics, index, plan, dust, packets)
                .is_err()
        {
            return LaserStop::Full;
        }
        *durability = Some(cell.durability - damage);
        let work = engine_material::ROCK.toughness * CELL_SIZE * CELL_SIZE * pulse::DEPTH;
        self.fracture_kj += work * f32::from(damage) / f32::from(HARDNESS);
        if !cut {
            return LaserStop::Scored;
        }
        self.charge_kj -= Self::BREAK;
        self.cuts += 1;
        self.detached += detached as u32;
        for piece in ground.terrain.iter().rev().take(detached) {
            self.detached_tonnes += physics.body_mass(piece.assembly.body()).unwrap();
        }
        self.fracture_kj += work * (2 * (dust::DIVISIONS - 1)) as f32;
        self.ejection_kj += dust.scatter(physics, ground.next_id, pose, center, seed, normal * 3.);
        LaserStop::Cut
    }
}
