//! A crushed tank sheds its wheels and folds at the turret mount.
//! The duel gives the turret no separate physical body. Its share of
//! the rebuild comes from the upper centre panel of the actual box.
use super::*;

impl Wreck {
    pub(super) fn crumple(
        &mut self,
        world: &mut PhysicsWorld,
        breakup: Breakup,
        hull: BodyMotion,
        gear: RunningGear,
        ids: &mut std::ops::Range<u64>,
    ) {
        let mut index = 0;
        for (side, motion) in gear.wheels.into_iter().enumerate() {
            let shape = Shape::Wheel {
                radius: gear.wheel_radius,
            };
            self.insert(
                world,
                breakup,
                &mut index,
                (Part::Wheel(side), shape, motion, [2, 2]),
                ids,
            );
        }

        // Two sloping breaks through the chassis and a fold halfway up
        // the middle. The four plates tile the original box exactly.
        let Vec2 { x, y } = gear.hull_half_extents;
        let bottom = 0.25 * x;
        let top = 0.5 * x;
        let mid = (top + bottom) * 0.5;
        let plate = |left, right, y| [Vec2::new(left, y), Vec2::new(right, y)];
        let panels = [
            (plate(-x, -bottom, -y), plate(-x, -top, y)),
            (plate(-bottom, bottom, -y), plate(-mid, mid, 0.0)),
            (plate(bottom, x, -y), plate(top, x, y)),
            (plate(-mid, mid, 0.0), plate(-top, top, y)),
        ];
        for (i, ([a, b], [d, c])) in panels.into_iter().enumerate() {
            let corners = [a, b, c, d];
            let center = centroid(corners);
            let offset = center.rotate_radians(hull.angle);
            let motion = BodyMotion {
                position: hull.position + offset,
                linear_velocity: hull.linear_velocity
                    + Vec2::new(-offset.y, offset.x) * hull.angular_velocity,
                ..hull
            };
            let shape = Shape::Hull {
                corners: corners.map(|p| p - center),
            };
            let part = if i == 3 {
                Part::Turret
            } else {
                Part::Hull { index: i, of: 3 }
            };
            self.insert(
                world,
                breakup,
                &mut index,
                (part, shape, motion, [2, 2]),
                ids,
            );
        }
    }
}
