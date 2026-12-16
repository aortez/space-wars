//! Retrieve a loose counterweight, then line it up on this bank's shelf.
//! Only the piece the hand actually caught gets measured for placement.
use super::*;
use engine_rapier::spaceling::grip::HAND_OFFSET;

// Bring the grip close enough to set down the wood on the flat, before
// either the pilot or the load goes over the lip during a pull.
const SITE: f32 = SHELF - 0.65;
pub(super) const MARGIN: f32 = 0.08;

impl Builder {
    pub(super) fn plan(
        &mut self,
        state: &SpacelingLabState,
        trial: &Trial,
        suit: &SpacelingSnapshot,
    ) -> SpacelingLabAction {
        let mut input = SpacelingLabAction::default();
        if !suit.grounded() || state.tick - self.since < SECOND / 2 {
            return input;
        }
        let branch = trial.layout.wood()[0];
        // At one suit width past the step the branch would tip. Look
        // for a weight before pushing the roof beyond that point.
        self.target = trial.layout.foot() + 2. * state.spaceling_spec.radius;
        if suit.motion.position.y < HEIGHT {
            self.start(Stage::Enter, state.tick);
        } else if state.grip().is_none() && trial.log_support(&state.physics).is_some() {
            self.start(Stage::CheckBalance, state.tick);
        } else if self.target <= branch.half.x {
            self.start(Stage::Stopped, state.tick);
        } else if let Some((id, point)) = state.target()
            && id.entity != branch.body.entity
            && point.x >= SITE
            && (point.x - suit.motion.position.x - HAND_OFFSET).abs() <= 0.01
        {
            // At the shelf with a relaxed arm (within a centimeter) the
            // hand can make the original straight push without a run-up.
            input.grip_held = true;
            self.start(Stage::Load, state.tick);
        } else {
            let mut job = Fetch::new(SITE, -WALL + HAND_OFFSET);
            if let Some(grip) = state.grip() {
                if grip.collider.entity == branch.body.entity {
                    self.start(Stage::Stopped, state.tick);
                    return input;
                }
                job = job.with_load(grip.collider.entity.value(), grip.point.x);
            }
            self.fetch = Some(job);
            self.start(Stage::Fetch, state.tick);
        }
        input
    }

    pub(super) fn find_weight(
        &mut self,
        state: &SpacelingLabState,
        suit: &SpacelingSnapshot,
        roof: BodyId,
    ) -> SpacelingLabAction {
        let job = self.fetch.as_mut().expect("active retrieval");
        let scan = || {
            state.spaceling.visible_material(&state.physics, |id| {
                id.entity != PLANET_ID && id.entity != roof.entity
            })
        };
        let hand = state.spaceling.observe_hand(
            &state.physics,
            state.facing,
            Some(SpacelingLabState::handles(&state.ground)),
        );
        let action = job.decide(suit, hand, scan, |p| p.x, STEP as f32);
        match job.step() {
            FetchStep::Ready => {
                let grip = state.grip().expect("retrieval ends in a live hold");
                let body = state.physics.collider_body(grip.collider).unwrap();
                let (_, end) = state.physics.body_solid_bounds(body).unwrap();
                let level = state.physics.motion(body).unwrap().angle.abs() < 0.10;
                let ready = grip.side > 0. && level && end.x >= SHELF - 0.12;
                self.start(if ready { Stage::Load } else { Stage::SetDown }, state.tick);
            }
            FetchStep::Exhausted => self.start(Stage::Stopped, state.tick),
            _ => {}
        }
        SpacelingLabAction {
            walk: action.walk,
            grip_held: action.toggle,
            ..Default::default()
        }
    }

    pub(super) fn line_up_weight(
        &mut self,
        state: &SpacelingLabState,
        suit: &SpacelingSnapshot,
    ) -> SpacelingLabAction {
        let mut input = SpacelingLabAction::default();
        let now = state.tick;
        let target = self
            .fetch
            .and_then(|job| job.target())
            .expect("retrieved piece");
        let selected = |id: ColliderId| id.entity.value() == target;
        if state.grip().is_none()
            && state
                .spaceling
                .visible_material(&state.physics, selected)
                .is_empty()
        {
            // The wood can pass out of sight at the top of a jump. Carry
            // on across, but require a fresh sighting before pushing.
            if self.stage == Stage::Cross && !suit.grounded() {
                input.walk = state.control.walk;
            } else {
                self.start(Stage::Stopped, now);
            }
            return input;
        }
        let bounds = state
            .wood()
            .iter()
            .find(|wood| wood.body.entity.value() == target)
            .and_then(|wood| state.physics.body_solid_bounds(wood.body));
        let Some((low, high)) = bounds else {
            self.start(Stage::Stopped, now);
            return input;
        };
        let p = suit.motion.position;
        let still = suit.grounded() && suit.relative_speed.abs() < 0.1;
        let gap = low.x - p.x;
        match self.stage {
            Stage::SetDown => {
                if state.grip().is_some() {
                    input.grip_held = !state.grip_was_held;
                } else if p.x > high.x {
                    if still && now - self.since > SECOND / 2 {
                        input.jump_held = true;
                        self.start(Stage::Cross, now);
                    }
                } else if gap < 0.60 {
                    // Let the block roll back without leaning against the suit.
                    input.walk = -0.45;
                } else if still && now - self.since > SECOND / 2 {
                    self.start(Stage::Nudge, now);
                }
            }
            Stage::Cross => {
                // A pull leaves us on the wrong side to load the roof.
                if !suit.grounded() && suit.motion.linear_velocity.y > 0.0 {
                    input.jump_held = true;
                }
                if p.y - state.spaceling_spec.half_height() > high.y {
                    input.walk = -0.50;
                }
                if suit.grounded() && now - self.since > 5 {
                    self.start(
                        if gap > 0. {
                            Stage::Nudge
                        } else {
                            Stage::Stopped
                        },
                        now,
                    );
                }
            }
            Stage::Nudge => {
                // A hand at the top corner rolls the piece. A gentle walk
                // with the hand open slides it along the shelf instead.
                let left = SHELF - MARGIN - high.x;
                if left <= 0. {
                    self.start(Stage::BackOff, now);
                } else if p.x >= SHELF - MARGIN {
                    self.start(Stage::Stopped, now);
                } else {
                    input.walk = (2. * left).clamp(0.06, 0.20);
                }
            }
            Stage::BackOff => {
                if gap < HAND_OFFSET + state.spaceling_spec.radius {
                    input.walk = -0.35;
                } else {
                    self.start(Stage::Regrip, now);
                }
            }
            Stage::Regrip => {
                if gap > HAND_OFFSET + 0.01 || state.facing < 0. {
                    input.walk = ((gap - HAND_OFFSET) * 2.).clamp(0.04, 0.27);
                } else if still {
                    if state.target().is_some_and(|(hit, _)| selected(hit)) {
                        input.grip_held = true;
                        self.start(Stage::Load, now);
                    } else {
                        self.start(Stage::Stopped, now);
                    }
                }
            }
            _ => unreachable!(),
        }
        input
    }
}
