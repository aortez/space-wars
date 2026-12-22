//! Use the same tug on a jet standing on its end and on a jet
//! coming off the stand. The hand supplies torque through the grip.
use super::*;
use engine_rapier::thruster;

impl Workshop {
    pub(super) fn tip_for_pickup(
        &mut self,
        pilot: &mut Stranded,
        world: &mut PhysicsWorld,
        suit: SpacelingSnapshot,
        bench: TestStand,
        motion: BodyMotion,
        around: Surroundings<'_>,
    ) -> Option<()> {
        let floor = pilot.layout.floor_y;
        let at = motion.position.x;
        let side = (at - pilot.feet.x).signum();
        let axis = Vec2::from_radians(motion.angle);
        if axis.y.abs() < 0.99
            || motion.linear_velocity.length() > 0.12
            || motion.angular_velocity.abs() > 0.25
            || !world
                .surface_contacts(self.jet.collider())
                .any(|hit| hit.collider == bench.support)
            || !scavenging::lane_clear(
                world,
                &[body().entity, self.jet.body().entity],
                at - side * 1.55,
                at + side * 0.5,
                floor,
                scavenging::WALK_HEIGHT,
            )
        {
            return None;
        }
        // Pulling the high end toward the suit decides which end of
        // the stand the motor will occupy. If this side rules out the
        // climb, go over the casing and pull from the other side.
        let forward = -side * axis.y.signum();
        let other = Vec2::new(at + side * 1.1, floor);
        if let Some(job) = &self.delivery
            && job.direction() != forward
            && job.present(pilot.layout, around)
            && job.safe(pilot.layout, around)
            && freight::Delivery::plan(pilot, world, around, bench, Some(forward), None).is_none()
            && freight::Delivery::plan(pilot, world, around, bench, Some(-forward), None).is_some()
            && pilot.safe_workshop_spot(other, around)
            && scavenging::lane_clear(
                world,
                &[body().entity, self.jet.body().entity],
                at - side * 0.5,
                at + side * 1.55,
                floor,
                scavenging::WALK_HEIGHT,
            )
            && pilot.approach_wood(world, other, true)
        {
            return Some(());
        }
        pilot.facing = side;
        // Reach the high corner with the wrist behind it. Pulling
        // toward the suit then tips the top toward the pilot.
        let top = at + axis.x * axis.y.signum() * thruster::HALF.x;
        let gap = (top - pilot.feet.x) * side;
        if !(0.60..=0.69).contains(&gap) {
            if pilot.phase != Phase::Walking {
                pilot.enter(Phase::Walking);
            }
            pilot.control.walk = side * ((gap - 0.68) * 1.4).clamp(-0.2, 0.2);
        } else if suit.support?.collider == bench.support && pilot.still >= STAND_TICKS {
            if !pilot.spaceling.try_grip(world, self.jet.collider(), side) {
                // A lean away can put the high corner just out of reach.
                // Inch closer while there is still room to pull.
                if gap < 0.61 {
                    return None;
                }
                pilot.control.walk = side * 0.05;
                return Some(());
            }
            self.start_turn(pilot, world, Stage::Tipping, side)?;
        }
        Some(())
    }

    pub(super) fn start_turn(
        &mut self,
        pilot: &mut Stranded,
        world: &PhysicsWorld,
        stage: Stage,
        side: f32,
    ) -> Option<()> {
        self.turn_from = world.motion(self.jet.body())?.angle;
        self.enter(stage, pilot.age);
        self.hand = Some(pilot.spaceling.grip(world)?.point);
        pilot.facing = side;
        pilot.control.walk = -side * 0.4;
        Some(())
    }

    pub(super) fn turn(
        &mut self,
        pilot: &mut Stranded,
        world: &mut PhysicsWorld,
        edge: Option<f32>,
    ) -> Option<()> {
        let motion = world.motion(self.jet.body())?;
        let axis = Vec2::from_radians(motion.angle);
        let side = pilot.facing;
        if pilot.age - self.since > 2 * SECOND {
            return None;
        }
        if self.hand.is_some() {
            let grip = pilot.spaceling.grip(world)?;
            if grip.collider != self.jet.collider() {
                return None;
            }
            // A tilted casing can already lean past the release angle
            // before the tug. Measure rotation from where the hand closed.
            let turned = libm::sinf(motion.angle - self.turn_from) * side;
            // A loose engine can also rise without rolling. Open the
            // hand as soon as it leaves its footing.
            let support = self.stand?.support;
            let lifting = edge.is_none()
                && !world
                    .surface_contacts(self.jet.collider())
                    .any(|c| c.collider == support);
            if motion.angular_velocity * side < 2. && turned < 0.06 && !lifting {
                self.hand = Some(grip.point);
                pilot.control.walk = -0.4 * side;
                return Some(());
            }
            pilot.spaceling.release_grip(world);
            self.hand = None;
            pilot.enter(Phase::Walking);
        }
        let (aligned, next) = if let Some(edge) = edge {
            let dx = edge - side * 0.98 - pilot.feet.x;
            pilot.control.walk = (dx * 1.4).clamp(-0.45, 0.45);
            (axis.x * side > 0.995, Stage::Seating)
        } else {
            // Give the casing room to fall. Once it settles, the usual
            // fetch plan can approach whichever end has the nozzle.
            let gap = (motion.position.x - pilot.feet.x) * side;
            pilot.control.walk = -side * (1.17 - gap).clamp(0., 0.35);
            (
                axis.x.abs() > 0.995 && motion.linear_velocity.length() < 0.1,
                Stage::Fetching,
            )
        };
        if self.ready(aligned && motion.angular_velocity.abs() < 0.25, SECOND / 4) {
            self.enter(next, pilot.age);
        }
        Some(())
    }
}
