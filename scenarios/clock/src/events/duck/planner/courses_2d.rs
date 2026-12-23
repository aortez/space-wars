//! Procedural 2D multi-tier Clock courses (Tiers 0–5) with flexible magic
//! door portals and reachable 2D waypoints.
//!
//! Every generated course is validated by `Graph::build` under conservative
//! player/brain physics so that `entrance -> waypoints[0..] -> exit` is always
//! physically traversable from either mirrored side.

use engine_common::{ClockDuckCoursePattern, ClockFont};
use rand::{Rng, SeedableRng, rngs::StdRng};

use super::graph::{Graph, headroom_clear, valid_surface, walk_clear};
use super::{Capabilities, Course, MAX_SURFACES, Portal, Portals, Surface, Waypoint};
use crate::{
    digit_surfaces::CELL_HALF,
    digits::{self, DIGIT_SLOT_COUNT, DisplaySnapshot, SegmentKind},
    fonts::{self, CellMask},
    layout::Layout,
};

/// Slab thickness for floating platforms, in duck radii.
const SLAB_THICKNESS_RADII: f32 = 1.4;
/// Vertical divider wall width (< 3.0r so it blocks passage without registering
/// as a landing surface or climbable ledge).
const WALL_WIDTH_RADII: f32 = 1.6;
/// Minimum headroom above a magic door portal, in duck radii.
const PORTAL_HEADROOM_RADII: f32 = 4.4;
/// Minimum headroom above a waypoint marker, in duck radii.
const WAYPOINT_HEADROOM_RADII: f32 = 3.2;

pub fn conservative_2d(width: f32, radius: f32) -> Capabilities {
    let gravity = engine_rapier::SURFACE_GRAVITY;
    let pace = (gravity / (radius * crate::events::duck::controller::PACE_PULL)).sqrt();
    let height = radius * 4.5;
    let flight = 2.0 * (2.0 * height / gravity).sqrt();
    let speed = width / 5.0 * pace;
    let acceleration = speed * crate::events::duck::controller::PUSH_RESPONSE * pace;
    Capabilities {
        height,
        flight,
        speed,
        acceleration,
    }
}

pub fn generate(
    width: f32,
    radius: f32,
    seed: u64,
    pattern: ClockDuckCoursePattern,
    budget: u32,
) -> Course {
    if pattern == ClockDuckCoursePattern::Digits {
        let layout = Layout::new(800.0 / 480.0);
        return generate_digits(layout, width, radius, seed, None, budget);
    }
    let mut rng = StdRng::seed_from_u64(seed ^ 0x3244_434f_5552_5345);
    let caps = conservative_2d(width, radius);
    let max_attempts = budget.clamp(1, 24);
    for attempt in 1..=max_attempts {
        let candidate = match pattern {
            ClockDuckCoursePattern::Steps => build_tier0_steps(width, radius, &mut rng),
            ClockDuckCoursePattern::Overhangs => build_tier1_overhangs(width, radius, &mut rng),
            ClockDuckCoursePattern::Forks => build_tier2_forks(width, radius, &mut rng),
            ClockDuckCoursePattern::Parkour2d => build_tier3_parkour_2d(width, radius, &mut rng),
            ClockDuckCoursePattern::Dense2d => build_tier4_dense_2d(width, radius, &mut rng),
            _ => unreachable!("non-2D pattern passed to courses_2d::generate"),
        };
        let course = Course {
            surfaces: candidate.surfaces,
            pattern,
            attempts: attempt,
            fallback: false,
            portals: Some(candidate.portals),
            waypoints: candidate.waypoints,
        };
        if validate_2d(&course, width, radius, caps) {
            return course;
        }
    }
    let mut fallback = authored_2d(width, radius, pattern);
    fallback.attempts = max_attempts;
    fallback.fallback = true;
    fallback
}

fn digits_calibration_caps(width: f32, radius: f32) -> Capabilities {
    // Use a height/speed/acceleration envelope strictly below a real duck's
    // live `push_delta` calibration (~4.455r jump, ~0.91x theoretical run speed,
    // ~0.86x launch acceleration), preserving real SURFACE_GRAVITY via
    // consistent flight time so every validated and pruned digit hop remains
    // available after live calibration.
    let mut caps = conservative_2d(width, radius);
    caps.height = radius * 4.30;
    caps.flight = 2.0 * (2.0 * caps.height / engine_rapier::SURFACE_GRAVITY).sqrt();
    caps.speed *= 0.88;
    caps.acceleration *= 0.85;
    caps
}

/// Validates a Tier 5 `Digits` course under BOTH the reduced live-calibration
/// capability envelope AND the nominal `conservative_2d` graph used by
/// `DuckEpisode` and the live scripted controller.
fn validate_digits_bidirectional_hops(
    course: &Course,
    width: f32,
    radius: f32,
) -> Option<(u32, u32)> {
    let cal_caps = digits_calibration_caps(width, radius);
    let nom_caps = conservative_2d(width, radius);
    let (cal_fwd, cal_rev) = validate_2d_bidirectional_hops(course, width, radius, cal_caps)?;
    let (nom_fwd, nom_rev) = validate_2d_bidirectional_hops(course, width, radius, nom_caps)?;
    Some((cal_fwd.max(nom_fwd), cal_rev.max(nom_rev)))
}

/// Generates a Tier 5 physical Clock-digits course directly from `layout` and
/// the current `display` snapshot, pairing exact lit glyph colliders with
/// minimal wooden access scaffolding and verifying both forward and reversed
/// routes so paired visits never mirror the clock face backwards.
pub(crate) fn generate_digits(
    layout: Layout,
    width: f32,
    radius: f32,
    seed: u64,
    display: Option<DisplaySnapshot>,
    budget: u32,
) -> Course {
    let mut rng = StdRng::seed_from_u64(seed ^ 0x4449_4749_5453_3244);
    let caps = digits_calibration_caps(width, radius);
    let max_attempts = budget.clamp(1, 24);
    let display = display.unwrap_or(DisplaySnapshot {
        font: ClockFont::Classic,
        digits: [Some(1), Some(2), Some(3), Some(4)],
        colon_lit: true,
        meridiem: None,
    });
    for attempt in 1..=max_attempts {
        if let Some(candidate) = build_tier5_digits(layout, width, radius, display, caps, &mut rng)
        {
            let course = Course {
                surfaces: candidate.surfaces,
                pattern: ClockDuckCoursePattern::Digits,
                attempts: attempt,
                fallback: false,
                portals: Some(candidate.portals),
                waypoints: candidate.waypoints,
            };
            if validate_digits_bidirectional_hops(&course, width, radius).is_some() {
                let mut course = prune_redundant_wood(course, layout, width, radius, &mut rng);
                // Randomize climb-up vs descend-down on the base orientation so
                // paired `entrance_right` visits stay 1 climb + 1 descent without
                // biasing left/right door telemetry toward climb vs descend.
                if rng.random_bool(0.5) {
                    course.reverse_route();
                }
                return course;
            }
        }
    }
    let mut fallback = authored_digits(layout, width, radius, display, caps);
    fallback.attempts = max_attempts;
    fallback.fallback = true;
    fallback
}

/// Deterministic authored 2D fallback per tier, guaranteed valid at every
/// supported Clock aspect ratio.
pub fn authored_2d(width: f32, radius: f32, pattern: ClockDuckCoursePattern) -> Course {
    let r = radius;
    let t = r * SLAB_THICKNESS_RADII;
    let (surfaces, portals, waypoints) = match pattern {
        ClockDuckCoursePattern::Steps => {
            let surfaces = vec![
                Surface::column(0.0, width, 0.0),
                Surface::slab(width * 0.26, width * 0.48, 2.4 * r - t, 2.4 * r),
                Surface::slab(width * 0.54, width * 0.80, 4.8 * r - t, 4.8 * r),
            ];
            let portals = Portals {
                entrance: Portal {
                    surface: 0,
                    x: width * 0.10,
                },
                exit: Portal {
                    surface: 1,
                    x: width * 0.37,
                },
            };
            let waypoints = vec![Waypoint {
                surface: 2,
                x: width * 0.68,
            }];
            (surfaces, portals, waypoints)
        }
        ClockDuckCoursePattern::Overhangs => {
            // Solid floor + 2-story floating overhang with step + climb access.
            let h1 = 5.8 * r;
            let h2 = 11.4 * r;
            let surfaces = vec![
                Surface::column(0.0, width, 0.0),
                Surface::slab(width * 0.16, width * 0.28, 2.6 * r - t, 2.6 * r),
                Surface::slab(width * 0.32, width * 0.76, h1 - t, h1),
                Surface::slab(width * 0.20, width * 0.48, h2 - t, h2),
            ];
            let portals = Portals {
                entrance: Portal {
                    surface: 0,
                    x: width * 0.56,
                },
                exit: Portal {
                    surface: 0,
                    x: width * 0.88,
                },
            };
            let waypoints = vec![
                // Directly above the entrance on the overhang: forces switchback.
                Waypoint {
                    surface: 2,
                    x: width * 0.56,
                },
                Waypoint {
                    surface: 3,
                    x: width * 0.32,
                },
            ];
            (surfaces, portals, waypoints)
        }
        ClockDuckCoursePattern::Forks => {
            let h1 = 6.0 * r;
            let h2 = 12.0 * r;
            // Lower corridor blocked in the middle by a wall; upper bridge open.
            let wall_start = width * 0.49;
            let wall_end = wall_start + r * WALL_WIDTH_RADII;
            let surfaces = vec![
                Surface::column(0.0, wall_start, 0.0),
                Surface::column(wall_end, width, 0.0),
                Surface::slab(wall_start, wall_end, 0.0, h1 - t),
                Surface::slab(width * 0.16, width * 0.30, 2.8 * r - t, 2.8 * r),
                Surface::slab(width * 0.34, width * 0.68, h1 - t, h1),
                Surface::slab(width * 0.72, width * 0.86, 3.0 * r - t, 3.0 * r),
                Surface::slab(width * 0.40, width * 0.62, h2 - t, h2),
            ];
            let portals = Portals {
                entrance: Portal {
                    surface: 0,
                    x: width * 0.09,
                },
                exit: Portal {
                    surface: 1,
                    x: width * 0.91,
                },
            };
            let waypoints = vec![
                Waypoint {
                    surface: 4,
                    x: width * 0.51,
                },
                Waypoint {
                    surface: 6,
                    x: width * 0.51,
                },
            ];
            (surfaces, portals, waypoints)
        }
        ClockDuckCoursePattern::Parkour2d => {
            let h1 = 6.0 * r;
            let h2 = 12.0 * r;
            // Floor split by pits + floating upper overhang and drop island.
            let surfaces = vec![
                Surface::column(0.0, width * 0.27, 0.0),
                Surface::column(width * 0.44, width * 0.64, 0.5 * r),
                Surface::column(width * 0.75, width, 0.0),
                Surface::slab(width * 0.22, width * 0.52, h1 - t, h1),
                Surface::slab(width * 0.56, width * 0.82, h2 - t, h2),
            ];
            let portals = Portals {
                entrance: Portal {
                    surface: 0,
                    x: width * 0.09,
                },
                exit: Portal {
                    surface: 2,
                    x: width * 0.90,
                },
            };
            let waypoints = vec![
                Waypoint {
                    surface: 3,
                    x: width * 0.36,
                },
                Waypoint {
                    surface: 4,
                    x: width * 0.70,
                },
            ];
            (surfaces, portals, waypoints)
        }
        ClockDuckCoursePattern::Dense2d | ClockDuckCoursePattern::Digits => {
            let h1 = 5.6 * r;
            let h2 = 11.2 * r;
            let h3 = 16.8 * r;
            let surfaces = vec![
                Surface::column(0.0, width * 0.36, 0.0),
                Surface::column(width * 0.46, width, 0.0),
                Surface::slab(width * 0.14, width * 0.30, 2.8 * r - t, 2.8 * r),
                Surface::slab(width * 0.34, width * 0.56, h1 - t, h1),
                Surface::slab(width * 0.62, width * 0.84, h1 - t, h1),
                Surface::slab(width * 0.22, width * 0.44, h2 - t, h2),
                Surface::slab(width * 0.50, width * 0.74, h2 - t, h2),
                Surface::slab(width * 0.36, width * 0.60, h3 - t, h3),
            ];
            let portals = Portals {
                entrance: Portal {
                    surface: 0,
                    x: width * 0.08,
                },
                exit: Portal {
                    surface: 7,
                    x: width * 0.48,
                },
            };
            let waypoints = vec![
                Waypoint {
                    surface: 4,
                    x: width * 0.73,
                },
                Waypoint {
                    surface: 5,
                    x: width * 0.33,
                },
                Waypoint {
                    surface: 6,
                    x: width * 0.62,
                },
            ];
            (surfaces, portals, waypoints)
        }
        _ => unreachable!("non-2D pattern passed to authored_2d"),
    };
    Course {
        surfaces,
        pattern,
        attempts: 0,
        fallback: false,
        portals: Some(portals),
        waypoints,
    }
}

pub fn validate_2d(course: &Course, width: f32, radius: f32, capabilities: Capabilities) -> bool {
    validate_2d_hops(course, width, radius, capabilities).is_some()
}

fn validate_2d_hops(
    course: &Course,
    width: f32,
    radius: f32,
    capabilities: Capabilities,
) -> Option<u32> {
    let portals = course.portals?;
    let is_digits = course.pattern == ClockDuckCoursePattern::Digits;
    let max_height = if is_digits { f32::MAX } else { radius * 30.0 };
    let max_hops = if is_digits { 16 } else { 12 };
    if course.surfaces.is_empty()
        || course.surfaces.len() > MAX_SURFACES
        || course.waypoints.is_empty()
        || course.surfaces.iter().any(|&s| {
            !valid_surface(s)
                || s.start < -radius * 8.0
                || s.end > width + radius * 8.0
                || s.height > max_height
        })
    {
        return None;
    }
    // Ground columns (`bottom.is_none()`) back water pools and retained floor
    // soil and must stay horizontally disjoint.
    let mut ground: Vec<(f32, f32)> = course
        .surfaces
        .iter()
        .filter(|s| s.bottom.is_none())
        .map(|s| (s.start, s.end))
        .collect();
    ground.sort_by(|a, b| a.0.total_cmp(&b.0));
    if ground.windows(2).any(|w| w[0].1 > w[1].0 + 1e-3) {
        return None;
    }
    let check_anchor = |surface: usize, x: f32, headroom: f32| -> bool {
        let Some(&s) = course.surfaces.get(surface) else {
            return false;
        };
        let Some((lo, hi)) = s.inside(radius) else {
            return false;
        };
        let min_x = lo.max(radius * 2.2);
        let max_x = hi.min(width - radius * 2.2);
        x >= min_x
            && x <= max_x
            && walk_clear(course, surface, x, x, radius)
            && headroom_clear(course, surface, x, radius, headroom)
    };
    if !check_anchor(
        portals.entrance.surface,
        portals.entrance.x,
        PORTAL_HEADROOM_RADII,
    ) || !check_anchor(portals.exit.surface, portals.exit.x, PORTAL_HEADROOM_RADII)
    {
        return None;
    }
    for wp in &course.waypoints {
        if !check_anchor(wp.surface, wp.x, WAYPOINT_HEADROOM_RADII) {
            return None;
        }
    }
    let graph = Graph::build(course, radius, capabilities);
    let mut cur_surface = portals.entrance.surface;
    let mut cur_x = portals.entrance.x;
    let mut total_hops = 0u32;
    for wp in &course.waypoints {
        let field = graph.route_to(course, wp.surface, wp.x, radius);
        let step = field.query(course, &graph, cur_surface, cur_x, radius)?;
        if step.distance < radius * 6.0 {
            return None;
        }
        total_hops = total_hops.saturating_add(step.hops);
        cur_surface = wp.surface;
        cur_x = wp.x;
    }
    let exit_field = graph.route_to(course, portals.exit.surface, portals.exit.x, radius);
    let exit_step = exit_field.query(course, &graph, cur_surface, cur_x, radius)?;
    if exit_step.distance < radius * 6.0 {
        return None;
    }
    total_hops = total_hops.saturating_add(exit_step.hops);
    if total_hops > max_hops {
        return None;
    }
    // Also verify entrance and exit aren't sitting directly on top of each other.
    let e_pos = (
        portals.entrance.x,
        course.surfaces[portals.entrance.surface].height,
    );
    let x_pos = (portals.exit.x, course.surfaces[portals.exit.surface].height);
    let sep = ((e_pos.0 - x_pos.0).powi(2) + (e_pos.1 - x_pos.1).powi(2)).sqrt();
    (sep >= radius * 6.0).then_some(total_hops)
}

fn validate_2d_bidirectional_hops(
    course: &Course,
    width: f32,
    radius: f32,
    capabilities: Capabilities,
) -> Option<(u32, u32)> {
    let fwd = validate_2d_hops(course, width, radius, capabilities)?;
    let mut reversed = course.clone();
    reversed.reverse_route();
    let rev = validate_2d_hops(&reversed, width, radius, capabilities)?;
    Some((fwd, rev))
}

/// Validates that both the forward route (`entrance -> wp[0..] -> exit`) and
/// the reversed route (`exit -> wp[..0].rev() -> entrance`) are traversable on
/// the same un-mirrored geometry.
#[cfg(test)]
pub fn validate_2d_bidirectional(
    course: &Course,
    width: f32,
    radius: f32,
    capabilities: Capabilities,
) -> bool {
    validate_2d_bidirectional_hops(course, width, radius, capabilities).is_some()
}

struct Candidate {
    surfaces: Vec<Surface>,
    portals: Portals,
    waypoints: Vec<Waypoint>,
}

fn pick_x(surface: Surface, width: f32, radius: f32, rng: &mut StdRng) -> f32 {
    let margin = radius * 2.4;
    let lo = (surface.start + margin).max(radius * 2.8);
    let hi = (surface.end - margin).min(width - radius * 2.8);
    if hi <= lo + 0.01 {
        (surface.start + surface.end) * 0.5
    } else {
        rng.random_range(lo..hi)
    }
}

/// Tier 0 · Steps: solid floor (no pits), 2–3 low stepped platforms (1.6–3.0r
/// rises reachable via ordinary jumps), flexible magic portals on floor or
/// steps, and 1 elevated waypoint placed ahead of the entrance with the exit
/// portal back toward the entrance side so solving the course requires reading
/// the goal in both directions (matching 1D Parkour's anti-one-way lap).
fn build_tier0_steps(width: f32, radius: f32, rng: &mut StdRng) -> Candidate {
    let r = radius;
    let t = r * SLAB_THICKNESS_RADII;
    let mut surfaces = Vec::with_capacity(MAX_SURFACES);
    // Solid floor across the whole room.
    surfaces.push(Surface::column(0.0, width, 0.0));

    let count = rng.random_range(2..=3);
    let h1 = r * rng.random_range(1.8..2.9);
    let s1_w = width * rng.random_range(0.18..0.24);
    let s1_x = width * rng.random_range(0.24..0.35);
    surfaces.push(Surface::slab(
        s1_x,
        (s1_x + s1_w).min(width * 0.56),
        h1 - t,
        h1,
    ));

    let h2 = if rng.random_bool(0.6) {
        h1 + r * rng.random_range(1.6..2.6)
    } else {
        r * rng.random_range(1.8..3.0)
    };
    let s2_w = width * rng.random_range(0.20..0.28);
    let s2_x = (surfaces[1].end + width * rng.random_range(0.04..0.09)).min(width * 0.66);
    surfaces.push(Surface::slab(
        s2_x,
        (s2_x + s2_w).min(width * 0.92),
        h2 - t,
        h2,
    ));

    if count == 3 {
        let h3 = r * rng.random_range(1.6..2.8);
        let s3_w = width * rng.random_range(0.13..0.17);
        let s3_x = width * rng.random_range(0.03..0.07);
        if s3_x + s3_w < surfaces[1].start - r * 1.5 {
            surfaces.push(Surface::slab(s3_x, s3_x + s3_w, h3 - t, h3));
        }
    }

    // Place entrance on the left (floor or low left step), waypoint ahead on the
    // right step (`surfaces[2]`), and exit back toward the left (step or floor).
    let has_left_step = surfaces.len() > 3;
    let ent_surf = if has_left_step && rng.random_bool(0.40) {
        3
    } else {
        0
    };
    let ent_x = if ent_surf == 0 {
        width * rng.random_range(0.06..0.14)
    } else {
        pick_x(surfaces[ent_surf], width, r, rng)
    };

    let wp_surf = 2;
    let wp_x = pick_x(surfaces[wp_surf], width, r, rng);

    let (exit_surf, exit_x) = if has_left_step && ent_surf != 3 && rng.random_bool(0.30) {
        (3, pick_x(surfaces[3], width, r, rng))
    } else if rng.random_bool(0.55) {
        (1, pick_x(surfaces[1], width, r, rng))
    } else if ent_surf == 0 {
        let lo = (ent_x + r * 7.5).min(width * 0.34);
        let hi = (surfaces[2].start - r * 4.0).clamp(lo + r, width * 0.44);
        (0, rng.random_range(lo..hi))
    } else {
        (0, width * rng.random_range(0.08..0.28))
    };

    Candidate {
        surfaces,
        portals: Portals {
            entrance: Portal {
                surface: ent_surf,
                x: ent_x,
            },
            exit: Portal {
                surface: exit_surf,
                x: exit_x,
            },
        },
        waypoints: vec![Waypoint {
            surface: wp_surf,
            x: wp_x,
        }],
    }
}

/// Tier 1 · Overhangs: solid floor (no pits), 2-story floating slabs with full
/// headroom underneath, climbable `5.5–6.2r` edges (or step+slab approaches),
/// 2 waypoints forcing at least one overhang switchback + controlled drop.
fn build_tier1_overhangs(width: f32, radius: f32, rng: &mut StdRng) -> Candidate {
    let r = radius;
    let t = r * SLAB_THICKNESS_RADII;
    let mut surfaces = Vec::with_capacity(MAX_SURFACES);
    surfaces.push(Surface::column(0.0, width, 0.0));

    let h1 = r * rng.random_range(5.6..6.2);
    let h2 = h1 + r * rng.random_range(5.4..6.1);

    // Main floating overhang across the middle with open room on at least one side.
    let ov_start = width * rng.random_range(0.24..0.34);
    let ov_end = width * rng.random_range(0.68..0.80);
    surfaces.push(Surface::slab(ov_start, ov_end, h1 - t, h1));

    // Optional intermediate helper step on one side so both direct climbs AND
    // step-up switchbacks appear across seeds.
    let step_left = rng.random_bool(0.5);
    let has_step = rng.random_bool(0.55);
    if has_step {
        let sh = r * rng.random_range(2.6..3.3);
        let sw = width * rng.random_range(0.11..0.15);
        let sx = if step_left {
            (ov_start - sw - r * rng.random_range(1.5..3.5)).max(r * 2.0)
        } else {
            (ov_end + r * rng.random_range(1.5..3.5)).min(width - sw - r * 2.0)
        };
        surfaces.push(Surface::slab(sx, sx + sw, sh - t, sh));
    }

    // Upper 2nd-story shelf offset to create a second switchback / drop.
    let top_left = rng.random_bool(0.5);
    let top_w = width * rng.random_range(0.22..0.32);
    let top_x = if top_left {
        width * rng.random_range(0.14..0.28)
    } else {
        width * rng.random_range(0.54..0.68)
    };
    let top_idx = surfaces.len();
    surfaces.push(Surface::slab(
        top_x,
        (top_x + top_w).min(width - r * 3.0),
        h2 - t,
        h2,
    ));

    // Place entrance directly underneath the overhang on ~70% of seeds so
    // reaching Waypoint 0 (on top of the overhang) forces walking AWAY from goal.x!
    let ent_under = rng.random_bool(0.7);
    let ent_surf = if ent_under || rng.random_bool(0.5) {
        0
    } else {
        top_idx
    };
    let ent_x = if ent_under {
        rng.random_range((ov_start + r * 4.0)..(ov_end - r * 4.0))
    } else {
        pick_x(surfaces[ent_surf], width, r, rng)
    };

    // Waypoint 0 on the overhang (aligned over entrance when ent_under).
    let wp0_x = if ent_under {
        ent_x.clamp(ov_start + r * 3.0, ov_end - r * 3.0)
    } else {
        pick_x(surfaces[1], width, r, rng)
    };
    let (wp0, wp1, exit) = if ent_surf == top_idx {
        // Start high → drop to overhang → drop to floor → exit on floor or step.
        (
            Waypoint {
                surface: 1,
                x: wp0_x,
            },
            Waypoint {
                surface: 0,
                x: width * rng.random_range(0.12..0.30),
            },
            Portal {
                surface: if rng.random_bool(0.5) { 0 } else { 1 },
                x: width * rng.random_range(0.74..0.90),
            },
        )
    } else {
        // Start low → switchback onto overhang → climb to upper shelf → exit floor or upper.
        let exit_surf = if rng.random_bool(0.6) { 0 } else { 1 };
        let exit_x = if exit_surf == 0 {
            if top_left {
                width * rng.random_range(0.76..0.92)
            } else {
                width * rng.random_range(0.08..0.24)
            }
        } else {
            pick_x(surfaces[1], width, r, rng)
        };
        (
            Waypoint {
                surface: 1,
                x: wp0_x,
            },
            Waypoint {
                surface: top_idx,
                x: pick_x(surfaces[top_idx], width, r, rng),
            },
            Portal {
                surface: exit_surf,
                x: exit_x,
            },
        )
    };

    Candidate {
        surfaces,
        portals: Portals {
            entrance: Portal {
                surface: ent_surf,
                x: ent_x,
            },
            exit,
        },
        waypoints: vec![wp0, wp1],
    }
}

/// Tier 2 · Forks: 2 stories, high-road/low-road branching where either a
/// vertical divider wall blocks the lower corridor (~50%) or a crossable short
/// floor pit sits under a low-headroom bridge (~50%, rewarding short hops over
/// full-height ceiling bonks), bridging overhangs and pits cleanly before
/// Tier 3's 3-story pit parkour.
fn build_tier2_forks(width: f32, radius: f32, rng: &mut StdRng) -> Candidate {
    let r = radius;
    let t = r * SLAB_THICKNESS_RADII;
    let wall_w = r * WALL_WIDTH_RADII;
    let mut surfaces = Vec::with_capacity(MAX_SURFACES);

    let block_lower = rng.random_bool(0.5);
    let add_pit = !block_lower;
    // Lower the bridge slightly on pit-under-bridge courses (`bottom = 3.9–4.4r`)
    // so full-height jumps clip the underside while controlled short hops sail
    // cleanly across the pit underneath.
    let h1 = if add_pit {
        r * rng.random_range(5.3..5.8)
    } else {
        r * rng.random_range(5.6..6.2)
    };
    let h2 = h1 + r * rng.random_range(5.6..6.2);

    let split_x = width * rng.random_range(0.45..0.55);
    // Floor surfaces (split cleanly around either a lower divider wall or a
    // crossable floor pit).
    if block_lower {
        surfaces.push(Surface::column(0.0, split_x, 0.0));
        surfaces.push(Surface::column(split_x + wall_w, width, 0.0));
        // Vertical wall blocking the lower corridor under the bridge.
        surfaces.push(Surface::slab(split_x, split_x + wall_w, 0.0, h1 - t));
    } else if add_pit {
        let pit_w = r * rng.random_range(5.5..8.0);
        surfaces.push(Surface::column(0.0, split_x - pit_w * 0.5, 0.0));
        surfaces.push(Surface::column(split_x + pit_w * 0.5, width, 0.0));
    } else {
        surfaces.push(Surface::column(0.0, width, 0.0));
    }
    let left_floor = 0;
    let right_floor = if block_lower || add_pit { 1 } else { 0 };

    // Left and right approach steps (optional on one side for climb variety).
    let step_l_h = r * rng.random_range(2.6..3.2);
    let step_r_h = r * rng.random_range(2.6..3.2);
    let step_l = Surface::slab(width * 0.14, width * 0.26, step_l_h - t, step_l_h);
    let step_r = Surface::slab(width * 0.74, width * 0.86, step_r_h - t, step_r_h);
    if rng.random_bool(0.75) {
        surfaces.push(step_l);
    }
    if rng.random_bool(0.75) {
        surfaces.push(step_r);
    }

    // Mid-level bridge across the middle.
    let bridge_start = width * rng.random_range(0.30..0.35);
    let bridge_end = width * rng.random_range(0.65..0.70);
    let bridge_idx = if !block_lower && rng.random_bool(0.75) {
        // Upper bridge blocked by a wall: split bridge into two halves with a divider.
        let b_mid = (bridge_start + bridge_end) * 0.5;
        let idx_l = surfaces.len();
        surfaces.push(Surface::slab(
            bridge_start,
            b_mid - wall_w * 0.5,
            h1 - t,
            h1,
        ));
        surfaces.push(Surface::slab(b_mid + wall_w * 0.5, bridge_end, h1 - t, h1));
        surfaces.push(Surface::slab(
            b_mid - wall_w * 0.5,
            b_mid + wall_w * 0.5,
            h1,
            h2 - t,
        ));
        idx_l
    } else {
        let idx = surfaces.len();
        surfaces.push(Surface::slab(bridge_start, bridge_end, h1 - t, h1));
        idx
    };

    // High tier (story 2) above the bridge.
    let high_w = width * rng.random_range(0.24..0.34);
    let high_x = width * rng.random_range(0.33..0.44);
    let high_idx = surfaces.len();
    surfaces.push(Surface::slab(
        high_x,
        (high_x + high_w).min(width - r * 4.0),
        h2 - t,
        h2,
    ));

    // Flexible portal placement (floor-to-floor across fork, low-to-high, or high-to-low).
    let mode = rng.random_range(0..3);
    let (entrance, wp0, wp1, exit) = match mode {
        0 => (
            Portal {
                surface: left_floor,
                x: width * rng.random_range(0.06..0.13),
            },
            Waypoint {
                surface: high_idx,
                x: pick_x(surfaces[high_idx], width, r, rng),
            },
            Waypoint {
                surface: bridge_idx,
                x: pick_x(surfaces[bridge_idx], width, r, rng),
            },
            Portal {
                surface: right_floor,
                x: width * rng.random_range(0.86..0.94),
            },
        ),
        1 => (
            Portal {
                surface: left_floor,
                x: width * rng.random_range(0.06..0.13),
            },
            Waypoint {
                surface: right_floor,
                x: width * rng.random_range(0.82..0.92),
            },
            Waypoint {
                surface: bridge_idx,
                x: pick_x(surfaces[bridge_idx], width, r, rng),
            },
            Portal {
                surface: high_idx,
                x: pick_x(surfaces[high_idx], width, r, rng),
            },
        ),
        _ => (
            Portal {
                surface: high_idx,
                x: pick_x(surfaces[high_idx], width, r, rng),
            },
            Waypoint {
                surface: left_floor,
                x: width * rng.random_range(0.07..0.16),
            },
            Waypoint {
                surface: right_floor,
                x: width * rng.random_range(0.84..0.93),
            },
            Portal {
                surface: bridge_idx,
                x: pick_x(surfaces[bridge_idx], width, r, rng),
            },
        ),
    };

    Candidate {
        surfaces,
        portals: Portals { entrance, exit },
        waypoints: vec![wp0, wp1],
    }
}

/// Tier 3 · Parkour 2D: multi-story overhangs, forks, real pits, sprint long
/// gaps, tower climbs, and controlled drops onto lower islands over pits.
fn build_tier3_parkour_2d(width: f32, radius: f32, rng: &mut StdRng) -> Candidate {
    let r = radius;
    let t = r * SLAB_THICKNESS_RADII;
    let mut surfaces = Vec::with_capacity(MAX_SURFACES);

    // Three ground islands separated by real pits (one long gap or two medium gaps).
    let long_left = rng.random_bool(0.5);
    let left_end = width * rng.random_range(0.22..0.27);
    let gap1 = if long_left {
        width * rng.random_range(0.15..0.19)
    } else {
        width * rng.random_range(0.08..0.12)
    };
    let mid_start = left_end + gap1;
    let mid_w = width * rng.random_range(0.14..0.20);
    let mid_end = (mid_start + mid_w).min(width * 0.68);
    let gap2 = if long_left {
        width * rng.random_range(0.08..0.12)
    } else {
        width * rng.random_range(0.14..0.18)
    };
    let right_start = (mid_end + gap2).min(width * 0.78);
    let mid_h = r * rng.random_range(0.0..1.4);

    surfaces.push(Surface::column(0.0, left_end, 0.0)); // 0: left runway
    surfaces.push(Surface::column(mid_start, mid_end, mid_h)); // 1: mid island
    surfaces.push(Surface::column(right_start, width, 0.0)); // 2: right runway

    // Floating mid-tier overhang(s) spanning above the islands & pits.
    let h1 = r * rng.random_range(5.6..6.2);
    let h2 = h1 + r * rng.random_range(5.5..6.1);
    let u1_start = (left_end - width * rng.random_range(0.06..0.10)).max(r * 6.0);
    let u1_end = (mid_start + width * rng.random_range(0.10..0.16)).min(width * 0.60);
    let u1_idx = surfaces.len();
    surfaces.push(Surface::slab(u1_start, u1_end, h1 - t, h1));

    let u2_start = (mid_end - width * rng.random_range(0.06..0.10)).max(u1_end + r * 5.8);
    let u2_end = (right_start + width * rng.random_range(0.08..0.14)).min(width - r * 5.0);
    let u2_idx = if u2_end - u2_start >= r * 6.0 {
        let idx = surfaces.len();
        surfaces.push(Surface::slab(u2_start, u2_end, h1 - t, h1));
        Some(idx)
    } else {
        None
    };

    // High tier platform creating a switchback / drop over pits.
    let high_start = width * rng.random_range(0.32..0.44);
    let high_end = (high_start + width * rng.random_range(0.22..0.30)).min(width - r * 6.0);
    let high_idx = surfaces.len();
    surfaces.push(Surface::slab(high_start, high_end, h2 - t, h2));

    // Optional wall on the mid-tier or tower pillar for routing variety.
    if rng.random_bool(0.4) {
        let h3 = h2 + r * rng.random_range(5.4..5.9);
        let p_start = width * rng.random_range(0.18..0.28);
        let p_end = p_start + width * rng.random_range(0.16..0.22);
        surfaces.push(Surface::slab(p_start, p_end, h3 - t, h3));
    }

    let alt_upper = u2_idx.unwrap_or(u1_idx);
    let (entrance, wp0, wp1, exit) = match rng.random_range(0..3) {
        0 => (
            Portal {
                surface: 0,
                x: width * rng.random_range(0.06..0.14),
            },
            Waypoint {
                surface: u1_idx,
                x: pick_x(surfaces[u1_idx], width, r, rng),
            },
            Waypoint {
                surface: high_idx,
                x: pick_x(surfaces[high_idx], width, r, rng),
            },
            Portal {
                surface: 2,
                x: width * rng.random_range(0.84..0.93),
            },
        ),
        1 => (
            Portal {
                surface: 0,
                x: width * rng.random_range(0.06..0.14),
            },
            Waypoint {
                surface: 1,
                x: pick_x(surfaces[1], width, r, rng),
            },
            Waypoint {
                surface: alt_upper,
                x: pick_x(surfaces[alt_upper], width, r, rng),
            },
            Portal {
                surface: high_idx,
                x: pick_x(surfaces[high_idx], width, r, rng),
            },
        ),
        _ => (
            Portal {
                surface: high_idx,
                x: pick_x(surfaces[high_idx], width, r, rng),
            },
            Waypoint {
                surface: 1,
                x: pick_x(surfaces[1], width, r, rng),
            },
            Waypoint {
                surface: 2,
                x: width * rng.random_range(0.84..0.93),
            },
            Portal {
                surface: u1_idx,
                x: pick_x(surfaces[u1_idx], width, r, rng),
            },
        ),
    };

    Candidate {
        surfaces,
        portals: Portals { entrance, exit },
        waypoints: vec![wp0, wp1],
    }
}

/// Tier 4 · Dense 2D: digit-scale bar and pillar grid spanning ~22–28r
/// vertically across 4 stories, mixed floor pits, 3 waypoints → portal exit.
fn build_tier4_dense_2d(width: f32, radius: f32, rng: &mut StdRng) -> Candidate {
    let r = radius;
    let t = r * SLAB_THICKNESS_RADII;
    let mut surfaces = Vec::with_capacity(MAX_SURFACES);

    // Base floor with 1 or 2 pits.
    let pit_x = width * rng.random_range(0.36..0.54);
    let pit_w = r * rng.random_range(8.0..13.0);
    surfaces.push(Surface::column(0.0, pit_x, 0.0));
    surfaces.push(Surface::column(pit_x + pit_w, width, 0.0));

    // Staggered horizontal bars across 4 vertical stories (evoking physical clock digits).
    let step_h = r * rng.random_range(5.4..5.9);
    let mut tier_indices: [Vec<usize>; 4] = Default::default();

    // Story 0.5 helper stepping bar on left or right.
    let low_h = r * rng.random_range(2.6..3.2);
    let low_x = if rng.random_bool(0.5) {
        width * rng.random_range(0.10..0.20)
    } else {
        width * rng.random_range(0.72..0.82)
    };
    let low_w = r * rng.random_range(6.5..9.5);
    surfaces.push(Surface::slab(
        low_x,
        (low_x + low_w).min(width - r * 3.0),
        low_h - t,
        low_h,
    ));

    for story in 1..=4usize {
        let y = step_h * story as f32;
        if y > r * 26.0 || surfaces.len() + 3 > MAX_SURFACES {
            break;
        }
        let bar_count = if story <= 2 { 3 } else { 2 };
        let phase = if story % 2 == 1 { 0.08 } else { 0.16 };
        let span = (0.84 - phase) / bar_count as f32;
        for b in 0..bar_count {
            let start = width * (phase + span * b as f32 + rng.random_range(-0.02..0.02));
            let bar_w = r * rng.random_range(7.0..13.5);
            let end = (start + bar_w).min(width - r * 3.5);
            if end - start >= r * 5.0 && surfaces.len() < MAX_SURFACES {
                let idx = surfaces.len();
                surfaces.push(Surface::slab(start.max(r * 3.5), end, y - t, y));
                tier_indices[story - 1].push(idx);
            }
        }
    }

    // Optional vertical divider wall on story 1 or 2.
    if surfaces.len() < MAX_SURFACES && !tier_indices[0].is_empty() && rng.random_bool(0.5) {
        let b = surfaces[tier_indices[0][0]];
        let wx = (b.start + b.end) * 0.5;
        if wx - b.start > r * 3.5 && b.end - wx > r * 3.5 {
            // Only add wall cleanly beside a bar rather than splitting mid-bar.
            let w_start = (b.end + r * 1.2).min(width - r * 4.0);
            surfaces.push(Surface::slab(
                w_start,
                w_start + r * WALL_WIDTH_RADII,
                b.height - step_h + r * 0.4,
                b.height,
            ));
        }
    }

    let pick_from =
        |list: &[usize], rng: &mut StdRng| -> usize { list[rng.random_range(0..list.len())] };
    let s1 = if !tier_indices[0].is_empty() {
        pick_from(&tier_indices[0], rng)
    } else {
        0
    };
    let s2 = if !tier_indices[1].is_empty() {
        pick_from(&tier_indices[1], rng)
    } else {
        s1
    };
    let s3 = if !tier_indices[2].is_empty() {
        pick_from(&tier_indices[2], rng)
    } else {
        s2
    };
    let top_s = if !tier_indices[3].is_empty() {
        pick_from(&tier_indices[3], rng)
    } else {
        s3
    };

    let start_high = rng.random_bool(0.35);
    let (entrance, waypoints, exit) = if start_high {
        (
            Portal {
                surface: top_s,
                x: pick_x(surfaces[top_s], width, r, rng),
            },
            vec![
                Waypoint {
                    surface: s2,
                    x: pick_x(surfaces[s2], width, r, rng),
                },
                Waypoint {
                    surface: s1,
                    x: pick_x(surfaces[s1], width, r, rng),
                },
                Waypoint {
                    surface: 1,
                    x: pick_x(surfaces[1], width, r, rng),
                },
            ],
            Portal {
                surface: 0,
                x: width * rng.random_range(0.06..0.16),
            },
        )
    } else {
        (
            Portal {
                surface: 0,
                x: width * rng.random_range(0.06..0.16),
            },
            vec![
                Waypoint {
                    surface: s1,
                    x: pick_x(surfaces[s1], width, r, rng),
                },
                Waypoint {
                    surface: s2,
                    x: pick_x(surfaces[s2], width, r, rng),
                },
                Waypoint {
                    surface: s3,
                    x: pick_x(surfaces[s3], width, r, rng),
                },
            ],
            {
                let exit_s = if rng.random_bool(0.65) { top_s } else { 1 };
                Portal {
                    surface: exit_s,
                    x: pick_x(surfaces[exit_s], width, r, rng),
                }
            },
        )
    };

    Candidate {
        surfaces,
        portals: Portals { entrance, exit },
        waypoints,
    }
}

/// Decomposes a 6×9 glyph `CellMask` into pairwise-disjoint axis-aligned cell
/// rectangles `(x0, y0, x1, y1)` that cover the exact lit cells of `mask`.
///
/// Pass 1 extracts exposed horizontal top shelves (`width >= 2` with no lit
/// cell directly above) from top to bottom so walkable digit tops stay single
/// continuous slabs; Pass 2 covers remaining cells by maximal area (favoring
/// tall vertical pillars/walls).
fn decompose_exposed_first(mask: CellMask) -> Vec<(i8, i8, i8, i8)> {
    let mut rem = mask.0;
    let mut rects = Vec::with_capacity(10);
    let bit = |x: i8, y: i8| 1u64 << (y * 6 + x);

    // Pass 1: exposed walkable horizontal shelves, top-down.
    for y in (0..9i8).rev() {
        let mut x = 0i8;
        while x < 6 {
            let is_exposed =
                |cx: i8| (rem & bit(cx, y)) != 0 && (y == 8 || (mask.0 & bit(cx, y + 1)) == 0);
            if is_exposed(x) {
                let x0 = x;
                while x + 1 < 6 && is_exposed(x + 1) {
                    x += 1;
                }
                let x1 = x;
                if x1 - x0 + 1 >= 2 {
                    let mut y0 = y;
                    while y0 > 0 && (x0..=x1).all(|cx| (rem & bit(cx, y0 - 1)) != 0) {
                        y0 -= 1;
                    }
                    rects.push((x0, y0, x1, y));
                    for cy in y0..=y {
                        for cx in x0..=x1 {
                            rem &= !bit(cx, cy);
                        }
                    }
                }
            }
            x += 1;
        }
    }

    // Pass 2: remaining cells covered by maximal-area rectangles (preferring tall walls).
    while rem != 0 {
        let mut best: Option<((i32, i32, i32), (i8, i8, i8, i8))> = None;
        for y0 in 0..9i8 {
            for x0 in 0..6i8 {
                if (rem & bit(x0, y0)) == 0 {
                    continue;
                }
                let mut max_x1 = 5i8;
                for y1 in y0..9i8 {
                    let mut x1 = x0;
                    while x1 <= max_x1 && (rem & bit(x1, y1)) != 0 {
                        x1 += 1;
                    }
                    x1 -= 1;
                    if x1 < x0 {
                        break;
                    }
                    max_x1 = x1;
                    let w = i32::from(x1 - x0 + 1);
                    let h = i32::from(y1 - y0 + 1);
                    let score = (w * h, h, w);
                    if best.is_none_or(|(b_score, _)| score > b_score) {
                        best = Some((score, (x0, y0, x1, y1)));
                    }
                }
            }
        }
        let Some((_, (x0, y0, x1, y1))) = best else {
            break;
        };
        rects.push((x0, y0, x1, y1));
        for cy in y0..=y1 {
            for cx in x0..=x1 {
                rem &= !bit(cx, cy);
            }
        }
    }

    rects
}

/// Converts every lit glyph cell in `display` (for any `ClockFont`: Classic,
/// Matrix, Sans, or Serif, including `--:--` unknown time) into exact physical
/// `Surface::digit_slab` rectangles aligned with `layout` in un-mirrored course
/// coordinates (`direction = +1.0`).
fn physical_digit_surfaces(
    layout: Layout,
    width: f32,
    display: DisplaySnapshot,
) -> Vec<(usize, SegmentKind, Surface)> {
    let half = CELL_HALF * layout.pitch;
    let mut out = Vec::with_capacity(DIGIT_SLOT_COUNT * 10);
    let push_rect = |out: &mut Vec<(usize, SegmentKind, Surface)>,
                     slot: usize,
                     kind: SegmentKind,
                     origin: engine_common::RenderPoint,
                     min_cx: i8,
                     min_cy: i8,
                     max_cx: i8,
                     max_cy: i8| {
        let wx0 = origin.x + (f32::from(min_cx) + 0.5) * layout.pitch - half;
        let wx1 = origin.x + (f32::from(max_cx) + 0.5) * layout.pitch + half;
        let wy0 = origin.y + (f32::from(min_cy) + 0.5) * layout.pitch - half;
        let wy1 = origin.y + (f32::from(max_cy) + 0.5) * layout.pitch + half;
        let start = wx0 + width * 0.5;
        let end = wx1 + width * 0.5;
        let bottom = wy0 - layout.floor_y;
        let top = wy1 - layout.floor_y;
        if bottom >= 0.0 && top > bottom && start >= 0.0 && end <= width {
            out.push((slot, kind, Surface::digit_slab(start, end, bottom, top)));
        }
    };

    for (slot, maybe_digit) in display.digits.into_iter().enumerate() {
        let origin = layout.digit_origin(slot);
        if display.font == ClockFont::Classic {
            let mask = match maybe_digit {
                Some(d) if d < 10 => digits::digit_mask(d),
                Some(d) if d == digits::DASH => 1 << (SegmentKind::Middle as u8),
                _ => continue,
            };
            for kind in SegmentKind::ALL {
                if mask & (1 << kind as u8) == 0 {
                    continue;
                }
                let cells = digits::cells(kind);
                let (mut min_cx, mut max_cx) = (i8::MAX, i8::MIN);
                let (mut min_cy, mut max_cy) = (i8::MAX, i8::MIN);
                for c in cells {
                    min_cx = min_cx.min(c.x);
                    max_cx = max_cx.max(c.x);
                    min_cy = min_cy.min(c.y);
                    max_cy = max_cy.max(c.y);
                }
                push_rect(&mut out, slot, kind, origin, min_cx, min_cy, max_cx, max_cy);
            }
        } else {
            let mask = fonts::glyph(display.font, maybe_digit);
            if mask.0 == 0 {
                continue;
            }
            for (x0, y0, x1, y1) in decompose_exposed_first(mask) {
                let kind = if y1 >= 7 {
                    SegmentKind::Top
                } else if y1 >= 3 {
                    SegmentKind::Middle
                } else {
                    SegmentKind::Bottom
                };
                push_rect(&mut out, slot, kind, origin, x0, y0, x1, y1);
            }
        }
    }
    out
}

/// Builds the solid floor, exact physical digit bars, and minimal wooden access
/// scaffolding (below-digits stairs, staggered central colon elevator, and
/// outer flank steps) without overlapping any digit bar.
fn build_digit_geometry(
    layout: Layout,
    width: f32,
    radius: f32,
    display: DisplaySnapshot,
) -> (Vec<Surface>, Vec<(usize, usize, SegmentKind)>) {
    let r = radius;
    let t = r * SLAB_THICKNESS_RADII;
    let mut surfaces = Vec::with_capacity(MAX_SURFACES);
    surfaces.push(Surface::column(0.0, width, 0.0));

    let digit_bars = physical_digit_surfaces(layout, width, display);
    let mut digit_meta = Vec::with_capacity(digit_bars.len());
    for &(slot, kind, surf) in &digit_bars {
        if surfaces.len() < MAX_SURFACES {
            let idx = surfaces.len();
            surfaces.push(surf);
            digit_meta.push((idx, slot, kind));
        }
    }

    let half = CELL_HALF * layout.pitch;
    let bottom_top = (layout.face_origin.y + 0.5 * layout.pitch + half) - layout.floor_y;
    let middle_top = (layout.face_origin.y + 4.5 * layout.pitch + half) - layout.floor_y;
    let top_top = (layout.face_origin.y + 8.5 * layout.pitch + half) - layout.floor_y;
    let bottom_bot = bottom_top - 2.0 * half;

    // Digit horizontal bounds in course coordinates (direction = +1.0).
    let slot_left =
        |slot: usize| layout.digit_origin(slot).x + 0.5 * layout.pitch - half + width * 0.5;
    let slot_right =
        |slot: usize| layout.digit_origin(slot).x + 5.5 * layout.pitch + half + width * 0.5;
    // Keep the two blinking colon dots (`x = 14.5..15.5`, `y = 2.25..3.25` and
    // `5.75..6.75` in grid units) completely uncovered by wooden rungs.
    let colon_dot_cx = layout.face_origin.x + 15.0 * layout.pitch + width * 0.5;
    let colon_dot_lo = colon_dot_cx - half;
    let colon_dot_hi = colon_dot_cx + half;
    let dot_bands = [2.25_f32, 5.75_f32].map(|y| {
        let cy = layout.face_origin.y + (y + 0.5) * layout.pitch - layout.floor_y;
        (cy - half - r * 0.15, cy + half + r * 0.15)
    });
    let colon_lo = slot_right(1) + r * 0.25;
    let colon_hi = slot_left(2) - r * 0.25;
    let colon_left_clear = (colon_dot_lo - r * 0.18).max(colon_lo);
    let colon_right_clear = (colon_dot_hi + r * 0.18).min(colon_hi);
    // Keep rungs in the two colon-dot vertical bands strictly clear of the dots,
    // while adjacent rungs (vertically well above/below both dots) extend to
    // keep a tight ~0.85r stagger gap so every Climb/Jump stays rock-solid.
    let colon_right_stagger = (colon_left_clear + r * 0.85).min(colon_hi);
    let colon_left_stagger = (colon_right_clear - r * 0.85).max(colon_lo);

    let mut push_wood = |start: f32, end: f32, top: f32| {
        let s = start.max(r * 0.4);
        let e = end.min(width - r * 0.4);
        let b = top - t;
        if surfaces.len() >= MAX_SURFACES || e - s < r * 3.4 || b < r * 1.4 {
            return;
        }
        // Never overlap any existing digit or wooden slab (skip floor column 0).
        let overlaps_existing = surfaces.iter().skip(1).any(|other| {
            let ob = other.bottom.unwrap_or(0.0);
            e > other.start - r * 0.15
                && s < other.end + r * 0.15
                && top > ob - r * 0.15
                && b < other.height + r * 0.15
        });
        if !overlaps_existing {
            surfaces.push(Surface::slab(s, e, b, top));
        }
    };

    // 1. Central colon staggered candidate rungs from floor up to `top_top`.
    //    Rungs whose vertical band intersects a blinking colon dot stay strictly
    //    outside the dot horizontally (~4.6r wide), while rungs vertically clear
    //    of both dots extend to keep a clean ~0.85r horizontal stagger gap.
    //    Redundant rungs are pruned away after route selection whenever the
    //    digits themselves carry the climb.
    let mut colon_heights = Vec::with_capacity(8);
    if bottom_top > r * 3.5 && bottom_top <= r * 32.0 {
        let n_below = ((bottom_top / (r * 5.0)).ceil() as usize).clamp(2, 5);
        for k in 1..n_below {
            colon_heights.push(bottom_top * (k as f32 / n_below as f32));
        }
        colon_heights.push(bottom_top);
        colon_heights.push(0.5 * (bottom_top + middle_top));
        colon_heights.push(middle_top);
        // Uniform half-story rhythm all the way to `top_top`, giving identical
        // clearance for up-climbs and down-jumps and level jumps onto both
        // Hours and Minutes `Top` bars.
        colon_heights.push(0.5 * (middle_top + top_top));
        colon_heights.push(top_top);
    }
    let dot_rungs_on_left = colon_heights
        .iter()
        .enumerate()
        .find_map(|(idx, &h)| {
            let b = h - t;
            dot_bands
                .iter()
                .any(|&(ylo, yhi)| h > ylo && b < yhi)
                .then_some(idx % 2 == 0)
        })
        .unwrap_or(true);
    for (idx, h) in colon_heights.into_iter().enumerate() {
        let b = h - t;
        let hits_dot_y = dot_bands.iter().any(|&(ylo, yhi)| h > ylo && b < yhi);
        let (s, e) = if idx % 2 == 0 {
            let end = if hits_dot_y || dot_rungs_on_left {
                colon_left_clear
            } else {
                colon_left_stagger
            };
            (colon_lo, end)
        } else {
            let start = if hits_dot_y || !dot_rungs_on_left {
                colon_right_clear
            } else {
                colon_right_stagger
            };
            (start, colon_hi)
        };
        push_wood(s, e, h);
    }

    // 2. Left and right below-digits approach steps (strictly disjoint horizontally
    //    from the outer flanks so every step has clean upward headroom) plus
    //    targeted upper-flank steps when an outer digit (`2`, `5`, `6`) has an
    //    open `Middle` bar facing the room margin.
    let left_margin = slot_left(0) - r * 0.4;
    let right_margin_start = slot_right(3) + r * 0.4;
    if bottom_top > r * 4.5 && bottom_top <= r * 24.0 {
        let step1 = (bottom_top * 0.36).clamp(r * 3.6, r * 5.2);
        let step2 = (bottom_top - r * 4.8)
            .max(step1 + r * 3.6)
            .min(bottom_bot - r * 2.2);
        push_wood(slot_left(0) + r * 1.5, slot_left(0) + r * 10.5, step1);
        push_wood(slot_right(3) - r * 10.5, slot_right(3) - r * 1.5, step1);
        if left_margin >= r * 4.2 && step2 > step1 + r * 1.8 {
            push_wood(r * 0.5, left_margin, step2);
        }
        if width - right_margin_start >= r * 4.2 && step2 > step1 + r * 1.8 {
            push_wood(right_margin_start, width - r * 0.5, step2);
        }
    }
    // Inspect emitted digit slabs directly so outer-flank helper steps and crown
    // connectors adapt automatically to Classic, Matrix, Sans, and Serif fonts.
    let mid_upper = 0.5 * (middle_top + top_top);
    let slot_has_open_flank_middle = |slot: usize, check_left: bool| -> bool {
        let has_mid = digit_bars.iter().any(|&(s, _, surf)| {
            s == slot
                && surf.end - surf.start >= r * 3.4
                && (surf.height - middle_top).abs() <= r * 3.6
        });
        if !has_mid {
            return false;
        }
        let flank_lo = if check_left {
            slot_left(slot) - r * 0.5
        } else {
            slot_right(slot) - r * 3.0
        };
        let flank_hi = if check_left {
            slot_left(slot) + r * 3.0
        } else {
            slot_right(slot) + r * 0.5
        };
        let upper_blocked = digit_bars.iter().any(|&(s, _, surf)| {
            let bot = surf.bottom.unwrap_or(0.0);
            s == slot
                && surf.end > flank_lo
                && surf.start < flank_hi
                && surf.height > middle_top + r * 1.5
                && bot < top_top - r * 2.0
        });
        !upper_blocked
    };
    if slot_has_open_flank_middle(0, true) && left_margin >= r * 4.2 {
        push_wood(r * 0.5, left_margin, mid_upper);
    }
    if slot_has_open_flank_middle(3, false) && width - right_margin_start >= r * 4.2 {
        push_wood(right_margin_start, width - r * 0.5, mid_upper);
    }

    // 3. Crown connectors above the vertical bars so outer digits (`0` or `3`)
    //    with walkable top shelves connect reliably across wide inter-digit
    //    spans under measured jump heights, and across topless inner digits
    //    (e.g. Classic `1` or `4` in `04:44`, `07:17`).
    let top_shelf_span = |slot: usize| -> Option<(f32, f32)> {
        digit_bars
            .iter()
            .filter_map(|&(s, _, surf)| {
                (s == slot && surf.height >= top_top - r * 0.6 && surf.end - surf.start >= r * 3.4)
                    .then_some((surf.start, surf.end))
            })
            .max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0)))
    };
    if let Some((_, r0)) = top_shelf_span(0) {
        if let Some((l1, _)) = top_shelf_span(1) {
            if l1 - r0 > r * 6.2 {
                let mid = 0.5 * (r0 + l1);
                push_wood(mid - r * 2.2, mid + r * 2.2, top_top - r * 0.4);
            }
        } else {
            let gap01 = (slot_right(0) + slot_left(1)) * 0.5;
            push_wood(gap01 - r * 2.2, gap01 + r * 2.2, top_top - r * 0.4);
            let mid1 = (slot_left(1) + slot_right(1)) * 0.5;
            push_wood(mid1 - r * 5.5, mid1 + r * 5.5, top_top);
        }
    }
    if let Some((l3, _)) = top_shelf_span(3) {
        if let Some((_, r2)) = top_shelf_span(2) {
            if l3 - r2 > r * 6.2 {
                let mid = 0.5 * (r2 + l3);
                push_wood(mid - r * 2.2, mid + r * 2.2, top_top - r * 0.4);
            }
        } else {
            let gap23 = (slot_right(2) + slot_left(3)) * 0.5;
            push_wood(gap23 - r * 2.2, gap23 + r * 2.2, top_top - r * 0.4);
            let mid2 = (slot_left(2) + slot_right(2)) * 0.5;
            push_wood(mid2 - r * 5.5, mid2 + r * 5.5, top_top);
        }
    }

    (surfaces, digit_meta)
}

/// Computes the set of walkable surfaces mutually reachable with the floor
/// (surface 0) under `graph`, automatically excluding sealed interiors inside
/// digits such as `0`, `8`, bottom of `6`, and top of `9`.
fn floor_connected_surfaces(course: &Course, graph: &Graph, radius: f32) -> Vec<usize> {
    let n = course.surfaces.len();
    let mut from_floor = vec![false; n];
    let mut queue = std::collections::VecDeque::new();
    from_floor[0] = true;
    queue.push_back(0usize);
    while let Some(u) = queue.pop_front() {
        for &ei in &graph.outgoing[u] {
            let v = graph.edges[ei].to;
            if !from_floor[v] {
                from_floor[v] = true;
                queue.push_back(v);
            }
        }
    }
    let mut rev_adj = vec![Vec::new(); n];
    for e in &graph.edges {
        rev_adj[e.to].push(e.from);
    }
    let mut to_floor = vec![false; n];
    to_floor[0] = true;
    queue.push_back(0usize);
    while let Some(u) = queue.pop_front() {
        for &v in &rev_adj[u] {
            if !to_floor[v] {
                to_floor[v] = true;
                queue.push_back(v);
            }
        }
    }
    (0..n)
        .filter(|&i| from_floor[i] && to_floor[i] && course.surfaces[i].inside(radius).is_some())
        .collect()
}

fn clear_anchor_x(
    course: &Course,
    surface: usize,
    width: f32,
    radius: f32,
    headroom: f32,
    rng: &mut StdRng,
) -> Option<f32> {
    let s = *course.surfaces.get(surface)?;
    let (lo, hi) = s.inside(radius)?;
    let min_x = lo.max(radius * 2.4);
    let max_x = hi.min(width - radius * 2.4);
    if max_x < min_x {
        return None;
    }
    let mid = (min_x + max_x) * 0.5;
    let candidates = [
        if max_x > min_x + 0.05 {
            rng.random_range(min_x..max_x)
        } else {
            mid
        },
        mid,
        min_x + (max_x - min_x) * 0.25,
        min_x + (max_x - min_x) * 0.75,
        min_x,
        max_x,
    ];
    candidates.into_iter().find(|&x| {
        walk_clear(course, surface, x, x, radius)
            && headroom_clear(course, surface, x, radius, headroom)
    })
}

fn clear_floor_portal_x(
    course: &Course,
    x_min: f32,
    x_max: f32,
    radius: f32,
    rng: &mut StdRng,
) -> Option<f32> {
    let mut xs = Vec::with_capacity(16);
    if x_max > x_min + 0.1 {
        xs.push(rng.random_range(x_min..x_max));
    }
    for i in 0..=12 {
        let f = i as f32 / 12.0;
        xs.push(x_min + (x_max - x_min) * f);
    }
    xs.into_iter().find(|&x| {
        walk_clear(course, 0, x, x, radius)
            && headroom_clear(course, 0, x, radius, PORTAL_HEADROOM_RADII)
    })
}

fn build_tier5_digits(
    layout: Layout,
    width: f32,
    radius: f32,
    display: DisplaySnapshot,
    caps: Capabilities,
    rng: &mut StdRng,
) -> Option<Candidate> {
    let (surfaces, digit_meta) = build_digit_geometry(layout, width, radius, display);
    let probe = Course {
        surfaces: surfaces.clone(),
        pattern: ClockDuckCoursePattern::Digits,
        attempts: 0,
        fallback: false,
        portals: None,
        waypoints: Vec::new(),
    };
    let graph = Graph::build(&probe, radius, caps);
    let connected = floor_connected_surfaces(&probe, &graph, radius);

    // Separate reachable horizontal digit bars (preferred waypoint hosts) from
    // reachable elevated wooden steps (fallback when digits have no horizontal bars, e.g. 11:11).
    let mut digit_hosts: Vec<(usize, usize, SegmentKind, f32)> = Vec::new();
    let mut wood_hosts: Vec<(usize, f32)> = Vec::new();
    for &idx in &connected {
        if idx == 0 {
            continue;
        }
        let Some(x) = clear_anchor_x(&probe, idx, width, radius, WAYPOINT_HEADROOM_RADII, rng)
        else {
            continue;
        };
        if probe.surfaces[idx].digit {
            let (slot, kind) = digit_meta
                .iter()
                .find_map(|&(di, s, k)| (di == idx).then_some((s, k)))
                .unwrap_or((0, SegmentKind::Top));
            digit_hosts.push((idx, slot, kind, x));
        } else {
            wood_hosts.push((idx, x));
        }
    }

    // Place one portal on the floor and the second portal perched directly on an
    // elevated physical Clock digit bar (or highest wooden rung on `11:11`), so
    // forward visits climb UP into the clock face and reversed visits descend
    // cleanly back to the floor within the 67.5 s visit horizon.
    let floor_left = rng.random_bool(0.5);
    let ent_x = if floor_left {
        clear_floor_portal_x(&probe, radius * 3.0, width * 0.42, radius, rng)?
    } else {
        clear_floor_portal_x(&probe, width * 0.58, width - radius * 3.0, radius, rng)?
    };

    let mut portal_digit_hosts: Vec<(usize, usize, SegmentKind, f32)> = Vec::new();
    for &(idx, slot, kind, _) in &digit_hosts {
        if let Some(px) = clear_anchor_x(&probe, idx, width, radius, PORTAL_HEADROOM_RADII, rng) {
            portal_digit_hosts.push((idx, slot, kind, px));
        }
    }
    let exit_portal = if !portal_digit_hosts.is_empty() {
        // Prefer an upper digit bar on the opposite half from the floor portal.
        let opposite: Vec<_> = portal_digit_hosts
            .iter()
            .copied()
            .filter(|&(_, slot, _, _)| if floor_left { slot >= 2 } else { slot <= 1 })
            .collect();
        let pool = if !opposite.is_empty() {
            &opposite
        } else {
            &portal_digit_hosts
        };
        let (idx, _, _, x) = pool[rng.random_range(0..pool.len())];
        Portal { surface: idx, x }
    } else {
        // All-1s reading (`11:11`) with no walkable horizontal digit bars: place
        // the elevated exit portal on a high wooden colon rung.
        let mut wood_portals: Vec<(usize, f32)> = wood_hosts
            .iter()
            .filter_map(|&(idx, _)| {
                let px = clear_anchor_x(&probe, idx, width, radius, PORTAL_HEADROOM_RADII, rng)?;
                Some((idx, px))
            })
            .collect();
        wood_portals.sort_by(|a, b| {
            probe.surfaces[b.0]
                .height
                .total_cmp(&probe.surfaces[a.0].height)
        });
        let &(idx, x) = wood_portals.first()?;
        Portal { surface: idx, x }
    };

    // Precompute all-pairs shortest hop distances on `graph` so waypoint
    // choices stay within a fast bidirectional hop budget (~<= 13 hops) and
    // never stitch together opposite-corner dead ends (e.g. `01:12`).
    let n_surf = probe.surfaces.len();
    let hop_dist = |start: usize| -> Vec<u32> {
        let mut d = vec![u32::MAX; n_surf];
        let mut q = std::collections::VecDeque::new();
        d[start] = 0;
        q.push_back(start);
        while let Some(u) = q.pop_front() {
            let next = d[u] + 1;
            for &ei in &graph.outgoing[u] {
                let v = graph.edges[ei].to;
                if d[v] == u32::MAX {
                    d[v] = next;
                    q.push_back(v);
                }
            }
        }
        d
    };
    let all_hops: Vec<Vec<u32>> = (0..n_surf).map(hop_dist).collect();
    let route_within_budget = |wps: &[Waypoint]| -> bool {
        let mut ordered: Vec<usize> = wps.iter().map(|w| w.surface).collect();
        ordered.sort_by(|&a, &b| {
            probe.surfaces[a]
                .height
                .total_cmp(&probe.surfaces[b].height)
        });
        let chain_hops = |start: usize, mids: &[usize], end: usize| -> u32 {
            let mut cur = start;
            let mut sum = 0u32;
            for &m in mids {
                let h = all_hops[cur][m];
                if h == u32::MAX {
                    return u32::MAX;
                }
                sum = sum.saturating_add(h);
                cur = m;
            }
            let h = all_hops[cur][end];
            if h == u32::MAX {
                u32::MAX
            } else {
                sum.saturating_add(h)
            }
        };
        let fwd = chain_hops(0, &ordered, exit_portal.surface);
        let rev_mids: Vec<usize> = ordered.iter().copied().rev().collect();
        let rev = chain_hops(exit_portal.surface, &rev_mids, 0);
        fwd <= 13 && rev <= 13
    };

    // Pick 2 waypoints on distinct surfaces along the climb, preferring open
    // lower/middle lit digit bars (`Bottom` / `Middle` on 2, 3, 5, 6, 9) for the
    // first stop when available and within the bidirectional hop budget.
    let mut waypoints = Vec::with_capacity(2);
    let mut used_surfaces = vec![0usize, exit_portal.surface];
    let pick_fitting = |pool: &[(usize, f32)],
                        used: &[usize],
                        existing: &[Waypoint],
                        rng: &mut StdRng|
     -> Option<Waypoint> {
        let fitting: Vec<_> = pool
            .iter()
            .copied()
            .filter(|&(idx, _)| {
                if used.contains(&idx) {
                    return false;
                }
                let mut trial = existing.to_vec();
                trial.push(Waypoint {
                    surface: idx,
                    x: 0.0,
                });
                route_within_budget(&trial)
            })
            .collect();
        if fitting.is_empty() {
            return None;
        }
        let (idx, x) = fitting[rng.random_range(0..fitting.len())];
        Some(Waypoint { surface: idx, x })
    };

    let low_mid_pool: Vec<(usize, f32)> = digit_hosts
        .iter()
        .copied()
        .filter(|&(_, _, kind, _)| matches!(kind, SegmentKind::Bottom | SegmentKind::Middle))
        .map(|(idx, _, _, x)| (idx, x))
        .collect();
    let near_digit_pool: Vec<(usize, f32)> = digit_hosts
        .iter()
        .copied()
        .filter(|&(_, slot, _, _)| if floor_left { slot <= 1 } else { slot >= 2 })
        .map(|(idx, _, _, x)| (idx, x))
        .collect();
    let all_digit_pool: Vec<(usize, f32)> = digit_hosts
        .iter()
        .copied()
        .map(|(idx, _, _, x)| (idx, x))
        .collect();

    if let Some(wp) = (!low_mid_pool.is_empty() && rng.random_bool(0.75))
        .then(|| pick_fitting(&low_mid_pool, &used_surfaces, &waypoints, rng))
        .flatten()
        .or_else(|| pick_fitting(&near_digit_pool, &used_surfaces, &waypoints, rng))
        .or_else(|| pick_fitting(&all_digit_pool, &used_surfaces, &waypoints, rng))
    {
        used_surfaces.push(wp.surface);
        waypoints.push(wp);
    }
    if waypoints.len() < 2
        && let Some(wp) = pick_fitting(&all_digit_pool, &used_surfaces, &waypoints, rng)
    {
        used_surfaces.push(wp.surface);
        waypoints.push(wp);
    }
    if waypoints.len() < 2 && !wood_hosts.is_empty() {
        wood_hosts.sort_by(|a, b| {
            probe.surfaces[b.0]
                .height
                .total_cmp(&probe.surfaces[a.0].height)
        });
        let top_wood: Vec<(usize, f32)> = wood_hosts.iter().copied().take(8).collect();
        while waypoints.len() < 2 {
            let Some(wp) = pick_fitting(&top_wood, &used_surfaces, &waypoints, rng)
                .or_else(|| pick_fitting(&wood_hosts, &used_surfaces, &waypoints, rng))
            else {
                break;
            };
            used_surfaces.push(wp.surface);
            waypoints.push(wp);
        }
    }
    if waypoints.is_empty() {
        return None;
    }
    // Order waypoints from lower to higher so the climb from floor -> elevated exit
    // flows smoothly upward (and `reverse_route` flows smoothly downward!).
    waypoints.sort_by(|a, b| {
        probe.surfaces[a.surface]
            .height
            .total_cmp(&probe.surfaces[b.surface].height)
    });

    Some(Candidate {
        surfaces,
        portals: Portals {
            entrance: Portal {
                surface: 0,
                x: ent_x,
            },
            exit: exit_portal,
        },
        waypoints,
    })
}

fn shuffle_indices(indices: &mut [usize], rng: &mut StdRng) {
    for i in (1..indices.len()).rev() {
        let j = rng.random_range(0..=i);
        indices.swap(i, j);
    }
}

fn remove_surface(course: &Course, drop_idx: usize) -> Option<Course> {
    if drop_idx == 0 || drop_idx >= course.surfaces.len() || course.surfaces[drop_idx].digit {
        return None;
    }
    let portals = course.portals?;
    if portals.entrance.surface == drop_idx
        || portals.exit.surface == drop_idx
        || course.waypoints.iter().any(|wp| wp.surface == drop_idx)
    {
        return None;
    }
    let remap = |s: usize| if s > drop_idx { s - 1 } else { s };
    let mut surfaces = course.surfaces.clone();
    surfaces.remove(drop_idx);
    let waypoints = course
        .waypoints
        .iter()
        .map(|wp| Waypoint {
            surface: remap(wp.surface),
            x: wp.x,
        })
        .collect();
    Some(Course {
        surfaces,
        pattern: course.pattern,
        attempts: course.attempts,
        fallback: course.fallback,
        portals: Some(Portals {
            entrance: Portal {
                surface: remap(portals.entrance.surface),
                x: portals.entrance.x,
            },
            exit: Portal {
                surface: remap(portals.exit.surface),
                x: portals.exit.x,
            },
        }),
        waypoints,
    })
}

/// Greedily removes every non-floor wooden slab whose removal preserves
/// bidirectional reachability within a tight hop budget. Central colon rungs
/// are attempted first (in randomized order) so open digit bars carry the climb
/// whenever possible and no single fixed ladder dominates every seed.
fn prune_redundant_wood(
    mut course: Course,
    layout: Layout,
    width: f32,
    radius: f32,
    rng: &mut StdRng,
) -> Course {
    let Some((base_fwd, base_rev)) = validate_digits_bidirectional_hops(&course, width, radius)
    else {
        return course;
    };
    let max_fwd = base_fwd.max((base_fwd + 1).min(10));
    let max_rev = base_rev.max((base_rev + 1).min(10));

    let half = CELL_HALF * layout.pitch;
    let colon_lo = layout.digit_origin(1).x + 5.5 * layout.pitch + half + width * 0.5;
    let colon_hi = layout.digit_origin(2).x + 0.5 * layout.pitch - half + width * 0.5;

    let mut colon_wood = Vec::new();
    let mut other_wood = Vec::new();
    for (idx, s) in course.surfaces.iter().enumerate().skip(1) {
        if s.digit {
            continue;
        }
        let mid = 0.5 * (s.start + s.end);
        if mid >= colon_lo && mid <= colon_hi {
            colon_wood.push(idx);
        } else {
            other_wood.push(idx);
        }
    }
    shuffle_indices(&mut colon_wood, rng);
    shuffle_indices(&mut other_wood, rng);

    let mut order = colon_wood;
    order.extend(other_wood);

    let mut pos = 0;
    while pos < order.len() {
        let drop_idx = order[pos];
        pos += 1;
        let Some(trimmed) = remove_surface(&course, drop_idx) else {
            continue;
        };
        if let Some((fwd, rev)) = validate_digits_bidirectional_hops(&trimmed, width, radius)
            && fwd <= max_fwd
            && rev <= max_rev
        {
            course = trimmed;
            for idx in &mut order[pos..] {
                if *idx > drop_idx {
                    *idx -= 1;
                }
            }
        }
    }
    course
}

/// Deterministic fallback for `Digits` that still retains the real physical
/// digit bars for `display` whenever possible, falling back to `authored_2d`
/// only on extreme aspect ratios where the clock face sits beyond jump reach.
fn authored_digits(
    layout: Layout,
    width: f32,
    radius: f32,
    display: DisplaySnapshot,
    caps: Capabilities,
) -> Course {
    let (surfaces, _) = build_digit_geometry(layout, width, radius, display);
    let probe = Course {
        surfaces: surfaces.clone(),
        pattern: ClockDuckCoursePattern::Digits,
        attempts: 0,
        fallback: false,
        portals: None,
        waypoints: Vec::new(),
    };
    let graph = Graph::build(&probe, radius, caps);
    let connected = floor_connected_surfaces(&probe, &graph, radius);
    let mut rng = StdRng::seed_from_u64(0xD161_75FA_11BA_C001);
    let host = connected
        .iter()
        .copied()
        .filter(|&i| i != 0)
        .filter_map(|i| {
            let x = clear_anchor_x(&probe, i, width, radius, WAYPOINT_HEADROOM_RADII, &mut rng)?;
            Some((i, probe.surfaces[i].digit, probe.surfaces[i].height, x))
        })
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| a.2.total_cmp(&b.2)));
    if let Some((wp_s, _, _, wp_x)) = host
        && let Some(ent_x) =
            clear_floor_portal_x(&probe, radius * 3.0, width * 0.42, radius, &mut rng)
        && let Some(exit_x) =
            clear_floor_portal_x(&probe, width * 0.58, width - radius * 3.0, radius, &mut rng)
    {
        let candidate = Course {
            surfaces,
            pattern: ClockDuckCoursePattern::Digits,
            attempts: 0,
            fallback: false,
            portals: Some(Portals {
                entrance: Portal {
                    surface: 0,
                    x: ent_x,
                },
                exit: Portal {
                    surface: 0,
                    x: exit_x,
                },
            }),
            waypoints: vec![Waypoint {
                surface: wp_s,
                x: wp_x,
            }],
        };
        if validate_digits_bidirectional_hops(&candidate, width, radius).is_some() {
            return candidate;
        }
    }
    let mut fallback = authored_2d(width, radius, ClockDuckCoursePattern::Digits);
    fallback.pattern = ClockDuckCoursePattern::Digits;
    fallback
}

/// Exact surface geometry equality used to preserve surviving digit bars,
/// wooden planks, portals, waypoints, and ledge attachments across live minute
/// rollovers and font switches.
pub(crate) fn same_surface(a: Surface, b: Surface) -> bool {
    a.digit == b.digit
        && a.bottom.is_some() == b.bottom.is_some()
        && (a.start - b.start).abs() < 1e-2
        && (a.end - b.end).abs() < 1e-2
        && (a.height - b.height).abs() < 1e-2
        && (a.bottom.unwrap_or(0.0) - b.bottom.unwrap_or(0.0)).abs() < 1e-2
}

/// Returns a safe clear `(x, y_above_floor)` perch atop the nearest reachable
/// surface ONLY when `(local_x, local_y)` is genuinely enclosed inside a
/// sealed pocket of slabs (such as `5` morphing into `0` or `3` into `8`) with
/// no hull-clear 2D path to open sky above the digits. Clear airborne space
/// above thin vertical bars or open ledges always returns `None`.
pub(crate) fn sealed_digit_escape(
    course: &Course,
    layout: Layout,
    width: f32,
    radius: f32,
    local_x: f32,
    local_y: f32,
) -> Option<(f32, f32)> {
    let r = radius;
    let non_floor = course.surfaces.get(1..)?;
    if non_floor.is_empty() {
        return None;
    }
    let max_slab_top = non_floor.iter().map(|s| s.height).fold(0.0_f32, f32::max);
    let max_room_y = (layout.canopy_y - layout.floor_y) - r * 1.05;
    let sky_y = (max_slab_top + r * 1.4).min(max_room_y);
    if local_y >= sky_y {
        return None;
    }

    // 1. Direct straight-up clearance check at true hull radius (`1.02r`): if
    //    nothing blocks the vertical ray from `(local_x, local_y)` to open sky,
    //    the duck has an unobstructed upward exit and is definitely not sealed.
    let hull_ray_rad = r * 1.02;
    let upward_ray_clear = non_floor.iter().all(|s| {
        let bot = s.bottom.unwrap_or(-100.0);
        if s.height < local_y - hull_ray_rad || bot > sky_y + hull_ray_rad {
            return true;
        }
        let near_x = local_x.clamp(s.start, s.end);
        let dx = local_x - near_x;
        if dx * dx >= hull_ray_rad * hull_ray_rad {
            return true;
        }
        let near_y = local_y.clamp(bot, s.height);
        let dy = local_y - near_y;
        s.height < local_y && dx * dx + dy * dy >= hull_ray_rad * hull_ray_rad
    });
    if upward_ray_clear {
        return None;
    }

    // 2. Require basic 4-sided digit enclosure evidence before bridging 1-cell
    //    digit seams: a duck in open air or inside an open `1` gap has no solid
    //    walls on both sides plus ceiling and floor, so it is never enclosed.
    let rad = r * 0.98;
    let pocket_span_x = layout.pitch * 6.5;
    let pocket_span_y = layout.pitch * 9.5;
    let has_ceiling = non_floor.iter().any(|s| {
        let bot = s.bottom.unwrap_or(0.0);
        bot >= local_y - r * 0.2
            && bot <= local_y + pocket_span_y
            && s.start <= local_x + r * 0.8
            && s.end >= local_x - r * 0.8
    });
    let has_left_wall = non_floor.iter().any(|s| {
        let bot = s.bottom.unwrap_or(-100.0);
        s.end <= local_x + r * 0.2
            && s.end >= local_x - pocket_span_x
            && s.height >= local_y - layout.pitch * 4.5
            && bot <= local_y + layout.pitch * 4.5
    });
    let has_right_wall = non_floor.iter().any(|s| {
        let bot = s.bottom.unwrap_or(-100.0);
        s.start >= local_x - r * 0.2
            && s.start <= local_x + pocket_span_x
            && s.height >= local_y - layout.pitch * 4.5
            && bot <= local_y + layout.pitch * 4.5
    });
    if !(has_ceiling && has_left_wall && has_right_wall) {
        return None;
    }

    // 3. Local 2D flood-fill at true hull clearance (`0.98r`) against real
    //    solids, plus virtual bridges across same-digit 1-cell vertical seams
    //    (gap <= 1.35 * pitch, e.g. Classic `0`'s mid-wall seam) that do NOT
    //    overlap the duck's own hull and lie on the left or right walls of an
    //    enclosed digit pocket.
    let mut seam_bridges: Vec<(f32, f32, f32, f32)> = Vec::new();
    let max_seam_gap = layout.pitch * 1.35;
    for (i, a) in non_floor.iter().enumerate() {
        if !a.digit {
            continue;
        }
        let ab = a.bottom.unwrap_or(0.0);
        for b in &non_floor[(i + 1)..] {
            if !b.digit {
                continue;
            }
            let bb = b.bottom.unwrap_or(0.0);
            let x_lo = a.start.max(b.start);
            let x_hi = a.end.min(b.end);
            if x_hi - x_lo < layout.pitch * 0.25 {
                continue;
            }
            let bridge = if bb > a.height && bb - a.height <= max_seam_gap {
                Some((x_lo, x_hi, a.height, bb))
            } else if ab > b.height && ab - b.height <= max_seam_gap {
                Some((x_lo, x_hi, b.height, ab))
            } else {
                None
            };
            if let Some((x0, x1, y0, y1)) = bridge {
                // Never materialize a virtual seam bridge on top of the duck itself.
                let near_x = local_x.clamp(x0, x1);
                let near_y = local_y.clamp(y0, y1);
                let dx = local_x - near_x;
                let dy = local_y - near_y;
                if dx * dx + dy * dy >= (r * 1.05) * (r * 1.05) {
                    seam_bridges.push((x0, x1, y0, y1));
                }
            }
        }
    }

    let step = r * 0.45;
    let wall_lo = layout.frame_width + r;
    let wall_hi = width - layout.frame_width - r;
    let min_x = (local_x - r * 14.0).max(wall_lo);
    let max_x = (local_x + r * 14.0).min(wall_hi);
    let min_y = r * 0.95;
    let max_y = (sky_y + step).min(max_room_y);
    if max_x <= min_x || max_y <= min_y {
        return None;
    }
    let nx = (((max_x - min_x) / step).ceil() as usize + 1).clamp(3, 128);
    let ny = (((max_y - min_y) / step).ceil() as usize + 1).clamp(3, 128);
    let cell_clear = |ix: usize, iy: usize| -> bool {
        let cx = min_x + ix as f32 * step;
        let cy = min_y + iy as f32 * step;
        let solid_clear = non_floor.iter().all(|s| {
            let bot = s.bottom.unwrap_or(-100.0);
            let near_x = cx.clamp(s.start, s.end);
            let near_y = cy.clamp(bot, s.height);
            let dx = cx - near_x;
            let dy = cy - near_y;
            dx * dx + dy * dy >= rad * rad
        });
        if !solid_clear {
            return false;
        }
        seam_bridges.iter().all(|&(x0, x1, y0, y1)| {
            let near_x = cx.clamp(x0, x1);
            let near_y = cy.clamp(y0, y1);
            let dx = cx - near_x;
            let dy = cy - near_y;
            dx * dx + dy * dy >= rad * rad
        })
    };
    let sx = ((local_x - min_x) / step)
        .round()
        .clamp(0.0, (nx - 1) as f32) as usize;
    let sy = ((local_y - min_y) / step)
        .round()
        .clamp(0.0, (ny - 1) as f32) as usize;

    let mut visited = vec![false; nx * ny];
    let mut queue = std::collections::VecDeque::new();
    let start_idx = sy * nx + sx;
    if cell_clear(sx, sy) {
        visited[start_idx] = true;
        queue.push_back((sx, sy));
    } else {
        for dy in -1_isize..=1 {
            for dx in -1_isize..=1 {
                let nix = sx as isize + dx;
                let niy = sy as isize + dy;
                if nix >= 0 && nix < nx as isize && niy >= 0 && niy < ny as isize {
                    let ux = nix as usize;
                    let uy = niy as usize;
                    let idx = uy * nx + ux;
                    if !visited[idx] && cell_clear(ux, uy) {
                        visited[idx] = true;
                        queue.push_back((ux, uy));
                    }
                }
            }
        }
    }

    let sky_iy = ((sky_y - min_y) / step).floor().clamp(0.0, (ny - 1) as f32) as usize;
    let open_left = min_x > wall_lo + step;
    let open_right = max_x < wall_hi - step;
    while let Some((ix, iy)) = queue.pop_front() {
        if iy >= sky_iy || (open_left && ix == 0) || (open_right && ix + 1 == nx) {
            return None;
        }
        for (dx, dy) in [(-1_isize, 0), (1, 0), (0, -1), (0, 1)] {
            let nix = ix as isize + dx;
            let niy = iy as isize + dy;
            if nix >= 0 && nix < nx as isize && niy >= 0 && niy < ny as isize {
                let ux = nix as usize;
                let uy = niy as usize;
                let idx = uy * nx + ux;
                if !visited[idx] && cell_clear(ux, uy) {
                    visited[idx] = true;
                    queue.push_back((ux, uy));
                }
            }
        }
    }

    // Genuinely enclosed: pick a clear, reachable roof perch directly above or nearest.
    let caps = digits_calibration_caps(width, radius);
    let graph = Graph::build(course, radius, caps);
    let connected = floor_connected_surfaces(course, &graph, radius);
    let mut best: Option<(f32, f32, f32)> = None;
    for &idx in &connected {
        let s = course.surfaces[idx];
        let Some((lo, hi)) = s.inside(r) else {
            continue;
        };
        let s_min_x = lo.max(r * 2.2);
        let s_max_x = hi.min(width - r * 2.2);
        if s_max_x < s_min_x {
            continue;
        }
        let ex = local_x.clamp(s_min_x, s_max_x);
        if !walk_clear(course, idx, ex, ex, r) {
            continue;
        }
        let ey = s.height + r * 1.12;
        let clear = non_floor.iter().all(|other| {
            let bot = other.bottom.unwrap_or(-100.0);
            let near_x = ex.clamp(other.start, other.end);
            let near_y = ey.clamp(bot, other.height);
            let dx = ex - near_x;
            let dy = ey - near_y;
            dx * dx + dy * dy >= (r * 0.98) * (r * 0.98)
        });
        if !clear {
            continue;
        }
        let dx = (ex - local_x).abs();
        let dy = (s.height - local_y).abs();
        // Strongly prefer lifting onto the same digit's reachable top bar.
        let score = if s.digit && s.height > local_y && dx <= r * 6.0 {
            dx + dy * 0.25
        } else {
            dx * 2.0 + dy + r * 20.0
        };
        if best.is_none_or(|(bs, _, _)| score < bs) {
            best = Some((score, ex, ey));
        }
    }
    best.map(|(_, ex, ey)| (ex, ey))
}

/// Reorders `course.surfaces` (leaving index `0` fixed) so every surface that
/// matches an entry in `old_surfaces` keeps its exact previous slot index when
/// `old_idx < new_len`, preserving Rapier body IDs and live support contacts
/// across minute rollovers and font switches.
fn preserve_surface_slots(course: &mut Course, old_surfaces: &[Surface]) {
    let n = course.surfaces.len();
    if n <= 1 || old_surfaces.len() <= 1 {
        return;
    }
    let mut placed: Vec<Option<(usize, Surface)>> = vec![None; n];
    let mut leftovers: Vec<(usize, Surface)> = Vec::new();
    placed[0] = Some((0, course.surfaces[0]));
    let mut used_old = vec![false; old_surfaces.len()];
    used_old[0] = true;

    for (orig_idx, &surf) in course.surfaces.iter().enumerate().skip(1) {
        let matched = old_surfaces
            .iter()
            .enumerate()
            .skip(1)
            .find(|&(oi, &os)| oi < n && !used_old[oi] && same_surface(os, surf));
        if let Some((oi, _)) = matched {
            used_old[oi] = true;
            placed[oi] = Some((orig_idx, surf));
        } else {
            leftovers.push((orig_idx, surf));
        }
    }
    let mut left_iter = leftovers.into_iter();
    for slot in placed.iter_mut().skip(1) {
        if slot.is_none() {
            *slot = left_iter.next();
        }
    }
    debug_assert!(left_iter.next().is_none());

    let mut remap = vec![0usize; n];
    let mut new_surfaces = Vec::with_capacity(n);
    for (new_idx, entry) in placed.into_iter().enumerate() {
        let (orig_idx, surf) = entry.expect("slot filled");
        remap[orig_idx] = new_idx;
        new_surfaces.push(surf);
    }
    course.surfaces = new_surfaces;
    if let Some(portals) = &mut course.portals {
        portals.entrance.surface = remap[portals.entrance.surface];
        portals.exit.surface = remap[portals.exit.surface];
    }
    for wp in &mut course.waypoints {
        wp.surface = remap[wp.surface];
    }
}

/// Updates an active physical `Digits` course in place when the live Clock
/// face changes minute or font (Stage 2B).
///
/// Surviving digit slabs, non-overlapping wooden planks, and still-clear
/// unclaimed waypoints / exit portals stay anchored where they are. Any
/// vanished target is re-homed onto the nearest reachable surviving digit bar
/// (or wooden step on all-1s readings), augmenting minimal scaffolding only
/// when needed so the duck is never stranded by a live minute rollover.
#[allow(clippy::too_many_arguments)]
pub(crate) fn update_digits_course(
    old: &Course,
    layout: Layout,
    width: f32,
    radius: f32,
    display: DisplaySnapshot,
    active_waypoint: usize,
    spawned: bool,
    duck_local: Option<(f32, f32)>,
    seed: u64,
) -> Course {
    let Some(old_portals) = old.portals else {
        return generate_digits(layout, width, radius, seed, Some(display), 16);
    };
    let old_has_digits = old.surfaces.iter().any(|s| s.digit);
    if !old_has_digits {
        // Portrait / extreme-aspect `authored_2d` fallbacks use split ground
        // columns with zero digit slabs; never mix a full-width floor with a
        // fallback ground column. Authored physical-digit fallbacks
        // (`old_has_digits == true`) still synchronize normally against the new
        // glyphs below.
        let fresh = generate_digits(layout, width, radius, seed, Some(display), 16);
        if !fresh.surfaces.iter().any(|s| s.digit) {
            return old.clone();
        }
        return fresh;
    }

    let r = radius;
    let cal_caps = digits_calibration_caps(width, radius);
    let nom_caps = conservative_2d(width, radius);
    let mut rng = StdRng::seed_from_u64(seed ^ 0x5359_4E43_4449_4754);

    // 1. Floor + exact new physical digit slabs.
    let mut surfaces = Vec::with_capacity(MAX_SURFACES);
    surfaces.push(Surface::column(0.0, width, 0.0));
    for (_, _, surf) in physical_digit_surfaces(layout, width, display) {
        if surfaces.len() < MAX_SURFACES {
            surfaces.push(surf);
        }
    }

    let overlaps_non_floor = |list: &[Surface], cand: Surface| -> bool {
        let cb = cand.bottom.unwrap_or(0.0);
        list.iter().skip(1).any(|other| {
            let ob = other.bottom.unwrap_or(0.0);
            cand.end > other.start - r * 0.15
                && cand.start < other.end + r * 0.15
                && cand.height > ob - r * 0.15
                && cb < other.height + r * 0.15
        })
    };

    // 2. Keep every existing floating wooden plank (`bottom.is_some()`, never a
    //    ground column) that does not overlap the new digits.
    for &s in old.surfaces.iter().skip(1) {
        if !s.digit
            && s.bottom.is_some()
            && surfaces.len() < MAX_SURFACES
            && !overlaps_non_floor(&surfaces, s)
        {
            surfaces.push(s);
        }
    }
    let kept_wood_end = surfaces.len();

    let find_matching = |list: &[Surface], old_idx: usize| -> Option<usize> {
        let old_s = *old.surfaces.get(old_idx)?;
        list.iter().position(|&s| same_surface(s, old_s))
    };

    let anchor_clear = |course: &Course, idx: usize, x: f32, headroom: f32| -> bool {
        let Some(&s) = course.surfaces.get(idx) else {
            return false;
        };
        let Some((lo, hi)) = s.inside(r) else {
            return false;
        };
        let min_x = lo.max(r * 2.2);
        let max_x = hi.min(width - r * 2.2);
        x >= min_x
            && x <= max_x
            && walk_clear(course, idx, x, x, r)
            && headroom_clear(course, idx, x, r, headroom)
    };

    let locate_duck_surface = |course: &Course| -> usize {
        let Some((dx, dy)) = duck_local else {
            return 0;
        };
        course
            .surfaces
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                dx >= s.start - r * 0.5
                    && dx <= s.end + r * 0.5
                    && s.height <= dy + r * 0.5
                    && dy - s.height <= r * 3.0
                    && s.inside(r).is_some()
            })
            .min_by(|(_, a), (_, b)| (dy - a.height).abs().total_cmp(&(dy - b.height).abs()))
            .map_or(0, |(idx, _)| idx)
    };

    let route_reachable_with =
        |course: &Course, start_surface: usize, start_x: f32, caps: Capabilities| -> bool {
            let Some(portals) = course.portals else {
                return false;
            };
            let graph = Graph::build(course, r, caps);
            let check_chain = |mut cur_s: usize, mut cur_x: f32| -> bool {
                for wp in course.waypoints.iter().skip(active_waypoint) {
                    let field = graph.route_to(course, wp.surface, wp.x, r);
                    if field.query(course, &graph, cur_s, cur_x, r).is_none() {
                        return false;
                    }
                    cur_s = wp.surface;
                    cur_x = wp.x;
                }
                let exit_field = graph.route_to(course, portals.exit.surface, portals.exit.x, r);
                exit_field.query(course, &graph, cur_s, cur_x, r).is_some()
            };
            let floor_ok = check_chain(0, width * 0.5);
            let start_ok = if start_surface == 0 {
                floor_ok
            } else {
                check_chain(start_surface, start_x)
            };
            floor_ok && start_ok
        };

    let route_reachable = |course: &Course, start_surface: usize, start_x: f32| -> bool {
        route_reachable_with(course, start_surface, start_x, cal_caps)
            && route_reachable_with(course, start_surface, start_x, nom_caps)
    };

    // 3. Fast path: if every unclaimed waypoint + exit (and entrance if not yet
    //    spawned) survived intact and remains reachable on the kept wood under
    //    both calibration and nominal graphs, keep the layout flicker-free.
    let mut probe = Course {
        surfaces: surfaces.clone(),
        pattern: ClockDuckCoursePattern::Digits,
        attempts: old.attempts,
        fallback: false,
        portals: None,
        waypoints: Vec::new(),
    };

    let try_fast_path = |probe: &Course| -> Option<Course> {
        let ent = if let Some(idx) = find_matching(&probe.surfaces, old_portals.entrance.surface) {
            if !spawned && !anchor_clear(probe, idx, old_portals.entrance.x, PORTAL_HEADROOM_RADII)
            {
                return None;
            }
            Portal {
                surface: idx,
                x: old_portals.entrance.x,
            }
        } else if spawned {
            Portal {
                surface: 0,
                x: old_portals.entrance.x.clamp(r * 2.4, width - r * 2.4),
            }
        } else {
            return None;
        };
        let exit_idx = find_matching(&probe.surfaces, old_portals.exit.surface)?;
        if !anchor_clear(probe, exit_idx, old_portals.exit.x, PORTAL_HEADROOM_RADII) {
            return None;
        }
        let exit = Portal {
            surface: exit_idx,
            x: old_portals.exit.x,
        };
        let mut waypoints = Vec::with_capacity(old.waypoints.len());
        for (i, wp) in old.waypoints.iter().enumerate() {
            if i < active_waypoint {
                let idx = find_matching(&probe.surfaces, wp.surface).unwrap_or(0);
                waypoints.push(Waypoint {
                    surface: idx,
                    x: wp.x.clamp(r * 2.4, width - r * 2.4),
                });
            } else {
                let idx = find_matching(&probe.surfaces, wp.surface)?;
                if !anchor_clear(probe, idx, wp.x, WAYPOINT_HEADROOM_RADII) {
                    return None;
                }
                waypoints.push(Waypoint {
                    surface: idx,
                    x: wp.x,
                });
            }
        }
        let mut candidate = Course {
            surfaces: probe.surfaces.clone(),
            pattern: ClockDuckCoursePattern::Digits,
            attempts: old.attempts,
            fallback: false,
            portals: Some(Portals {
                entrance: ent,
                exit,
            }),
            waypoints,
        };
        let (start_s, start_x) = if spawned {
            let s = locate_duck_surface(&candidate);
            let x = duck_local
                .map(|(dx, _)| dx)
                .unwrap_or(width * 0.5)
                .clamp(r * 2.4, width - r * 2.4);
            (s, x)
        } else {
            (ent.surface, ent.x)
        };
        if route_reachable(&candidate, start_s, start_x) {
            preserve_surface_slots(&mut candidate, &old.surfaces);
            Some(candidate)
        } else {
            None
        }
    };

    if let Some(stable) = try_fast_path(&probe) {
        return stable;
    }

    // 4. Slow path: a digit bar supporting a target or bridge changed. Augment
    //    with non-overlapping candidate wooden scaffolding from the new reading,
    //    re-home vanished targets to nearest reachable digit bars while keeping
    //    strict separation from surviving anchors, and prune only newly added wood.
    let (candidate_geo, _) = build_digit_geometry(layout, width, radius, display);
    for s in candidate_geo.into_iter().skip(1) {
        if !s.digit
            && s.bottom.is_some()
            && surfaces.len() < MAX_SURFACES
            && !overlaps_non_floor(&surfaces, s)
        {
            surfaces.push(s);
        }
    }
    probe.surfaces = surfaces;

    let cal_graph = Graph::build(&probe, r, cal_caps);
    let nom_graph = Graph::build(&probe, r, nom_caps);
    let cal_conn = floor_connected_surfaces(&probe, &cal_graph, r);
    let nom_conn = floor_connected_surfaces(&probe, &nom_graph, r);
    let connected: Vec<usize> = cal_conn
        .into_iter()
        .filter(|idx| nom_conn.contains(idx))
        .collect();

    // Pre-identify surviving remaining anchors so rehoming never collapses a
    // vanished waypoint onto an already-surviving exit or sibling waypoint.
    let kept_entrance = find_matching(&probe.surfaces, old_portals.entrance.surface).filter(|&i| {
        spawned
            || (connected.contains(&i)
                && anchor_clear(&probe, i, old_portals.entrance.x, PORTAL_HEADROOM_RADII))
    });
    let kept_exit = find_matching(&probe.surfaces, old_portals.exit.surface).filter(|&i| {
        connected.contains(&i) && anchor_clear(&probe, i, old_portals.exit.x, PORTAL_HEADROOM_RADII)
    });
    let kept_wps: Vec<Option<usize>> = old
        .waypoints
        .iter()
        .enumerate()
        .map(|(i, wp)| {
            if i < active_waypoint {
                None
            } else {
                find_matching(&probe.surfaces, wp.surface).filter(|&idx| {
                    connected.contains(&idx)
                        && anchor_clear(&probe, idx, wp.x, WAYPOINT_HEADROOM_RADII)
                })
            }
        })
        .collect();

    let mut reserved_surfaces: Vec<usize> = Vec::new();
    let mut reserved_points: Vec<(f32, f32)> = Vec::new();
    if !spawned && let Some(idx) = kept_entrance {
        reserved_surfaces.push(idx);
        reserved_points.push((old_portals.entrance.x, probe.surfaces[idx].height));
    }
    if let Some(idx) = kept_exit {
        reserved_surfaces.push(idx);
        reserved_points.push((old_portals.exit.x, probe.surfaces[idx].height));
    }
    for (wp, kept) in old.waypoints.iter().zip(&kept_wps) {
        if let Some(idx) = *kept {
            reserved_surfaces.push(idx);
            reserved_points.push((wp.x, probe.surfaces[idx].height));
        }
    }

    let rehome_anchor = |old_surface: usize,
                         old_x: f32,
                         headroom: f32,
                         avoid_surfaces: &[usize],
                         avoid_points: &[(f32, f32)],
                         rng: &mut StdRng|
     -> (usize, f32) {
        let old_h = old.surfaces.get(old_surface).map_or(0.0, |s| s.height);
        let far_enough = |x: f32, y: f32, min_sep: f32| -> bool {
            avoid_points
                .iter()
                .all(|&(px, py)| ((x - px).powi(2) + (y - py).powi(2)).sqrt() >= min_sep)
        };
        let pick_best = |digit_only: bool, respect_avoid: bool, min_sep: f32, rng: &mut StdRng| {
            let mut best: Option<(f32, usize, f32)> = None;
            for &idx in &connected {
                if idx == 0 {
                    continue;
                }
                if digit_only && !probe.surfaces[idx].digit {
                    continue;
                }
                if respect_avoid && avoid_surfaces.contains(&idx) {
                    continue;
                }
                let Some(ax) = clear_anchor_x(&probe, idx, width, r, headroom, rng) else {
                    continue;
                };
                let sy = probe.surfaces[idx].height;
                if !far_enough(ax, sy, min_sep) {
                    continue;
                }
                let d = ((ax - old_x).powi(2) + (sy - old_h).powi(2)).sqrt();
                if best.is_none_or(|(bd, _, _)| d < bd) {
                    best = Some((d, idx, ax));
                }
            }
            best.map(|(_, idx, x)| (idx, x))
        };
        let sep_strict = r * 6.0;
        let sep_min = r * 3.5;
        pick_best(true, true, sep_strict, rng)
            .or_else(|| pick_best(false, true, sep_strict, rng))
            .or_else(|| pick_best(true, true, sep_min, rng))
            .or_else(|| pick_best(true, false, sep_strict, rng))
            .or_else(|| pick_best(false, true, sep_min, rng))
            .or_else(|| pick_best(false, false, sep_min, rng))
            .or_else(|| {
                // Distinct floor spot separated from reserved anchors.
                for _ in 0..8 {
                    if let Some(x) = clear_floor_portal_x(&probe, r * 3.0, width - r * 3.0, r, rng)
                        && far_enough(x, 0.0, sep_strict)
                    {
                        return Some((0, x));
                    }
                }
                clear_floor_portal_x(&probe, r * 3.0, width - r * 3.0, r, rng).map(|x| (0, x))
            })
            .unwrap_or((0, (width * 0.5).clamp(r * 2.4, width - r * 2.4)))
    };

    let entrance = if let Some(idx) = kept_entrance {
        Portal {
            surface: idx,
            x: old_portals.entrance.x,
        }
    } else if spawned {
        Portal {
            surface: 0,
            x: old_portals.entrance.x.clamp(r * 2.4, width - r * 2.4),
        }
    } else {
        let (idx, x) = rehome_anchor(
            old_portals.entrance.surface,
            old_portals.entrance.x,
            PORTAL_HEADROOM_RADII,
            &reserved_surfaces,
            &reserved_points,
            &mut rng,
        );
        reserved_surfaces.push(idx);
        reserved_points.push((x, probe.surfaces[idx].height));
        Portal { surface: idx, x }
    };

    let exit = if let Some(idx) = kept_exit {
        Portal {
            surface: idx,
            x: old_portals.exit.x,
        }
    } else {
        let (idx, x) = rehome_anchor(
            old_portals.exit.surface,
            old_portals.exit.x,
            PORTAL_HEADROOM_RADII,
            &reserved_surfaces,
            &reserved_points,
            &mut rng,
        );
        reserved_surfaces.push(idx);
        reserved_points.push((x, probe.surfaces[idx].height));
        Portal { surface: idx, x }
    };

    let mut waypoints = Vec::with_capacity(old.waypoints.len());
    for (i, wp) in old.waypoints.iter().enumerate() {
        if i < active_waypoint {
            let idx = find_matching(&probe.surfaces, wp.surface).unwrap_or(0);
            waypoints.push(Waypoint {
                surface: idx,
                x: wp.x.clamp(r * 2.4, width - r * 2.4),
            });
        } else if let Some(idx) = kept_wps[i] {
            waypoints.push(Waypoint {
                surface: idx,
                x: wp.x,
            });
        } else {
            let (idx, x) = rehome_anchor(
                wp.surface,
                wp.x,
                WAYPOINT_HEADROOM_RADII,
                &reserved_surfaces,
                &reserved_points,
                &mut rng,
            );
            reserved_surfaces.push(idx);
            reserved_points.push((x, probe.surfaces[idx].height));
            waypoints.push(Waypoint { surface: idx, x });
        }
    }

    let mut updated = Course {
        surfaces: probe.surfaces,
        pattern: ClockDuckCoursePattern::Digits,
        attempts: old.attempts,
        fallback: false,
        portals: Some(Portals { entrance, exit }),
        waypoints,
    };

    let start_anchor = |course: &Course| -> (usize, f32) {
        if spawned {
            let s = locate_duck_surface(course);
            let x = duck_local
                .map(|(dx, _)| dx)
                .unwrap_or(width * 0.5)
                .clamp(r * 2.4, width - r * 2.4);
            (s, x)
        } else {
            let ent = course.portals.unwrap().entrance;
            (ent.surface, ent.x)
        }
    };

    // Prune only newly augmented wooden planks (`>= kept_wood_end`) so
    // previously surviving wood stays completely undisturbed.
    if updated.surfaces.len() > kept_wood_end {
        let mut aug: Vec<usize> = (kept_wood_end..updated.surfaces.len()).collect();
        shuffle_indices(&mut aug, &mut rng);
        let mut pos = 0;
        while pos < aug.len() {
            let drop_idx = aug[pos];
            pos += 1;
            let Some(trimmed) = remove_surface(&updated, drop_idx) else {
                continue;
            };
            let (start_s, start_x) = start_anchor(&trimmed);
            if route_reachable(&trimmed, start_s, start_x) {
                updated = trimmed;
                for idx in &mut aug[pos..] {
                    if *idx > drop_idx {
                        *idx -= 1;
                    }
                }
            }
        }
    }

    let (start_s, start_x) = start_anchor(&updated);
    if !route_reachable(&updated, start_s, start_x) {
        // Deterministic fallback if rehoming still failed validation (e.g. an
        // extreme digit transition while unspawned).
        let mut fresh = generate_digits(layout, width, radius, seed, Some(display), 16);
        preserve_surface_slots(&mut fresh, &old.surfaces);
        return fresh;
    }

    preserve_surface_slots(&mut updated, &old.surfaces);
    updated
}
