//! A survey uses the bearing faces supplied by the host, the last flood
//! line and the pilot's actual pack. No terrain is added for a landing.
use super::*;
use crate::spaceling::{JUMP_TAKEOFF_ENERGY, joinery::PlankCut};
use engine_material::WOOD;

/// The two boards go on separate ledges. The way out points back
/// toward the stock, along the local tangent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoftSite {
    pub deck: ColliderId,
    pub roof: ColliderId,
    pub side: f32,
}

#[derive(Clone, Copy)]
struct Seat {
    id: ColliderId,
    at: Vec2,
    rise: f32,
    cost: f32,
}

/// A half-metre plank rides by one end. Give the pendulum time to
/// settle before crossing and allow for braking and the final descent.
pub(super) fn within_charge(
    world: &PhysicsWorld,
    pilot: &SpacelingAssembly,
    rise: f32,
    span: f32,
    load: f32,
) -> bool {
    can_fly(world, pilot, rise, span.abs() / SPEED, load)
}

/// Leave charge for a small correction after the last descent.
pub(super) const LANDING_RESERVE: f32 = 0.06;

pub(super) fn can_fly(
    world: &PhysicsWorld,
    pilot: &SpacelingAssembly,
    rise: f32,
    crossing: f32,
    load: f32,
) -> bool {
    flight_cost(world, pilot, rise, crossing, load)
        .is_some_and(|burn| burn + JUMP_TAKEOFF_ENERGY <= 1. - LANDING_RESERVE)
}

pub(super) fn flight_cost(
    world: &PhysicsWorld,
    pilot: &SpacelingAssembly,
    rise: f32,
    crossing: f32,
    load: f32,
) -> Option<f32> {
    let swing = if load == 0. { 0. } else { SWING_SECONDS };
    let seconds = swing + crossing.max(0.).max((rise + 1.) / jetpack::RISE_SPEED) + 0.65;
    burn(world, pilot, seconds, load)
}

pub(super) fn burn(
    world: &PhysicsWorld,
    pilot: &SpacelingAssembly,
    seconds: f32,
    load: f32,
) -> Option<f32> {
    // A rotating planet can apply its own gravity to the suit while
    // the world's uniform acceleration is zero. Budget a surface g.
    let gravity = crate::SURFACE_GRAVITY;
    let mass = world.body_mass(pilot.body())?;
    (load == 0. || jetpack::Carry::can_lift(load, gravity))
        .then(|| seconds * gravity * (1. + load / mass) / (jetpack::THRUST * jetpack::BURN_SECONDS))
}

/// Project a point above the centre onto the current bearing surface.
/// This keeps the aim with the branch when it droops under the pilot.
pub(super) fn top(world: &PhysicsWorld, id: ColliderId, up: Vec2) -> Option<Vec2> {
    let pose = world.motion(world.collider_body(id)?)?;
    let (point, inside) = world.nearest_boundary_point(id, pose.position + up)?;
    (!inside).then_some(point)
}

impl LoftSite {
    /// Each candidate is a separate, supported shelf with a centred
    /// collider. The stock mark is on the bank between the two pickups.
    /// Flood heights are measured upward from that bank at the given site.
    pub fn survey(
        world: &PhysicsWorld,
        pilot: &SpacelingAssembly,
        stock: Vec2,
        side: f32,
        shelves: impl IntoIterator<Item = ColliderId>,
        flood: impl Fn(Vec2) -> Option<f32>,
    ) -> Option<Self> {
        if side.abs() != 1. || !stock.x.is_finite() || !stock.y.is_finite() {
            return None;
        }
        pilot.jetpack()?;
        let up = pilot.snapshot(world)?.up;
        let out = right(up) * side;
        let spec = pilot.spec();
        let height = spec.half_height() * 2.;
        let load = WOOD.density * 0.5 * 0.5 * PlankCut::Floor.thickness();
        let mut seats = Vec::new();
        for id in shelves {
            let Some(at) = top(world, id, up) else {
                continue;
            };
            let rise = (at - stock).dot(up);
            let span = (stock - at).dot(out);
            // Space to climb beside the shelves and brake under the
            // ceiling. Budget the farther pickup, not just the midpoint.
            if span < 4.5 || rise < height || !within_charge(world, pilot, rise, span + 1., load) {
                continue;
            }
            // Leave room for the whole plank and a stance at the lip.
            // Reject a rounded top, a steep face or a blocked approach.
            if ![-0.4, 0.46].into_iter().all(|x| {
                let end = at + out * x;
                world
                    .nearest_boundary_point(id, end)
                    .is_some_and(|(p, _)| p.distance_to(end) < 0.025)
            }) {
                continue;
            }
            let clear = |x: f32, y: f32, width: f32, depth: f32| {
                world.current_cuboid_is_clear(
                    at + out * x + up * y,
                    -out.angle_radians(),
                    Vec2::new(width, depth) * 0.5,
                    spec.collision_groups,
                    &[pilot.body().entity],
                )
            };
            // Fit a swinging plank plus the suit under any overhang.
            // The pilot climbs vertically before crossing above the yard.
            if clear((span + 0.55) * 0.5, 0.65, span + 1.45, 1.2)
                && clear(span - 0.45, 0.65 - rise * 0.5, 2.9, rise)
            {
                seats.push(Seat {
                    id,
                    at,
                    rise,
                    cost: libm::hypotf(span, rise),
                });
            }
        }
        let mut best = None;
        for deck in &seats {
            // Keep a suit of air above the old waterline for the exit.
            let Some(high) = flood(deck.at) else { continue };
            if !high.is_finite() || high < 0. || deck.rise < high + height {
                continue;
            }
            for roof in &seats {
                let gap = roof.rise - deck.rise;
                if !(height + 0.4..=2.5).contains(&gap) || (roof.at - deck.at).dot(out).abs() > 0.06
                {
                    continue;
                }
                let cost = deck.cost + roof.cost;
                if best.is_none_or(|(prior, _)| cost < prior) {
                    best = Some((
                        cost,
                        Self {
                            deck: deck.id,
                            roof: roof.id,
                            side,
                        },
                    ));
                }
            }
        }
        best.map(|(_, site)| site)
    }
}
