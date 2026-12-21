//! Dry joints in a supported roof. Only the newly disconnected rock separates.
//! The gauges sample the completed physics step, before either cutter can fire.
use super::*;
use engine_rapier::world::RayHit;

#[derive(Clone, Debug)]
pub struct Rockfall {
    pub(crate) runout: Option<Box<siege::Runout>>,
    // Block size and depth of the jointed band, in half-metre cells.
    width: i32,
    height: i32,
    depth: i32,
    pub wheels: [bool; 2],
    pub wheel_ticks: u64,
    /// Length of the barrel beyond the first obstruction, in metres.
    pub buried: f32,
    pub clod: bool,
    pub buried_ticks: u64,
    pub route_ticks: u64,
    pub clods_cut: u64,
}

impl Rockfall {
    pub(crate) fn new(width: i32, height: i32, depth: i32) -> Self {
        Self {
            runout: None,
            width,
            height,
            depth,
            wheels: [false; 2],
            wheel_ticks: 0,
            buried: 0.,
            clod: false,
            buried_ticks: 0,
            route_ticks: 0,
            clods_cut: 0,
        }
    }

    pub(super) fn separate(
        &self,
        plan: PreparedRelease,
        field: &Terrain,
    ) -> Result<PreparedRelease, TerrainError> {
        let left = field.width() as i32 / 2 - 22;
        let base = field.height() as i32 / 2 + 75;
        plan.split_detached(|at| {
            let y = at.y - base;
            if !(0..self.depth).contains(&y) || at.x < left {
                // Intact cap or material outside the bed.
                return (self.depth, 0);
            }
            let row = y / self.height;
            let stagger = (self.width / 2) * (row % 2);
            (row, (at.x - left + stagger) / self.width)
        })
    }
}

pub(super) fn observe(
    state: &mut SpacewarsState,
    tank: tanks::TankId,
    pose: Option<&tanks::TankSnapshot>,
    hit: Option<RayHit>,
) {
    let t = &mut state.terrain;
    let Some(r) = t.rockfall.as_mut() else { return };
    r.wheels = [false; 2];
    r.buried = 0.;
    r.clod = false;
    let Some(pose) = pose else { return };
    let is_clod = |id| {
        t.loose
            .as_ref()
            .is_some_and(|pool| pool.iter().any(|g| g.id() == id))
    };
    if let Some(hit) = hit {
        let id = hit.collider.entity;
        let depth = (pose.muzzle_position - pose.mount_position).length() - hit.distance;
        if depth > 0.
            && (physics::planet_index(id).is_some()
                || t.fragments.contains_key(&id.value())
                || is_clod(id))
        {
            r.buried = depth;
            r.clod = is_clod(id);
            r.buried_ticks += 1;
        }
    }
    if let Some(wheels) = state.physics.tanks.wheel_colliders(tank) {
        for e in state.physics.world.contact_events() {
            if e.impulse_magnitude <= 0. {
                continue;
            }
            for (i, wheel) in wheels.iter().enumerate() {
                let other = if *wheel == e.collider_a {
                    e.collider_b
                } else if *wheel == e.collider_b {
                    e.collider_a
                } else {
                    continue;
                };
                r.wheels[i] |=
                    t.fragments.contains_key(&other.entity.value()) || is_clod(other.entity);
            }
        }
    }
    r.wheel_ticks += u64::from(r.wheels.contains(&true));
    r.route_ticks += u64::from(pose.drive_blocked);
}
