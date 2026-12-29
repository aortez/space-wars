//! One swept, non-load-bearing point per connected clipping. All displacements
//! come from the same point motion, including the spin inherited at release.
use crate::{
    root_uptake::RootUptake,
    world::{PhysicsWorld, RayCastOptions},
};
use engine_core::{
    Vec2,
    plants::{self, Environment, Support},
};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Pose {
    pub position: Vec2,
    pub up: Vec2,
    pub velocity: Vec2,
    pub spin: f32,
}

#[derive(Clone)]
pub struct Clipping {
    pub members: Vec<u64>,
    pub rest: Option<Rest>,
    // Last position in the departing body's frame, for the next sweep.
    frame: Option<(Support, Vec2)>,
}

#[derive(Clone, Copy)]
pub struct Rest {
    pub support: Support,
    pub local: Vec2,
    up: Vec2,
    pub contact: Vec2,
    pub continuous: bool,
}

impl Rest {
    // A resting point follows the moving surface only while it is still
    // there. Only a separate, paid growth decision can make it a support.
    fn pose<'a>(self, field: &impl Fn(u64) -> Option<RootUptake<'a>>) -> Option<Pose> {
        let r = field(self.support.body)?;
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
    pub fn new(members: Vec<u64>, frame: Option<(Support, Vec2)>) -> Self {
        Self {
            members,
            frame,
            rest: None,
        }
    }
    pub fn clear_rest(&mut self) {
        if let Some(rest) = self.rest.take()
            && self.frame.is_some()
        {
            self.frame = Some((rest.support, rest.local));
        }
    }
    pub fn landed(&self) -> bool {
        self.rest.is_some()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn advance<'a>(
        &mut self,
        physics: &PhysicsWorld,
        field: impl Fn(u64) -> Option<RootUptake<'a>>,
        poses: &mut BTreeMap<u64, Pose>,
        dt: f32,
        reach: f32,
        recoverable: bool,
        gravity: impl FnOnce(Vec2) -> Vec2,
    ) {
        let old = poses[&self.members[0]];
        let next = if let Some(p) = self.rest.and_then(|r| r.pose(&field)) {
            self.rest.as_mut().unwrap().continuous = true;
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
            // A cushion's sample is above its foot. Sweep the foot, so a
            // landed clipping remains visible and vulnerable on the ground.
            let start = old.position - old.up * reach;
            // Sweep the departing material in its own moving frame. A
            // rapidly orbiting rim can travel farther than the entire
            // fall in one step. Other bodies retain their world sweep.
            let departure = self.frame.and_then(|(s, local)| {
                let r = field(s.body)?;
                if r.assembly.plant_support() != s {
                    return None;
                }
                let from = physics.body_point_to_world(r.assembly.body(), local)?;
                Some((s, from))
            });
            let cast = |from, own| {
                let delta = if own {
                    p.position - from
                } else {
                    delta + (old.up - p.up) * reach
                };
                let length = delta.length();
                let hit = physics.cast_ray_keeping(
                    from,
                    delta,
                    RayCastOptions {
                        max_distance: length,
                        ..Default::default()
                    },
                    |id| {
                        field(id.entity.value()).is_some()
                            && departure.is_some_and(|(s, _)| s.body == id.entity.value()) == own
                    },
                )?;
                Some((hit.distance / length, hit, delta))
            };
            let first = cast(start, false)
                .into_iter()
                .chain(departure.and_then(|(_, from)| cast(from, true)))
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, hit, path)) = first
                && let Some(r) = field(hit.collider.entity.value())
                && let Some(m) = physics.motion(r.assembly.body())
            {
                let normal = if hit.normal.length_squared() > 0.5 {
                    hit.normal
                } else {
                    -path.normalized()
                };
                let rest = Rest {
                    support: r.assembly.plant_support(),
                    continuous: false,
                    local: (hit.point + normal * 0.02 + p.up * reach - m.position)
                        .rotate_radians(-m.angle),
                    contact: (hit.point - normal * 0.02 - m.position).rotate_radians(-m.angle),
                    up: p.up.rotate_radians(-m.angle),
                };
                if let Some(settled) = rest.pose(&field) {
                    // Friction from a glancing hit cannot instantly arrest a
                    // fast pass along the surface. Sweep again next step.
                    let relative = velocity - settled.velocity;
                    let tangent = Vec2::new(-normal.y, normal.x);
                    let along = relative.dot(tangent);
                    let brake = relative.dot(normal).abs();
                    if recoverable
                        && along.abs()
                            > brake + plants::grass::rooting::MAX_SPEED * r.terrain.cell_size()
                    {
                        p.position = settled.position;
                        p.velocity = settled.velocity + tangent * (along - along.signum() * brake);
                    } else {
                        self.rest = Some(rest);
                        p = settled;
                    }
                }
            }
            self.frame = departure.and_then(|(s, _)| {
                let body = field(s.body)?.assembly.body();
                Some((s, physics.world_point_to_body(body, p.position)?))
            });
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
