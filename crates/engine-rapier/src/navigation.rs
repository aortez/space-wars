//! A destination in world coordinates and the physical conditions for arrival.
//! The caller updates a moving target each tick. Only a new attempt gets a new id.
use engine_core::Vec2;
use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NavigationGoal {
    pub id: u64,
    pub position: Vec2,
    /// Velocity of this point, including the rotation of its support.
    pub velocity: Vec2,
    /// None leaves success entirely to the host, e.g. crossing a portal.
    pub arrival: Option<ArrivalCriteria>,
    /// Intervals allowed since the first observation. None gives no time limit.
    pub deadline_ticks: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ArrivalCriteria {
    pub radius: f32,
    /// Maximum speed relative to the target in m/s. Some(0) requires a match.
    pub max_speed: Option<f32>,
    /// Maximum absolute angular speed in rad/s.
    pub max_spin: Option<f32>,
    pub require_grounded: bool,
    pub require_balanced: bool,
    pub facing: Option<Facing>,
    /// Consecutive qualifying intervals. Zero accepts a single qualifying sample.
    pub dwell_ticks: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Facing {
    /// World-space unit vector. A walker can use either local tangent.
    pub direction: Vec2,
    /// Cosine of the allowed angular error.
    pub min_dot: f32,
}

/// Measured at the same instant as the destination. Unknown posture cannot
/// satisfy an explicit posture requirement.
#[derive(Debug, Clone, Copy, Default)]
pub struct NavigationSample {
    pub position: Vec2,
    pub velocity: Vec2,
    pub spin: f32,
    pub grounded: bool,
    pub balanced: bool,
    pub facing: Option<Vec2>,
}

fn finite(v: Vec2) -> bool {
    v.x.is_finite() && v.y.is_finite()
}

fn unit(v: Vec2) -> bool {
    (v.length_squared() - 1.).abs() <= 1e-5
}

impl Facing {
    fn accepts(self, heading: Vec2) -> bool {
        // Rotation can leave a unit vector a few ulps short. Identical
        // headings must still pass an exact (min_dot = 1) requirement.
        let scale = (heading.length_squared() * self.direction.length_squared()).sqrt();
        heading.dot(self.direction) >= self.min_dot * scale
    }
}

impl ArrivalCriteria {
    /// A pass through a circle, at any speed and in any posture.
    pub const fn within(radius: f32) -> Self {
        Self {
            radius,
            max_speed: None,
            max_spin: None,
            require_grounded: false,
            require_balanced: false,
            facing: None,
            dwell_ticks: 0,
        }
    }

    fn valid(self) -> bool {
        let limit = |v: f32| v.is_finite() && v >= 0.;
        limit(self.radius)
            && self.max_speed.is_none_or(limit)
            && self.max_spin.is_none_or(limit)
            && self
                .facing
                .is_none_or(|f| unit(f.direction) && (-1.0..=1.0).contains(&f.min_dot))
    }
}

impl NavigationGoal {
    /// A target whose host supplies the arrival predicate.
    pub const fn target(id: u64, position: Vec2, velocity: Vec2) -> Self {
        Self {
            id,
            position,
            velocity,
            arrival: None,
            deadline_ticks: None,
        }
    }

    pub fn valid(self) -> bool {
        finite(self.position)
            && finite(self.velocity)
            && self.arrival.is_none_or(|a| {
                a.valid()
                    && self
                        .deadline_ticks
                        .is_none_or(|limit| a.dwell_ticks <= limit)
            })
    }

    /// Check one instant, independent of dwell. The scenario still owns
    /// interaction checks such as a clear line from shoulder to handle.
    pub fn qualifies(self, sample: NavigationSample) -> bool {
        self.assess(sample).is_ok_and(|(_, ok)| ok)
    }

    fn assess(self, sample: NavigationSample) -> Result<(ArrivalErrors, bool), &'static str> {
        if !self.valid() || !sample.valid() {
            return Err("invalid navigation goal or sample");
        }
        let errors = ArrivalErrors {
            position: sample.position.distance_to(self.position),
            velocity: sample.velocity.distance_to(self.velocity),
            spin: sample.spin.abs(),
        };
        let ok = self.arrival.is_some_and(|a| {
            errors.position <= a.radius
                && a.max_speed.is_none_or(|limit| errors.velocity <= limit)
                && a.max_spin.is_none_or(|limit| errors.spin <= limit)
                && (!a.require_grounded || sample.grounded)
                && (!a.require_balanced || sample.balanced)
                && a.facing
                    .is_none_or(|f| sample.facing.is_some_and(|v| f.accepts(v)))
        });
        Ok((errors, ok))
    }
}

impl NavigationSample {
    fn valid(self) -> bool {
        finite(self.position)
            && finite(self.velocity)
            && self.spin.is_finite()
            && self.facing.is_none_or(unit)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoalOutcome {
    Arrived,
    Deadline,
}

/// Errors at the current instant, in meters, meters per second and radians per second.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct ArrivalErrors {
    pub position: f32,
    pub velocity: f32,
    pub spin: f32,
}

/// Progress belongs to one actor. Updating a target's pose preserves the
/// clock. Sampling the same tick twice earns no additional time.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct GoalProgress {
    pub elapsed_ticks: u32,
    pub dwell_ticks: u32,
    pub errors: ArrivalErrors,
    pub outcome: Option<GoalOutcome>,
    #[serde(skip)]
    last: Option<Observation>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Observation {
    id: u64,
    tick: u64,
    qualified: bool,
}

impl GoalProgress {
    /// Count only complete intervals, with both endpoints in tolerance.
    /// An arrival on the deadline counts. A result stands until the id changes.
    pub fn observe(
        &mut self,
        tick: u64,
        goal: NavigationGoal,
        sample: NavigationSample,
    ) -> Result<(), &'static str> {
        let (errors, qualified) = goal.assess(sample)?;
        if let Some(last) = self.last.filter(|last| last.id == goal.id) {
            if tick == last.tick || self.outcome.is_some() {
                return Ok(());
            }
            if last.tick.checked_add(1) != Some(tick) {
                return Err("navigation needs consecutive ticks");
            }
            self.elapsed_ticks = self.elapsed_ticks.saturating_add(1);
            self.dwell_ticks = if qualified && last.qualified {
                self.dwell_ticks.saturating_add(1)
            } else {
                0
            };
        } else {
            *self = Self::default();
        }
        self.errors = errors;
        self.last = Some(Observation {
            id: goal.id,
            tick,
            qualified,
        });
        if qualified
            && goal
                .arrival
                .is_some_and(|a| self.dwell_ticks >= a.dwell_ticks)
        {
            self.outcome = Some(GoalOutcome::Arrived);
        } else if goal
            .deadline_ticks
            .is_some_and(|limit| self.elapsed_ticks >= limit)
        {
            self.outcome = Some(GoalOutcome::Deadline);
        }
        Ok(())
    }
}
