//! Two finite tools on the ordinary ship and tank mounts.
use super::*;
use engine_rapier::{
    terrain::{
        GrainSeed, MaterialEdit,
        cutter::{Abrasion, BeamTrace, LaserStop},
    },
    world::{RayCastOptions, RayHit},
};

/// A lab instrument fixed to the rock at the left edge of the tunnel.
/// Its sight is updated even when the trigger is up.
#[derive(Clone, Debug)]
pub struct TunnelCutter {
    pub gun: Laser,
    pub degrees: u8,
    pub mount: Vec2,
    pub sight: Vec2,
    trigger: bool,
}

impl Default for TunnelCutter {
    fn default() -> Self {
        Self {
            gun: Laser::new(),
            degrees: 90,
            mount: Self::MOUNT,
            sight: Self::MOUNT,
            trigger: false,
        }
    }
}

impl TunnelCutter {
    // Stand 5 cm to the right of the corner where the two exposed
    // edges meet, so a vertical ray strikes the flat part of the face.
    pub const MOUNT: Vec2 = Vec2::new(-6.45, 19.);

    pub(crate) fn aim(&mut self, degrees: u8, fire: bool) {
        self.degrees = degrees.min(90);
        self.trigger = fire;
    }

    /// Apply the pulse between the previous contact solve and the next
    /// integration. A new profile then receives fresh bearing impulses.
    pub(super) fn advance(&mut self, state: &mut SpacewarsState, dust: &mut Dust) {
        self.gun.beam = None;
        let p = state.planets[0];
        let from = p.position + dust.rotation.rotate(self.mount, p.wrapper_angle);
        let dir = dust.rotation.rotate(
            Vec2::X,
            p.wrapper_angle + f32::from(self.degrees).to_radians(),
        );
        let hit = sight(state, dust, None, from, dir);
        let to = hit.map_or(from + dir * Laser::RANGE, |h| h.point);
        self.sight = dust.rotation.rotate(to - p.position, -p.wrapper_angle);
        if !std::mem::take(&mut self.trigger) || !self.gun.discharge() {
            return;
        }
        let mut durability = None;
        let stop = hit.map_or(LaserStop::Clear, |h| {
            burn(state, &mut self.gun, dust, h, &mut durability)
        });
        self.gun.beam = Some(BeamTrace {
            tick: state.tick + 1,
            from,
            to,
            stop,
            durability,
        });
    }
}

fn sight(
    state: &SpacewarsState,
    dust: &Dust,
    id: Option<PhysicsId>,
    origin: Vec2,
    dir: Vec2,
) -> Option<RayHit> {
    state.physics.world.cast_ray_keeping(
        origin,
        dir,
        RayCastOptions {
            max_distance: Laser::RANGE,
            collision_groups: physics::LASER_GROUPS,
            exclude_entity: id,
            ..Default::default()
        },
        |c| {
            !dust.contains(c.entity)
                && !state
                    .debris
                    .iter()
                    .any(|d| d.physics_id == c.entity.value() && d.kind == DebrisKind::Shell)
        },
    )
}

/// Sample both sight lines before either tool changes the geometry.
pub(crate) fn fire(state: &mut SpacewarsState, tank: tanks::TankId, cut: bool) {
    let Some(mut trial) = state.terrain.fracture.take() else {
        return;
    };
    let pose = state.tank_snapshot(tank);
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
        pose.as_ref()
            .filter(|_| cut || state.terrain.rockfall.is_some())
            .map(|t| {
                (
                    PhysicsId::new(tank.entity()),
                    t.mount_position,
                    t.muzzle_position,
                    t.muzzle_direction,
                )
            }),
    ];
    let mut traces = rays.map(|ray| {
        let (id, origin, muzzle, dir) = ray?;
        let hit = sight(state, &trial.dust, Some(id), origin, dir);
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
    if state.terrain.rockfall.is_some() {
        rockfall::observe(
            state,
            tank,
            pose.as_ref(),
            traces[1].and_then(|(_, hit)| hit),
        );
        if !cut {
            traces[1] = None;
        }
    }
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
        if state.terrain.rockfall.is_none() {
            return LaserStop::Blocked;
        }
        return cut_grain(state, gun, dust, hit, left);
    };
    let body = physics::primary_body(id);
    let pose = state.physics.world.motion(body).unwrap();
    let local = dust.rotation.rotate(hit.point - pose.position, -pose.angle);
    let normal = dust.rotation.rotate(hit.normal, -pose.angle);
    let Some(at) = geometry.contact_cell(field, local, normal) else {
        return LaserStop::Blocked;
    };
    let cell = field.cell(at).unwrap();
    let hardness = field.material(cell.material).unwrap().hardness;
    gun.burn_cell(cell, hardness, normal, left, |damage, velocity| {
        abrade(state, dust, id, at, damage, Launch::Beam(velocity))
    })
}

pub(super) enum Launch {
    Beam(Vec2),
    Grains([Vec2; PER_CELL]),
}

/// Cutters, tires and slow crushing use the same admission, terrain edit and dust IDs.
pub(super) fn abrade(
    state: &mut SpacewarsState,
    dust: &mut Dust,
    id: PhysicsId,
    at: CellCoord,
    damage: u8,
    launch: Launch,
) -> Option<Abrasion> {
    let (field, _) = source(&state.terrain, id)?;
    let cell = field.cell(at)?;
    let body = physics::primary_body(id);
    let pose = state.physics.world.motion(body)?;
    let center = state.physics.world.center_of_mass(body)?;
    let seed = GrainSeed {
        cell,
        cell_size: field.cell_size(),
        parent_offset: field.cell_center(at),
    };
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
    let plan = PreparedRelease::from_edits(field, [MaterialEdit::Discard(edit)]).ok()?;
    if plan.discarded_cells() != u64::from(cut) {
        return None;
    }
    let (detached, tonnes) = release(state, id, plan, if cut { PER_CELL } else { 0 })?;
    let kinetic = if cut {
        let first = dust.packets.len();
        let world = &mut state.physics.world;
        let next = &mut state.terrain.next_fragment;
        let k = match launch {
            Launch::Beam(velocity) => dust.scatter(world, next, pose, center, seed, velocity),
            Launch::Grains(deltas) => dust.launch(world, next, pose, center, seed, deltas),
        };
        register(state, &dust.packets[first..]);
        refresh_deposits(dust, &state.terrain.planets[&0].field);
        k
    } else {
        0.
    };
    Some(Abrasion {
        detached: detached as u32,
        tonnes,
        kinetic,
    })
}

fn cut_grain(
    state: &mut SpacewarsState,
    gun: &mut Laser,
    dust: &mut Dust,
    hit: RayHit,
    left: &mut Option<u8>,
) -> LaserStop {
    let id = hit.collider.entity;
    let Some(grain) = state
        .terrain
        .loose
        .as_ref()
        .and_then(|pool| pool.iter().find(|g| g.id() == id))
    else {
        return LaserStop::Blocked;
    };
    let cell = grain.cell();
    let Some(material) = state.terrain.planets[&0].field.material(cell.material) else {
        return LaserStop::Blocked;
    };
    let hardness = material.hardness;
    let seed = GrainSeed {
        cell,
        cell_size: grain.cell_size(),
        parent_offset: Vec2::ZERO,
    };
    let Some(pose) = state.physics.world.motion(grain.body()) else {
        return LaserStop::Blocked;
    };
    let normal = dust.rotation.rotate(hit.normal, -pose.angle);
    gun.burn_cell(cell, hardness, normal, left, |damage, velocity| {
        let cut = damage == cell.durability;
        if cut && (dust.room() == Some(0) || !can_allocate(state, PER_CELL)) {
            return None;
        }
        if !state
            .terrain
            .loose
            .as_mut()?
            .abrade_grain(&mut state.physics.world, id, cell, damage)
        {
            return None;
        }
        let mut kinetic = 0.;
        if cut {
            state.terrain.rockfall.as_mut().unwrap().clods_cut += 1;
            state.physics.terrain_fragments.remove(&id.value());
            let first = dust.packets.len();
            kinetic = dust.scatter(
                &mut state.physics.world,
                &mut state.terrain.next_fragment,
                pose,
                pose.position,
                seed,
                velocity,
            );
            register(state, &dust.packets[first..]);
        }
        Some(Abrasion {
            detached: 0,
            tonnes: 0.,
            kinetic,
        })
    })
}
