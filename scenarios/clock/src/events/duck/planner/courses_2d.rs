//! Procedural 2D multi-tier Clock courses (Tiers 0–4) with flexible magic
//! door portals and reachable 2D waypoints.
//!
//! Every generated course is validated by `Graph::build` under conservative
//! player/brain physics so that `entrance -> waypoints[0..] -> exit` is always
//! physically traversable from either mirrored side.

use engine_common::ClockDuckCoursePattern;
use rand::{Rng, SeedableRng, rngs::StdRng};

use super::graph::{Graph, headroom_clear, valid_surface, walk_clear};
use super::{Capabilities, Course, MAX_SURFACES, Portal, Portals, Surface, Waypoint};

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
        ClockDuckCoursePattern::Dense2d => {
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
    let Some(portals) = course.portals else {
        return false;
    };
    if course.surfaces.is_empty()
        || course.surfaces.len() > MAX_SURFACES
        || course.waypoints.is_empty()
        || course.surfaces.iter().any(|&s| {
            !valid_surface(s)
                || s.start < -radius * 8.0
                || s.end > width + radius * 8.0
                || s.height > radius * 30.0
        })
    {
        return false;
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
        return false;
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
        return false;
    }
    for wp in &course.waypoints {
        if !check_anchor(wp.surface, wp.x, WAYPOINT_HEADROOM_RADII) {
            return false;
        }
    }
    let graph = Graph::build(course, radius, capabilities);
    let mut cur_surface = portals.entrance.surface;
    let mut cur_x = portals.entrance.x;
    let mut total_hops = 0u32;
    for wp in &course.waypoints {
        let field = graph.route_to(course, wp.surface, wp.x, radius);
        let Some(step) = field.query(course, &graph, cur_surface, cur_x, radius) else {
            return false;
        };
        if step.distance < radius * 6.0 {
            return false;
        }
        total_hops = total_hops.saturating_add(step.hops);
        cur_surface = wp.surface;
        cur_x = wp.x;
    }
    let exit_field = graph.route_to(course, portals.exit.surface, portals.exit.x, radius);
    let Some(exit_step) = exit_field.query(course, &graph, cur_surface, cur_x, radius) else {
        return false;
    };
    if exit_step.distance < radius * 6.0 {
        return false;
    }
    total_hops = total_hops.saturating_add(exit_step.hops);
    if total_hops > 12 {
        return false;
    }
    // Also verify entrance and exit aren't sitting directly on top of each other.
    let e_pos = (
        portals.entrance.x,
        course.surfaces[portals.entrance.surface].height,
    );
    let x_pos = (portals.exit.x, course.surfaces[portals.exit.surface].height);
    let sep = ((e_pos.0 - x_pos.0).powi(2) + (e_pos.1 - x_pos.1).powi(2)).sqrt();
    sep >= radius * 6.0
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

/// Tier 2 · Forks: 2–3 stories, high-road/low-road branching where a vertical
/// divider wall blocks either the lower corridor or the upper bridge, plus
/// rare (~28%) short floor pits.
fn build_tier2_forks(width: f32, radius: f32, rng: &mut StdRng) -> Candidate {
    let r = radius;
    let t = r * SLAB_THICKNESS_RADII;
    let wall_w = r * WALL_WIDTH_RADII;
    let mut surfaces = Vec::with_capacity(MAX_SURFACES);

    let h1 = r * rng.random_range(5.6..6.2);
    let h2 = h1 + r * rng.random_range(5.6..6.2);
    let block_lower = rng.random_bool(0.55);
    let add_pit = !block_lower && rng.random_bool(0.45); // ~20-28% overall

    let split_x = width * rng.random_range(0.45..0.55);
    // Floor surfaces (split cleanly around any wall or rare pit).
    if block_lower {
        surfaces.push(Surface::column(0.0, split_x, 0.0));
        surfaces.push(Surface::column(split_x + wall_w, width, 0.0));
        // Vertical wall blocking the lower corridor under the bridge.
        surfaces.push(Surface::slab(split_x, split_x + wall_w, 0.0, h1 - t));
    } else if add_pit {
        let pit_w = r * rng.random_range(7.0..11.5);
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
    let bridge_idx = if !block_lower && rng.random_bool(0.65) {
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

    // Optional 3rd story peak on ~40% of seeds.
    let peak_idx = if rng.random_bool(0.4) {
        let h3 = h2 + r * rng.random_range(5.4..6.0);
        let pw = width * rng.random_range(0.18..0.24);
        let px = if rng.random_bool(0.5) {
            width * rng.random_range(0.16..0.26)
        } else {
            width * rng.random_range(0.58..0.68)
        };
        let idx = surfaces.len();
        surfaces.push(Surface::slab(px, px + pw, h3 - t, h3));
        Some(idx)
    } else {
        None
    };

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
                surface: peak_idx.unwrap_or(bridge_idx),
                x: pick_x(surfaces[peak_idx.unwrap_or(bridge_idx)], width, r, rng),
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
                surface: peak_idx.unwrap_or(high_idx),
                x: pick_x(surfaces[peak_idx.unwrap_or(high_idx)], width, r, rng),
            },
        ),
        _ => (
            Portal {
                surface: peak_idx.unwrap_or(high_idx),
                x: pick_x(surfaces[peak_idx.unwrap_or(high_idx)], width, r, rng),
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
    let mid_w = width * rng.random_range(0.17..0.23);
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
