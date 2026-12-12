//! Release a tank's crew after damage and before the next physics step.

use super::*;
use engine_rapier::world::{ColliderId, ColliderRole, ColliderSpec, PhysicsWorld};

/// The new fragments aren't indexed yet. Test their actual triangles as a
/// single proposed assembly, in the frame of the former chassis.
fn clear_of_wreck(pieces: &[DebrisState], hull: BodyMotion) -> impl Fn(&TankExit) -> bool + use<> {
    let spec = SurfaceSortieState::spec();
    let shapes: Vec<_> = pieces
        .iter()
        .enumerate()
        .map(|(i, piece)| {
            let id = ColliderId::new(PhysicsId::new(1), ColliderRole::PRIMARY, i as u16);
            let points = piece.fragment_shape.expect("a tank breaks into triangles");
            let mut shape = ColliderSpec::convex_polygon(id, points.to_vec());
            shape.local_position = piece.position - hull.position;
            shape.local_angle = piece.rotation_radians;
            shape
        })
        .collect();
    let clear = PhysicsWorld::capsule_assembly_clearance_test(
        &shapes,
        spec.half_segment,
        spec.radius + 0.04,
        spec.collision_groups,
    );
    move |exit| {
        clear(
            exit.position,
            rotation_for_direction(exit.up),
            hull.position,
            0.0,
        )
    }
}

impl SurfaceSortieState {
    pub(super) fn release_tank_crew(&mut self, player: usize, chassis: BodyMotion) {
        let mut pieces = std::mem::take(&mut self.pilots[player].pending_wreck);
        let exit = self.crew_exit(chassis, &mut pieces);
        let offset = exit.position - chassis.position;
        let velocity =
            chassis.linear_velocity + Vec2::new(-offset.y, offset.x) * chassis.angular_velocity;
        assert!(self.put_out(player, exit, velocity, chassis.angular_velocity));
        let pilot = &mut self.pilots[player];
        if let Some(vitals) = &mut pilot.vitals
            && vitals.alive()
        {
            vitals.protect_ejection(self.world.tick);
        }
        pilot.controls_armed = false;
        pilot.control = SpacelingControl::default();
        self.world.last_step_metrics.added += 1;
        // These pieces waited through the normal debris cleanup pass.
        let bounds = universe_bounds(self.world.config.universe_radius as f32);
        self.world.debris.extend(
            pieces
                .into_iter()
                .filter(|piece| debris_bounds(piece).intersects_circle(bounds)),
        );
    }

    fn crew_exit(&self, chassis: BodyMotion, pieces: &mut [DebrisState]) -> TankExit {
        let clear = clear_of_wreck(pieces, chassis);
        if let Some((planet, floors)) = self.hatch_floors(chassis, None) {
            for floor in floors.into_iter().flatten() {
                let exit = TankExit {
                    planet,
                    position: Self::standing_position(&floor),
                    up: floor.normal,
                };
                if !self.exit_reserved(exit.position) && clear(&exit) {
                    return exit;
                }
            }
        }
        // The hatch floors might be gone or far below. Look over the hull,
        // then to either side and a body length higher, all within the tank's
        // immediate neighborhood. No supporting contact is required.
        let over = self.hull_exit(chassis).expect("a sortie has a planet");
        let right = Vec2::new(over.up.y, -over.up.x);
        let step = 2.0 * Self::spec().half_height() + 0.12;
        for rise in [0.0, step] {
            for across in [0.0, step, -step, step * 2.0, -step * 2.0] {
                let exit = TankExit {
                    position: over.position + right * across + over.up * rise,
                    ..over
                };
                if self.exit_clear(&exit) && clear(&exit) {
                    return exit;
                }
            }
        }

        // A tank wedged into a tunnel can leave no free space outside.
        // Break the hull into its two ends and keep the crew compartment
        // between them. The hub fragments already lie outside that space.
        split_around_seat(chassis, pieces);
        let clear = clear_of_wreck(pieces, chassis);
        let along = Vec2::X.rotate_radians(chassis.angle);
        let seat = TankExit {
            position: chassis.position,
            up: along,
            ..over
        };
        let normal = Vec2::Y.rotate_radians(chassis.angle);
        let spec = Self::spec();
        let fits = self.world.physics.world.capsule_clearance_test(
            spec.half_segment,
            spec.radius,
            spec.collision_groups,
            None,
        );
        let mut compartment = None;
        for height in [0.0, 0.2, -0.2] {
            for offset in [0.0, 0.2, -0.2] {
                let position = seat.position + along * offset + normal * height;
                let exit = TankExit { position, ..seat };
                if clear(&exit) {
                    compartment.get_or_insert(exit);
                    if !self.exit_reserved(position)
                        && fits(position, rotation_for_direction(along))
                    {
                        return exit;
                    }
                }
            }
        }
        // Only possible if the hull itself was already interpenetrating
        // another body. Keep that contact for the solver, never add a new
        // one with our own fragments or teleport out of the enclosure.
        compartment.expect("the chassis ends leave the center clear of the wreck")
    }
}

/// Keep the two chassis pieces within the former hull. Their masses stay
/// equal and their centers opposite, retaining the hull's linear momentum.
fn split_around_seat(chassis: BodyMotion, pieces: &mut [DebrisState]) {
    let spec = physics::tank_spec();
    let w = spec.chassis_half_width;
    let h = spec.chassis_half_height;
    let end = [Vec2::new(w * 0.5, -h), Vec2::new(w, -h), Vec2::new(w, h)];
    for (piece, sign) in pieces.iter_mut().zip([1.0, -1.0]) {
        let center = polygon_center(&end) * sign;
        let offset = center.rotate_radians(chassis.angle);
        let mut part = DebrisState::new_fragment(
            chassis.position + offset,
            end.map(|v| v * sign - center),
            chassis.linear_velocity + Vec2::new(-offset.y, offset.x) * chassis.angular_velocity,
            chassis.angular_velocity,
            piece.color,
        );
        part.rotation_radians = chassis.angle;
        part.inertial_mass = piece.inertial_mass;
        part.spawn_tick = piece.spawn_tick;
        *piece = part;
    }
}
