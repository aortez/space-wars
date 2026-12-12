//! A pilot boarding its own tank and getting out of it.
//!
//! A pilot on foot boards the nearest of its ship's entrances and its own
//! tanks' hatches that it stands within reach of, or if none, the one it
//! stands nearest to reaching. Of two as near, its ship comes first, then the
//! tank with the lower id. A tank it may board is live, fights for the
//! pilot's side, and no other pilot holds it. A pilot boards a tank, and gets
//! out of one, only while the tank rests still, however it lies. If only the
//! tank's motion or the pilot's footing stands in the way, the pilot's press
//! asks the tank to brake and waits up to two seconds for both to settle. A
//! pilot gets out through the first of its tank's hatches with floor and room
//! for it, or else over its hull. A destroyed tank puts its pilot out over
//! its hull, or else at a hatch.

use super::*;
use crate::tanks::{STILL_SPEED, STILL_SPIN};
use engine_rapier::world::{BodyMotion, RayHit};

/// How near one of its tank's hatches a pilot on foot boards it from.
pub(super) const TANK_BOARDING_RANGE: f32 = 2.0;
/// How long a request to board waits for the tank and the pilot to settle,
/// in ticks.
const TANK_REQUEST_TICKS: u64 = 120;

/// A pilot's request to board its tank, which waits for the tank to brake
/// and the pilot to settle at a hatch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TankBoarding {
    pub tank: TankId,
    /// The tick the request gives up at.
    pub until: u64,
}

/// Where a pilot leaving a tank stands: its body's center, the way up it
/// stands, and the planet whose ground it stands on or over.
#[derive(Debug, Clone, Copy)]
struct TankExit {
    planet: usize,
    position: Vec2,
    up: Vec2,
}

/// How near a pilot stands to boarding at an entrance or hatch: within its
/// reach and this far from it, or this far beyond its reach.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Approach {
    Within(f32),
    Beyond(f32),
}

impl Approach {
    /// How near a pilot `distance` from an entrance or hatch stands to
    /// boarding there, if it may board within `reach` of it.
    pub(super) fn new(distance: f32, reach: f32) -> Self {
        if distance <= reach {
            Self::Within(distance)
        } else {
            Self::Beyond(distance - reach)
        }
    }

    /// Whether a pilot boards here rather than at `other`: the nearer of two
    /// within its reach, one within its reach rather than one beyond, and of
    /// two beyond its reach, the one it is nearer reaching.
    pub(super) fn before(self, other: Self) -> bool {
        match (self, other) {
            (Self::Within(a), Self::Within(b)) | (Self::Beyond(a), Self::Beyond(b)) => a < b,
            (Self::Within(_), Self::Beyond(_)) => true,
            (Self::Beyond(_), Self::Within(_)) => false,
        }
    }

    /// Of a pilot's ship, whose nearest entrance it approaches as `ship` if
    /// it may board it, and of `tanks`, each approached at its nearest hatch,
    /// the tank whose approach comes before the ship's and every other
    /// tank's. None if that is the ship. Of two as near, the ship comes
    /// first, then the tank weighed first.
    pub(super) fn choose<T: Copy>(
        ship: Option<Self>,
        tanks: impl IntoIterator<Item = (Self, T)>,
    ) -> Option<T> {
        let mut best: Option<(Self, T)> = None;
        for (approach, tank) in tanks {
            if best.is_none_or(|(nearest, _)| approach.before(nearest)) {
                best = Some((approach, tank));
            }
        }
        let (approach, tank) = best?;
        ship.is_none_or(|ship| approach.before(ship))
            .then_some(tank)
    }
}

/// Where hatch `side` of a tank stands in its chassis's frame: beyond an
/// end of the chassis and the wheel under it, far enough for a pilot's body
/// to clear both, and below the chassis's middle.
fn tank_hatch_offset(side: usize) -> Vec2 {
    let spec = physics::tank_spec();
    Vec2::new((spec.chassis_half_width + 0.7) * [1.0, -1.0][side], -1.0)
}

impl SurfaceSortieState {
    /// The planet whose surface is nearest `position`.
    pub(super) fn nearest_planet(&self, position: Vec2) -> Option<usize> {
        let distance = |index: usize, radius: f32| {
            position.distance_to(motion::SurfaceFrame::read(&self.world.physics, index).position)
                - radius * BODY_BOUNDS_RADIUS_SCALE
        };
        self.world
            .planets
            .iter()
            .enumerate()
            .min_by(|(a, pa), (b, pb)| distance(*a, pa.radius).total_cmp(&distance(*b, pb.radius)))
            .map(|(index, _)| index)
    }

    /// The motion of tank `tank`'s chassis, if the world holds the tank.
    pub(super) fn tank_chassis(&self, tank: TankId) -> Option<BodyMotion> {
        let body = self.world.physics.tanks.chassis_body(tank)?;
        self.world.physics.world.motion(body)
    }

    /// Whether `player`'s pilot may take tank `tank`: the tank is live and
    /// fights for the pilot's side, and no other pilot holds it.
    fn tank_eligible(&self, player: usize, tank: TankId) -> bool {
        let pilot = &self.pilots[player];
        let tanks = &self.world.physics.tanks;
        tanks.allegiance(tank) == Some(Allegiance::Player(pilot.owner))
            && tanks
                .lease(tank)
                .is_some_and(|lease| lease.pilot().is_none_or(|holder| holder == pilot.id))
    }

    /// For each of tank `tank`'s hatches, the floor beside it that an upright
    /// pilot can stand on with room for its body, and the planet the floor is
    /// on. A body of `exclude`'s doesn't take up that room.
    pub(super) fn tank_hatches(
        &self,
        tank: TankId,
        exclude: Option<PhysicsId>,
    ) -> Option<(usize, [Option<RayHit>; 2])> {
        self.hatch_floors(self.tank_chassis(tank)?, exclude)
    }

    /// The hatch floors, as [`Self::tank_hatches`] finds them, of a tank
    /// whose chassis moves as `chassis` does.
    fn hatch_floors(
        &self,
        chassis: BodyMotion,
        exclude: Option<PhysicsId>,
    ) -> Option<(usize, [Option<RayHit>; 2])> {
        let planet = self.nearest_planet(chassis.position)?;
        if !self.world.terrain.planets.contains_key(&planet) {
            return None;
        }
        let spec = Self::spec();
        let clear = self.world.physics.world.capsule_clearance_test(
            spec.half_segment,
            spec.radius + 0.04,
            spec.collision_groups,
            exclude,
        );
        let ray = |origin, direction, distance| {
            self.world
                .physics
                .material_ground_ray(planet, origin, direction, distance)
        };
        let hatches = [0, 1].map(|side| {
            let hatch = chassis.position + tank_hatch_offset(side).rotate_radians(chassis.angle);
            Self::select_hatch_floor(
                self.material_footing_near(planet, chassis.position, hatch, &ray),
                &clear,
                false,
            )
        });
        Some((planet, hatches))
    }

    /// Whether tank `tank` rests as still against the ground as its guard
    /// counts a tank still: on its wheels if `on_wheels`, or else touching
    /// anything at all.
    pub(super) fn tank_still(&self, tank: TankId, on_wheels: bool) -> bool {
        let tanks = &self.world.physics.tanks;
        let world = &self.world.physics.world;
        let Some(snapshot) = tanks.snapshot(world, tank) else {
            return false;
        };
        let chassis = snapshot.assembly.chassis;
        let (Some(body), Some(planet)) = (
            tanks.chassis_body(tank),
            self.nearest_planet(chassis.position),
        ) else {
            return false;
        };
        let Some(center) = world.center_of_mass(body) else {
            return false;
        };
        let ground = motion::SurfaceFrame::read(&self.world.physics, planet);
        let resting = if on_wheels {
            snapshot.assembly.is_grounded()
        } else {
            !snapshot.assembly.contacts.is_empty()
        };
        resting
            && (chassis.linear_velocity - motion::point_velocity(ground, center)).length()
                <= STILL_SPEED
            && (chassis.angular_velocity - ground.angular_velocity).abs() <= STILL_SPIN
    }

    /// Whether the pilot in `snapshot` stands balanced and still on a
    /// planet's surface.
    fn pilot_settled(&self, snapshot: &SpacelingSnapshot) -> bool {
        let planet = snapshot.support.and_then(|support| {
            physics::planet_surface_support_index(support.collider)
                .filter(|&index| index < self.world.planets.len())
        });
        snapshot.grounded()
            && snapshot.balance == SpacelingBalance::Balanced
            && planet.is_some_and(|planet| {
                let ground = motion::SurfaceFrame::read(&self.world.physics, planet);
                let relative = snapshot.motion.linear_velocity
                    - motion::point_velocity(ground, snapshot.motion.position);
                relative.length() <= SETTLED_SPEED
            })
    }

    /// The tank `player`'s pilot on foot would board. Of its ship's entrances
    /// and its own tanks' hatches, the pilot boards at the one its
    /// [`Approach`] puts before the others. None if that is one of its
    /// ship's. The tanks are weighed in id order.
    pub(super) fn tank_target(&self, player: usize) -> Option<TankId> {
        let pilot = &self.pilots[player];
        let tanks: Vec<TankId> = self
            .world
            .physics
            .tanks
            .ids()
            .filter(|&tank| self.tank_eligible(player, tank))
            .collect();
        if tanks.is_empty() {
            return None;
        }
        let position = pilot.snapshot(&self.world.physics)?.motion.position;
        let nearest = |points: &mut dyn Iterator<Item = Vec2>| {
            points
                .map(|point| position.distance_to(point))
                .min_by(f32::total_cmp)
        };
        let ship = self
            .vehicle_accessible(player)
            .then(|| {
                nearest(
                    &mut self
                        .boarding_access(player)
                        .into_iter()
                        .flatten()
                        .map(|e| e.0),
                )
            })
            .flatten()
            .map(|distance| Approach::new(distance, BOARDING_RANGE));
        let exclude = Some(pilot_physics_id(pilot.owner));
        let approaches = tanks.into_iter().filter_map(|tank| {
            let (_, hatches) = self.tank_hatches(tank, exclude)?;
            let distance = nearest(&mut hatches.into_iter().flatten().map(|h| h.point))?;
            Some((Approach::new(distance, TANK_BOARDING_RANGE), tank))
        });
        Approach::choose(ship, approaches)
    }

    /// Whether `player`'s pilot on foot can board tank `tank` now, and if
    /// not, why. The pilot is too far unless it stands within reach of a
    /// hatch with floor.
    pub(super) fn tank_boarding_readiness(&self, player: usize, tank: TankId) -> TransferResult {
        let pilot = &self.pilots[player];
        let Some(snapshot) = pilot.snapshot(&self.world.physics) else {
            return TransferResult::VehicleUnavailable;
        };
        if !self.tank_eligible(player, tank) {
            return TransferResult::VehicleUnavailable;
        }
        let Some((_, hatches)) = self.tank_hatches(tank, Some(pilot_physics_id(pilot.owner)))
        else {
            return TransferResult::TooFar;
        };
        if !hatches
            .iter()
            .flatten()
            .any(|hatch| snapshot.motion.position.distance_to(hatch.point) <= TANK_BOARDING_RANGE)
        {
            return TransferResult::TooFar;
        }
        if !self.pilot_settled(&snapshot) {
            return TransferResult::MustBeSupported;
        }
        if !self.tank_still(tank, false) {
            return TransferResult::TankNotSettled;
        }
        TransferResult::Ready
    }

    /// Where a pilot in tank `tank` would get out, if the tank rests still,
    /// however it lies: on the floor at the first of its hatches with room
    /// for the pilot, or else over its hull. Otherwise, why it can't.
    fn tank_exit(&self, tank: TankId) -> Result<TankExit, TransferResult> {
        // Neither floor nor the tank's contacts with the changed ground can be
        // found while this step's changes to the ground wait to be indexed, so
        // no hatch is yet known to have floor, nor the tank to rest.
        if self.world.physics.material_queries_dirty {
            return Err(TransferResult::ExitBlocked);
        }
        if !self.tank_still(tank, false) {
            return Err(TransferResult::TankNotSettled);
        }
        let chassis = self
            .tank_chassis(tank)
            .ok_or(TransferResult::VehicleUnavailable)?;
        self.hatch_exit(chassis)
            .or_else(|| self.hull_exit(chassis).filter(|exit| self.exit_clear(exit)))
            .ok_or(TransferResult::ExitBlocked)
    }

    /// Where a pilot gets out at the first hatch, with floor and room for
    /// it, of a tank whose chassis moves as `chassis` does.
    fn hatch_exit(&self, chassis: BodyMotion) -> Option<TankExit> {
        let (planet, floors) = self.hatch_floors(chassis, None)?;
        floors
            .into_iter()
            .flatten()
            .map(|floor| TankExit {
                planet,
                position: Self::standing_position(&floor),
                up: floor.normal,
            })
            .find(|exit| !self.exit_reserved(exit.position))
    }

    /// Where a pilot gets out over the hull of a tank whose chassis moves as
    /// `chassis` does: upright against the pull of the planet nearest the
    /// tank, on the line up through the hull's middle, just clear of the hull
    /// and of any wheel beside that line, however the tank lies and its
    /// wheels hang.
    fn hull_exit(&self, chassis: BodyMotion) -> Option<TankExit> {
        let planet = self.nearest_planet(chassis.position)?;
        let center = motion::SurfaceFrame::read(&self.world.physics, planet).position;
        let up = (chassis.position - center).normalized();
        let spec = physics::tank_spec();
        let pilot = Self::spec();
        let turned = |offset: Vec2| offset.rotate_radians(chassis.angle);
        // How far the hull reaches above its middle, as it lies.
        let mut reach = turned(Vec2::Y).dot(up).abs() * spec.chassis_half_height
            + turned(Vec2::X).dot(up).abs() * spec.chassis_half_width;
        // And how far each wheel does at either end of its travel, if
        // anywhere in its travel it comes near enough the line to meet the
        // pilot's body there. A destroyed tank's wheel breaks into a square
        // as wide as the wheel, whose corners reach `wheel` from its middle.
        let across = Vec2::new(up.y, -up.x);
        let wheel = spec.wheel_radius * std::f32::consts::SQRT_2;
        let near = wheel + pilot.radius + 0.12;
        for side in [-1.0, 1.0] {
            let ends = [-1.0, 1.0].map(|end| {
                let length = spec.suspension_rest_length + end * spec.suspension_travel;
                turned(Vec2::new(
                    side * spec.wheel_offset,
                    spec.suspension_anchor_height - length,
                ))
            });
            let [a, b] = ends.map(|middle| middle.dot(across));
            if a.signum() != b.signum() || a.abs().min(b.abs()) < near {
                let top = ends[0].dot(up).max(ends[1].dot(up)) + wheel;
                reach = reach.max(top);
            }
        }
        Some(TankExit {
            planet,
            position: chassis.position + up * (reach + pilot.half_height() + 0.12),
            up,
        })
    }

    /// Whether a pilot's body has room at `exit`, clear of the world and of
    /// the other pilots.
    fn exit_clear(&self, exit: &TankExit) -> bool {
        let spec = Self::spec();
        !self.exit_reserved(exit.position)
            && self.world.physics.world.capsule_is_clear(
                exit.position,
                rotation_for_direction(exit.up),
                spec.half_segment,
                spec.radius + 0.04,
                spec.collision_groups,
            )
    }

    /// Whether a pilot in tank `tank` can get out now, and if not, why.
    pub(super) fn tank_exit_readiness(&self, tank: TankId) -> TransferResult {
        self.tank_exit(tank).err().unwrap_or(TransferResult::Ready)
    }

    /// Where the center of an upright pilot standing on `floor` is.
    fn standing_position(floor: &RayHit) -> Vec2 {
        floor.point + floor.normal * (Self::spec().half_height() + 0.12)
    }

    /// Boards `player`'s pilot into tank `tank` if it can now. If only the
    /// tank's motion or the pilot's footing stands in the way, asks the tank
    /// to brake while the pilot waits.
    pub(super) fn request_tank(&mut self, player: usize, tank: TankId) -> TransferResult {
        match self.tank_boarding_readiness(player, tank) {
            TransferResult::Ready => self.board_tank(player, tank),
            TransferResult::TankNotSettled | TransferResult::MustBeSupported => {
                let id = self.pilots[player].id;
                let physics = &mut self.world.physics;
                if !physics
                    .tanks
                    .lease_to(&mut physics.world, tank, TankLease::Boarding(id))
                {
                    return TransferResult::VehicleUnavailable;
                }
                self.pilots[player].tank_boarding = Some(TankBoarding {
                    tank,
                    until: self.world.tick + TANK_REQUEST_TICKS,
                });
                TransferResult::BoardingRequested
            }
            other => other,
        }
    }

    /// Boards `player`'s pilot into the tank it waits for once it can, or
    /// ends its request: when the tank is destroyed, when the tank or the
    /// pilot can no longer take part, when the pilot leaves the hatch or the
    /// hatch's floor goes, or once the request gives up. None while the
    /// request waits on, or if the pilot has none.
    pub(super) fn advance_tank_request(&mut self, player: usize) -> Option<TransferResult> {
        let request = self.pilots[player].tank_boarding?;
        let pilot = &self.pilots[player];
        let readiness = match self.world.physics.tanks.lease(request.tank) {
            None => TransferResult::TankLost,
            Some(held) if held == TankLease::Boarding(pilot.id) => {
                self.tank_boarding_readiness(player, request.tank)
            }
            Some(_) => TransferResult::VehicleUnavailable,
        };
        let waiting = match readiness {
            TransferResult::TankNotSettled | TransferResult::MustBeSupported => true,
            // No floor can be found while this step's changes to the ground
            // wait to be indexed.
            TransferResult::TooFar => self.world.physics.material_queries_dirty,
            _ => false,
        };
        let result = match readiness {
            TransferResult::Ready => return Some(self.board_tank(player, request.tank)),
            _ if waiting && self.world.tick < request.until => return None,
            _ if waiting => TransferResult::BoardingTimedOut,
            other => other,
        };
        self.cancel_tank_request(player);
        Some(result)
    }

    /// Ends `player`'s pilot's request to board, returning the tank to its
    /// own control.
    pub(super) fn cancel_tank_request(&mut self, player: usize) {
        let pilot = &mut self.pilots[player];
        if let Some(request) = pilot.tank_boarding.take() {
            self.world
                .physics
                .tanks
                .release_lease(request.tank, pilot.id);
        }
    }

    /// Takes `player`'s pilot from foot into tank `tank`, which the pilot
    /// holds until it gets out.
    fn board_tank(&mut self, player: usize, tank: TankId) -> TransferResult {
        let id = self.pilots[player].id;
        let physics = &mut self.world.physics;
        if !physics
            .tanks
            .lease_to(&mut physics.world, tank, TankLease::Crewed(id))
        {
            self.cancel_tank_request(player);
            return TransferResult::VehicleUnavailable;
        }
        let pilot = &mut self.pilots[player];
        pilot.tank_boarding = None;
        let body = pilot.board(Occupancy::Tank(tank)).expect("pilot on foot");
        if let Some(pack) = body.jetpack() {
            pilot.jetpack_charge = Some(pack.charge);
        }
        self.world
            .physics
            .world
            .remove_entity(pilot_physics_id(pilot.owner));
        TransferResult::Boarded
    }

    /// Puts `player`'s pilot out of tank `tank` where [`Self::tank_exit`]
    /// finds it room, moving as the ground there does, and returns the tank
    /// to its own control.
    pub(super) fn exit_tank(&mut self, player: usize, tank: TankId) -> TransferResult {
        let exit = match self.tank_exit(tank) {
            Ok(exit) => exit,
            Err(result) => return result,
        };
        let ground = motion::SurfaceFrame::read(&self.world.physics, exit.planet);
        let velocity = motion::point_velocity(ground, exit.position);
        if !self.put_out(player, exit, velocity, ground.angular_velocity) {
            return TransferResult::ExitBlocked;
        }
        let id = self.pilots[player].id;
        self.world.physics.tanks.release_lease(tank, id);
        self.world.resume_tank_defense(tank);
        TransferResult::Exited
    }

    /// Puts out on foot each pilot whose tank the last step destroyed, with
    /// the health it had. Ends each request to board a destroyed tank.
    pub(super) fn release_lost_tank_crews(&mut self) {
        for index in 0..self.world.tank_losses.len() {
            let loss = self.world.tank_losses[index];
            for player in 0..self.player_count() {
                let pilot = &self.pilots[player];
                if pilot
                    .tank_boarding
                    .is_some_and(|request| request.tank == loss.id)
                {
                    let pilot = &mut self.pilots[player];
                    pilot.tank_boarding = None;
                    pilot.last_transfer = TransferResult::TankLost;
                    pilot.last_transfer_tick = Some(self.world.tick);
                }
                if self.pilots[player].tank() == Some(loss.id) {
                    let chassis = loss.chassis.expect("a live tank's chassis is in the world");
                    self.release_tank_crew(player, chassis);
                }
            }
        }
    }

    /// Puts `player`'s pilot out on foot from a destroyed tank whose chassis
    /// moved as `chassis` does: over the hull if its body has room there, or
    /// else at a hatch with room for it, or else over the hull regardless.
    /// It moves as the chassis did at that point.
    fn release_tank_crew(&mut self, player: usize, chassis: BodyMotion) {
        let hull = self
            .hull_exit(chassis)
            .expect("a world that held a tank has a planet");
        let exit = Some(hull)
            .filter(|exit| self.exit_clear(exit))
            .or_else(|| self.hatch_exit(chassis))
            .unwrap_or(hull);
        let offset = exit.position - chassis.position;
        let velocity =
            chassis.linear_velocity + Vec2::new(-offset.y, offset.x) * chassis.angular_velocity;
        assert!(
            self.put_out(player, exit, velocity, chassis.angular_velocity),
            "a tank's crew has no external body"
        );
        let pilot = &mut self.pilots[player];
        pilot.controls_armed = false;
        pilot.control = SpacelingControl::default();
        self.world.last_step_metrics.added += 1;
    }

    /// Puts `player`'s pilot out on foot upright at `exit`, moving at
    /// `velocity` and turning at `spin`, with the charge its jetpack had.
    /// False, leaving the pilot as it was, if the world can't take its body.
    fn put_out(&mut self, player: usize, exit: TankExit, velocity: Vec2, spin: f32) -> bool {
        let pilot = &mut self.pilots[player];
        let Some(mut body) = SpacelingAssembly::insert(
            &mut self.world.physics.world,
            pilot_physics_id(pilot.owner),
            exit.position,
            rotation_for_direction(exit.up),
            Self::spec(),
        ) else {
            return false;
        };
        if let Some(charge) = pilot.jetpack_charge {
            assert!(body.equip_jetpack(charge));
        }
        self.world
            .physics
            .world
            .set_velocity(body.body(), velocity, spin, true);
        pilot.set_on_foot(body);
        true
    }
}
