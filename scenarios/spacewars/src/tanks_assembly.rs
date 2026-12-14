//! An unfinished tank already owns all its bodies and armor. Its tank ID is
//! also its job key. Only a live unfinished actor can make the transition.

use super::*;
use crate::{
    PlayerId, SpacewarsState,
    bases::{self, BaseId, BaseObservation, Support},
};
use std::{cell::Cell, time::Duration};

pub const TANK_SETTLE_TIME: Duration = Duration::from_millis(500);
pub const REACH_IN_HULLS: f32 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TankSite {
    pub home: usize,
    pub base: BaseId,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TankPhase {
    Assembling(TankAssembly),
    Operational { built_at: Option<TankSite> },
}

impl TankPhase {
    pub fn operational(self) -> bool {
        matches!(self, Self::Operational { .. })
    }

    pub fn site(self) -> Option<TankSite> {
        match self {
            Self::Assembling(build) => Some(build.site),
            Self::Operational { built_at } => built_at,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AssemblyStatus {
    Neutral,
    BaseUnavailable,
    OutOfReach,
    Unsupported,
    Tilted,
    Moving,
    Settling,
    Working,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TankAssembly {
    pub site: TankSite,
    pub status: AssemblyStatus,
    pub elapsed: Duration,
    pub required: Duration,
    pub settled: Duration,
    /// From the chassis center to the nearest point on the pad baseline.
    pub distance: Option<f32>,
    /// Pairs, manifolds and contacts visited across both wheels this step.
    pub contact_work: usize,
    // Admission consumes its own tick. Repeated callbacks cannot add time.
    last_step: u64,
}

impl TankAssembly {
    pub(crate) fn new(site: TankSite, required: Duration, tick: u64) -> Self {
        Self {
            site,
            status: AssemblyStatus::Unsupported,
            elapsed: Duration::ZERO,
            required,
            settled: Duration::ZERO,
            distance: None,
            contact_work: 0,
            last_step: tick,
        }
    }

    pub fn progress(self) -> f32 {
        (self.elapsed.as_secs_f64() / self.required.as_secs_f64()) as f32
    }

    pub(crate) fn ready(self) -> bool {
        self.status == AssemblyStatus::Working && self.elapsed == self.required
    }

    pub fn reach() -> f32 {
        REACH_IN_HULLS * 2.0 * crate::physics::tank_spec().chassis_half_width
    }

    pub(crate) fn distance_to(base: BaseObservation, chassis: Vec2) -> f32 {
        let local = (chassis - base.motion.position).rotate_radians(-base.motion.angle);
        let half = bases::WIDTH * 0.5;
        local.distance_to(Vec2::new(local.x.clamp(-half, half), -bases::HEIGHT * 0.5))
    }

    fn advance(&mut self, status: AssemblyStatus, dt: Duration) {
        self.status = status;
        if status != AssemblyStatus::Settling {
            self.settled = Duration::ZERO;
            return;
        }
        let settling = dt.min(TANK_SETTLE_TIME - self.settled);
        self.settled += settling;
        if self.settled == TANK_SETTLE_TIME {
            self.status = AssemblyStatus::Working;
            self.elapsed = self
                .elapsed
                .saturating_add(dt - settling)
                .min(self.required);
        }
    }
}

impl Tanks {
    /// Assignment depends on actor membership, even when a physics lookup fails.
    pub(crate) fn phase(&self, id: TankId) -> Option<TankPhase> {
        Some(self.actors.get(&id)?.phase)
    }

    pub(crate) fn built_for(&self, home: usize) -> bool {
        self.actors
            .values()
            .any(|t| t.phase.site().is_some_and(|s| s.home == home))
    }

    pub(crate) fn assembling(&self) -> impl Iterator<Item = (TankId, TankSite)> + '_ {
        self.actors
            .iter()
            .filter_map(|(&id, tank)| match tank.phase {
                TankPhase::Assembling(build) => Some((id, build.site)),
                _ => None,
            })
    }
}

impl Tank {
    fn factory_support(
        &self,
        world: &PhysicsWorld,
        base: BaseObservation,
        build: &mut TankAssembly,
    ) -> AssemblyStatus {
        if base.scaffold || base.support != Support::Usable {
            AssemblyStatus::BaseUnavailable
        } else {
            self.assembly_support(world, base, build)
        }
    }

    fn assembly_support(
        &self,
        world: &PhysicsWorld,
        base: BaseObservation,
        build: &mut TankAssembly,
    ) -> AssemblyStatus {
        let [body, left, right] = self.assembly.bodies();
        let Some(m) = world.motion(body) else {
            return AssemblyStatus::Unsupported;
        };
        let distance = TankAssembly::distance_to(base, m.position);
        build.distance = Some(distance);
        if distance > TankAssembly::reach() {
            return AssemblyStatus::OutOfReach;
        }
        let up = -self.gravity[0].normalized();
        let vertical = Vec2::Y.rotate_radians(m.angle);
        if vertical.dot(up) < SUPPORT_NORMAL {
            return AssemblyStatus::Tilted;
        }
        let remaining = Cell::new(CONTACT_BUDGET);
        let radius = crate::physics::tank_spec().wheel_radius;
        let mut moving = false;
        for (wheel, collider) in [left, right]
            .into_iter()
            .zip(self.assembly.wheel_colliders())
        {
            let Some(wheel) = world.motion(wheel) else {
                return AssemblyStatus::Unsupported;
            };
            let mut supported = false;
            for contact in world.surface_contacts_bounded(collider, &remaining) {
                if contact.separation > SUPPORT_GAP || !bases::retained(contact.collider, base.home)
                {
                    continue;
                }
                // The solver points predate integration. Reconstruct the patch on
                // the turning ground and compare motion in that frame.
                let ground = world.collider_body(contact.collider).unwrap();
                let frame = world.motion(ground).unwrap();
                let point =
                    frame.position + contact.local_surface.position.rotate_radians(frame.angle);
                let normal = contact.local_surface.normal.rotate_radians(frame.angle);
                if normal.dot(vertical) <= SUPPORT_NORMAL
                    || normal.dot(up) < SUPPORT_NORMAL
                    || point.distance_to(wheel.position) > radius + SUPPORT_GAP
                {
                    continue;
                }
                supported = true;
                let surface = world.velocity_at_point(ground, m.position).unwrap();
                moving |= (m.linear_velocity - surface).length() > STILL_SPEED
                    || (m.angular_velocity - frame.angular_velocity).abs() > STILL_SPIN;
            }
            build.contact_work = CONTACT_BUDGET - remaining.get();
            if !supported || remaining.get() == 0 {
                return AssemblyStatus::Unsupported;
            }
        }
        if moving {
            AssemblyStatus::Moving
        } else {
            AssemblyStatus::Settling
        }
    }
}

impl SpacewarsState {
    /// Only the committed flag transition can transfer a build. The interval
    /// ending in a capture was neutral, so recheck support without earning time.
    pub(crate) fn change_build_owner(&mut self, base: BaseObservation, owner: Option<PlayerId>) {
        let site = TankSite {
            home: base.home,
            base: base.id,
        };
        for tank in self.physics.tanks.actors.values_mut() {
            let TankPhase::Assembling(mut build) = tank.phase else {
                continue;
            };
            if build.site != site {
                continue;
            }
            let status = if let Some(owner) = owner {
                tank.allegiance = Allegiance::Player(owner);
                tank.factory_support(&self.physics.world, base, &mut build)
            } else {
                AssemblyStatus::Neutral
            };
            build.advance(status, Duration::ZERO);
            tank.phase = TankPhase::Assembling(build);
        }
    }

    /// Resolve after physics and damage and before the shared presence sample.
    pub(crate) fn advance_tank_assembly(
        &mut self,
        id: TankId,
        base: Option<BaseObservation>,
        owner: Option<PlayerId>,
        dt: Duration,
    ) -> bool {
        let Some(tank) = self.physics.tanks.actors.get_mut(&id) else {
            return false;
        };
        let TankPhase::Assembling(mut build) = tank.phase else {
            return false;
        };
        if build.last_step == self.tick || dt.is_zero() {
            return false;
        }
        build.last_step = self.tick;
        build.distance = None;
        build.contact_work = 0;
        let status = match (base, owner) {
            (_, None) => AssemblyStatus::Neutral,
            (Some(b), Some(owner))
                if b.id == build.site.base
                    && b.home == build.site.home
                    && tank.allegiance == Allegiance::Player(owner) =>
            {
                tank.factory_support(&self.physics.world, b, &mut build)
            }
            _ => AssemblyStatus::BaseUnavailable,
        };
        build.advance(status, dt);
        tank.phase = TankPhase::Assembling(build);
        build.ready()
    }

    /// A late or repeated activation can never arm a different tank. A build
    /// at full progress still needs fresh support on the activation step.
    pub(crate) fn activate_tank_assembly(&mut self, id: TankId) -> bool {
        let Some(tank) = self.physics.tanks.actors.get_mut(&id) else {
            return false;
        };
        let TankPhase::Assembling(build) = tank.phase else {
            return false;
        };
        if build.last_step != self.tick || !build.ready() || tank.health <= 0. {
            return false;
        }
        tank.phase = TankPhase::Operational {
            built_at: Some(build.site),
        };
        if !self.guard_tank(id) {
            let tank = self.physics.tanks.actors.get_mut(&id).unwrap();
            tank.phase = TankPhase::Assembling(build);
            return false;
        }
        true
    }
}

impl TankAssembly {
    /// The bare running gear always shows the actual suspension. Armor panels
    /// replace amber cross braces along the hull. The rail follows fractional
    /// work even between panels and stays distinct from the health bar.
    pub(crate) fn draw(
        self,
        frame: &mut crate::RenderFrame,
        mut drawing: engine_core::tank::Drawing,
    ) {
        use crate::{ROVER_LAYER, RenderColor, RenderPolygon, RenderPrimitive, render_point};
        let team = drawing.color;
        let amber = RenderColor::rgb(1.0, 0.69, 0.14);
        let steel = RenderColor::rgb(0.23, 0.33, 0.4);
        drawing.color = steel;
        drawing.draw_chassis(frame, ROVER_LAYER);
        let mut plate = |points: [(f32, f32); 4], color| {
            let vertices = points
                .into_iter()
                .map(|(x, y)| {
                    let local = Vec2::new(x, y).component_mul(drawing.half_extents);
                    render_point(drawing.center + local.rotate_radians(drawing.angle))
                })
                .collect();
            frame.push_primitive(
                ROVER_LAYER,
                RenderPrimitive::Polygon(RenderPolygon::filled(vertices, color)),
            );
        };
        let progress = self.progress();
        for i in 0..4 {
            let left = -0.74 + i as f32 * 0.38;
            let right = left + 0.34;
            if progress >= (i + 1) as f32 / 5.0 {
                plate(
                    [(left, -0.63), (right, -0.63), (right, 0.63), (left, 0.63)],
                    team,
                );
            } else {
                for y in [-0.63, 0.63] {
                    plate(
                        [(left, y), (left + 0.09, y), (right, -y), (right - 0.09, -y)],
                        amber,
                    );
                }
            }
        }
        let rail = |x| [(-0.8, 0.9), (x, 0.9), (x, 1.32), (-0.8, 1.32)];
        plate(rail(0.8), RenderColor::rgb(0.07, 0.13, 0.2));
        if progress > 0.0 {
            plate(rail(-0.8 + 1.6 * progress), amber);
        }
    }
}
