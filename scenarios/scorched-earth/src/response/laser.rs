//! A finite, held cutting beam for the standalone Quarry. Each pulse
//! traces the current physics world. Reaching a new face takes a new pulse.
use super::*;
use crate::material::Ground;
pub use engine_rapier::terrain::cutter::{BeamTrace, Laser, LaserStop};
use engine_rapier::world::RayHit;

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

impl Duel {
    pub fn lasers(&self) -> Option<&[Laser; 2]> {
        self.response.as_ref()?.lasers.as_ref()
    }
    /// Change one trial seat's load without disturbing either capacitor.
    pub fn switch_laser(&mut self, seat: usize) {
        if let Some(guns) = self.response.as_mut().and_then(|t| t.lasers.as_mut())
            && let Some(gun) = guns.get_mut(seat)
        {
            gun.enabled = !gun.enabled;
            gun.beam = None;
        }
    }

    pub(crate) fn fire_laser(&mut self, physics: &mut PhysicsWorld, seat: usize) {
        let mut gun = self.lasers().unwrap()[seat];
        if !gun.discharge() {
            return;
        }
        // A shell and a beam cannot fire on the same tick, even with two
        // input sources. Switching weapons never refills the capacitor.
        self.tanks[seat].next_shot = self.tick + 1;
        let barrel = self.barrel(physics, seat);
        let dir = self.direction(
            physics.motion(self.tanks[seat].body).unwrap().position,
            seat,
        );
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
            beam.stop = burn(
                &mut gun,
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

fn burn(
    gun: &mut Laser,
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
    let point = dust.rotation.rotate(hit.point - pose.position, -pose.angle);
    let normal = dust.rotation.rotate(hit.normal, -pose.angle);
    let Some(at) = part.geometry.contact_cell(&part.terrain, point, normal) else {
        return LaserStop::Blocked;
    };
    let cell = part.terrain.cell(at).unwrap();
    gun.burn_cell(
        cell,
        seam::hardness(cell.material),
        normal,
        durability,
        |damage, velocity| ground.abrade(physics, dust, index, at, damage, velocity),
    )
}
