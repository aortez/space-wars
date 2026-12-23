//! Slide a board in from the open side. Stop short of the wall to
//! leave a strip of exposed ground for runoff.
use super::*;

const CHANNEL: f32 = 0.05;

fn room_for_runoff(gap: f32) -> bool {
    (gap - CHANNEL).abs() <= 0.04
}

impl ShelterSite {
    /// The peg marks the back of the wall. A board pinned out in the
    /// yard cannot serve as the floor, even if the hand can reach it.
    pub(super) fn floor_point(
        self,
        board: TimberPeg,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
    ) -> Option<Vec2> {
        if board.support != self.base.support {
            return None;
        }
        let up = pilot.snapshot(world)?.up;
        let post = world.motion(self.base.timber.body)?.position;
        let pin = world.connection_pose(self.base.foot)?.0;
        let out = right(up) * (pin - post).dot(right(up)).signum();
        let center = world.motion(board.timber.body)?.position;
        let widths = self.base.size(world, up)?.x + board.size(world, up)?.x;
        let gap = (post - center).dot(out) - widths * 0.5;
        if !room_for_runoff(gap) {
            return None;
        }
        board.floor_point(pilot, world, facing)
    }
}

impl ShelterBuilder {
    pub(super) fn lay_floor(
        &mut self,
        v: &SiteView,
        site: ShelterSite,
        world: &PhysicsWorld,
        facing: f32,
        spec: SpacelingSpec,
    ) -> Option<HandAction> {
        let board = site.floor?;
        let mut input = HandAction::default();
        if site.floor_down(world) {
            self.begin(site.roof_stage(world));
            return Some(input);
        }
        if board.support != site.base.support || world.connection(board.foot).is_some() {
            return None;
        }
        let size = board.size(world, v.up)?;
        let center = world.motion(board.timber.body)?.position;
        let x = (center - v.origin).dot(v.out);
        let end = x - size.x * 0.5;
        let height = spec.half_height();
        if self.stage == CrossFloor {
            return Some(self.cross(v, end - spec.radius - 0.11, height));
        }
        if !v.floor() || size.y >= spec.radius {
            return None;
        }
        let gap = -x - (v.base_size.x + size.x) * 0.5;
        if self.stage == PushFloor {
            // Only the curved toe of the boot touches a low board.
            // Brake before the boot rolls over it.
            let toe = (size.y * (2. * spec.radius - size.y)).sqrt();
            let stop = -v.base_size.x * 0.5 - CHANNEL - size.x - toe;
            if gap > CHANNEL + 0.008 && v.here.x < stop - 0.003 {
                self.aim(v, stop, height);
                input.walk = v.side * ((stop - v.here.x) * 1.5).min(0.11);
                return Some(input);
            }
            self.begin(PinFloor);
        }
        // A kicked or misplaced board may have run up against the
        // wall or gone too far to give the pilot a place to stand.
        if !room_for_runoff(gap) {
            return None;
        }
        if facing * v.side < 0. {
            self.aim(v, x, height);
            input.walk = 0.025 * v.side;
        }
        Some(input)
    }
}
