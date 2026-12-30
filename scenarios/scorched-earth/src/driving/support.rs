use super::*;
use engine_rapier::world::SurfaceContact;

/// The scripted driver's footing assessment. A possible retreat does not
/// qualify the tank for a stable shot. Pilots control their own motors.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum DriveSupport {
    None,
    Normal,
    Downhill(f32),
}

impl DriveSupport {
    // The wheel span is relative to the horizon. In the hull frame,
    // up.x is positive when driving right climbs.
    fn for_grade(span: Vec2, up: Vec2) -> Self {
        if span.x <= 0. {
            return Self::None;
        }
        let within = |degrees: f32| {
            span.y.abs() <= span.x * libm::tanf(degrees.to_radians())
                && up.y >= libm::cosf(degrees.to_radians())
        };
        if within(40.) {
            Self::Normal
        } else if within(60.) && up.x * span.y > 0. {
            // Only retreat when chassis and wheels agree on the direction.
            Self::Downhill(-up.x.signum())
        } else {
            Self::None
        }
    }

    pub(super) fn permits(self, axis: f32) -> bool {
        match self {
            Self::None => false,
            Self::Normal => true,
            Self::Downhill(direction) => axis * direction > 0.,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct SupportContext {
    up: Vec2,
    angle: f32,
    support: DriveSupport,
    min_up: f32,
    separation: f32,
}

impl SupportContext {
    pub(crate) fn accepts(self, contact: SurfaceContact) -> bool {
        self.support == DriveSupport::Normal && self.under_wheel(contact)
    }

    fn under_wheel(self, contact: SurfaceContact) -> bool {
        contact.impulses_enabled
            && contact.separation <= self.separation
            && contact.normal.dot(self.up) > 0.0
            && contact.normal.dot(self.up) >= self.min_up
            && contact.normal.rotate_radians(-self.angle).y >= 0.5
    }
}

impl Duel {
    /// Strongest upward physical contact per tire, in chassis order.
    /// Clock hosts the duel in a world with +Y up.
    pub(crate) fn wheel_contacts(
        &self,
        physics: &PhysicsWorld,
        player: usize,
    ) -> [Option<SurfaceContact>; 2] {
        self.running_gear[player].wheel_colliders().map(|wheel| {
            physics
                .surface_contacts(wheel)
                .filter(|c| c.impulses_enabled && c.separation <= 0.03 * self.placement.scale)
                .max_by(|a, b| a.normal.y.total_cmp(&b.normal.y))
        })
    }

    pub(crate) fn reference_support_context(
        &self,
        physics: &PhysicsWorld,
        player: usize,
    ) -> SupportContext {
        SupportContext {
            up: self.up(self
                .motion(physics, self.tanks[player].body)
                .unwrap()
                .position),
            angle: self.motion(physics, self.tanks[player].body).unwrap().angle,
            support: DriveSupport::Normal,
            separation: 0.03 * self.placement.scale,
            min_up: libm::cosf(40.0_f32.to_radians()),
        }
    }

    pub(crate) fn support_context(&self, physics: &PhysicsWorld, player: usize) -> SupportContext {
        let mut context = self.reference_support_context(physics, player);
        let [_, left, right] = self.running_gear[player].bodies();
        let span = self.motion(physics, right).unwrap().position
            - self.motion(physics, left).unwrap().position;
        // Cell corners may have 45° contact normals on a shallow hill.
        // Limit the grade across the actual wheelbase instead, and retain
        // live contacts below an upright chassis. Neither proximity rays
        // nor the chassis alone provide footing for an aimed shot.
        let span = Vec2::new(
            span.x * context.up.y - span.y * context.up.x,
            span.dot(context.up),
        );
        context.support = DriveSupport::for_grade(span, context.up.rotate_radians(-context.angle));
        context.min_up = 0.0;
        context
    }

    fn wheel_support(
        &self,
        physics: &PhysicsWorld,
        player: usize,
        context: SupportContext,
    ) -> DriveSupport {
        if context.support != DriveSupport::None
            && self.running_gear[player]
                .wheel_colliders()
                .into_iter()
                .any(|collider| {
                    physics
                        .surface_contacts(collider)
                        .any(|c| context.under_wheel(c))
                })
        {
            context.support
        } else {
            DriveSupport::None
        }
    }

    pub(crate) fn drive_support(&self, physics: &PhysicsWorld, player: usize) -> DriveSupport {
        self.wheel_support(physics, player, self.support_context(physics, player))
    }

    pub(crate) fn has_track_support(&self, physics: &PhysicsWorld, player: usize) -> bool {
        self.drive_support(physics, player) == DriveSupport::Normal
    }

    /// Retained solely for exact diagnostic prefixes and same-state controls.
    pub(crate) fn reference_drive_support(
        &self,
        physics: &PhysicsWorld,
        player: usize,
    ) -> DriveSupport {
        self.wheel_support(
            physics,
            player,
            self.reference_support_context(physics, player),
        )
    }
}

impl ScorchedState {
    pub(crate) fn reference_support_context(&self, player: usize) -> SupportContext {
        self.duel.reference_support_context(&self.physics, player)
    }
    pub(crate) fn support_context(&self, player: usize) -> SupportContext {
        self.duel.support_context(&self.physics, player)
    }

    pub(crate) fn has_track_support(&self, player: usize) -> bool {
        self.duel.has_track_support(&self.physics, player)
    }
    #[cfg(test)]
    pub(crate) fn has_reference_track_support(&self, player: usize) -> bool {
        self.duel.reference_drive_support(&self.physics, player) == DriveSupport::Normal
    }
}

#[test]
fn the_cpu_checks_both_the_hull_and_the_wheel_span() {
    use DriveSupport::*;
    let support = |span: f32, hull: f32| {
        DriveSupport::for_grade(
            Vec2::X.rotate_radians(span.to_radians()),
            Vec2::Y.rotate_radians(-hull.to_radians()),
        )
    };
    for sign in [-1., 1.] {
        assert_eq!(support(sign * 39., sign * 39.), Normal);
        assert_eq!(support(sign * 39., sign * 41.), Downhill(-sign));
        assert_eq!(support(sign * 41., sign * 39.), Downhill(-sign));
        assert_eq!(support(sign * 59., sign * 59.), Downhill(-sign));
        assert_eq!(support(sign * 61., sign * 59.), None);
        assert_eq!(support(sign * 59., sign * 61.), None);
        assert_eq!(support(sign * 45., -sign * 45.), None);
    }
}
