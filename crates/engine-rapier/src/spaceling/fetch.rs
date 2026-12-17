//! Find a load on a walkable stretch of ground and bring it to a work site.
//! The host decides what material is useful and what to do on arrival. This
//! task can see a surface and try a grip, but knows no masses or body poses.

use super::clearance::{Clearance, ClearanceStep};
pub use super::grip::HandAction as FetchAction;
use super::grip::{GripMotion, HAND_OFFSET, HandObservation, Haul, REACH};
use super::{RADIUS, SpacelingSnapshot};
use engine_core::Vec2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum FetchStep {
    Search,
    SearchBack,
    Approach,
    Grip,
    Haul,
    TryAnother,
    Ready,
    Exhausted,
    ClearPath,
}

#[derive(Debug, Clone, Copy)]
pub struct Sighting {
    pub object: u64,
    pub along: f32,
    pub rejected: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct Fetch {
    goal: f32,
    limit: f32,
    seen: [Option<Sighting>; 4],
    target: Option<u64>,
    // Keep the attempt through the retry. A second stall rejects this load.
    clearance: Option<Clearance>,
    step: FetchStep,
    elapsed: f32,
}

impl Fetch {
    /// Both endpoints and all readings are meters in the same local ground
    /// frame, increasing to the right. The limit leaves room for the suit.
    pub fn new(goal: f32, limit: f32) -> Self {
        Self {
            goal,
            limit,
            seen: [None; 4],
            target: None,
            clearance: None,
            step: FetchStep::Search,
            elapsed: 0.,
        }
    }

    /// Take over an existing hold only when the caller has identified it as
    /// eligible. The next reading must confirm the grip as for a fresh one.
    pub fn with_load(mut self, object: u64, along: f32) -> Self {
        self.observe(object, along);
        self.clearance = None;
        self.target = Some(object);
        self.enter(FetchStep::Grip);
        self
    }

    pub fn step(&self) -> FetchStep {
        self.step
    }

    pub fn target(&self) -> Option<u64> {
        self.target
    }

    /// Retained until we change loads. Retry means we found the original
    /// again. Clear means the obstruction rolled out of the way on its own.
    pub fn clearance(&self) -> Option<&Clearance> {
        self.clearance.as_ref()
    }

    pub fn elapsed(&self) -> f32 {
        self.elapsed
    }

    pub fn sightings(&self) -> impl Iterator<Item = &Sighting> {
        self.seen.iter().flatten()
    }

    fn enter(&mut self, step: FetchStep) {
        self.step = step;
        self.elapsed = 0.;
    }

    /// Remember the first few prospects for this job. Keep a failed attempt
    /// even when the piece is in view again. A remembered position is a place
    /// to look, never authority to pick up whatever is there now.
    fn observe(&mut self, object: u64, along: f32) {
        if !along.is_finite()
            || along < self.limit.min(self.goal) - RADIUS
            || along > self.limit.max(self.goal) + RADIUS
        {
            return;
        }
        if let Some(piece) = self.seen.iter_mut().flatten().find(|s| s.object == object) {
            piece.along = along;
        } else if let Some(slot) = self.seen.iter_mut().find(|s| s.is_none()) {
            *slot = Some(Sighting {
                object,
                along,
                rejected: false,
            });
        }
    }

    fn reject(&mut self) {
        for piece in self.seen.iter_mut().flatten() {
            if Some(piece.object) == self.target {
                piece.rejected = true;
            }
        }
        self.enter(FetchStep::TryAnother);
    }

    // Sweep from the site to the limit and back. Turn around early if
    // a rejected piece was last seen blocking the way.
    fn search(&mut self, here: f32, toward: f32, input: &mut FetchAction) {
        let next = self
            .sightings()
            .filter(|s| !s.rejected)
            .min_by(|a, b| {
                (a.along - here)
                    .abs()
                    .total_cmp(&(b.along - here).abs())
                    .then(a.object.cmp(&b.object))
            })
            .copied();
        if let Some(piece) = next {
            self.target = Some(piece.object);
            self.enter(FetchStep::Approach);
            return;
        }

        let outward = self.step == FetchStep::Search;
        let (end, sign) = if outward {
            (self.limit, -toward)
        } else {
            (self.goal, toward)
        };
        let blocked = self
            .sightings()
            .any(|s| s.rejected && (0.0..0.60).contains(&((s.along - here) * sign)));
        if blocked || (end - here) * sign <= 0.1 || self.elapsed > 4. {
            self.enter(if outward {
                FetchStep::SearchBack
            } else {
                FetchStep::Exhausted
            });
        } else {
            input.walk = 0.32 * sign;
        }
    }

    fn approach(
        &mut self,
        here: f32,
        still: bool,
        in_view: bool,
        hand: Option<HandObservation>,
        input: &mut FetchAction,
    ) {
        let Some(piece) = self
            .sightings()
            .find(|s| Some(s.object) == self.target)
            .copied()
        else {
            // An existing hold can have started outside the search area.
            self.reject();
            return;
        };
        let offset = piece.along - here;
        let reachable = matches!(hand, Some(HandObservation::Reachable {object,..}) if Some(object) == self.target);
        // If the piece disappeared, go to the last sighting and check it.
        // Only a fresh hand reading can close the grip.
        if self.elapsed > 3.
            || offset.abs() < RADIUS
            || (!in_view && !reachable && offset.abs() <= HAND_OFFSET)
        {
            self.reject();
        } else if offset.abs() < HAND_OFFSET - 0.02 {
            input.walk = -offset.signum() * 0.15;
        } else if reachable && offset.abs() <= HAND_OFFSET + 0.015 {
            if still {
                input.toggle = true;
                self.enter(FetchStep::Grip);
            }
        } else {
            input.walk = offset.signum() * ((offset.abs() - HAND_OFFSET) * 2.).clamp(0.05, 0.45);
        }
    }

    fn haul(
        &mut self,
        hand: Option<HandObservation>,
        scan: impl FnOnce() -> Vec<(u64, Vec2)>,
        along: impl Fn(Vec2) -> f32,
        center: Vec2,
        toward: f32,
        input: &mut FetchAction,
    ) {
        let Some(HandObservation::Holding {
            object,
            point,
            motion,
            side,
            ..
        }) = hand
        else {
            self.reject();
            return;
        };
        if Some(object) != self.target {
            self.reject();
            return;
        }
        let position = along(point);
        let remaining = (self.goal - position) * toward;
        if remaining <= 0.06 {
            self.enter(FetchStep::Ready);
        } else if motion == GripMotion::Stalled || self.elapsed > 5. {
            input.toggle = true;
            // A heavy load can stall on clear ground. Only interrupt a pull
            // for a different visible piece within a suit width at our back.
            // A piece rejected for hauling can still yield to a short shove.
            if motion == GripMotion::Stalled
                && side * toward < 0.
                && self.clearance.is_none()
                && let Some((other, _)) = scan().into_iter().find(|(id, p)| {
                    let gap = (along(*p) - along(center)) * toward;
                    *id != object
                        && gap > 0.
                        && gap <= 2. * RADIUS
                        && p.distance_to(center) <= REACH
                })
            {
                self.observe(object, position);
                self.clearance = Some(Clearance::after_stall(object, toward, other));
                self.enter(FetchStep::ClearPath);
            } else {
                self.reject();
            }
        } else if self.elapsed >= 0.4 {
            self.step = FetchStep::Haul;
            if self.clearance.is_some() && side * toward < 0. {
                // The returning hand can be stretched or compressed. Ease
                // into the load with the same reach limit as any second grip.
                input.walk =
                    Haul::retry().walk(motion, point.distance_to(center), self.goal - position);
                return;
            }
            // Pull gently until the load moves. Backing up too fast can
            // tear the hand loose before it reads a stall.
            let pace = if side * toward >= 0. {
                0.33
            } else if motion == GripMotion::Moving {
                0.25
            } else {
                0.10
            };
            input.walk = toward * (remaining * 0.9).clamp(0.10, pace);
        }
    }

    fn clear_path(
        &mut self,
        suit: &SpacelingSnapshot,
        hand: Option<HandObservation>,
        along: impl Fn(Vec2) -> f32,
        dt: f32,
    ) -> FetchAction {
        let task = self.clearance.as_mut().expect("a stalled pull");
        let action = task.clear_path(suit, hand, along, dt);
        match task.step() {
            // Resume our own approach. The grip has to be aligned and the
            // hand must confirm the original load again before we close it.
            ClearanceStep::Retry | ClearanceStep::Clear => self.enter(FetchStep::Approach),
            ClearanceStep::Blocked => self.reject(),
            _ => {}
        }
        action
    }

    /// One fresh observation per physics step. Scan while searching, on
    /// approach and on a stalled pull. Only scanned material is eligible
    /// for a clearing push. Map world points to the goal's local coordinates
    /// so remembered positions travel with the ground. At Ready the hand
    /// still holds the selected piece for placement by the caller.
    pub fn decide(
        &mut self,
        suit: &SpacelingSnapshot,
        hand: Option<HandObservation>,
        scan: impl FnOnce() -> Vec<(u64, Vec2)>,
        along: impl Fn(Vec2) -> f32,
        dt: f32,
    ) -> FetchAction {
        use FetchStep::*;
        let mut input = FetchAction::default();
        if matches!(self.step, Exhausted | Ready) {
            return input;
        }
        self.elapsed += dt;
        if self.step == ClearPath {
            return self.clear_path(suit, hand, along, dt);
        }
        if !suit.grounded() || suit.needs_get_up() {
            if self.elapsed > 5. {
                input.toggle = matches!(hand, Some(HandObservation::Holding { .. }));
                self.enter(Exhausted);
            }
            return input;
        }
        let toward = (self.goal - self.limit).signum();
        match self.step {
            Search | SearchBack | Approach => {
                let here = along(suit.motion.position);
                let mut in_view = false;
                for (object, point) in scan() {
                    in_view |= self.target == Some(object);
                    self.observe(object, along(point));
                }
                if self.step == Approach {
                    self.approach(
                        here,
                        suit.relative_speed.abs() < 0.1,
                        in_view,
                        hand,
                        &mut input,
                    );
                } else {
                    self.search(here, toward, &mut input);
                }
            }
            Grip | Haul => self.haul(hand, scan, along, suit.motion.position, toward, &mut input),
            TryAnother => {
                // Leave a gap between grip presses. A loss remains on the
                // suit's display for a second before it reports reach again.
                if self.elapsed > 0.5 && !matches!(hand, Some(HandObservation::Lost(_))) {
                    if matches!(hand, Some(HandObservation::Holding { .. })) {
                        input.toggle = true;
                        self.enter(Exhausted);
                    } else {
                        self.target = None;
                        self.clearance = None;
                        self.enter(Search);
                    }
                }
            }
            Ready | Exhausted | ClearPath => unreachable!(),
        }
        input
    }
}
