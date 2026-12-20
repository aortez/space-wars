//! Two finite tools on the ordinary ship and tank mounts.
use super::*;
use engine_rapier::{
    terrain::{
        GrainSeed, MaterialEdit,
        cutter::{Abrasion, BeamTrace, LaserStop},
    },
    world::{RayCastOptions, RayHit},
};

/// Sample both sight lines before either tool changes the geometry.
pub(crate) fn fire(state: &mut SpacewarsState, tank: tanks::TankId, cut: bool) {
    let Some(mut trial) = state.terrain.fracture.take() else {
        return;
    };
    let ship = &mut state.ships[0];
    let pilot = (ship.laser_firing || ship.queued_laser_fire) && !ship.dead && !ship.cannon_firing;
    ship.queued_laser_fire = false;
    let rays = [
        pilot.then(|| {
            (
                physics::ship_entity(0),
                ship.position,
                ship_mount_center(ship),
                ship.direction,
            )
        }),
        state.tank_snapshot(tank).filter(|_| cut).map(|t| {
            (
                PhysicsId::new(tank.entity()),
                t.mount_position,
                t.muzzle_position,
                t.muzzle_direction,
            )
        }),
    ];
    let traces = rays.map(|ray| {
        let (id, origin, muzzle, dir) = ray?;
        let hit = state.physics.world.cast_ray_keeping(
            origin,
            dir,
            RayCastOptions {
                max_distance: Laser::RANGE,
                collision_groups: physics::LASER_GROUPS,
                exclude_entity: Some(id),
                ..Default::default()
            },
            |c| {
                !trial.dust.contains(c.entity)
                    && !state
                        .debris
                        .iter()
                        .any(|d| d.physics_id == c.entity.value() && d.kind == DebrisKind::Shell)
            },
        );
        let from = if hit.is_some_and(|h| h.distance < (muzzle - origin).length()) {
            origin
        } else {
            muzzle
        };
        let to = hit.map_or(origin + dir * Laser::RANGE, |h| h.point);
        Some((
            BeamTrace {
                tick: state.tick,
                from,
                to,
                stop: LaserStop::Clear,
                durability: None,
            },
            hit,
        ))
    });
    for (gun, trace) in trial.guns.iter_mut().zip(traces) {
        gun.beam = None;
        let Some((mut beam, hit)) = trace else {
            continue;
        };
        if !gun.discharge() {
            continue;
        }
        if let Some(hit) = hit {
            beam.stop = burn(state, gun, &mut trial.dust, hit, &mut beam.durability);
        }
        gun.beam = Some(beam);
    }
    state.terrain.fracture = Some(trial);
}

fn burn(
    state: &mut SpacewarsState,
    gun: &mut Laser,
    dust: &mut Dust,
    hit: RayHit,
    left: &mut Option<u8>,
) -> LaserStop {
    let id = hit.collider.entity;
    let Some((field, geometry)) = source(&state.terrain, id) else {
        return LaserStop::Blocked;
    };
    let body = physics::primary_body(id);
    let pose = state.physics.world.motion(body).unwrap();
    let center = state.physics.world.center_of_mass(body).unwrap();
    let local = dust.rotation.rotate(hit.point - pose.position, -pose.angle);
    let normal = dust.rotation.rotate(hit.normal, -pose.angle);
    let Some(at) = geometry.contact_cell(field, local, normal) else {
        return LaserStop::Blocked;
    };
    let cell = field.cell(at).unwrap();
    let seed = GrainSeed {
        cell,
        cell_size: field.cell_size(),
        parent_offset: field.cell_center(at),
    };
    let hardness = field.material(cell.material).unwrap().hardness;
    gun.burn_cell(cell, hardness, normal, left, |damage, velocity| {
        let cut = damage == cell.durability;
        if cut && dust.room() == Some(0) {
            return None;
        }
        let edit = TerrainEdit {
            brush: Brush::Circle {
                center: at,
                radius: 0,
            },
            mode: EditMode::Damage(damage),
        };
        let plan = PreparedRelease::from_edits(
            source(&state.terrain, id)?.0,
            [MaterialEdit::Discard(edit)],
        )
        .ok()?;
        if plan.discarded_cells() != u64::from(cut) {
            return None;
        }
        let detached = plan.fragment_count() as u32;
        let tonnes = release(state, id, plan, if cut { PER_CELL } else { 0 })?;
        let kinetic = if cut {
            let first = dust.packets.len();
            let k = dust.scatter(
                &mut state.physics.world,
                &mut state.terrain.next_fragment,
                pose,
                center,
                seed,
                velocity,
            );
            register(state, &dust.packets[first..]);
            refresh_deposits(dust, &state.terrain.planets[&0].field);
            k
        } else {
            0.
        };
        Some(Abrasion {
            detached,
            tonnes,
            kinetic,
        })
    })
}
