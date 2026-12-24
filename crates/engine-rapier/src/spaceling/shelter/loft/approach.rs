//! Approach the bearing face in its moving frame. Only the ordinary
//! grip, walk and jump controls come out of this controller.
use super::*;
use crate::spaceling::joinery::MAX_BEARING_SPIN;

// Work a little inside the surveyed edge so landing on a sliding
// plank doesn't kick it out from under the roof.
const LIP_STANCE: f32 = 0.44;
const LANDING: f32 = 0.38;
/// Give a rocking board a chance to fall flat on its own.
const SETTLE_SECONDS: f32 = 1.35;
/// Height of the suit's centre above the bearing on an empty approach.
pub(super) const APPROACH_HEIGHT: f32 = 0.73;

/// Rain that lands on the uphill end runs back towards the boots.
/// Measure the slope across the width of the deck in local gravity.
/// Leave the landing centred if either end lacks a bearing or the
/// drop over half a metre is less than a millimetre.
fn downhill_shift(
    loft: Loft,
    world: &PhysicsWorld,
    origin: Vec2,
    up: Vec2,
    out: Vec2,
) -> Option<f32> {
    let end = |side: f32| {
        let probe = origin + out * (side * FLOORBOARD_HALF.y) + up * 0.05;
        let (at, inside) = world.nearest_boundary_point(loft.deck.support, probe)?;
        (!inside).then_some(at)
    };
    let span = end(1.)? - end(-1.)?;
    let fall = -span.dot(up);
    if span.dot(out) < 2. * (FLOORBOARD_HALF.y - crate::spaceling::joinery::GAP)
        || fall.abs() < 0.001
    {
        return None;
    }
    // Both planks are the same length. Aim a little downhill of
    // the roof to allow for flex, with room beside the load to land.
    let downhill = fall.signum();
    let roof = world.motion(loft.roof.timber.body)?.position;
    let offset = (roof - origin).dot(out) * downhill;
    Some(downhill * (offset + SWAY).clamp(0., LIP_STANCE - LANDING))
}

pub(super) struct ApproachView {
    pub(super) suit: SpacelingSnapshot,
    pack: jetpack::JetpackSnapshot,
    origin: Vec2,
    pub(super) velocity: Vec2,
    out: Vec2,
    side: f32,
    pub(super) dt: f32,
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
        job: &mut LoftBuilder,
        dt: f32,
    ) -> Option<Self> {
        let out = right(suit.up) * loft.side;
        let mut origin = top(world, peg.support, suit.up)?;
        // The long crossing has a braking run before the hand opens.
        // Keep the short swing and the wind correction as surveyed.
        if job.stage == Carry
            && job.delivery == Delivery::Deck
            && job.cruise
            && job.deck_shift.is_none()
            && loft.drift == Vec2::ZERO
            && (suit.motion.position - origin).dot(out).abs() < recovery::FINAL
        {
            job.deck_shift = Some(downhill_shift(loft, world, origin, suit.up, out).unwrap_or(0.));
        }
        // If the loose roof already has a full bearing, aim the deck
        // into its rain shadow. Keep space outside it to put a boot down.
        if job.storing_deck()
            && matches!(job.stage, Carry | Divert)
            && let Some(at) = loft.roof.floor_contact(world, suit.up)
        {
            let shadow = (at + loft.drift - origin).dot(out);
            origin += out * shadow.clamp(-0.15, LIP_STANCE - LANDING);
        } else if let Some(shift) = job.deck_shift {
            origin += out * shift;
        } else if matches!(
            job.stage,
            Carry | Divert | Align | Slide | Settle | Fasten | LiftBoots | StepAside
        ) {
            // Set the upwind board deeper into its shelf. Rejoin
            // measures boot room on the actual rail. The wind offset
            // can make a centred board look as if it needs a pull.
            let drift = loft.drift.dot(out);
            let inset = if job.working_on_deck() { -drift } else { drift };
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
            number: job.stage as u64 + if job.working_on_deck() { 64 } else { 0 },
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
        self.side * ((x - self.x) * 1.45).clamp(-CAREFUL_WALK, CAREFUL_WALK)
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
            APPROACH_HEIGHT
        } else {
            landing
        };
        self.fly(to, y, 3., 5.)
    }

    /// Stand at the chosen end and turn back toward the load.
    pub(super) fn line_up(&mut self, board: f32, stance: f32, face: f32) -> Option<f32> {
        self.stand_at(board + stance * PICKUP, stance, face)
    }

    pub(super) fn stand_at(&mut self, x: f32, stance: f32, face: f32) -> Option<f32> {
        if (self.x - x).abs() > 0.004 || self.suit.relative_speed.abs() > 0.06 {
            Some(self.walk(x))
        } else if face * stance >= 0. {
            Some(-stance * self.side * 0.02)
        } else {
            None
        }
    }

    pub(super) fn can_step_back(
        &self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        ground: ColliderId,
        peg: TimberPeg,
    ) -> bool {
        let up = self.suit.up;
        let feet = self.suit.motion.position - up * pilot.spec().half_height();
        let heel = feet + self.out * (2. * pilot.spec().radius);
        world
            .nearest_boundary_point(ground, heel)
            .is_some_and(|(p, _)| p.distance_to(heel) < crate::spaceling::joinery::GAP)
            && recovery::space(
                world,
                pilot,
                peg,
                feet - self.out * PICKUP,
                up,
                self.out,
                PICKUP + 2. * pilot.spec().radius,
            )
    }

    pub(super) fn pickup(
        &mut self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        ground: ColliderId,
        peg: TimberPeg,
        face: f32,
        job: &LoftBuilder,
    ) -> Option<HandAction> {
        let elapsed = job.elapsed;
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
        let stance = span
            + PICKUP
            + if job.stance != Stance::Near {
                pilot.spec().radius
            } else {
                0.
            };
        if let Some(walk) = self.stand_at(stance, 1., face) {
            input.walk = walk;
        } else if self.suit.energy >= 0.999 && elapsed > 0.3 {
            input.toggle = true;
        }
        Some(input)
    }

    pub(super) fn deliver(&mut self, elapsed: f32, cruise: bool) -> HandAction {
        swing(self.lower_load(cruise), elapsed)
    }

    pub(super) fn lower_load(&mut self, cruise: bool) -> HandAction {
        let mut input = HandAction::default();
        if !self.suit.grounded() {
            let y = if self.x > 0.75 { 0.67 } else { 0.458 };
            let speed = if cruise {
                crossing::approach_speed(self.x - LANDING)
            } else {
                SPEED
            };
            input = self.fly(LANDING, y, speed, 5.);
        }
        input.toggle = self.x < 0.47 && (0.38..0.62).contains(&self.y);
        input
    }

    fn step_aside(&mut self, stance: f32) -> f32 {
        self.walk(stance * 0.48).clamp(-0.10, 0.10)
    }

    pub(super) fn room_to_hop(&self, pilot: &SpacelingAssembly, world: &PhysicsWorld) -> bool {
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

    /// If the pilot is propping up a board, try to free it without
    /// another pull. A short hop needs clearance and a reserve for escape.
    fn free_boot(
        &mut self,
        builder: &mut LoftBuilder,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        peg: TimberPeg,
        wood: crate::world::BodyMotion,
    ) -> Option<HandAction> {
        let suit = self.suit;
        let solid = ColliderId::new(peg.timber.body.entity, ColliderRole::PRIMARY, 0);
        let touching = world
            .surface_contacts(solid)
            .any(|c| c.collider.entity == pilot.body().entity);
        // A rocking plank can lose contact for a tick. Give it
        // another second only if its centre has tipped past its
        // narrow foot toward the suit and the end can reach us.
        let lining_up = builder.elapsed <= SETTLE_SECONDS + 1.;
        if !touching {
            let half = peg.timber.half;
            let axis = Vec2::Y.rotate_radians(wood.angle);
            let top = axis * (axis.dot(suit.up).signum() * half.y);
            let gap = self.x - self.across(wood.position);
            if !lining_up
                || top.dot(self.out) * gap.signum() <= half.x
                || gap.abs() >= half.y + pilot.spec().radius + SWAY
            {
                return None;
            }
        }
        let stance = self.x.signum();
        let mut input = HandAction::default();
        // Require actual contact to hop. Once lined up allow
        // the same flex as the landing if the board itself
        // prevents the last centimetres of the step.
        let to = stance * crate::spaceling::grip::HAND_OFFSET;
        // If the board is still tipping, the boot may come free
        // on its own. Allow the extra reach only once the spin
        // relative to the branch is low enough for a peg.
        let spin = wood.angular_velocity - suit.support?.angular_velocity;
        let flex = if !lining_up && spin.abs() <= MAX_BEARING_SPIN {
            SWAY
        } else {
            0.
        };
        if !touching || (to - self.x).abs() > 0.01 + flex || suit.relative_speed.abs() > 0.1 {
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
        Some(input)
    }

    fn after_hop(
        &mut self,
        builder: &mut LoftBuilder,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        peg: TimberPeg,
        support: ColliderId,
    ) -> Option<HandAction> {
        let mut input = HandAction::default();
        let id = peg.timber.body;
        let stance = self.x.signum();
        // The board can fall under the boots while one foot
        // touches the next bough. If there's no room to step
        // down on this side, walk back over the board. While on
        // the neighbouring bough, aim inwards even for a narrow
        // overlap. Only step off a swaying end once on the board.
        let on_board = support.entity == id.entity;
        let margin = if on_board { SWAY } else { 0. };
        let at = world.motion(id)?.position;
        let radius = pilot.spec().radius;
        let load = self.across(at);
        if builder.pull == Pull::Across
            && (self.x - load).abs() + margin < peg.timber.half.y
            && load * stance + peg.timber.half.y + radius > LIP_STANCE
            && self.x.abs() <= LIP_STANCE + radius
            && (self.y - pilot.spec().half_height()).abs() < radius
            && self.height(at) < radius
            && recovery::rests(world, peg, peg.support, self.suit.up)
        {
            input.walk = self.walk(0.);
            if on_board {
                builder.pull = Pull::Opposite;
                builder.begin(Rejoin);
            }
        } else if on_board {
            input.walk = self.walk(stance * 0.48).clamp(-0.06, 0.06);
        } else {
            return None;
        }
        Some(input)
    }

    /// Stand on the bearing beside the board, on whichever side is
    /// exposed. A sideways pull can leave the end propped on a boot.
    pub(super) fn settle(
        &mut self,
        builder: &mut LoftBuilder,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        loft: Loft,
        facing: f32,
        eligible: impl Fn(ColliderId) -> bool,
    ) -> Option<HandAction> {
        let peg = builder.board(loft);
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
        if support != peg.support {
            if builder.stage != LiftBoots {
                return None;
            }
            return self.after_hop(builder, pilot, world, peg, support);
        }
        if builder.stage == StepAside && builder.elapsed < 0.32 {
            input.walk = self.step_aside(stance);
            return Some(input);
        }
        if builder.elapsed < 0.32 {
            return Some(input);
        }
        let wood = world.motion(id)?;
        let at = wood.position;
        let load = self.across(at);
        // After a hop the board can rock for several seconds. Wait
        // for the actual fit before deciding whether to pull again.
        let waited = builder.elapsed > SETTLE_SECONDS;
        let stuck = builder.stage == Settle && waited;
        let solid = ColliderId::new(id.entity, ColliderRole::PRIMARY, 0);
        if peg.anchored(world) {
            builder.begin(if builder.working_on_deck() {
                Enter
            } else {
                Recharge
            });
        } else if stuck
            && self.height(at) > 0.1
            && let Some(action) = self.free_boot(builder, pilot, world, peg, wood)
        {
            return Some(action);
        } else if (self.x - load) * facing * self.side > 0. {
            input.walk = -facing * 0.02;
        } else if peg.floor_point(pilot, world, facing).is_some() {
            // Both ends can be supported yet leave no place for the
            // suit under the roof. Try one more pull before committing.
            // Leave two centimetres for the branches to flex as
            // they take the load and the flood recedes.
            if builder.storing_deck() {
                builder.begin(Recharge);
            } else if builder.working_on_deck()
                && loft.berth(world, suit.up, pilot.spec(), SWAY).is_none()
            {
                if let Some(pull) = builder.pull.for_berth(load, self.x) {
                    builder.pull = pull;
                    builder.begin(Align);
                } else {
                    builder.evacuate();
                }
            } else {
                builder.press = true;
                if builder.stage != Fasten {
                    builder.begin(Fasten);
                }
            }
        } else if builder.stage == LiftBoots
            && waited
            && builder.pull == Pull::Across
            && recovery::rests(world, peg, peg.support, suit.up)
            && world
                .surface_contacts(solid)
                .any(|c| c.collider.entity == pilot.body().entity && c.normal.dot(suit.up) < -0.5)
            && pilot
                .grip_target(world, facing, eligible)
                .is_some_and(|(handle, _)| handle == solid)
        {
            // The hop trapped the near end under a boot. Pull from
            // here once. Backing up to the usual grip can put the
            // pilot over the edge of the branch.
            builder.pull = Pull::Retry;
            builder.begin(Slide);
            input.toggle = true;
        } else if stuck
            && let Some(correction) = builder.pull.correction(load, self.height(at))
            && recovery::rests(world, peg, peg.support, suit.up)
        {
            // The board still has a foothold on the intended branch.
            builder.pull = correction;
            builder.begin(Align);
        } else {
            let side = (self.x - load).signum();
            input.walk = self
                .walk((load + side * 0.398).clamp(-LIP_STANCE, LIP_STANCE))
                .clamp(-0.05, 0.05);
        }
        Some(input)
    }

    /// The temporary peg leaves a known landing on the bank.
    /// On the empty trip back we can run off the lip, then brake
    /// for that spot and drop the last metre as we slow down.
    pub(super) fn descend(&mut self, loft: Loft, world: &PhysicsWorld) -> Option<HandAction> {
        let deck = world.motion(loft.deck.timber.body)?;
        let x = self.across(deck.position) + PICKUP;
        let height = self.height(deck.position) + 0.38;
        let distance = (x - self.x).abs();
        let (speed, gain, drop) = if loft.stock_peg().anchored(world) {
            self.velocity = deck.linear_velocity;
            // Keep a fifth of the steering acceleration in reserve.
            let brake = 0.8 * jetpack::AIR_ACCELERATION;
            let speed = (2. * brake * distance).sqrt().min(jetpack::AIR_SPEED);
            (speed, 8., recovery::FINAL)
        } else {
            // A loose board can shift. Slow down early and line
            // up directly above the pickup before descending.
            let speed = if distance > 8. { recovery::CRUISE } else { 4. };
            (speed, 5., 0.10)
        };
        let y = if distance > drop {
            height + 1.22
        } else {
            height
        };
        Some(self.fly(x, y, speed, gain))
    }

    pub(super) fn leave_for_stock(&mut self, at: Vec2) -> HandAction {
        if self.suit.grounded() {
            HandAction {
                walk: self.side,
                ..Default::default()
            }
        } else {
            // Clear the lip even if the bank has drifted back under it.
            let x = (self.across(at) + PICKUP).max(LIP_CLEAR + 0.45);
            self.fly(x, 0.59, jetpack::AIR_SPEED, 5.)
        }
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

pub(super) fn swing(mut input: HandAction, elapsed: f32) -> HandAction {
    // Tap jump and let the load swing under the hand before crossing.
    if elapsed < SWING_SECONDS {
        input.walk = 0.;
    }
    if elapsed < 0.086 {
        input.jump_held = false;
    }
    input
}
