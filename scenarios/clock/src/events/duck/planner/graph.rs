//! Shared 2D platform reachability graph and exact continuous geodesic routing.
//!
//! One directed graph over a course's walkable surfaces serves three callers:
//! 1. Procedural 2D course generation (solvability validation).
//! 2. The scripted duck's 2D multi-tier navigation controller.
//! 3. Evolutionary geodesic progress scoring (so walking away from `goal.x`
//!    around an overhang toward an opening strictly improves progress).

use std::cmp::Ordering;
use std::collections::{BinaryHeap, VecDeque};

use engine_core::Vec2;

use super::{Capabilities, Course, Plan, SPRINT, Surface};
use crate::events::duck::DT;
use crate::events::duck::controller::{AIR_PUSH, PUSH_RESPONSE};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveKind {
    Walk,
    Drop,
    Jump,
    EdgeJump,
    Climb,
}

impl MoveKind {
    /// Small tie-break cost in duck radii so shortest paths prefer simpler,
    /// faster moves when two routes have similar physical length.
    fn penalty_radii(self) -> f32 {
        match self {
            Self::Walk => 0.0,
            Self::Drop => 0.5,
            Self::Jump => 1.0,
            Self::EdgeJump => 2.0,
            Self::Climb => 3.0,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Edge {
    pub from: usize,
    pub to: usize,
    pub kind: MoveKind,
    pub plan: Plan,
    /// Traversal cost in meters (arc span plus small move-kind penalty).
    pub cost: f32,
}

#[derive(Debug, Clone)]
pub struct Graph {
    pub surface_count: usize,
    pub edges: Vec<Edge>,
    pub outgoing: Vec<Vec<usize>>,
}

/// Precomputed shortest remaining geodesic distance from every graph edge
/// takeoff to a specific `(target_surface, target_x)`.
#[derive(Debug, Clone)]
pub struct RouteField {
    pub target_surface: usize,
    pub target_x: f32,
    edge_cost_to_goal: Vec<f32>,
    edge_hops_to_goal: Vec<u32>,
    surface_hops_to_goal: Vec<u32>,
}

#[derive(Debug, Clone, Copy)]
pub struct RouteStep {
    pub distance: f32,
    pub hops: u32,
    pub next_edge: Option<usize>,
}

/// True when the duck can walk horizontally on `surface` between `x1` and `x2`
/// without colliding with any other slab, wall, or low overhead ceiling.
pub fn walk_clear(course: &Course, surface: usize, x1: f32, x2: f32, radius: f32) -> bool {
    let Some(&s) = course.surfaces.get(surface) else {
        return false;
    };
    let lo = x1.min(x2) - radius * 0.92;
    let hi = x1.max(x2) + radius * 0.92;
    let foot_y = s.height + radius * 0.08;
    let head_y = s.height + radius * 2.15;
    course.surfaces.iter().enumerate().all(|(idx, other)| {
        if idx == surface {
            return true;
        }
        let overlaps_x = hi > other.start && lo < other.end;
        if !overlaps_x {
            return true;
        }
        let other_bot = other.bottom.unwrap_or(f32::NEG_INFINITY);
        head_y <= other_bot || foot_y >= other.height
    })
}

/// True when a standing duck or portal at `(surface, x)` has enough headroom
/// (`headroom_radii` radii above `surface.height`) clear of other slabs.
pub fn headroom_clear(
    course: &Course,
    surface: usize,
    x: f32,
    radius: f32,
    headroom_radii: f32,
) -> bool {
    let Some(&s) = course.surfaces.get(surface) else {
        return false;
    };
    let lo = x - radius * 1.1;
    let hi = x + radius * 1.1;
    let foot_y = s.height + radius * 0.08;
    let head_y = s.height + radius * headroom_radii;
    course.surfaces.iter().enumerate().all(|(idx, other)| {
        if idx == surface {
            return true;
        }
        let overlaps_x = hi > other.start && lo < other.end;
        if !overlaps_x {
            return true;
        }
        let other_bot = other.bottom.unwrap_or(f32::NEG_INFINITY);
        head_y <= other_bot || foot_y >= other.height
    })
}

/// True when pulling up onto `target`'s edge at `edge_x` (approaching in
/// direction `dir`) clears every other slab/ceiling during Rise -> Across -> Settle.
fn climb_headroom_clear(
    course: &Course,
    target: usize,
    edge_x: f32,
    dir: f32,
    radius: f32,
) -> bool {
    let to = course.surfaces[target];
    let hang_x = edge_x - dir * radius * 1.15;
    let land_x = edge_x + dir * radius * 1.65;
    let lo = hang_x.min(land_x) - radius * 1.05;
    let hi = hang_x.max(land_x) + radius * 1.05;
    let bot_y = to.height - radius * 1.1;
    let top_y = to.height + radius * 2.8;
    course.surfaces.iter().enumerate().all(|(idx, other)| {
        if idx == target {
            return true;
        }
        let overlaps_x = hi > other.start && lo < other.end;
        if !overlaps_x {
            return true;
        }
        let other_bot = other.bottom.unwrap_or(f32::NEG_INFINITY);
        top_y <= other_bot || bot_y >= other.height
    })
}

fn try_walk(
    course: &Course,
    from_idx: usize,
    to_idx: usize,
    dir: f32,
    radius: f32,
    capabilities: Capabilities,
) -> Option<Plan> {
    let from = course.surfaces[from_idx];
    let to = course.surfaces[to_idx];
    if (to.height - from.height).abs() > radius * 0.2 {
        return None;
    }
    let (from_left, from_right) = from.inside(radius)?;
    let (to_left, to_right) = to.inside(radius)?;
    let from_edge = if dir > 0.0 { from.end } else { from.start };
    let to_edge = if dir > 0.0 { to.start } else { to.end };
    let gap = (to_edge - from_edge) * dir;
    if !(-radius * 0.25..=radius * 0.55).contains(&gap) {
        return None;
    }
    let takeoff_x = if dir > 0.0 { from_right } else { from_left };
    let landing_x = if dir > 0.0 { to_left } else { to_right };
    if !walk_clear(course, from_idx, takeoff_x, from_edge, radius)
        || !walk_clear(course, to_idx, to_edge, landing_x, radius)
    {
        return None;
    }
    let span = (landing_x - takeoff_x).abs().max(radius * 0.5);
    let cruise = capabilities.speed * 0.75;
    Some(Plan {
        source: from_idx,
        target: to_idx,
        takeoff: Vec2::new(takeoff_x, from.height),
        landing: Vec2::new(landing_x, to.height),
        flight: (span / cruise).max(DT),
        cruise,
        running: true,
        edge: false,
        climb: false,
        drop: false,
        walk: true,
        cut_time: None,
        next_target: None,
    })
}

/// Player/brain `push_delta` ground response rate (1/s) at `capabilities`' pace.
pub(crate) fn ground_rate(radius: f32, capabilities: Capabilities) -> f32 {
    PUSH_RESPONSE * capabilities.pace(radius)
}

/// Player/brain `push_delta` airborne response rate (1/s) at `capabilities`' pace.
pub(crate) fn air_rate(radius: f32, capabilities: Capabilities) -> f32 {
    ground_rate(radius, capabilities) * AIR_PUSH
}

/// Horizontal displacement per unit constant airborne push target velocity `u`
/// from `v0 = 0` over time `t` under `push_delta`.
fn push_air_gain(rate: f32, t: f32) -> f32 {
    t - (1.0 - libm::expf(-rate * t)) / rate
}

/// Horizontal velocity at time `t` from `v0 = 0` under constant airborne push
/// target `u` in `push_delta`.
fn push_air_vel(rate: f32, u: f32, t: f32) -> f32 {
    u * (1.0 - libm::expf(-rate * t))
}

/// Exact ground distance needed under `push_delta` (pushing `Sprint(1.0)`) to
/// accelerate from `from_speed` up to `target_speed`.
pub(crate) fn push_accel_dist(
    from_speed: f32,
    target_speed: f32,
    radius: f32,
    capabilities: Capabilities,
) -> f32 {
    let v0 = from_speed.max(0.0);
    if v0 >= target_speed * 0.96 {
        return 0.0;
    }
    let g_rate = ground_rate(radius, capabilities);
    let max_push = capabilities.speed * SPRINT;
    let clamped_target = target_speed.min(max_push * 0.94);
    if v0 >= clamped_target {
        return 0.0;
    }
    let t = libm::logf((max_push - v0) / (max_push - clamped_target)) / g_rate;
    (max_push * t - (clamped_target - v0) / g_rate).max(0.0)
}

/// Conservative run-up distance needed to accelerate from rest to `cruise`
/// under `push_delta` using full sprint push (`SPRINT * speed`).
pub(crate) fn push_run_up(cruise: f32, radius: f32, capabilities: Capabilities) -> f32 {
    push_accel_dist(0.0, cruise, radius, capabilities) * 1.2 + cruise * DT * 2.0 + radius * 0.75
}

/// Conservative ground braking distance from speed `v` under `push_delta`
/// opposing push + floor friction.
fn push_stop_dist(v: f32, radius: f32, capabilities: Capabilities) -> f32 {
    let brake_acc = (ground_rate(radius, capabilities) * capabilities.speed * 0.85)
        .max(capabilities.acceleration * 0.65)
        .max(radius);
    v * v / (2.0 * brake_acc) + v * DT * 2.0 + radius * 0.35
}

/// Vertical displacement `y(t) - takeoff.y` for a jump launched at `launch`
/// under `gravity`, with optional early jump release at `cut_time` scaling
/// ascending speed by `JUMP_CUT_VELOCITY_SCALE`.
pub(crate) fn jump_vertical(time: f32, launch: f32, gravity: f32, cut_time: Option<f32>) -> f32 {
    if let Some(t_cut) = cut_time
        && time > t_cut
    {
        let y_cut = launch * t_cut - 0.5 * gravity * t_cut * t_cut;
        let v_cut = (launch - gravity * t_cut).max(0.0);
        let v_after = v_cut * crate::events::duck::player_control::JUMP_CUT_VELOCITY_SCALE;
        let dt = time - t_cut;
        y_cut + v_after * dt - 0.5 * gravity * dt * dt
    } else {
        launch * time - 0.5 * gravity * time * time
    }
}

/// Descending landing time to reach height delta `rise` under optional early
/// jump release `cut_time`, returning `None` if the cut apex falls short.
fn jump_flight(rise: f32, launch: f32, gravity: f32, cut_time: Option<f32>) -> Option<f32> {
    if let Some(t_cut) = cut_time {
        let y_cut = launch * t_cut - 0.5 * gravity * t_cut * t_cut;
        let v_cut = launch - gravity * t_cut;
        if v_cut <= 0.0 {
            return None;
        }
        let v_after = v_cut * crate::events::duck::player_control::JUMP_CUT_VELOCITY_SCALE;
        let apex = y_cut + v_after * v_after / (2.0 * gravity);
        if rise > apex * 0.88 {
            return None;
        }
        let disc = v_after * v_after - 2.0 * gravity * (rise - y_cut);
        if disc <= 0.0 {
            return None;
        }
        Some(t_cut + (v_after + disc.sqrt()) / gravity)
    } else {
        let apex = launch * launch / (2.0 * gravity);
        if rise > apex * 0.88 {
            return None;
        }
        let disc = launch * launch - 2.0 * gravity * rise;
        if disc <= 0.0 {
            return None;
        }
        Some((launch + disc.sqrt()) / gravity)
    }
}

/// Trajectory sampler matching real player/brain `push_delta` airborne dynamics
/// (constant speed for running/drop jumps; exponential `push_delta` ramp for
/// standing jumps and climbs). Shared by graph clearance and 2D debug arcs.
pub fn sample_push(plan: Plan, radius: f32, capabilities: Capabilities, fraction: f32) -> Vec2 {
    let t = plan.flight * fraction.clamp(0.0, 1.0);
    let gravity = 8.0 * capabilities.height / capabilities.flight.powi(2);
    let launch = if plan.drop || plan.walk {
        0.0
    } else {
        4.0 * capabilities.height / capabilities.flight
    };
    let dir = (plan.landing.x - plan.takeoff.x).signum();
    let a_rate = air_rate(radius, capabilities);
    let dx = if plan.running || plan.walk {
        plan.cruise * t
    } else {
        plan.cruise * push_air_gain(a_rate, t)
    };
    Vec2::new(
        plan.takeoff.x + dir * dx,
        if plan.walk {
            plan.takeoff.y
        } else {
            plan.takeoff.y + jump_vertical(t, launch, gravity, plan.cut_time)
        },
    )
}

/// 2D AABB-aware trajectory clearance under real player/brain `push_delta`
/// airborne dynamics (constant speed for running/drop jumps; exponential
/// `push_delta` ramp for standing jumps and climbs).
fn clear_arc_push(course: &Course, plan: Plan, radius: f32, capabilities: Capabilities) -> bool {
    const SAMPLES: usize = 24;
    // Keep strictly more than one duck radius of clearance around every slab
    // corner so launch-position tolerances (±0.25r) never clip overhead ledges.
    let margin = radius * 1.18;
    for step in 1..SAMPLES {
        let frac = step as f32 / SAMPLES as f32;
        let sample = sample_push(plan, radius, capabilities, frac);
        let x = sample.x;
        let center_y = sample.y + radius;
        for (idx, surface) in course.surfaces.iter().enumerate() {
            if idx == plan.source {
                if plan.drop && frac < 0.14 {
                    continue;
                }
                if !plan.drop && frac < 0.08 {
                    continue;
                }
            }
            if idx == plan.target && frac > 0.85 {
                continue;
            }
            let top = surface.height;
            let bot = surface.bottom.unwrap_or(f32::NEG_INFINITY);
            let near_x = x.clamp(surface.start, surface.end);
            let near_y = center_y.clamp(bot, top);
            let dist_sq = (x - near_x).powi(2) + (center_y - near_y).powi(2);
            if dist_sq < margin * margin {
                return false;
            }
        }
    }
    true
}

fn try_drop(
    course: &Course,
    from_idx: usize,
    to_idx: usize,
    dir: f32,
    radius: f32,
    capabilities: Capabilities,
) -> Option<Plan> {
    let from = course.surfaces[from_idx];
    let to = course.surfaces[to_idx];
    let drop_h = from.height - to.height;
    if drop_h < radius * 0.4 {
        return None;
    }
    let (from_left, from_right) = from.inside(radius)?;
    let (to_left, to_right) = to.inside(radius)?;
    let from_edge = if dir > 0.0 { from.end } else { from.start };
    let back = if dir > 0.0 { from_left } else { from_right };
    let gravity = 8.0 * capabilities.height / capabilities.flight.powi(2);
    let flight = (2.0 * drop_h / gravity).sqrt();
    if !flight.is_finite() || flight <= DT || flight > 2.5 / capabilities.pace(radius) {
        return None;
    }
    // Step slightly past the edge as the round hull loses support.
    let takeoff_x = from_edge + dir * radius * 0.35;
    let approach_x = from_edge - dir * radius * 0.5;
    if (approach_x - back) * dir < 0.0
        || !walk_clear(
            course,
            from_idx,
            back.clamp(from_left, from_right),
            approach_x,
            radius,
        )
    {
        // Still allow if there is local room right behind the edge.
        if !walk_clear(
            course,
            from_idx,
            (approach_x - dir * radius * 1.5).clamp(from_left, from_right),
            approach_x,
            radius,
        ) {
            return None;
        }
    }
    // Try gentle roll-off speeds first, then faster drops across gaps.
    // Under `push_delta`, holding `target = cruise` after stepping off at
    // `v0 = cruise` maintains constant horizontal speed `cruise` throughout.
    // Include denser slow fractions so increasing nominal speed never loses
    // tighter shaft drops validated at a lower calibration speed.
    for speed_frac in [0.18_f32, 0.24, 0.29, 0.33, 0.44, 0.55, 0.66, 0.85] {
        let cruise = capabilities.speed * speed_frac;
        let need_run = push_run_up(cruise, radius, capabilities);
        let run_start = approach_x - dir * need_run;
        if (run_start - back) * dir < -radius * 0.25 {
            continue;
        }
        let clamped_start = run_start.clamp(from_left, from_right);
        if !walk_clear(course, from_idx, clamped_start, approach_x, radius) {
            continue;
        }
        let landing_x = takeoff_x + dir * cruise * flight;
        let stop = push_stop_dist(cruise, radius, capabilities);
        let far = if dir > 0.0 { to_right } else { to_left };
        if landing_x < to_left + radius * 0.2
            || landing_x > to_right - radius * 0.2
            || (far - landing_x) * dir < stop
        {
            continue;
        }
        if !walk_clear(course, to_idx, landing_x, landing_x, radius) {
            continue;
        }
        let plan = Plan {
            source: from_idx,
            target: to_idx,
            takeoff: Vec2::new(takeoff_x, from.height),
            landing: Vec2::new(landing_x, to.height),
            flight,
            cruise,
            running: true,
            edge: true,
            climb: false,
            drop: true,
            walk: false,
            cut_time: None,
            next_target: None,
        };
        if clear_arc_push(course, plan, radius, capabilities) {
            return Some(plan);
        }
    }
    None
}

fn try_jump(
    course: &Course,
    from_idx: usize,
    to_idx: usize,
    dir: f32,
    radius: f32,
    capabilities: Capabilities,
) -> Option<Plan> {
    let from = course.surfaces[from_idx];
    let to = course.surfaces[to_idx];
    let rise = to.height - from.height;
    if rise > capabilities.height * 0.88 {
        return None;
    }
    let (from_left, from_right) = from.inside(radius)?;
    let (to_left, to_right) = to.inside(radius)?;
    let gravity = 8.0 * capabilities.height / capabilities.flight.powi(2);
    let launch = 4.0 * capabilities.height / capabilities.flight;
    let t_up = launch / gravity;
    let a_rate = air_rate(radius, capabilities);
    let max_air_push = capabilities.speed * SPRINT * 0.82;
    let to_edge = if dir > 0.0 { to.start } else { to.end };
    let near = if dir > 0.0 { to_left } else { to_right };
    let far = if dir > 0.0 { to_right } else { to_left };
    let middle = (to_left + to_right) * 0.5;
    let default_takeoff = if dir > 0.0 { from_right } else { from_left };
    // Support both non-overlapping gaps (takeoff near `from`'s edge) AND
    // overlapping floating overhangs (takeoff on `from` just outside `to`'s edge).
    let mut takeoffs = [default_takeoff; 5];
    let mut count = 1;
    for offset in [1.8_f32, 2.8, 4.0, 5.4] {
        let candidate = to_edge - dir * radius * offset;
        if candidate >= from_left && candidate <= from_right {
            takeoffs[count] = candidate;
            count += 1;
        }
    }
    // Try full jump first; only try early-release short hops when a valid full
    // jump candidate actually failed overhead/wall arc clearance. Intermediate
    // cut fractions keep lower-apex clearances viable even as max jump height
    // rises from calibration caps to nominal live capabilities.
    let mut full_arc_blocked = false;
    for cut_time in [
        None,
        Some(t_up * 0.65),
        Some(t_up * 0.45),
        Some(t_up * 0.30),
        Some(t_up * 0.18),
        Some(t_up * 0.08),
    ] {
        let Some(flight) = jump_flight(rise, launch, gravity, cut_time) else {
            continue;
        };
        if !flight.is_finite() || flight > 2.0 / capabilities.pace(radius) {
            continue;
        }
        let gain = push_air_gain(a_rate, flight);
        if gain <= DT {
            continue;
        }
        for &takeoff_x in &takeoffs[..count] {
            if !walk_clear(course, from_idx, takeoff_x, takeoff_x, radius) {
                continue;
            }
            for landing_x in [near, (near + middle) * 0.5, middle] {
                let distance = (landing_x - takeoff_x) * dir;
                if distance <= radius * 0.5 {
                    continue;
                }
                let air_target = distance / gain;
                if air_target > max_air_push {
                    continue;
                }
                let v_land = push_air_vel(a_rate, air_target, flight);
                let stop = push_stop_dist(v_land, radius, capabilities);
                if (far - landing_x) * dir < stop {
                    continue;
                }
                if !walk_clear(course, to_idx, landing_x, landing_x, radius) {
                    continue;
                }
                let plan = Plan {
                    source: from_idx,
                    target: to_idx,
                    takeoff: Vec2::new(takeoff_x, from.height),
                    landing: Vec2::new(landing_x, to.height),
                    flight,
                    cruise: air_target,
                    running: false,
                    edge: false,
                    climb: false,
                    drop: false,
                    walk: false,
                    cut_time,
                    next_target: None,
                };
                if clear_arc_push(course, plan, radius, capabilities) {
                    return Some(plan);
                }
                if cut_time.is_none() {
                    full_arc_blocked = true;
                }
            }
        }
        if cut_time.is_none() && !full_arc_blocked {
            break;
        }
    }
    None
}

fn try_edge_jump(
    course: &Course,
    from_idx: usize,
    to_idx: usize,
    dir: f32,
    radius: f32,
    capabilities: Capabilities,
) -> Option<Plan> {
    let from = course.surfaces[from_idx];
    let to = course.surfaces[to_idx];
    let rise = to.height - from.height;
    if rise > capabilities.height * 0.85 {
        return None;
    }
    let (from_left, from_right) = from.inside(radius)?;
    let (to_left, to_right) = to.inside(radius)?;
    let from_edge = if dir > 0.0 { from.end } else { from.start };
    let to_edge = if dir > 0.0 { to.start } else { to.end };
    let gravity = 8.0 * capabilities.height / capabilities.flight.powi(2);
    let launch = 4.0 * capabilities.height / capabilities.flight;
    let t_up = launch / gravity;
    let near = if dir > 0.0 { to_left } else { to_right };
    let (far, back) = if dir > 0.0 {
        (to_right, from_left)
    } else {
        (to_left, from_right)
    };
    let mut takeoffs = [from_edge - dir * radius * 0.5; 3];
    let mut count = 1;
    // Also support running jumps from an interior takeoff outside a floating slab.
    for offset in [2.6_f32, 4.2] {
        let candidate = to_edge - dir * radius * offset;
        if candidate >= from_left && candidate <= from_right {
            takeoffs[count] = candidate;
            count += 1;
        }
    }
    // Try full jump first; only try early-release short hops when a valid full
    // jump candidate actually failed overhead/wall arc clearance. Intermediate
    // cut fractions keep lower-apex clearances viable even as max jump height
    // rises from calibration caps to nominal live capabilities.
    let mut full_arc_blocked = false;
    for cut_time in [
        None,
        Some(t_up * 0.65),
        Some(t_up * 0.45),
        Some(t_up * 0.30),
        Some(t_up * 0.18),
        Some(t_up * 0.08),
    ] {
        let Some(flight) = jump_flight(rise, launch, gravity, cut_time) else {
            continue;
        };
        if !flight.is_finite() || flight > 2.0 / capabilities.pace(radius) {
            continue;
        }
        for &takeoff_x in &takeoffs[..count] {
            let span = (near - takeoff_x) * dir;
            if span <= radius * 1.5 {
                continue;
            }
            let cruise = (span + radius * 0.5) / (flight - DT);
            if cruise <= capabilities.speed * 0.25 || cruise > capabilities.speed * SPRINT * 0.85 {
                continue;
            }
            let landing_x = takeoff_x + dir * cruise * flight;
            let stop = push_stop_dist(cruise, radius, capabilities);
            let need_run = push_run_up(cruise, radius, capabilities);
            if (far - landing_x) * dir < stop || (takeoff_x - back) * dir < need_run {
                continue;
            }
            let run_start = takeoff_x - dir * need_run;
            if !walk_clear(course, from_idx, run_start, takeoff_x, radius)
                || !walk_clear(
                    course,
                    to_idx,
                    landing_x,
                    landing_x + dir * stop.min(radius * 3.0),
                    radius,
                )
            {
                continue;
            }
            let plan = Plan {
                source: from_idx,
                target: to_idx,
                takeoff: Vec2::new(takeoff_x, from.height),
                landing: Vec2::new(landing_x, to.height),
                flight,
                cruise,
                running: true,
                edge: true,
                climb: false,
                drop: false,
                walk: false,
                cut_time,
                next_target: None,
            };
            if clear_arc_push(course, plan, radius, capabilities) {
                return Some(plan);
            }
            if cut_time.is_none() {
                full_arc_blocked = true;
            }
        }
        if cut_time.is_none() && !full_arc_blocked {
            break;
        }
    }
    None
}

fn try_climb(
    course: &Course,
    from_idx: usize,
    to_idx: usize,
    dir: f32,
    radius: f32,
    capabilities: Capabilities,
) -> Option<Plan> {
    let from = course.surfaces[from_idx];
    let to = course.surfaces[to_idx];
    let rise = to.height - from.height;
    // Overlap `try_jump`'s ceiling (`0.88 * height`) so calibration changes
    // never open a dead zone between jump and climb eligibility.
    if rise < (capabilities.height * 0.70).max(radius * 3.0) {
        return None;
    }
    let (from_left, from_right) = from.inside(radius)?;
    to.inside(radius)?;
    let gravity = 8.0 * capabilities.height / capabilities.flight.powi(2);
    let launch = 4.0 * capabilities.height / capabilities.flight;
    // Match `ledge::geometry::Edge::in_reach_from` (`offset.y in [-2.0r, -0.1r]`).
    // `dy(t) = center_y(t) - (from.height + r)` lies in `[rise - 3.0r, rise - 1.1r]`.
    let lift_lo = (rise - radius * 2.85).max(radius * 0.15);
    let disc_lo = launch * launch - 2.0 * gravity * lift_lo;
    if disc_lo <= 0.0 {
        return None;
    }
    let early_lo = (launch - disc_lo.sqrt()) / gravity;
    let late_lo = (launch + disc_lo.sqrt()) / gravity;
    let lift_hi = rise - radius * 1.25;
    let disc_hi = launch * launch - 2.0 * gravity * lift_hi;
    // If the jump's apex rises above `anchor.y - 0.1r` (`disc_hi > 0`), target
    // the falling pass `[late_hi, late_lo]` through the catch band instead of
    // arriving at the apex above the ledge!
    let (win_start, win_end) = if disc_hi > 0.0 {
        let late_hi = (launch + disc_hi.sqrt()) / gravity;
        (late_hi, late_lo)
    } else {
        (early_lo, late_lo)
    };
    if win_end - win_start < 0.08 / capabilities.pace(radius) {
        return None;
    }
    let to_edge = if dir > 0.0 { to.start } else { to.end };
    if !climb_headroom_clear(course, to_idx, to_edge, dir, radius) {
        return None;
    }
    let hang_x = to_edge - dir * radius * 1.3;
    let (near, back) = if dir > 0.0 {
        (from_right, from_left)
    } else {
        (from_left, from_right)
    };
    let a_rate = air_rate(radius, capabilities);
    let max_air_push = capabilities.speed * SPRINT * 0.82;
    // Try interior takeoff right beside a floating overhang as well as the
    // facing edge of `from` when separated by a gap.
    let mut distances = [0.0_f32; 5];
    let mut d_count = 0;
    let edge_dist = ((hang_x - near) * dir).max(radius * 1.4);
    distances[d_count] = edge_dist;
    d_count += 1;
    for d in [1.4_f32, 2.0, 2.8, 3.8] {
        distances[d_count] = radius * d;
        d_count += 1;
    }
    // First try standing climbs (`v0 = 0`, constant `push_delta` air push).
    for &distance in &distances[..d_count] {
        let takeoff_x = hang_x - dir * distance;
        if (takeoff_x - back) * dir < 0.0 || (near - takeoff_x) * dir < 0.0 {
            continue;
        }
        if !walk_clear(course, from_idx, takeoff_x, takeoff_x, radius) {
            continue;
        }
        for share in [0.45, 0.6, 0.75] {
            let arrive = win_start + (win_end - win_start) * share;
            let gain = push_air_gain(a_rate, arrive);
            if gain <= DT {
                continue;
            }
            let air_target = distance / gain;
            if air_target > max_air_push {
                continue;
            }
            let plan = Plan {
                source: from_idx,
                target: to_idx,
                takeoff: Vec2::new(takeoff_x, from.height),
                landing: Vec2::new(hang_x, to.height),
                flight: arrive,
                cruise: air_target,
                running: false,
                edge: false,
                climb: true,
                drop: false,
                walk: false,
                cut_time: None,
                next_target: None,
            };
            if clear_arc_push(course, plan, radius, capabilities) {
                return Some(plan);
            }
        }
    }
    // Fall back to a running climb across a wider approach gap (`v0 = cruise`).
    for &distance in &distances[..d_count] {
        let takeoff_x = hang_x - dir * distance;
        if (takeoff_x - back) * dir < 0.0 || (near - takeoff_x) * dir < 0.0 {
            continue;
        }
        for share in [0.45, 0.6, 0.75] {
            let arrive = win_start + (win_end - win_start) * share;
            if arrive <= DT {
                continue;
            }
            let cruise = distance / arrive;
            if cruise < capabilities.speed * 0.2 || cruise > capabilities.speed * 0.90 {
                continue;
            }
            let need_run = push_run_up(cruise, radius, capabilities);
            if (takeoff_x - back) * dir < need_run {
                continue;
            }
            let run_start = takeoff_x - dir * need_run;
            if !walk_clear(course, from_idx, run_start, takeoff_x, radius) {
                continue;
            }
            let plan = Plan {
                source: from_idx,
                target: to_idx,
                takeoff: Vec2::new(takeoff_x, from.height),
                landing: Vec2::new(hang_x, to.height),
                flight: arrive,
                cruise,
                running: true,
                edge: true,
                climb: true,
                drop: false,
                walk: false,
                cut_time: None,
                next_target: None,
            };
            if clear_arc_push(course, plan, radius, capabilities) {
                return Some(plan);
            }
        }
    }
    None
}

/// For a climb edge, the duck finishes standing slightly inside the target's
/// corner rather than at `hang_x`.
pub fn edge_landing_surface_x(course: &Course, edge: &Edge, radius: f32) -> f32 {
    let to = course.surfaces[edge.to];
    let Some((left, right)) = to.inside(radius) else {
        return edge.plan.landing.x;
    };
    if edge.kind == MoveKind::Climb {
        let dir = (edge.plan.landing.x - edge.plan.takeoff.x).signum();
        if dir > 0.0 { left } else { right }
    } else {
        edge.plan.landing.x.clamp(left, right)
    }
}

impl Graph {
    pub fn build(course: &Course, radius: f32, capabilities: Capabilities) -> Self {
        let n = course.surfaces.len();
        let mut edges = Vec::new();
        let mut outgoing = vec![Vec::new(); n];
        let walkable: Vec<bool> = course
            .surfaces
            .iter()
            .map(|s| s.inside(radius).is_some())
            .collect();
        for (from, &from_ok) in walkable.iter().enumerate() {
            if !from_ok {
                continue;
            }
            for (to, &to_ok) in walkable.iter().enumerate() {
                if from == to || !to_ok {
                    continue;
                }
                for dir in [-1.0_f32, 1.0] {
                    let chosen = try_walk(course, from, to, dir, radius, capabilities)
                        .map(|p| (MoveKind::Walk, p))
                        .or_else(|| {
                            try_drop(course, from, to, dir, radius, capabilities)
                                .map(|p| (MoveKind::Drop, p))
                        })
                        .or_else(|| {
                            try_jump(course, from, to, dir, radius, capabilities)
                                .map(|p| (MoveKind::Jump, p))
                        })
                        .or_else(|| {
                            try_climb(course, from, to, dir, radius, capabilities)
                                .map(|p| (MoveKind::Climb, p))
                        })
                        .or_else(|| {
                            try_edge_jump(course, from, to, dir, radius, capabilities)
                                .map(|p| (MoveKind::EdgeJump, p))
                        });
                    if let Some((kind, plan)) = chosen {
                        let cost =
                            (plan.landing - plan.takeoff).length() + kind.penalty_radii() * radius;
                        let idx = edges.len();
                        edges.push(Edge {
                            from,
                            to,
                            kind,
                            plan,
                            cost,
                        });
                        outgoing[from].push(idx);
                    }
                }
            }
        }
        Self {
            surface_count: n,
            edges,
            outgoing,
        }
    }

    pub fn route_to(
        &self,
        course: &Course,
        target_surface: usize,
        target_x: f32,
        radius: f32,
    ) -> RouteField {
        let m = self.edges.len();
        let mut dist = vec![f32::INFINITY; m];
        let mut hops = vec![u32::MAX; m];
        let mut surface_hops = vec![u32::MAX; self.surface_count];
        if target_surface >= self.surface_count {
            return RouteField {
                target_surface,
                target_x,
                edge_cost_to_goal: dist,
                edge_hops_to_goal: hops,
                surface_hops_to_goal: surface_hops,
            };
        }

        #[derive(Clone, Copy)]
        struct Entry {
            cost: f32,
            hops: u32,
            edge: usize,
        }
        impl PartialEq for Entry {
            fn eq(&self, other: &Self) -> bool {
                self.cost.to_bits() == other.cost.to_bits()
                    && self.hops == other.hops
                    && self.edge == other.edge
            }
        }
        impl Eq for Entry {}
        impl Ord for Entry {
            fn cmp(&self, other: &Self) -> Ordering {
                other
                    .cost
                    .total_cmp(&self.cost)
                    .then_with(|| other.hops.cmp(&self.hops))
                    .then_with(|| other.edge.cmp(&self.edge))
            }
        }
        impl PartialOrd for Entry {
            fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
                Some(self.cmp(other))
            }
        }

        let mut incoming: Vec<Vec<usize>> = vec![Vec::new(); self.surface_count];
        for (idx, edge) in self.edges.iter().enumerate() {
            incoming[edge.to].push(idx);
        }

        let mut heap = BinaryHeap::new();
        // Seed edges landing directly on `target_surface`.
        for &e_idx in &incoming[target_surface] {
            let edge = &self.edges[e_idx];
            let land_x = edge_landing_surface_x(course, edge, radius);
            if walk_clear(course, target_surface, land_x, target_x, radius) {
                let c = edge.cost + (land_x - target_x).abs();
                if c < dist[e_idx] {
                    dist[e_idx] = c;
                    hops[e_idx] = 1;
                    heap.push(Entry {
                        cost: c,
                        hops: 1,
                        edge: e_idx,
                    });
                }
            }
        }

        while let Some(Entry {
            cost,
            hops: h,
            edge: next_idx,
        }) = heap.pop()
        {
            if cost > dist[next_idx] + 1e-6 {
                continue;
            }
            let next_edge = &self.edges[next_idx];
            let surf = next_edge.from;
            let takeoff_x = next_edge.plan.takeoff.x;
            for &prev_idx in &incoming[surf] {
                let prev = &self.edges[prev_idx];
                let land_x = edge_landing_surface_x(course, prev, radius);
                if !walk_clear(course, surf, land_x, takeoff_x, radius) {
                    continue;
                }
                let cand_cost = prev.cost + (land_x - takeoff_x).abs() + cost;
                let cand_hops = h.saturating_add(1);
                if cand_cost + 1e-5 < dist[prev_idx]
                    || ((cand_cost - dist[prev_idx]).abs() <= 1e-5 && cand_hops < hops[prev_idx])
                {
                    dist[prev_idx] = cand_cost;
                    hops[prev_idx] = cand_hops;
                    heap.push(Entry {
                        cost: cand_cost,
                        hops: cand_hops,
                        edge: prev_idx,
                    });
                }
            }
        }

        // Pure surface-level minimum hops via backward BFS over edges that can
        // actually reach `(target_surface, target_x)`. Because this depends only
        // on the surface index, walking along one slab can never switch routes
        // into a spurious hop reduction.
        surface_hops[target_surface] = 0;
        let mut queue = VecDeque::new();
        queue.push_back(target_surface);
        while let Some(surf) = queue.pop_front() {
            let next_h = surface_hops[surf].saturating_add(1);
            for &e_idx in &incoming[surf] {
                if !dist[e_idx].is_finite() {
                    continue;
                }
                let prev_surf = self.edges[e_idx].from;
                if next_h < surface_hops[prev_surf] {
                    surface_hops[prev_surf] = next_h;
                    queue.push_back(prev_surf);
                }
            }
        }

        RouteField {
            target_surface,
            target_x,
            edge_cost_to_goal: dist,
            edge_hops_to_goal: hops,
            surface_hops_to_goal: surface_hops,
        }
    }
}

impl RouteField {
    /// Minimum number of graph hops from `surface` to `target_surface`,
    /// independent of `x` on `surface`.
    pub fn surface_hops(&self, surface: usize) -> Option<u32> {
        self.surface_hops_to_goal
            .get(surface)
            .copied()
            .filter(|&h| h < u32::MAX)
    }

    pub fn query(
        &self,
        course: &Course,
        graph: &Graph,
        surface: usize,
        x: f32,
        radius: f32,
    ) -> Option<RouteStep> {
        if surface >= graph.surface_count {
            return None;
        }
        let mut best: Option<RouteStep> = None;
        if surface == self.target_surface && walk_clear(course, surface, x, self.target_x, radius) {
            best = Some(RouteStep {
                distance: (x - self.target_x).abs(),
                hops: 0,
                next_edge: None,
            });
        }
        for &e_idx in &graph.outgoing[surface] {
            let rem = self.edge_cost_to_goal[e_idx];
            if !rem.is_finite() {
                continue;
            }
            let edge = &graph.edges[e_idx];
            if !walk_clear(course, surface, x, edge.plan.takeoff.x, radius) {
                continue;
            }
            let total = (x - edge.plan.takeoff.x).abs() + rem;
            let hops = self.edge_hops_to_goal[e_idx];
            let better = match best {
                None => true,
                Some(prev) => {
                    total + 1e-5 < prev.distance
                        || ((total - prev.distance).abs() <= 1e-5 && hops < prev.hops)
                }
            };
            if better {
                best = Some(RouteStep {
                    distance: total,
                    hops,
                    next_edge: Some(e_idx),
                });
            }
        }
        best
    }
}

/// Checks whether a candidate 2D surface lies inside `[0, width]` and has valid
/// vertical ordering.
pub fn valid_surface(surface: Surface) -> bool {
    surface.start.is_finite()
        && surface.end.is_finite()
        && surface.height.is_finite()
        && surface.start < surface.end
        && surface.height >= 0.0
        && surface
            .bottom
            .is_none_or(|b| b.is_finite() && b < surface.height)
}
