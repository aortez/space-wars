//! Mass-conserving conversion of workshop timber feedstock into live
//! propellant inside a [`PropellantTank`].
use super::{Board, GAP, SpacelingAssembly, launch::ground_root, right};
use crate::{
    thruster::PropellantTank,
    tree::LooseWood,
    world::{BodyKind, PhysicsId, PhysicsWorld},
};
use engine_core::Vec2;

/// Maximum gap from a feedstock board's center to the nearest point on the
/// propellant tank casing for the press to accept it.
pub const FEED_RANGE: f32 = 0.75;

/// A mass-conserving press check pairing one [`PropellantTank`] with loose
/// feedstock stock staged beside it.
#[derive(Debug, Clone, Copy)]
pub struct FuelPress<'a> {
    pub feedstock: &'a [LooseWood],
}

impl<'a> FuelPress<'a> {
    /// Identify the closest eligible feedstock board staged next to `tank`
    /// that fits inside the tank's remaining capacity, along with the hand
    /// point on the tank casing for progress display.
    pub fn candidate(
        self,
        tank: &PropellantTank,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
    ) -> Option<(usize, Vec2)> {
        let suit = pilot.snapshot(world)?;
        let ground = ground_root(world, world.collider_body(suit.support?.collider)?);
        if world.body_kind(ground) == Some(BodyKind::Dynamic)
            || suit.needs_get_up()
            || suit.relative_speed.abs() > 0.12
            || pilot.grip(world).is_some()
        {
            return None;
        }
        if world.body_kind(tank.body()) != Some(BodyKind::Dynamic) {
            return None;
        }
        let tank_pose = world.motion(tank.body())?;
        let ground_pose = world.motion(ground)?;
        let tank_slip = world.velocity_at_point(tank.body(), tank_pose.position)?
            - world.velocity_at_point(ground, tank_pose.position)?;
        if tank_slip.length() > 0.15
            || (tank_pose.angular_velocity - ground_pose.angular_velocity).abs() > 0.5
        {
            return None;
        }
        let targets = if let Some((board, _)) = Board::face(world, tank.as_payload(), suit.up) {
            let across = right(suit.up) * facing.signum();
            [
                None,
                Some(board.center - across * board.half_width),
                Some(
                    board.center + suit.up * board.half_height - across * (board.half_width - GAP),
                ),
            ]
        } else {
            [None, None, None]
        };
        let hand = targets
            .into_iter()
            .find_map(|target| pilot.reachable_surface(world, tank.collider(), facing, target))?;
        let room = tank.remaining_capacity();
        if room <= 1e-6 {
            return None;
        }
        let mut best: Option<(usize, f32, PhysicsId)> = None;
        for (index, piece) in self.feedstock.iter().enumerate() {
            if piece.body == tank.body()
                || world.body_kind(piece.body) != Some(BodyKind::Dynamic)
                || world.joints_on(piece.body).next().is_some()
            {
                continue;
            }
            let Some(pose) = world.motion(piece.body) else {
                continue;
            };
            let Some(mass) = world.body_mass(piece.body) else {
                continue;
            };
            // Strict conservation of mass: only accept a piece whose full mass
            // fits into the tank without silently discarding surplus material.
            if !mass.is_finite() || mass <= 0.0 || mass > room + 1e-5 {
                continue;
            }
            let Some(piece_vel) = world.velocity_at_point(piece.body, pose.position) else {
                continue;
            };
            let Some(ground_vel) = world.velocity_at_point(ground, pose.position) else {
                continue;
            };
            if (piece_vel - ground_vel).length() > 0.15
                || (pose.angular_velocity - ground_pose.angular_velocity).abs() > 0.5
            {
                continue;
            }
            let Some((nearest, _)) = world.nearest_boundary_point(tank.collider(), pose.position)
            else {
                continue;
            };
            let distance = nearest.distance_to(pose.position);
            if distance > FEED_RANGE {
                continue;
            }
            if best.is_none_or(|(_, best_dist, best_id)| {
                distance < best_dist - 1e-5
                    || ((distance - best_dist).abs() <= 1e-5 && piece.body.entity < best_id)
            }) {
                best = Some((index, distance, piece.body.entity));
            }
        }
        best.map(|(index, _, _)| (index, hand))
    }

    /// Consume the eligible feedstock board and transfer its exact mass into
    /// `tank`. Returns the consumed entity's [`PhysicsId`] so the host can
    /// remove it from its own wood registry.
    pub fn press(
        self,
        tank: &mut PropellantTank,
        pilot: &SpacelingAssembly,
        world: &mut PhysicsWorld,
        facing: f32,
    ) -> Option<PhysicsId> {
        let (index, _) = self.candidate(tank, pilot, world, facing)?;
        let piece = self.feedstock[index];
        let mass = world.body_mass(piece.body)?;
        let loaded = tank.load(world, mass);
        if loaded <= 0.0 {
            return None;
        }
        assert!(
            world.remove_entity(piece.body.entity),
            "feedstock verified live before loading"
        );
        Some(piece.body.entity)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        SURFACE_GRAVITY,
        spaceling::{SpacelingControl, SpacelingSpec, shelter::build::FLOORBOARD_HALF},
        thruster::tank,
        world::{
            BodyId, BodyKind, BodyMotion, BodyRole, BodySpec, ColliderId, ColliderRole,
            ColliderSpec, PhysicsWorldConfig,
        },
    };
    use std::f32::consts::FRAC_PI_2;

    const DT: f32 = 1.0 / 60.0;

    fn board(n: u64) -> LooseWood {
        LooseWood {
            body: BodyId::new(PhysicsId::new(n), BodyRole::PRIMARY),
            half: FLOORBOARD_HALF,
            rounded: false,
        }
    }

    #[test]
    fn fuel_press_conserves_exact_feedstock_mass_and_refuses_surplus_board() {
        let gravity = -Vec2::Y * SURFACE_GRAVITY;
        let mut w = PhysicsWorld::new(PhysicsWorldConfig {
            gravity,
            solver_iterations: 8,
            ..Default::default()
        });
        let floor = BodyId::new(PhysicsId::new(1), BodyRole::PRIMARY);
        let floor_col = ColliderId::new(floor.entity, ColliderRole::PRIMARY, 0);
        let mut slab = ColliderSpec::cuboid(floor_col, 4.0, 0.25);
        slab.local_position = Vec2::new(0.0, -0.25);
        assert!(w.insert_body(
            floor,
            BodySpec {
                kind: BodyKind::Fixed,
                ..Default::default()
            },
            &[slab],
        ));
        let mut tank = PropellantTank::insert(
            &mut w,
            PhysicsId::new(2),
            BodyMotion {
                position: Vec2::new(0.0, tank::HALF.x),
                angle: FRAC_PI_2,
                linear_velocity: Vec2::ZERO,
                angular_velocity: 0.0,
            },
            0.0,
        )
        .unwrap();
        // Three identical workshop floorboards stacked right beside/on the tank.
        let mut stock = Vec::new();
        for (i, pos) in [
            Vec2::new(0.0, 2.0 * tank::HALF.x + FLOORBOARD_HALF.x),
            Vec2::new(0.0, 2.0 * tank::HALF.x + 3.0 * FLOORBOARD_HALF.x),
            Vec2::new(0.0, 2.0 * tank::HALF.x + 5.0 * FLOORBOARD_HALF.x),
        ]
        .into_iter()
        .enumerate()
        {
            let piece = board(10 + i as u64);
            assert!(piece.insert(
                &mut w,
                BodySpec {
                    position: pos,
                    angle: FRAC_PI_2,
                    ..Default::default()
                },
            ));
            stock.push(piece);
        }
        let mut pilot = SpacelingAssembly::insert(
            &mut w,
            PhysicsId::new(3),
            Vec2::new(-0.62, 0.45),
            0.0,
            SpacelingSpec::default(),
        )
        .unwrap();
        for _ in 0..45 {
            pilot.apply_control(&mut w, SpacelingControl::default(), gravity, DT);
            w.step(DT);
        }

        let board_mass = w.body_mass(stock[0].body).unwrap();
        assert!((board_mass - 0.01125).abs() < 1e-6, "got {board_mass}");
        assert!((w.body_mass(tank.body()).unwrap() - tank::DRY_MASS).abs() < 1e-6);

        // Press first board: 12.5 kg -> 23.75 kg.
        let consumed1 = FuelPress { feedstock: &stock }
            .press(&mut tank, &pilot, &mut w, 1.0)
            .expect("first board presses");
        assert!(
            w.motion(BodyId::new(consumed1, BodyRole::PRIMARY))
                .is_none()
        );
        stock.retain(|p| p.body.entity != consumed1);
        assert!((tank.fuel() - board_mass).abs() < 1e-6);
        assert!((w.body_mass(tank.body()).unwrap() - (tank::DRY_MASS + board_mass)).abs() < 1e-6);

        for _ in 0..45 {
            pilot.apply_control(&mut w, SpacelingControl::default(), gravity, DT);
            w.step(DT);
        }

        // Press second board: 23.75 kg -> 35.0 kg (full).
        let consumed2 = FuelPress { feedstock: &stock }
            .press(&mut tank, &pilot, &mut w, 1.0)
            .expect("second board presses");
        assert!(
            w.motion(BodyId::new(consumed2, BodyRole::PRIMARY))
                .is_none()
        );
        stock.retain(|p| p.body.entity != consumed2);
        assert!((tank.fuel() - tank::CAPACITY).abs() < 1e-6);
        assert!(
            (w.body_mass(tank.body()).unwrap() - (tank::DRY_MASS + tank::CAPACITY)).abs() < 1e-6
        );
        assert!(
            (w.dynamic_body_inertia(tank.body()).unwrap()
                - tank::inertia(tank::DRY_MASS + tank::CAPACITY))
            .abs()
                < 1e-6
        );

        // Third board is refused cleanly without being destroyed.
        assert!(
            FuelPress { feedstock: &stock }
                .press(&mut tank, &pilot, &mut w, 1.0)
                .is_none()
        );
        assert_eq!(stock.len(), 1);
        assert!(w.motion(stock[0].body).is_some());
    }
}
