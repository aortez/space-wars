//! Approach the bearing face in its moving frame. Only the ordinary
//! grip, walk and jump controls come out of this controller.
use super::*;

// Work a little inside the surveyed edge so landing on a sliding
// plank doesn't kick it out from under the roof.
const LIP_STANCE: f32 = 0.44;

pub(super) struct ApproachView {
    pub(super) suit: SpacelingSnapshot,
    pack: jetpack::JetpackSnapshot,
    origin: Vec2,
    velocity: Vec2,
    out: Vec2,
    side: f32,
    dt: f32,
    pub(super) x: f32,
    pub(super) y: f32,
    number: u64,
    pub(super) goal: Option<NavigationGoal>,
}

impl ApproachView {
    pub(super) fn new(
        loft: Loft,
        peg: TimberPeg,
        world: &PhysicsWorld,
        suit: SpacelingSnapshot,
        pack: jetpack::JetpackSnapshot,
        job: &LoftBuilder,
        dt: f32,
    ) -> Option<Self> {
        let out = right(suit.up) * loft.side;
        // Set the upwind board deeper into its shelf. Preserve a
        // stance on the lip of each support while fastening it.
        let mut origin = top(world, peg.support, suit.up)?;
        if matches!(
            job.stage,
            Carry | Rejoin | Align | Slide | Settle | Fasten | LiftBoots | StepAside
        ) {
            let drift = loft.drift.dot(out);
            let inset = if job.deck { -drift } else { drift };
            origin -= out * inset.clamp(0., 0.15);
        }
        let delta = suit.motion.position - origin;
        Some(Self {
            suit,
            pack,
            origin,
            velocity: world.velocity_at_point(world.collider_body(peg.support)?, origin)?,
            out,
            side: loft.side,
            dt,
            x: delta.dot(out),
            y: delta.dot(suit.up),
            number: job.stage as u64 + if job.deck { 32 } else { 0 },
            goal: None,
        })
    }
    pub(super) fn across(&self, at: Vec2) -> f32 {
        (at - self.origin).dot(self.out)
    }
    pub(super) fn height(&self, at: Vec2) -> f32 {
        (at - self.origin).dot(self.suit.up)
    }
    fn aim(&mut self, x: f32, y: f32) {
        let at = self.origin + self.out * x + self.suit.up * y;
        self.goal = Some(NavigationGoal::target(self.number, at, self.velocity));
    }
    pub(super) fn walk(&mut self, x: f32) -> f32 {
        self.aim(x, self.y);
        self.side * ((x - self.x) * 1.45).clamp(-0.16, 0.16)
    }
    pub(super) fn fly(&mut self, x: f32, y: f32, speed: f32, gain: f32) -> HandAction {
        self.aim(x, y);
        let frame = (self.pack.reference_velocity - self.velocity).dot(self.out);
        let climb = (self.suit.motion.linear_velocity - self.velocity).dot(self.suit.up);
        HandAction {
            walk: self.side * (((x - self.x) * gain).clamp(-speed, speed) - frame)
                / jetpack::AIR_SPEED,
            jump_held: climb < super::super::climb_speed(y - self.y),
            toggle: false,
        }
    }

    // In a handover the pilot can start almost directly below the
    // ledge. Climb clear of its edge before steering over the top.
    pub(super) fn launch_empty(&mut self) -> HandAction {
        let mut input = HandAction::default();
        if self.x < 1. {
            input.walk = self.walk(1.2);
        } else {
            input.jump_held = self.suit.energy >= 0.99 && self.suit.relative_speed.abs() < 0.1;
        }
        input
    }

    pub(super) fn climb_empty(&mut self, x: f32, landing: f32) -> HandAction {
        // Stay outside during ascent. Stop steering out before the
        // boots touch down, even on a branch that gives a little.
        let to = if self.y < 0.35 { 1. } else { x };
        let y = if (x - self.x).abs() > 0.08 {
            0.73
        } else {
            landing
        };
        self.fly(to, y, 3., 5.)
    }

    /// Stand at the chosen end and turn back toward the load.
    pub(super) fn line_up(&mut self, board: f32, stance: f32, face: f32) -> Option<f32> {
        let x = board + stance * PICKUP;
        if (self.x - x).abs() > 0.004 || self.suit.relative_speed.abs() > 0.06 {
            Some(self.walk(x))
        } else if face * stance >= 0. {
            Some(-stance * self.side * 0.02)
        } else {
            None
        }
    }

    pub(super) fn pickup(
        &mut self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        ground: ColliderId,
        peg: TimberPeg,
        face: f32,
        elapsed: f32,
    ) -> Option<HandAction> {
        let mut input = HandAction::default();
        let support = self.suit.support.map(|s| s.collider);
        // A new trial has no contacts until its first solver step.
        if support.is_none() && elapsed < 0.5 {
            return Some(input);
        }
        if support != Some(ground) {
            return None;
        }
        let id = peg.timber.body;
        let wood = world.motion(id)?.position;
        let span = self.across(wood);
        if let Some(walk) = self.line_up(span, 1., face) {
            input.walk = walk;
        } else if self.suit.energy >= 0.999 && elapsed > 0.3 {
            let rise = -self.height(wood);
            if !recovery::can_deliver(world, pilot, rise, span, world.body_mass(id)?)
                || !world
                    .surface_contacts(ColliderId::new(id.entity, ColliderRole::PRIMARY, 0))
                    .any(|c| c.collider == ground && c.normal.dot(self.suit.up) > 0.99)
            {
                return None;
            }
            input.toggle = true;
        }
        Some(input)
    }

    pub(super) fn deliver(&mut self, elapsed: f32, cruise: bool) -> HandAction {
        let mut input = HandAction::default();
        if !self.suit.grounded() {
            // Tap jump and let the load swing under the hand
            // before crossing. Lower it over the bearing face.
            let y = if self.x > 0.75 { 0.67 } else { 0.458 };
            let speed = if cruise {
                let stop = (self.x - 0.38 - recovery::FINAL).max(0.);
                (SPEED * SPEED + 2. * jetpack::AIR_ACCELERATION * 0.75 * stop)
                    .sqrt()
                    .min(recovery::CRUISE)
            } else {
                SPEED
            };
            input = self.fly(0.38, y, speed, 5.);
            if elapsed < 0.53 {
                input.walk = 0.;
            }
            if elapsed < 0.086 {
                input.jump_held = false;
            }
        }
        input.toggle = self.x < 0.47 && (0.38..0.62).contains(&self.y);
        input
    }

    fn step_aside(&mut self, stance: f32) -> f32 {
        self.walk(stance * 0.48).clamp(-0.10, 0.10)
    }

    fn room_to_hop(&self, pilot: &SpacelingAssembly, world: &PhysicsWorld) -> bool {
        // A tap gives one tick at takeoff speed, then cuts the
        // remaining upward speed. Check the space above the helmet
        // for the whole rise, including a little branch movement.
        let spec = pilot.spec();
        let g = crate::SURFACE_GRAVITY;
        let remaining =
            (spec.jump_speed - g * self.dt).max(0.) * crate::spaceling::JUMP_CUT_VELOCITY_SCALE;
        let rise = spec.jump_speed * self.dt + remaining * remaining / (2. * g) + SWAY;
        world.current_cuboid_is_clear(
            self.suit.motion.position + self.suit.up * (spec.half_height() + rise * 0.5),
            -self.out.angle_radians(),
            Vec2::new(spec.radius, rise * 0.5),
            spec.collision_groups,
            &[pilot.body().entity],
        )
    }

    /// Stand on the bearing beside the board, on whichever side is
    /// exposed. A sideways pull can leave the end propped on a boot.
    pub(super) fn settle(
        &mut self,
        builder: &mut LoftBuilder,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        loft: Loft,
        peg: TimberPeg,
        facing: f32,
    ) -> Option<HandAction> {
        let suit = self.suit;
        let id = peg.timber.body;
        let mut input = HandAction::default();
        let stance = self.x.signum();
        if !suit.grounded() {
            if builder.stage != LiftBoots {
                return Some(self.fly(0.38, 0.41, 0.6, 4.));
            }
            // Let go of jump immediately for a short hop. Once the
            // boots are clear, steer back toward the edge of the ledge.
            if builder.elapsed > 0.08 {
                let lip = stance * LIP_STANCE;
                self.aim(lip, 0.41);
                input.walk = self.side * ((lip - self.x) * 1.23).clamp(-0.095, 0.095);
            }
            return Some(input);
        }
        let support = suit.support?.collider;
        if builder.stage == LiftBoots && support.entity == id.entity {
            // The board flattened underneath us. Step down before
            // testing the fit. The peg needs both ends on the bearing.
            input.walk = self.walk(stance * 0.48).clamp(-0.06, 0.06);
            return Some(input);
        }
        if support != peg.support {
            return None;
        }
        if builder.stage == StepAside && builder.elapsed < 0.32 {
            input.walk = self.step_aside(stance);
            return Some(input);
        }
        if builder.elapsed < 0.32 {
            return Some(input);
        }
        let at = world.motion(id)?.position;
        let load = self.across(at);
        // After a hop the board can rock for several seconds. Wait
        // for the actual fit before deciding whether to pull again.
        let stuck = builder.stage == Settle && builder.elapsed > 1.35;
        let solid = ColliderId::new(id.entity, ColliderRole::PRIMARY, 0);
        if peg.anchored(world) {
            builder.begin(if builder.deck { Enter } else { Recharge });
        } else if stuck
            && self.height(at) > 0.1
            && world
                .surface_contacts(solid)
                .any(|c| c.collider.entity == pilot.body().entity)
        {
            // Try once, only after the board has had time to settle
            // by itself. Leave enough charge for a safe departure.
            let to = stance * crate::spaceling::grip::HAND_OFFSET;
            if (to - self.x).abs() > 0.01 || suit.relative_speed.abs() > 0.1 {
                input.walk = self.walk(to).clamp(-0.08, 0.08);
            } else if !self.room_to_hop(pilot, world) {
                // Under a low branch there can still be enough lip
                // to draw the foot sideways and let the board fall.
                input.walk = self.step_aside(stance);
                builder.begin(StepAside);
            } else if suit.energy > 0.73 {
                input.jump_held = true;
                builder.begin(LiftBoots);
            }
        } else if (self.x - load) * facing * self.side > 0. {
            input.walk = -facing * 0.02;
        } else if peg.floor_point(pilot, world, facing).is_some() {
            // Both ends can be supported yet leave no place for the
            // suit under the roof. Try one more pull before committing.
            // Leave two centimetres for the branches to flex as
            // they take the load and the flood recedes.
            if builder.deck && loft.berth(world, suit.up, pilot.spec(), SWAY).is_none() {
                if builder.realigned {
                    builder.evacuate();
                } else {
                    builder.realigned = true;
                    builder.begin(Align);
                }
            } else {
                builder.press = true;
                if builder.stage != Fasten {
                    builder.begin(Fasten);
                }
            }
        } else if stuck
            && !builder.realigned
            && (load.abs() > FLOORBOARD_HALF.y || self.height(at) > 0.20)
            && world
                .surface_contacts(solid)
                .any(|c| c.collider == peg.support && c.normal.dot(suit.up) > 0.99)
        {
            // A board standing on end can topple across two branches.
            // It has a foothold but not enough wood under both ends
            // for a peg. Try pulling it in before giving up.
            builder.realigned = true;
            builder.begin(Align);
        } else {
            let side = (self.x - load).signum();
            input.walk = self
                .walk((load + side * 0.398).clamp(-LIP_STANCE, LIP_STANCE))
                .clamp(-0.05, 0.05);
        }
        Some(input)
    }

    pub(super) fn leave(&mut self) -> HandAction {
        if self.suit.grounded() {
            HandAction {
                walk: self.side * 0.56,
                ..Default::default()
            }
        } else {
            self.fly(LIP_CLEAR + 0.45, 0.59, 3., 5.)
        }
    }
}
