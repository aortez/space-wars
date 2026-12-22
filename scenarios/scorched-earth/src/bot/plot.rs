//! Plotted aim. Before each shot, the tank traces one shell for each whole
//! degree of elevation through the current world, flying it as a fired shell
//! flies, and fires the middle of the widest band of arcs that reach the
//! target. An opening between obstacles shows up as such a band.
use super::*;
use crate::duel::{flight_end, shell_step, struck};

/// The flattest and steepest arcs traced, in degrees. One arc per degree finds
/// an opening a few degrees wide.
pub(super) const LOWEST_DEGREES: u16 = 10;
pub(super) const HIGHEST_DEGREES: u16 = 80;
/// Rays one tank may cast for its plot in a tick. A shell casts one ray a
/// tick, and a plot of every arc casts about 10,000, so a plot spreads over
/// about 20 ticks instead of stalling one.
pub(super) const CASTS_PER_TICK: u32 = 512;
/// Plotting starts this long before the next shot is due, three times what a
/// plot usually takes.
pub(super) const LEAD_TICKS: u64 = 60;
/// A trace ends this long after its arc should have passed the target.
const OVERRUN_TICKS: u32 = 30;
/// A traced burst this close to the target's center reaches the target.
const REACH: f32 = 1.5;
/// A plot that found nothing it could fire is redone this much later.
const RETRY_TICKS: u64 = 60;
/// A plot begins again if the hull's velocity at the barrel pivot changes by
/// more than this, in duel units per second.
const PIVOT_VELOCITY_MARGIN: f32 = 0.5;

/// One traced arc: its elevation and power, and where its shell stopped.
#[derive(Debug, Clone, Copy, Serialize)]
pub(crate) struct TracedArc {
    pub elevation: f32,
    pub power: f32,
    pub end: Vec2,
    pub termination: &'static str,
    /// How far from the target's center the shell burst. A hit on the target
    /// is zero. A shell that leaves, expires, passes the target or hits its own
    /// tank bursts nowhere useful and has none.
    pub miss: Option<f32>,
    /// Simulated ticks flown until the arc stopped (including the impact tick).
    pub ticks: u32,
}

impl TracedArc {
    pub fn reaches(self) -> bool {
        self.miss.is_some_and(|miss| miss <= REACH)
    }
}

/// A shell part way through its trace.
#[derive(Debug, Clone, Copy)]
struct Trace {
    elevation: f32,
    power: f32,
    position: Vec2,
    velocity: Vec2,
    age: u32,
    /// The age at which the arc is well past the target.
    limit: u32,
}

/// The tank's pose when its plot began. Every arc launches from it, carried
/// by the hull's velocity at its center of mass, `center`, and its spin.
#[derive(Debug, Clone, Copy, Serialize)]
struct Pose {
    position: Vec2,
    angle: f32,
    velocity: Vec2,
    spin: f32,
    center: Vec2,
}

impl Pose {
    /// `player`'s tank as it stands now.
    fn of(state: &Duel, physics: &PhysicsWorld, player: usize) -> Option<Self> {
        let body = state.tanks[player].body;
        let motion = state.motion(physics, body)?;
        let carriage = state.carriage(physics, body)?;
        Some(Self {
            position: motion.position,
            angle: motion.angle,
            velocity: carriage.velocity,
            spin: carriage.spin,
            center: carriage.center,
        })
    }

    /// How the hull carries the barrel.
    fn carriage(self) -> Carriage {
        Carriage {
            center: self.center,
            velocity: self.velocity,
            spin: self.spin,
        }
    }

    /// The velocity the hull carries the barrel's pivot at, spin included.
    fn pivot_velocity(self) -> Vec2 {
        let pivot = self.position + Vec2::Y.rotate_radians(self.angle) * cannon::PIVOT_HEIGHT;
        self.carriage().velocity_at(pivot)
    }
}

#[derive(Clone, Serialize)]
pub(crate) struct Plot {
    shooter: Pose,
    target: Vec2,
    facing: f32,
    pub started: u64,
    pub finished: Option<u64>,
    /// Rays cast so far, barrels included.
    pub casts: u32,
    /// How many traced arcs reach the target.
    pub reaching: u16,
    pub chosen: Option<TracedArc>,
    /// Set once the chosen arc is fired. The next shot gets a new plot.
    pub fired: bool,
    /// Which quarter of the widest reaching band to select: `None` picks the
    /// midpoint; `Some(false)` / `Some(true)` pick the lower / upper quarter to
    /// clear a contested arc after a midair round collision.
    #[serde(skip)]
    band_bias: Option<bool>,
    /// The next elevation to launch, in degrees.
    #[serde(skip)]
    next: u16,
    #[serde(skip)]
    trace: Option<Trace>,
    /// Every arc traced so far, from the flattest.
    #[serde(skip)]
    pub arcs: Vec<TracedArc>,
}

impl Plot {
    fn new(state: &Duel, physics: &PhysicsWorld, player: usize) -> Self {
        let target = state
            .motion(physics, state.tanks[1 - player].body)
            .unwrap()
            .position;
        Self::at(state, physics, player, target)
    }

    /// A plot from `player`'s tank as it stands at `target`, in the duel's
    /// units.
    pub(crate) fn at(state: &Duel, physics: &PhysicsWorld, player: usize, target: Vec2) -> Self {
        let shooter = Pose::of(state, physics, player).unwrap();
        Self {
            shooter,
            target,
            facing: (target.x - shooter.position.x).signum(),
            started: state.tick,
            finished: None,
            casts: 0,
            reaching: 0,
            chosen: None,
            fired: false,
            band_bias: None,
            next: LOWEST_DEGREES,
            trace: None,
            arcs: Vec::with_capacity(usize::from(HIGHEST_DEGREES - LOWEST_DEGREES + 1)),
        }
    }

    /// Whether the tank has moved off the plot's pose, or the hull velocity at
    /// the barrel pivot has shifted enough to change the traced arcs.
    fn moved(&self, state: &Duel, physics: &PhysicsWorld, player: usize) -> bool {
        let now = Pose::of(state, physics, player).unwrap();
        now.position.distance_to(self.shooter.position) > 1.0
            || (now.angle - self.shooter.angle).abs() > 8.0_f32.to_radians()
            || now
                .pivot_velocity()
                .distance_to(self.shooter.pivot_velocity())
                > PIVOT_VELOCITY_MARGIN
    }

    /// Traces arcs until this tick's rays are spent or every arc is traced.
    pub(crate) fn advance(&mut self, state: &Duel, physics: &PhysicsWorld, player: usize) {
        let entities = state.tanks.map(|tank| tank.body.entity);
        let mut casts = 0;
        while casts < CASTS_PER_TICK {
            let Some(trace) = &mut self.trace else {
                if self.next > HIGHEST_DEGREES {
                    self.finish(state.tick);
                    break;
                }
                let elevation = f32::from(self.next).to_radians();
                self.next += 1;
                match self.launch(state, physics, player, elevation, &mut casts) {
                    Ok(trace) => self.trace = Some(trace),
                    Err(termination) => self.arcs.push(TracedArc {
                        elevation,
                        power: 0.0,
                        end: self.shooter.position,
                        termination,
                        miss: None,
                        ticks: 0,
                    }),
                }
                continue;
            };
            casts += 1;
            let (next_velocity, movement, hit) = shell_step(
                physics,
                &state.placement,
                entities[player],
                trace.position,
                trace.velocity,
                trace.age,
            );
            let end = if let Some(hit) = hit {
                Some((
                    state.placement.point_from_world(hit.point),
                    struck(entities, player, hit.collider),
                    trace.age + 1,
                ))
            } else {
                trace.position += movement;
                trace.velocity = next_velocity;
                trace.age += 1;
                flight_end(&state.placement, trace.position, trace.age)
                    .or((trace.age >= trace.limit).then_some("passed"))
                    .map(|termination| (trace.position, termination, trace.age))
            };
            if let Some((end, termination, ticks)) = end {
                let miss = match termination {
                    "opponent" => Some(0.0),
                    "terrain" => Some(end.distance_to(self.target)),
                    _ => None,
                };
                self.arcs.push(TracedArc {
                    elevation: trace.elevation,
                    power: trace.power,
                    end,
                    termination,
                    miss,
                    ticks,
                });
                self.trace = None;
            }
        }
        self.casts += casts;
    }

    /// The shell this plot fires at `elevation`, as `Duel::fire` would launch
    /// it, unless the barrel is blocked or no power reaches the target.
    fn launch(
        &self,
        state: &Duel,
        physics: &PhysicsWorld,
        player: usize,
        elevation: f32,
        casts: &mut u32,
    ) -> Result<Trace, &'static str> {
        let (barrel_geom, direction) = barrel(self.shooter, self.facing, elevation);
        let Barrel { pivot, muzzle } = barrel_geom;
        let carried = self.shooter.carriage().velocity_at(pivot);
        let max_power = state.placement.max_power();
        let power = firing_power(muzzle, direction, carried, self.target, max_power)
            .ok_or("unreachable")?
            .clamp(cannon::MIN_POWER, max_power);
        *casts += 1;
        // Share the exact radius-aware barrel sweep with `Duel::launch` so
        // off-axis obstacles and obstructed pivots agree between plot and fire.
        if state
            .barrel_sweep(physics, state.tanks[player].body.entity, barrel_geom)
            .is_some()
        {
            return Err("blocked barrel");
        }
        let velocity = cannon::launch_velocity(direction, power, pivot, self.shooter.carriage());
        // Horizontal speed is constant, so the arc reaches the target's X then.
        let ticks = ((self.target.x - muzzle.x) / velocity.x / DT).ceil();
        let limit = if ticks.is_finite() && ticks > 0.0 {
            (ticks as u32).saturating_add(OVERRUN_TICKS)
        } else {
            SHELL_LIFETIME_TICKS
        };
        Ok(Trace {
            elevation,
            power,
            position: muzzle,
            velocity,
            age: 0,
            limit,
        })
    }

    fn finish(&mut self, tick: u64) {
        self.finished = Some(tick);
        self.reaching = self.arcs.iter().filter(|arc| arc.reaches()).count() as u16;
        self.chosen = choose(&self.arcs, self.band_bias);
    }

    /// The chosen arc, once every arc is traced, if it reaches the target.
    fn reaching(&self) -> Option<TracedArc> {
        self.finished?;
        self.chosen.filter(|arc| arc.reaches())
    }

    /// The direction the reaching arc leaves the barrel in.
    pub(crate) fn direction(&self) -> Option<Vec2> {
        let arc = self.reaching()?;
        Some(barrel(self.shooter, self.facing, arc.elevation).1)
    }

    /// How long the reaching arc's shell flies until it bursts, in ticks.
    pub(crate) fn flight_ticks(&self) -> Option<u32> {
        Some(self.reaching()?.ticks)
    }

    pub fn mode(&self) -> &'static str {
        match (self.finished, self.chosen) {
            _ if self.fired => "waiting to plot",
            (None, _) => "plotting",
            (Some(_), Some(arc)) if arc.reaches() => "plotted hit",
            (Some(_), Some(_)) => "plotted near miss",
            (Some(_), None) => "no plotted shot",
        }
    }
}

/// The barrel at `elevation` from `pose`, as `Duel::barrel` places it, and the
/// direction it points.
fn barrel(pose: Pose, facing: f32, elevation: f32) -> (Barrel, Vec2) {
    let direction = cannon::direction(elevation, facing, Vec2::Y);
    (Barrel::new(pose.position, pose.angle, direction), direction)
}

/// The launch speed along `direction` whose arc from `muzzle` passes through
/// `target` under symplectic Euler integration (`v' = v - g DT`, `p' = p + v' DT`),
/// matching how carried cannon rounds fly in Rapier. The `velocity` the hull
/// carries the barrel's pivot at carries the shell too, as it does in `fire`.
/// From a still hull there is none when the barrel points below the target, or
/// away from it. A hull that lifts the shell can let two positive speeds reach
/// a target above the barrel; when only one lies within
/// `cannon::MIN_POWER..=max_power`, this answers that speed. When both do, it
/// prefers the shorter flight; when neither does, it answers the one closest to
/// the cannon's limits.
pub(crate) fn firing_power(
    muzzle: Vec2,
    direction: Vec2,
    velocity: Vec2,
    target: Vec2,
    max_power: f32,
) -> Option<f32> {
    let cross = |a: Vec2, b: Vec2| a.x * b.y - a.y * b.x;
    let offset = target - muzzle;
    // Symplectic Euler advances the shell to `muzzle + (power * direction + effective) t - (0, g t² / 2)`
    // after `t = N DT` seconds, where `effective = velocity - (0, g DT / 2)`.
    let effective = velocity - Vec2::new(0.0, 0.5 * GRAVITY * DT);
    let a = 0.5 * GRAVITY * direction.x;
    let b = -cross(direction, effective);
    let c = cross(direction, offset);
    let discriminant = b * b - 4.0 * a * c;
    if a.abs() < 1e-6 || discriminant < 0.0 {
        return None;
    }
    let root = discriminant.sqrt();
    let mut times = [(-b - root) / (2.0 * a), (-b + root) / (2.0 * a)];
    times.sort_by(f32::total_cmp);
    let in_range = |power: f32| (cannon::MIN_POWER..=max_power).contains(&power);
    let mut powers = times.into_iter().filter(|t| *t > 0.0).filter_map(|t| {
        let along = offset - effective * t + Vec2::new(0.0, 0.5 * GRAVITY * t * t);
        let power = along.dot(direction) / t;
        (power > 0.0).then_some(power)
    });
    let first = powers.next()?;
    match powers.next() {
        Some(second) if !in_range(first) => {
            if in_range(second)
                || (second - second.clamp(cannon::MIN_POWER, max_power)).abs()
                    < (first - first.clamp(cannon::MIN_POWER, max_power)).abs()
            {
                Some(second)
            } else {
                Some(first)
            }
        }
        _ => Some(first),
    }
}

/// The middle of the widest band of neighboring arcs that reach the target,
/// which leaves the shot the most room on either side. When `band_bias` is set
/// (after a midair round collision), picks the lower (`false`) or upper (`true`)
/// quarter of that band so opposing plotters separate their arcs vertically.
/// With no such band, the arc that bursts nearest the target.
fn choose(arcs: &[TracedArc], band_bias: Option<bool>) -> Option<TracedArc> {
    let mut widest: Option<std::ops::Range<usize>> = None;
    let mut start = 0;
    for (index, arc) in arcs.iter().enumerate() {
        if !arc.reaches() {
            start = index + 1;
        } else if widest
            .as_ref()
            .is_none_or(|band| index + 1 - start > band.len())
        {
            widest = Some(start..index + 1);
        }
    }
    if let Some(band) = widest {
        let span = band.len() - 1;
        let offset = match band_bias {
            None => span / 2,
            Some(false) => span / 4,
            Some(true) => (span * 3) / 4,
        };
        return Some(arcs[band.start + offset]);
    }
    arcs.iter()
        .filter(|arc| arc.miss.is_some())
        .min_by(|a, b| a.miss.unwrap().total_cmp(&b.miss.unwrap()))
        .copied()
}

impl Bot {
    /// Advances the plot for this tank's next shot. A plot begins a little
    /// before the shot is due, once the last shell has landed, any dodge is
    /// over, and (when driving) the hull has settled, and begins again
    /// whenever the tank moves off its pose or its pivot velocity shifts.
    fn advance_plot(&mut self, state: &Duel, physics: &PhysicsWorld, player: usize) {
        if self.pending.is_some()
            || self.dodging()
            || state.tick + LEAD_TICKS < state.tanks[player].next_shot
        {
            return;
        }
        let redo = self.plot.as_ref().is_none_or(|plot| {
            plot.fired
                || plot.moved(state, physics, player)
                || plot
                    .finished
                    .is_some_and(|tick| plot.chosen.is_none() && state.tick >= tick + RETRY_TICKS)
        });
        if redo {
            if state.config.cpu_driving && !state.hull_settled(physics, player) {
                if self.plot.as_ref().is_some_and(|plot| !plot.fired) {
                    self.plot = None;
                }
                if self.relocation.is_none() && state.tick >= self.hold_until {
                    self.mode = "waiting to plot";
                }
                return;
            }
            let mut plot = Plot::new(state, physics, player);
            if self
                .last_shot
                .is_some_and(|shot| shot.termination == "shell")
                && self.last_interception_cpu
            {
                plot.band_bias = Some(player == 0);
            }
            self.plot = Some(plot);
        }
        let plot = self.plot.as_mut().unwrap();
        if plot.finished.is_none() {
            plot.advance(state, physics, player);
        }
        if self.relocation.is_none() && state.tick >= self.hold_until {
            self.mode = plot.mode();
        }
    }

    /// The arc a finished plot chose for the next shot.
    pub(super) fn plotted_arc(&self) -> Option<TracedArc> {
        self.plot
            .as_ref()
            .filter(|plot| plot.finished.is_some() && !plot.fired)
            .and_then(|plot| plot.chosen)
    }

    /// Whether the last finished plot found an arc that reaches the target.
    pub(super) fn plotted_hit(&self) -> bool {
        self.plot
            .as_ref()
            .and_then(|plot| plot.chosen)
            .is_some_and(TracedArc::reaches)
    }
}

impl Duel {
    pub(crate) fn advance_plot(&mut self, physics: &PhysicsWorld, player: usize) {
        if self.config.cpu_policy[player] != CpuPolicy::Plotted
            || !self.calibrated_cpu(player)
            || !self.is_cpu_controlled(player)
        {
            return;
        }
        let mut bot = std::mem::take(&mut self.bots[player]);
        bot.advance_plot(self, physics, player);
        self.bots[player] = bot;
    }

    /// Points the barrel along the plotted arc. Its power reaches where the
    /// target is now, from the barrel as the hull carries it now, which is the
    /// plotted power unless either tank has moved.
    pub(super) fn aim_plotted(&mut self, physics: &PhysicsWorld, player: usize) {
        let arc = self.bots[player]
            .plotted_arc()
            .expect("a plotted tank fires only a plotted arc");
        let facing = self.bots[player].plot.as_ref().unwrap().facing;
        let target = self
            .motion(physics, self.tanks[1 - player].body)
            .unwrap()
            .position;
        let pose = Pose::of(self, physics, player).unwrap();
        let (Barrel { pivot, muzzle }, direction) = barrel(pose, facing, arc.elevation);
        let tank = &mut self.tanks[player];
        tank.facing = facing;
        tank.elevation = arc.elevation;
        let max_power = self.placement.max_power();
        tank.speed = firing_power(
            muzzle,
            direction,
            pose.carriage().velocity_at(pivot),
            target,
            max_power,
        )
        .map_or(arc.power, |power| power.clamp(cannon::MIN_POWER, max_power));
    }
}

impl Duel {
    /// Fires one shell from `player`'s tank along `plot`'s reaching arc, as a
    /// host's own choreography may once the duel is over: the barrel turns
    /// onto the arc, and the shell leaves at the power that reaches the
    /// plot's target from where the tank stands now. The CPUs record nothing
    /// of it. Answers the shell's id, or none without a reaching arc, with
    /// the tank retired, or with too many shells in flight.
    pub(crate) fn fire_plot(
        &mut self,
        physics: &mut PhysicsWorld,
        player: usize,
        plot: &Plot,
    ) -> Option<u64> {
        let arc = plot.reaching()?;
        if self.retired[player].is_some()
            || cannon::room(self.shells_of(player), self.shells.len()).is_err()
        {
            return None;
        }
        let pose = Pose::of(self, physics, player)?;
        let (Barrel { pivot, muzzle }, direction) = barrel(pose, plot.facing, arc.elevation);
        let carried = pose.carriage().velocity_at(pivot);
        let max_power = self.placement.max_power();
        let speed = firing_power(muzzle, direction, carried, plot.target, max_power)
            .map_or(arc.power, |power| power.clamp(cannon::MIN_POWER, max_power));
        let tank = &mut self.tanks[player];
        tank.facing = plot.facing;
        tank.elevation = arc.elevation;
        tank.speed = speed;
        Some(self.launch(physics, player, false))
    }
}

#[cfg(test)]
mod tests;
