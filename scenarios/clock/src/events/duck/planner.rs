//! Bounded, course-local planning. Geometry is shared with rendering/physics;
//! reachability uses measured movement capabilities, never a second simulator.

use engine_common::ClockDuckCoursePattern;
use engine_core::Vec2;
use rand::{Rng, SeedableRng, rngs::StdRng};

use super::{DT, controller::PACE_PULL};

pub mod courses_2d;
pub mod graph;

pub const MAX_SURFACES: usize = 64;
/// A sprint's speed, as a share of running speed.
pub const SPRINT: f32 = 1.5;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Surface {
    pub start: f32,
    pub end: f32,
    /// Height above the event floor.
    pub height: f32,
    /// Bottom face height above the event floor for floating 2D slabs/walls,
    /// or `None` for a solid column extending down to `bounds_min.y`.
    pub bottom: Option<f32>,
    /// True when this slab backs a rendered physical Clock digit segment so the
    /// arena renderer omits wooden fill over the glowing face.
    pub digit: bool,
}

impl Surface {
    pub const fn column(start: f32, end: f32, height: f32) -> Self {
        Self {
            start,
            end,
            height,
            bottom: None,
            digit: false,
        }
    }

    pub const fn slab(start: f32, end: f32, bottom: f32, height: f32) -> Self {
        Self {
            start,
            end,
            height,
            bottom: Some(bottom),
            digit: false,
        }
    }

    pub const fn digit_slab(start: f32, end: f32, bottom: f32, height: f32) -> Self {
        Self {
            start,
            end,
            height,
            bottom: Some(bottom),
            digit: true,
        }
    }

    pub fn bottom_y(self, floor_y: f32, bounds_min_y: f32) -> f32 {
        self.bottom.map_or(bounds_min_y, |b| floor_y + b)
    }

    pub fn inside(self, radius: f32) -> Option<(f32, f32)> {
        let margin = radius * 1.5;
        (self.end - self.start > margin * 2.0).then_some((self.start + margin, self.end - margin))
    }
}

/// A magic door portal anchored on a walkable course surface.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Portal {
    pub surface: usize,
    pub x: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Portals {
    pub entrance: Portal,
    pub exit: Portal,
}

/// A 2D waypoint target anchored on a walkable course surface.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Waypoint {
    pub surface: usize,
    pub x: f32,
}

#[derive(Debug, Clone)]
pub struct Course {
    pub surfaces: Vec<Surface>,
    pub pattern: ClockDuckCoursePattern,
    pub attempts: u32,
    pub fallback: bool,
    /// Magic entrance/exit portals for 2D courses. `None` uses the legacy
    /// hinged side-wall doors at `x = 0` and `x = width`.
    pub portals: Option<Portals>,
    /// Ordered 2D waypoints visited before opening the exit portal.
    pub waypoints: Vec<Waypoint>,
}

impl Course {
    pub fn is_portal_course(&self) -> bool {
        self.portals.is_some()
    }

    /// Reverses the visit route in-place (`entrance <-> exit` and reversed
    /// waypoints) without mirroring geometry horizontally — used by physical
    /// `Digits` courses so paired visits keep readable un-mirrored Clock time.
    pub fn reverse_route(&mut self) {
        if let Some(portals) = &mut self.portals {
            std::mem::swap(&mut portals.entrance, &mut portals.exit);
        }
        self.waypoints.reverse();
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Capabilities {
    pub height: f32,
    pub flight: f32,
    pub speed: f32,
    pub acceleration: f32,
}

impl Capabilities {
    /// The share of its full pace a duck of `radius` moves at, from the pull
    /// its measured jump shows. The longest flights it plans and the latest
    /// landings it reaches for are counted at its full pace, and take as much
    /// longer as this is slower.
    pub fn pace(self, radius: f32) -> f32 {
        let gravity = 8.0 * self.height / self.flight.powi(2);
        (gravity / (radius * PACE_PULL)).sqrt()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejection {
    Narrow,
    High,
    Range,
    Obstructed,
}

#[derive(Debug, Clone, Copy)]
pub struct Plan {
    pub source: usize,
    pub target: usize,
    pub takeoff: Vec2,
    pub landing: Vec2,
    pub flight: f32,
    pub cruise: f32,
    pub running: bool,
    /// A running jump that takes off at the source's edge and holds its
    /// speed. Once the duck cannot stop before the edge, it is committed.
    pub edge: bool,
    /// A jump that catches the target's near edge and climbs it. The landing
    /// is where the duck stops in reach of the edge, and the flight is how
    /// long it takes to get there.
    pub climb: bool,
    /// A controlled roll-off drop from a higher slab onto a lower slab (no jump).
    pub drop: bool,
    /// A direct walk/step across adjacent equal-height slabs (no jump).
    pub walk: bool,
    /// Optional elapsed seconds after launch at which Jump is released to
    /// trigger `JUMP_CUT_VELOCITY_SCALE` (`0.5`) for a low-headroom short hop.
    pub cut_time: Option<f32>,
    pub next_target: Option<usize>,
}

impl Plan {
    pub fn sample(self, capabilities: Capabilities, fraction: f32) -> Vec2 {
        let time = self.flight * fraction.clamp(0.0, 1.0);
        let gravity = 8.0 * capabilities.height / capabilities.flight.powi(2);
        let launch = if self.drop || self.walk {
            0.0
        } else {
            4.0 * capabilities.height / capabilities.flight
        };
        let direction = (self.landing.x - self.takeoff.x).signum();
        Vec2::new(
            self.takeoff.x
                + direction
                    * if self.running {
                        self.cruise * time
                    } else {
                        travel(
                            time,
                            self.flight,
                            self.cruise,
                            capabilities.acceleration * 0.85,
                        )
                    },
            if self.walk {
                self.takeoff.y
            } else {
                self.takeoff.y + graph::jump_vertical(time, launch, gravity, self.cut_time)
            },
        )
    }
}

/// Distance travelled while accelerating from rest and braking back to rest.
fn travel(time: f32, duration: f32, cruise: f32, acceleration: f32) -> f32 {
    let ramp = cruise / acceleration;
    let t = time.clamp(0.0, duration);
    if t < ramp {
        0.5 * acceleration * t * t
    } else if t <= duration - ramp {
        cruise * (t - ramp * 0.5)
    } else {
        let remaining = duration - t;
        cruise * (duration - ramp) - 0.5 * acceleration * remaining * remaining
    }
}

pub fn plan(
    course: &Course,
    source: usize,
    target: usize,
    radius: f32,
    capabilities: Capabilities,
) -> Result<Plan, Rejection> {
    if source >= course.surfaces.len()
        || target >= course.surfaces.len()
        || source == target
        || ![
            radius,
            capabilities.height,
            capabilities.flight,
            capabilities.speed,
            capabilities.acceleration,
        ]
        .into_iter()
        .all(|value| value.is_finite() && value > 0.0)
    {
        return Err(Rejection::Range);
    }
    let from = course.surfaces[source];
    let to = course.surfaces[target];
    let direction = if target > source { 1.0 } else { -1.0 };
    let (from_left, from_right) = from.inside(radius).ok_or(Rejection::Narrow)?;
    let (left, right) = to.inside(radius).ok_or(Rejection::Narrow)?;
    let takeoff = Vec2::new(
        if direction > 0.0 {
            from_right
        } else {
            from_left
        },
        from.height,
    );
    let rise = to.height - from.height;
    if rise >= capabilities.height * 0.85 {
        return Err(Rejection::High);
    }
    // A parabola reconstructed from measured peak height and same-height
    // airtime. Higher/lower targets use the descending root of that parabola.
    let gravity = 8.0 * capabilities.height / capabilities.flight.powi(2);
    let launch = 4.0 * capabilities.height / capabilities.flight;
    let flight = (launch + (launch * launch - 2.0 * gravity * rise).sqrt()) / gravity;
    if !flight.is_finite() || flight > 2.0 / capabilities.pace(radius) {
        return Err(Rejection::Range);
    }
    let acceleration = capabilities.acceleration * 0.85;
    let near = if direction > 0.0 { left } else { right };
    let middle = (left + right) * 0.5;
    let mut rejection = Rejection::Range;
    for landing_x in [middle, (middle + near) * 0.5, near] {
        let distance = (landing_x - takeoff.x) * direction;
        let discriminant = flight * flight - 4.0 * distance / acceleration;
        if distance <= 0.0 || discriminant < 0.0 {
            continue;
        }
        let cruise = acceleration * 0.5 * (flight - discriminant.sqrt());
        if cruise > capabilities.speed * 0.9 {
            continue;
        }
        let result = Plan {
            source,
            target,
            takeoff,
            landing: Vec2::new(landing_x, to.height),
            flight,
            cruise,
            running: false,
            edge: false,
            climb: false,
            drop: false,
            walk: false,
            cut_time: None,
            next_target: None,
        };
        if clear_arc(course, result, radius, capabilities) {
            return Ok(result);
        }
        rejection = Rejection::Obstructed;
    }
    Err(rejection)
}

/// Conservative expanded body clearance along a plan's arc, including any
/// intervening obstacles and 2D overhead slabs. Work is capped by the small
/// course and flight. The arc is checked a tick apart at the duck's full pace,
/// so at the same points along it at any pace.
pub fn clear_arc(course: &Course, plan: Plan, radius: f32, capabilities: Capabilities) -> bool {
    let Some((left, right)) = course.surfaces[plan.target].inside(radius) else {
        return false;
    };
    let sample = DT / capabilities.pace(radius);
    let steps = (plan.flight / sample).ceil().max(1.0) as u32;
    let dir = (plan.landing.x - plan.takeoff.x).signum();
    let source_edge = if dir > 0.0 {
        course.surfaces[plan.source].end
    } else {
        course.surfaces[plan.source].start
    };
    (1..=steps).all(|step| {
        let point = plan.sample(capabilities, (step as f32 * sample / plan.flight).min(1.0));
        course.surfaces.iter().enumerate().all(|(index, surface)| {
            let overlaps =
                point.x + radius * 1.2 > surface.start && point.x - radius * 1.2 < surface.end;
            if !overlaps {
                return true;
            }
            // Rolling off the source slab's edge on a controlled drop clears
            // its own corner as long as the trajectory stays outside the edge.
            if plan.drop && index == plan.source && (point.x - source_edge) * dir >= 0.0 {
                return true;
            }
            if point.y >= surface.height + radius * 0.15 {
                return true;
            }
            if let Some(bottom) = surface.bottom
                && point.y + radius * 2.15 <= bottom
            {
                return true;
            }
            index == plan.target
                && point.x >= left - radius * 0.02
                && point.x <= right + radius * 0.02
                && point.y >= surface.height - radius * 0.02
        })
    })
}

/// The two surfaces of a link between neighbours, and its direction.
fn link(
    course: &Course,
    source: usize,
    target: usize,
    radius: f32,
    capabilities: Capabilities,
) -> Result<(Surface, Surface, f32), Rejection> {
    if source >= course.surfaces.len()
        || target >= course.surfaces.len()
        || source.abs_diff(target) != 1
        || ![
            radius,
            capabilities.height,
            capabilities.flight,
            capabilities.speed,
            capabilities.acceleration,
        ]
        .into_iter()
        .all(|value| value.is_finite() && value > 0.0)
    {
        return Err(Rejection::Range);
    }
    let direction = if target > source { 1.0 } else { -1.0 };
    Ok((course.surfaces[source], course.surfaces[target], direction))
}

/// The distance a duck needs to reach `cruise` from a standstill.
pub fn run_up(cruise: f32, radius: f32, capabilities: Capabilities) -> f32 {
    cruise * cruise / (2.0 * capabilities.acceleration * 0.65) + radius
}

/// A running jump that takes off within half a radius of the source's edge
/// and holds its speed: a long jump over a gap too wide for running speed, at
/// up to a sprint, or a step off a ledge onto ground right below it, which a
/// standing jump from further back would hit. Once the duck can no longer
/// stop before the edge, it is committed.
pub fn edge_jump(
    course: &Course,
    source: usize,
    target: usize,
    radius: f32,
    capabilities: Capabilities,
) -> Result<Plan, Rejection> {
    let (from, to, direction) = link(course, source, target, radius, capabilities)?;
    let rise = to.height - from.height;
    if rise >= capabilities.height * 0.5 {
        return Err(Rejection::High);
    }
    let (from_left, from_right) = from.inside(radius).ok_or(Rejection::Narrow)?;
    let (left, right) = to.inside(radius).ok_or(Rejection::Narrow)?;
    let edge = if direction > 0.0 {
        from.end
    } else {
        from.start
    };
    let takeoff = Vec2::new(edge - direction * radius * 0.5, from.height);
    let gravity = 8.0 * capabilities.height / capabilities.flight.powi(2);
    let launch = 4.0 * capabilities.height / capabilities.flight;
    let flight = (launch + (launch * launch - 2.0 * gravity * rise).sqrt()) / gravity;
    // Its longest flight is two seconds at the duck's full pace.
    if !flight.is_finite() || flight > 2.0 / capabilities.pace(radius) {
        return Err(Rejection::Range);
    }
    // The duck jumps on the tick it would reach the takeoff, so it can take
    // off a tick's travel early. Even then it lands half a radius inside.
    let near = if direction > 0.0 { left } else { right };
    let cruise = ((near - takeoff.x) * direction + radius * 0.5) / (flight - DT);
    if cruise > capabilities.speed * SPRINT * 0.95 {
        return Err(Rejection::Range);
    }
    let landing_x = takeoff.x + direction * cruise * flight;
    // Room to stop after landing, and to reach the cruise before the takeoff.
    let stop = cruise * cruise / (2.0 * capabilities.acceleration * 0.65)
        + cruise * DT * 3.0
        + radius * 0.5;
    let (far, back) = if direction > 0.0 {
        (right, from_left)
    } else {
        (left, from_right)
    };
    if (far - landing_x) * direction < stop
        || (takeoff.x - back) * direction < run_up(cruise, radius, capabilities)
    {
        return Err(Rejection::Narrow);
    }
    let plan = Plan {
        source,
        target,
        takeoff,
        landing: Vec2::new(landing_x, to.height),
        flight,
        cruise,
        running: true,
        edge: true,
        climb: false,
        drop: false,
        walk: false,
        cut_time: None,
        next_target: None,
    };
    if clear_arc(course, plan, radius, capabilities) {
        Ok(plan)
    } else {
        Err(Rejection::Obstructed)
    }
}

/// A jump that catches the near edge of a step too high to jump onto, to
/// climb it. The duck jumps from a standstill and stops 1.3 radii short of
/// the edge while its middle is within 1.7 radii below the top, inside the
/// ledge's reach, so it catches the edge before it can touch the wall.
pub fn climb(
    course: &Course,
    source: usize,
    target: usize,
    radius: f32,
    capabilities: Capabilities,
) -> Result<Plan, Rejection> {
    let (from, to, direction) = link(course, source, target, radius, capabilities)?;
    let rise = to.height - from.height;
    // A jump whose top clears the edge by a radius lands instead of
    // catching; keep a quarter radius more between the two.
    if rise < capabilities.height + radius * 0.25 {
        return Err(Rejection::Range);
    }
    let (left, right) = from.inside(radius).ok_or(Rejection::Narrow)?;
    to.inside(radius).ok_or(Rejection::Narrow)?;
    let gravity = 8.0 * capabilities.height / capabilities.flight.powi(2);
    let launch = 4.0 * capabilities.height / capabilities.flight;
    // The feet's height when the middle is 1.7 radii below the top.
    let lift = rise - radius * 2.7;
    let discriminant = launch * launch - 2.0 * gravity * lift;
    if discriminant <= 0.0 {
        return Err(Rejection::High);
    }
    let early = (launch - discriminant.sqrt()) / gravity;
    let late = (launch + discriminant.sqrt()) / gravity;
    // Its reach is open for at least 0.15 s at the duck's full pace.
    if late - early < 0.15 / capabilities.pace(radius) {
        return Err(Rejection::High);
    }
    let edge = if direction > 0.0 { to.start } else { to.end };
    let hang_x = edge - direction * radius * 1.3;
    let (near, back) = if direction > 0.0 {
        (right, left)
    } else {
        (left, right)
    };
    let distance = ((hang_x - near) * direction).max(radius * 2.0);
    if (hang_x - direction * distance - back) * direction < 0.0 {
        return Err(Rejection::Narrow);
    }
    let acceleration = capabilities.acceleration * 0.85;
    let mut rejection = Rejection::Range;
    // Arrive early in the reach, unless a wider gap needs the time.
    for share in [0.4, 0.55, 0.7] {
        let arrive = early + (late - early) * share;
        let discriminant = arrive * arrive - 4.0 * distance / acceleration;
        if discriminant < 0.0 {
            continue;
        }
        let cruise = acceleration * 0.5 * (arrive - discriminant.sqrt());
        if cruise > capabilities.speed * 0.9 {
            continue;
        }
        let plan = Plan {
            source,
            target,
            takeoff: Vec2::new(hang_x - direction * distance, from.height),
            landing: Vec2::new(hang_x, to.height),
            flight: arrive,
            cruise,
            running: false,
            edge: false,
            climb: true,
            drop: false,
            walk: false,
            cut_time: None,
            next_target: None,
        };
        if clear_arc(course, plan, radius, capabilities) {
            return Ok(plan);
        }
        rejection = Rejection::Obstructed;
    }
    Err(rejection)
}

impl Course {
    #[cfg(test)]
    pub fn generated(width: f32, radius: f32, seed: u64) -> Self {
        Self::generate_with_budget(width, radius, seed, 16)
    }

    #[cfg(test)]
    pub fn generate_with_budget(width: f32, radius: f32, seed: u64, budget: u32) -> Self {
        Self::pattern_with_budget(
            width,
            radius,
            seed,
            ClockDuckCoursePattern::Platforms,
            budget,
        )
    }

    #[cfg(test)]
    pub fn varied(
        width: f32,
        radius: f32,
        seed: u64,
        pattern: Option<ClockDuckCoursePattern>,
    ) -> Self {
        Self::varied_for_layout(
            crate::layout::Layout::new(800.0 / 480.0),
            width,
            radius,
            seed,
            pattern,
            None,
        )
    }

    pub(crate) fn varied_for_layout(
        layout: crate::layout::Layout,
        width: f32,
        radius: f32,
        seed: u64,
        pattern: Option<ClockDuckCoursePattern>,
        display: Option<crate::digits::DisplaySnapshot>,
    ) -> Self {
        let mut selector = StdRng::seed_from_u64(seed ^ 0x434f_5552_5345_5459);
        let pattern = pattern.unwrap_or_else(|| {
            [
                ClockDuckCoursePattern::Platforms,
                ClockDuckCoursePattern::Terraces,
                ClockDuckCoursePattern::TwoJump,
                ClockDuckCoursePattern::Shortcut,
                ClockDuckCoursePattern::Parkour,
            ][selector.random_range(0..5)]
        });
        if pattern == ClockDuckCoursePattern::Digits {
            return courses_2d::generate_digits(layout, width, radius, seed, display, 16);
        }
        Self::pattern_with_budget(width, radius, seed, pattern, 16)
    }

    fn pattern_with_budget(
        width: f32,
        radius: f32,
        seed: u64,
        pattern: ClockDuckCoursePattern,
        budget: u32,
    ) -> Self {
        if pattern.is_2d() {
            return courses_2d::generate(width, radius, seed, pattern, budget);
        }
        let mut rng = StdRng::seed_from_u64(seed ^ 0x504c_4154_464f_524d);
        // Generate against a smaller capability envelope than the tuned duck.
        // The runtime planner still has to measure its own actual capabilities.
        let conservative = if pattern == ClockDuckCoursePattern::Parkour {
            // A duck measures a jump 4.455 radii high and 52 ticks long at
            // its full pace, at every aspect. Parkour's long gaps and towers
            // need most of it.
            Capabilities {
                height: radius * 4.3,
                flight: 0.85,
                speed: width / 5.0,
                acceleration: width / 5.0 * 6.0,
            }
        } else {
            Capabilities {
                height: radius * 4.0,
                flight: 0.80,
                speed: width / 5.0,
                acceleration: width / 5.0 * 6.0,
            }
        };
        for attempt in 1..=budget.min(16) {
            let surfaces = if pattern == ClockDuckCoursePattern::Parkour {
                parkour(width, radius, &mut rng)
            } else if pattern == ClockDuckCoursePattern::Platforms {
                let count = rng.random_range(2..=3);
                let mut surfaces = Vec::with_capacity(MAX_SURFACES);
                surfaces.push(Surface::column(-radius * 8.0, width * 0.25, 0.0));
                let slot = width * 0.5 / count as f32;
                for i in 0..count {
                    let center = width * 0.25
                        + slot * (i as f32 + 0.5)
                        + rng.random_range(-0.04..0.04) * slot;
                    let half_width = slot * rng.random_range(0.29..0.37);
                    surfaces.push(Surface::column(
                        center - half_width,
                        center + half_width,
                        radius * rng.random_range(0.7..2.6),
                    ));
                }
                surfaces.push(Surface::column(width * 0.75, width + radius * 8.0, 0.0));
                surfaces
            } else {
                let mut surfaces = Self::authored(width, radius, pattern).surfaces;
                // Keep recognizable routes; vary raised surfaces without changing
                // the authored runway/landing widths. Every result is revalidated.
                for surface in &mut surfaces {
                    surface.height *= rng.random_range(0.9..1.1);
                }
                surfaces
            };
            let course = Self {
                surfaces,
                pattern,
                attempts: attempt,
                fallback: false,
                portals: None,
                waypoints: Vec::new(),
            };
            // The far runway is at least a fifth of the course, as in the
            // other patterns.
            let runway = course.surfaces.last().unwrap().start <= width * 0.8;
            if runway && course.valid_routes(radius, conservative) {
                return course;
            }
        }
        let mut course = Self::fixed(width, radius, 0);
        course.attempts = budget.min(16);
        course.fallback = true;
        course
    }

    pub fn authored(width: f32, radius: f32, pattern: ClockDuckCoursePattern) -> Self {
        if pattern.is_2d() {
            return courses_2d::authored_2d(width, radius, pattern);
        }
        let spans: &[(f32, f32, f32)] = match pattern {
            ClockDuckCoursePattern::TwoJump => {
                &[(0.0, 0.30, 0.0), (0.33, 0.42, 1.0), (0.45, 1.0, 0.0)]
            }
            ClockDuckCoursePattern::Shortcut => &[
                (0.0, 0.24, 0.0),
                (0.255, 0.315, 0.45),
                (0.33, 0.64, 0.0),
                (0.70, 1.0, 0.0),
            ],
            ClockDuckCoursePattern::Terraces => &[
                (0.0, 0.25, 0.0),
                (0.28, 0.42, 0.9),
                (0.45, 0.59, 2.0),
                (0.62, 0.76, 1.0),
                (0.79, 1.0, 0.0),
            ],
            // A long gap, then a tower.
            ClockDuckCoursePattern::Parkour => &[
                (0.0, 0.26, 0.0),
                (0.46, 0.62, 0.5),
                (0.64, 0.72, 6.5),
                (0.72, 1.0, 0.0),
            ],
            ClockDuckCoursePattern::Platforms => return Self::fixed(width, radius, 0),
            _ => unreachable!("2D patterns handled above"),
        };
        let mut surfaces: Vec<_> = spans
            .iter()
            .map(|&(start, end, height)| {
                Surface::column(start * width, end * width, height * radius)
            })
            .collect();
        surfaces.first_mut().unwrap().start = -radius * 8.0;
        surfaces.last_mut().unwrap().end = width + radius * 8.0;
        Self {
            surfaces,
            pattern,
            attempts: 0,
            fallback: false,
            portals: None,
            waypoints: Vec::new(),
        }
    }

    pub fn valid_routes(&self, radius: f32, capabilities: Capabilities) -> bool {
        if self.portals.is_some() {
            let max_x = self.surfaces.iter().map(|s| s.end).fold(0.0_f32, f32::max);
            return courses_2d::validate_2d(self, max_x, radius, capabilities);
        }
        if !(2..=MAX_SURFACES).contains(&self.surfaces.len())
            || self.surfaces.iter().any(|s| {
                !s.start.is_finite()
                    || !s.end.is_finite()
                    || !s.height.is_finite()
                    || s.height < 0.0
                    || s.start >= s.end
            })
            || self
                .surfaces
                .windows(2)
                .any(|pair| pair[0].end > pair[1].start)
        {
            return false;
        }
        // Only parkour's challenges need a jump from the edge or a climb.
        let parkour = self.pattern == ClockDuckCoursePattern::Parkour;
        let reachable = |source, target| {
            plan(self, source, target, radius, capabilities).is_ok()
                || (parkour
                    && (edge_jump(self, source, target, radius, capabilities).is_ok()
                        || climb(self, source, target, radius, capabilities).is_ok()))
        };
        (0..self.surfaces.len() - 1).all(|i| reachable(i, i + 1) && reachable(i + 1, i))
    }

    /// Fixed regression fixtures: single platform, ascending steps, and gap.
    pub fn fixed(width: f32, radius: f32, fixture: usize) -> Self {
        let surfaces = match fixture {
            0 => vec![
                Surface::column(-radius * 8.0, width * 0.35, 0.0),
                Surface::column(width * 0.39, width * 0.61, radius * 1.3),
                Surface::column(width * 0.65, width + radius * 8.0, 0.0),
            ],
            1 => vec![
                Surface::column(-radius * 8.0, width * 0.25, 0.0),
                Surface::column(width * 0.28, width * 0.42, radius * 0.9),
                Surface::column(width * 0.45, width * 0.59, radius * 2.0),
                Surface::column(width * 0.62, width * 0.76, radius * 1.0),
                Surface::column(width * 0.79, width + radius * 8.0, 0.0),
            ],
            _ => vec![
                Surface::column(-radius * 8.0, width * 0.46, 0.0),
                Surface::column(width * 0.54, width + radius * 8.0, 0.0),
            ],
        };
        Self {
            surfaces,
            pattern: ClockDuckCoursePattern::Platforms,
            attempts: 0,
            fallback: false,
            portals: None,
            waypoints: Vec::new(),
        }
    }
}

#[derive(Clone, Copy)]
enum Challenge {
    /// A gap too wide to clear without running.
    Long,
    /// A step too high to jump onto, which takes a catch and a climb, and a
    /// drop as deep on its far side.
    Tower,
    /// A raised platform that a walking jump reaches.
    Hop,
}

/// Two challenges, at least one of them a long gap or a tower, between level
/// runways at the floor. Each challenge ends on a rest platform before the
/// next. The bands sit inside what a person's duck does reliably, measured in
/// the duck's own physics on a course a hundred radii wide: a running jump
/// clears 24 radii from a standstill 11 radii back, a walking jump 16, and a
/// duck catches and climbs a step 5.5 to 6.5 radii high from a gap of up to 6.
/// Gaps scale with the course, as speed does, and heights with the duck.
fn parkour(width: f32, radius: f32, rng: &mut StdRng) -> Vec<Surface> {
    use Challenge::*;
    const TEMPLATES: [[Challenge; 2]; 7] = [
        [Long, Tower],
        [Tower, Long],
        [Tower, Tower],
        [Long, Hop],
        [Hop, Long],
        [Tower, Hop],
        [Hop, Tower],
    ];
    let template = TEMPLATES[rng.random_range(0..TEMPLATES.len())];
    let mut surfaces = Vec::with_capacity(MAX_SURFACES);
    surfaces.push(Surface::column(
        -radius * 8.0,
        width * rng.random_range(0.24..0.27),
        0.0,
    ));
    // A climb's gap is often none, so the tower rises from the platform.
    let climb_gap = |rng: &mut StdRng| {
        if rng.random_bool(0.3) {
            0.0
        } else {
            radius * rng.random_range(0.5..6.0)
        }
    };
    for (index, challenge) in template.into_iter().enumerate() {
        let from = *surfaces.last().unwrap();
        let last = index + 1 == template.len();
        let height = if last {
            0.0
        } else {
            radius * rng.random_range(0.0..0.6)
        };
        let start = match challenge {
            Long => from.end + width * rng.random_range(0.19..0.21),
            Tower => {
                // Both climbs, up from either side, are 5.5 to 6.5 radii.
                let top = (from.height.max(height) + radius * rng.random_range(5.5..6.5))
                    .min(from.height.min(height) + radius * 6.5);
                let start = from.end + climb_gap(rng);
                let end = start + radius * rng.random_range(6.0..10.0);
                surfaces.push(Surface::column(start, end, top));
                end + climb_gap(rng)
            }
            Hop => {
                let start = from.end + width * rng.random_range(0.04..0.06);
                let end = start + width * rng.random_range(0.08..0.12);
                surfaces.push(Surface::column(
                    start,
                    end,
                    radius * rng.random_range(0.7..2.6),
                ));
                end + width * rng.random_range(0.04..0.06)
            }
        };
        let end = if last {
            width + radius * 8.0
        } else {
            start + width * rng.random_range(0.12..0.16)
        };
        surfaces.push(Surface::column(start, end, height));
    }
    surfaces
}
