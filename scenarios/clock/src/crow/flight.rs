//! Small arcade flight controller: bounded lateral steering, gravity/drag and
//! lift on each wing downstroke. It owns no collision world or random stream:
//! it steers a bird's body by the velocity it gives it for the next step, and
//! the step moves the body.
use crate::layout::Layout;
use engine_core::Vec2;

#[cfg(test)]
mod tests;

pub(crate) const DT: f32 = 1.0 / 60.0;
/// The pull every bird flies against, whatever its size, which its
/// controller brings: the world's gravity does not act on a bird's body, but
/// the room's pull is this one.
pub(crate) fn gravity(layout: Layout) -> f32 {
    crate::arena::gravity(layout)
}

/// How quick a bird of the room's pitch is at the room's pull. Its moves
/// were made against 10 of its pitches a second squared, 40 m/s², and keep
/// their shape at the room's 18 m/s², slowed as a fall is, by
/// sqrt(40 / 18), 1.49: its speeds and rates go as this pace, its
/// accelerations as its square, and its times as one over it. A bird of
/// another pitch keeps the pace of its size, [`Flight::pace`].
pub(crate) const PACE: f32 = 0.670_820_4;

/// How many ticks a move of a bird of the room's pitch takes at its pace
/// that took `ticks` at the old pull.
pub(crate) const fn ticks(ticks: u64) -> u64 {
    (ticks as f32 / PACE + 0.5) as u64
}

/// How fast across a bird of the room's pitch `haste` times as quick as the
/// crow cruises in the room at `layout`, in its units a second.
pub(crate) fn cruising_speed(layout: Layout, haste: f32) -> f32 {
    let width = layout.bounds_max.x - layout.bounds_min.x;
    (width * 0.55).max(layout.pitch * 9.0) * PACE * haste
}

/// How far below a rigid support to aim on approach, in pitches.
pub(super) const LAND_DEPTH: f32 = 0.6;

/// How high a hop's arc rises over the line between its ends, in pitches.
const HOP_HEIGHT: f32 = 0.9;
/// How much faster than its arc a hop brings the body back onto it, in
/// pitches a second at the pace of a bird of the room's pitch. Held back by
/// something in the way, the legs push at the arc's own pace and this much
/// more instead of flinging it, and once free the body catches up no
/// faster.
const HOP_CATCH_UP: f32 = 2.0 * PACE;

/// The velocity that carries a bird along a hop from `from` to `to` over
/// `duration` ticks, `tick` ticks in, with its feet at `position`: the arc's
/// own motion to its next tick, and a bounded pull back onto the arc if the
/// body is off it. Nothing in the way, the body follows the arc exactly.
pub(crate) fn hop(
    from: Vec2,
    to: Vec2,
    tick: u64,
    duration: u64,
    position: Vec2,
    layout: Layout,
) -> Vec2 {
    let arc = |tick: u64| {
        let t = (tick as f32 / duration as f32).min(1.0);
        from * (1.0 - t) + to * t + Vec2::new(0.0, layout.pitch * HOP_HEIGHT * 4.0 * t * (1.0 - t))
    };
    let along = (arc(tick + 1) - arc(tick)) / DT;
    let back = (arc(tick) - position) / DT;
    let most = layout.pitch * HOP_CATCH_UP;
    let back = if back.length() > most {
        back * (most / back.length())
    } else {
        back
    };
    along + back
}

/// A wingbeat's raise, downstroke and recovery at the old pull, in ticks.
const STROKE: [u64; 3] = [3, 6, 9];

#[derive(Debug, Clone, Copy, PartialEq)]
struct Stroke {
    tick: u32,
    /// Total upward velocity supplied by this downstroke, before gravity/drag.
    impulse: f32,
    amplitude: f32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
enum Leg {
    #[default]
    Climb,
    Cross,
    Land,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Flight {
    pub velocity: Vec2,
    /// Normalized wing pose: raised (+1), level (0), lowered (-1).
    pub wing: f32,
    /// How much quicker than the crow this bird flies: its cruising speed,
    /// its steering gains and the lift it can call on all scale by it. The
    /// landing acceptance does not, so a hasty bird still sets down softly.
    pub haste: f32,
    /// The room's pitch over the bird's, 1 for a bird of the room's pitch.
    /// In the bird's pitches, the room's pull is this many times as strong
    /// as for a bird of the room's pitch.
    room: f32,
    leg: Leg,
    launch_x: f32,
    stroke: Option<Stroke>,
}

impl Default for Flight {
    fn default() -> Self {
        Self {
            velocity: Vec2::ZERO,
            wing: 0.0,
            haste: 1.0,
            room: 1.0,
            leg: Leg::default(),
            launch_x: 0.0,
            stroke: None,
        }
    }
}

impl Flight {
    /// The crow's controller at `haste` times its pace.
    pub fn hasty(haste: f32) -> Self {
        Self {
            haste,
            ..Self::default()
        }
    }

    /// The crow's controller for a bird drawn and flown at `pitch` in the
    /// room at `room`.
    pub fn sized(room: Layout, pitch: f32) -> Self {
        Self {
            room: room.pitch / pitch,
            ..Self::default()
        }
    }

    /// The same bird's controller, at rest.
    pub fn at_rest(&self) -> Self {
        Self {
            haste: self.haste,
            room: self.room,
            ..Self::default()
        }
    }

    /// How quick the bird is at the room's pull: [`PACE`] for a bird of the
    /// room's pitch, and as the square root of the room's pitch over its own
    /// for another, so that its moves keep their shape as its fall does.
    pub fn pace(&self) -> f32 {
        PACE * self.room.sqrt()
    }

    /// How many ticks the bird's move takes at its pace that took `ticks` at
    /// the old pull.
    pub fn ticks(&self, ticks: u64) -> u64 {
        (ticks as f32 / self.pace() + 0.5) as u64
    }

    /// The room's pull, in meters a second squared, for a bird of any size:
    /// in its own pitches, it pulls a larger bird less.
    pub fn gravity(&self, layout: Layout) -> f32 {
        gravity(layout)
    }

    /// How fast across the bird cruises in the room at `layout`, in its
    /// units a second.
    fn speed(&self, layout: Layout) -> f32 {
        let width = layout.bounds_max.x - layout.bounds_min.x;
        (width * 0.55).max(layout.pitch * 9.0) * self.pace() * self.haste
    }

    pub fn retarget(&mut self, position: Vec2, grounded: bool, layout: Layout) {
        self.leg = Leg::Climb;
        self.launch_x = position.x;
        if grounded {
            self.velocity.x = 0.0;
            self.push_off(layout);
        }
    }

    fn push_off(&mut self, layout: Layout) {
        // A real foot contact can interrupt an obsolete landing stroke.
        // Start the next stroke above that support with a small leg push.
        self.velocity.y = layout.pitch * 2.0 * self.pace();
        self.stroke = None;
        self.wing = 0.0;
    }

    /// Whether a bird whose feet are down on its spot has landed: on the
    /// last leg of its flight, and slow enough to stand.
    pub fn touchdown(&self, layout: Layout) -> bool {
        let pace = self.pace();
        self.leg == Leg::Land
            && self.velocity.y >= -layout.pitch * 2.5 * pace
            && self.velocity.x.abs() <= layout.pitch * 0.6 * pace
    }

    /// Steers from `position` toward `target`, by the leg of the flight it is
    /// on: the wingbeat and the velocity the body takes into the next step.
    pub fn steer(
        &mut self,
        position: Vec2,
        target: Vec2,
        cruise: f32,
        layout: Layout,
        leaving: bool,
    ) {
        self.steer_within(position, target, cruise, layout, leaving, f32::INFINITY);
    }

    /// Steers as [`Flight::steer`] does, but asks for no more speed across
    /// than `limit`, to keep behind another bird.
    pub fn steer_within(
        &mut self,
        position: Vec2,
        target: Vec2,
        cruise: f32,
        layout: Layout,
        leaving: bool,
        limit: f32,
    ) {
        let scale = layout.pitch;
        let gravity = self.gravity(layout);
        let haste = self.haste;
        // Its speeds and rates go as its pace, and its times as one over it.
        let pace = self.pace();
        let quick = pace * haste;
        let speed = self.speed(layout);
        if self.leg == Leg::Climb && position.y >= cruise {
            self.leg = Leg::Cross;
        }
        if !leaving
            && self.leg == Leg::Cross
            && (position.x - target.x).abs() < layout.pitch * 0.25
            && self.velocity.x.abs() < scale * 0.6 * pace
        {
            self.leg = Leg::Land;
        }
        let aim = match self.leg {
            Leg::Climb => Vec2::new(self.launch_x, cruise),
            Leg::Cross => Vec2::new(target.x, cruise),
            // Aim just through the support, so the wingbeat's small hover
            // oscillation cannot leave the feet indefinitely above the perch.
            Leg::Land => target - Vec2::new(0.0, scale * LAND_DEPTH),
        };
        // Critically damped near the target: do not overshoot and turn around
        // repeatedly during the final approach.
        let desired_x = ((aim.x - position.x) * 2.5 * quick)
            .clamp(-speed, speed)
            .clamp(-limit, limit);
        let acceleration_x = ((desired_x - self.velocity.x) * 10.0 * pace)
            .clamp(-speed * 3.0 * pace, speed * 3.0 * pace);
        // Forward motion supports some weight while gliding, but never all of it.
        let glide = gravity * 0.55 * (self.velocity.x.abs() / speed).min(1.0);
        let drag = self.velocity.y * 0.9 * pace;
        // The body's remaining headroom bounds a climb near the upper frame,
        // the speed from which it can still stop below it.
        let headroom =
            (layout.bounds_max.y - layout.frame_width - scale * 1.6 - position.y).max(0.0);
        let safe_speed = (2.0 * gravity * 0.45 * headroom).sqrt();
        if self.stroke.is_none() {
            // Start a deliberate stroke only when the glide can no longer
            // carry the desired motion. Leave room for the resulting rise.
            let error = aim.y - position.y - self.velocity.y * 0.15 / pace;
            let desired_y = (error * 2.5 * quick).clamp(-scale * 6.0 * quick, scale * 7.0 * quick);
            if self.velocity.y < desired_y - scale * 0.4 * pace {
                let landing = self.leg == Leg::Land;
                let extra = scale * pace * if landing { 0.3 } else { 1.2 };
                let minimum = scale * pace * if landing { 1.0 } else { 2.8 };
                let impulse =
                    (desired_y - self.velocity.y + (gravity - glide) * 0.15 / pace + extra)
                        .clamp(minimum, scale * 8.0 * quick);
                // It bounds a stroke even during a strong climb.
                let impulse = impulse.min((safe_speed - self.velocity.y).max(0.0));
                if impulse > scale * 0.1 * pace {
                    self.stroke = Some(Stroke {
                        tick: 0,
                        impulse,
                        amplitude: (impulse / (scale * 6.0 * pace)).sqrt().min(1.0),
                    });
                }
            }
        }
        let kick = self.advance_wings();
        self.velocity.x += acceleration_x * DT;
        self.velocity.y += kick + (glide - gravity - drag) * DT;
        // Whatever carries the body up faster than that, an interrupted
        // hop's spring or a push, the spread wings brake.
        self.velocity.y = self.velocity.y.min(safe_speed);
    }

    fn advance_wings(&mut self) -> f32 {
        let [raise, down, recover] = STROKE.map(|ticks| self.ticks(ticks) as u32);
        let Some(stroke) = &mut self.stroke else {
            self.wing = 0.0;
            return 0.0;
        };
        let mut kick = 0.0;
        self.wing = if stroke.tick < raise {
            let t = (stroke.tick + 1) as f32 / raise as f32;
            stroke.amplitude * (1.0 - libm::cosf(t * std::f32::consts::PI)) * 0.5
        } else if stroke.tick < raise + down {
            let tick = stroke.tick - raise;
            let t = (tick as f32 + 0.5) / down as f32;
            // The sampled weights sum to one, making impulse independent of
            // the visual stroke shape. The matching wing travels downward.
            kick = stroke.impulse
                * libm::sinf(t * std::f32::consts::PI)
                * libm::sinf(std::f32::consts::PI / (2 * down) as f32);
            stroke.amplitude * libm::cosf(((tick + 1) as f32 / down as f32) * std::f32::consts::PI)
        } else {
            let t = (stroke.tick - raise - down + 1) as f32 / recover as f32;
            -stroke.amplitude * (1.0 + libm::cosf(t * std::f32::consts::PI)) * 0.5
        };
        stroke.tick += 1;
        if stroke.tick == raise + down + recover {
            self.stroke = None;
        }
        kick
    }
}
