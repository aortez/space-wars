//! One swept, non-load-bearing point per connected clipping. All displacements
//! come from the same point motion, including the spin inherited at release.
use super::*;
use engine_rapier::world::RayCastOptions;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Pose {
    pub position: Vec2,
    pub up: Vec2,
    pub velocity: Vec2,
    pub spin: f32,
}

#[derive(Clone)]
pub(super) struct Clipping {
    pub members: Vec<u64>,
    rest: Option<Rest>,
}

#[derive(Clone, Copy)]
struct Rest {
    support: Support,
    local: Vec2,
    up: Vec2,
    contact: Vec2,
}

impl Rest {
    // A resting point follows the moving surface only while it is still
    // there. It never becomes a plant support or offers resource intake.
    fn pose(self, world: &SpacewarsState) -> Option<Pose> {
        let r = field(world, self.support.body, [0; 2])?;
        if !r.support_valid(Some(self.support), [0, 0]) {
            return None;
        }
        r.geometry.source_cell(r.terrain, self.contact)?;
        let body = r.assembly.body();
        let motion = r.world.motion(body)?;
        let position = r.world.body_point_to_world(body, self.local)?;
        Some(Pose {
            position,
            up: self.up.rotate_radians(motion.angle),
            velocity: r.world.velocity_at_point(body, position)?,
            spin: motion.angular_velocity,
        })
    }
}

impl Clipping {
    pub fn new(members: Vec<u64>) -> Self {
        Self {
            members,
            rest: None,
        }
    }
    pub fn clear_rest(&mut self) {
        self.rest = None;
    }
    pub fn landed(&self) -> bool {
        self.rest.is_some()
    }

    pub fn advance(
        &mut self,
        world: &SpacewarsState,
        poses: &mut BTreeMap<u64, Pose>,
        dt: f32,
        reach: f32,
        gravity: impl FnOnce(Vec2) -> Vec2,
    ) {
        let old = poses[&self.members[0]];
        let next = if let Some(p) = self.rest.and_then(|r| r.pose(world)) {
            p
        } else {
            self.rest = None;
            let velocity = old.velocity + gravity(old.position) * dt;
            let delta = velocity * dt;
            let mut p = Pose {
                position: old.position + delta,
                velocity,
                spin: old.spin,
                up: old.up.rotate_radians(old.spin * dt).normalized(),
            };
            let physics = &world.physics.world;
            // A cushion's sample is above its foot. Sweep the foot, so a
            // landed clipping remains visible and vulnerable on the ground.
            let start = old.position - old.up * reach;
            let path = delta + (old.up - p.up) * reach;
            if let Some(hit) = physics.cast_ray_keeping(
                start,
                path,
                RayCastOptions {
                    max_distance: path.length(),
                    ..Default::default()
                },
                |id| world.terrain.field(id.entity).is_some(),
            ) && let Some(r) = field(world, hit.collider.entity.value(), [0; 2])
                && let Some(m) = physics.motion(r.assembly.body())
            {
                let normal = if hit.normal.length_squared() > 0.5 {
                    hit.normal
                } else {
                    -path.normalized()
                };
                let rest = Rest {
                    support: r.assembly.plant_support(),
                    local: (hit.point + normal * 0.02 + p.up * reach - m.position)
                        .rotate_radians(-m.angle),
                    contact: (hit.point - normal * 0.02 - m.position).rotate_radians(-m.angle),
                    up: p.up.rotate_radians(-m.angle),
                };
                if let Some(settled) = rest.pose(world) {
                    self.rest = Some(rest);
                    p = settled;
                }
            }
            p
        };
        let turn = |v: Vec2| {
            let x = old.up.x * next.up.x + old.up.y * next.up.y;
            let y = old.up.x * next.up.y - old.up.y * next.up.x;
            Vec2::new(v.x * x - v.y * y, v.x * y + v.y * x)
        };
        for id in &self.members[1..] {
            let p = poses.get_mut(id).unwrap();
            let offset = turn(p.position - old.position);
            *p = Pose {
                position: next.position + offset,
                velocity: next.velocity + Vec2::new(-offset.y, offset.x) * next.spin,
                up: turn(p.up).normalized(),
                spin: next.spin,
            };
        }
        poses.insert(self.members[0], next);
    }
}
