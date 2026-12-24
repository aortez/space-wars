use super::*;
use crate::events::meltdown::Lengths;

mod edge_lab;

fn column(index: usize, bed: f64, height: f64) -> Column {
    Column {
        left: index as f64 * 3.0,
        width: 3.0,
        bed,
        bed_edges: [bed; 2],
        surface: bed + height,
        volume: height * 3.0,
        displaced: 0.0,
        velocity: 0.0,
    }
}

#[test]
fn shared_surface_edges_preserve_area_and_do_not_bridge_dry_spots_or_steps() {
    for columns in [
        vec![
            column(0, 0.0, 4.0),
            column(1, 0.0, 12.0),
            column(2, 0.0, 3.0),
            column(3, 0.0, 9.0),
        ],
        vec![
            column(0, 0.0, 4.0),
            column(1, 0.0, 0.0),
            column(2, 0.0, 3.0),
            column(3, 2.0, 9.0),
        ],
        vec![column(0, -200.0, 4.0)],
    ] {
        let mut area = 0.0;
        for (i, c) in columns.iter().copied().enumerate() {
            if !visible(c) {
                continue;
            }
            let previous = i.checked_sub(1).map(|i| columns[i]);
            let next = columns.get(i + 1).copied();
            let edge = surface_edges(c, previous, next);
            assert!(edge.iter().all(|&y| y >= c.bed && y.is_finite()));
            area += ((edge[0] + edge[1]) * 0.5 - c.bed) * c.width;
            if let Some(next) = next {
                if next.bed == c.bed && visible(next) {
                    assert_eq!(
                        edge[1],
                        surface_edges(next, Some(c), columns.get(i + 2).copied())[0]
                    );
                } else {
                    assert_eq!(edge[1], c.surface);
                }
            }
        }
        assert!((area - columns.iter().map(|c| c.volume).sum::<f64>()).abs() < 1e-8);
    }
}

pub(super) fn area(points: &[Vec2]) -> f64 {
    if points.len() < 3 {
        return 0.0;
    }
    let anchor = points[0];
    points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .map(|(a, b)| {
            let a = *a - anchor;
            let b = *b - anchor;
            a.x as f64 * b.y as f64 - a.y as f64 * b.x as f64
        })
        .sum::<f64>()
        .abs()
        * 0.5
}

#[test]
fn accelerating_ribbons_thin_and_preserve_volume_before_clipping() {
    for dt in [1.0 / 30.0, 1.0 / 60.0, 1.0 / 120.0] {
        for volume in [0.01, 1.0, 100.0] {
            for velocity in [
                Vec2::ZERO,
                Vec2::new(100.0, 0.0),
                Vec2::new(0.0, -200.0),
                Vec2::new(60.0, -900.0),
            ] {
                let p = Parcel {
                    position: Vec2::ZERO,
                    velocity,
                    volume,
                    duration: dt,
                    horizontal_bounds: None,
                };
                let points = ribbon(p, 1.0, engine_rapier::SURFACE_GRAVITY);
                assert!(
                    (area(&points) - volume).abs() < volume * 2e-3,
                    "{p:?}: rendered={}",
                    area(&points)
                );
                if velocity.y < 0.0 {
                    assert!((points[2] - points[1]).length() <= (points[3] - points[0]).length());
                }
            }
        }
    }
}

#[test]
fn channel_clipping_keeps_convex_ribbons_inside_banks_without_shearing_them() {
    for x in [-30.0, -10.0, 0.0, 10.0, 30.0] {
        for vx in [-100.0, 0.0, 100.0] {
            let points = ribbon(
                Parcel {
                    position: Vec2::new(x, -20.0),
                    velocity: Vec2::new(vx, -100.0),
                    volume: 10.0,
                    duration: 1.0 / 60.0,
                    horizontal_bounds: Some([-10.0, 10.0]),
                },
                1.0,
                engine_rapier::SURFACE_GRAVITY,
            );
            let clipped: Vec<_> = clip_channel(points, Some([-10.0, 10.0]))
                .into_iter()
                .map(|p| Vec2::new(p.x, p.y))
                .collect();
            assert!(clipped.iter().all(|p| p.x.abs() <= 10.0 && p.y.is_finite()));
            assert!(clipped.len() <= 6);
            assert!(area(&clipped) <= area(&points) + 1e-4);
            for (i, a) in clipped.iter().enumerate() {
                let b = clipped[(i + 1) % clipped.len()];
                let c = clipped[(i + 2) % clipped.len()];
                let ab = b - *a;
                let bc = c - b;
                assert!(ab.x * bc.y - ab.y * bc.x >= -1e-4);
            }
            if x.abs() == 30.0 {
                assert!(clipped.is_empty());
            }
        }
    }
}

#[test]
fn compact_splash_outlines_preserve_volume_and_clip_at_their_own_walls() {
    for volume in [0.01, 1.0, 100.0] {
        for x in [-60.0, 0.0, 20.0] {
            let p = Parcel {
                position: Vec2::new(x, 0.0),
                velocity: Vec2::ZERO,
                volume,
                duration: 1.0 / 60.0,
                horizontal_bounds: Some([-60.0, 20.0]),
            };
            let points = drop_outline(p);
            assert!((area(&points) - volume).abs() < volume * 1e-4);
            let clipped: Vec<_> = clip_channel(points, p.horizontal_bounds)
                .into_iter()
                .map(|p| Vec2::new(p.x, p.y))
                .collect();
            assert!(clipped.iter().all(|p| (-60.0..=20.0).contains(&p.x)));
            assert!(area(&clipped) <= volume * 1.0001);
        }
    }
}

#[test]
fn a_block_keeps_its_digit_color_and_square_outline_until_impact() {
    use crate::{ClockAction, ClockConfig, ClockReading, ClockScenario};
    use engine_common::{ClockEventKind, ClockEventProfile, Scenario};
    use std::time::Duration;
    let mut state = ClockScenario::init(
        ClockConfig {
            event_profile: ClockEventProfile::Off,
            ..ClockConfig::default()
        },
        42,
    );
    ClockScenario::step(
        &mut state,
        &[
            ClockAction::set_reading(ClockReading::new(8, 8, 0).unwrap()),
            ClockAction::preview_event(ClockEventKind::Meltdown),
        ],
        Duration::ZERO,
    );
    // Compare the blocks themselves. The afterglow and the colon can
    // change with the event tick even while the poses are held fixed.
    let layout = Layout::new(state.aspect_ratio());
    let look = state.appearance();
    let blocks = |event: &MeltdownEvent| {
        let mut frame = RenderFrame::default();
        render_solids(&mut frame, event, layout, look);
        frame
    };
    let Some(crate::events::ActiveEvent::Meltdown(event)) = &mut state.active_event else {
        panic!()
    };
    let before = blocks(event);
    assert!(!before.layers.is_empty());
    event.tick = 100;
    assert_eq!(blocks(event), before);
}

#[test]
fn reformation_is_bottom_up_monotone_and_complete_before_cleanup() {
    // On the cabinet, the HyperPixel and portrait, at each one's pace.
    for aspect in [4.0 / 3.0, 800.0 / 480.0, 0.6] {
        let lengths = Lengths::at(Layout::new(aspect));
        for row in 0..=8 {
            assert_eq!(lengths.reform_progress(0, row), 0.0);
            assert_eq!(lengths.reform_progress(lengths.refilling - 1, row), 1.0);
            let mut previous = 0.0;
            for tick in 0..lengths.refilling {
                let p = lengths.reform_progress(tick, row);
                assert!(p >= previous && p <= 1.0);
                previous = p;
            }
        }
        // A third of the way in, the bottom row is more than half grown and
        // the top has yet to begin.
        let third = lengths.refilling / 3;
        assert!(lengths.reform_progress(third, 0) > 0.5, "{aspect}");
        assert_eq!(lengths.reform_progress(third, 8), 0.0, "{aspect}");
    }
}

fn is_convex_polygon(pts: &[Vec2]) -> bool {
    let n = pts.len();
    if n < 3 {
        return false;
    }
    let mut sign = 0.0_f32;
    for i in 0..n {
        let a = pts[(i + 1) % n] - pts[i];
        let b = pts[(i + 2) % n] - pts[(i + 1) % n];
        let cross = a.x * b.y - a.y * b.x;
        if cross.abs() > 1e-4 {
            if sign == 0.0 {
                sign = cross.signum();
            } else if cross.signum() != sign {
                return false;
            }
        }
    }
    true
}

fn point_in_convex_ccw(point: Vec2, poly: &[Vec2]) -> bool {
    let n = poly.len();
    (0..n).all(|i| {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        (b.x - a.x) * (point.y - a.y) - (b.y - a.y) * (point.x - a.x) >= -1e-4
    })
}

#[test]
fn droplet_highlight_stays_strictly_inside_convex_outline_across_orientations_and_apex() {
    for volume in [0.05, 0.5, 4.0, 20.0] {
        for velocity in [
            Vec2::ZERO,
            Vec2::new(0.0, 0.0001),
            Vec2::new(0.0, -35.0),
            Vec2::new(12.0, 18.0),
            Vec2::new(-18.0, -24.0),
            Vec2::new(20.0, 0.0),
        ] {
            let drop = DropletShape::from_parcel(
                Parcel {
                    position: Vec2::new(3.0, -2.0),
                    velocity,
                    volume,
                    duration: 1.0 / 60.0,
                    horizontal_bounds: None,
                },
                18.0,
                1.65,
            );
            let outline = drop.outline();
            let cap = droplet_highlight(drop);
            assert!(is_convex_polygon(&outline));
            assert!(is_convex_polygon(&cap));
            assert!((area(&outline) - volume).abs() <= volume * 1e-4);
            assert!(area(&cap) > 0.0 && area(&cap) < area(&outline) * 0.35);
            for p in cap {
                assert!(
                    point_in_convex_ccw(p, &outline),
                    "highlight vertex {p:?} escaped droplet outline for vel={velocity:?}"
                );
            }
        }
    }
}

#[test]
fn boot_deep_runoff_is_visible_on_the_digit_and_stops_at_the_step() {
    use engine_water::{Boundary, PoolSpec, SolidBox, WaterConfig, WaterWorld};
    let pool = |left| PoolSpec {
        left,
        column_width: 1.6,
        bed: vec![0.; 2],
        boundaries: [Boundary::Closed; 2],
    };
    let mut water = WaterWorld::new(WaterConfig::default(), vec![pool(-4.), pool(0.)]).unwrap();
    // Five centimeters in the basin and on one half of the digit.
    water.add_to_pool(0, -3., 0.08).unwrap();
    water.add_to_pool(1, 0.8, 0.08).unwrap();
    let step = SolidBox::new(Vec2::new(0.8, 0.125), Vec2::new(0.25, 0.125), 0.).unwrap();
    water.set_solid_boxes(&[step]).unwrap();
    let mut frame = RenderFrame::new(Camera2::new(RenderPoint::ZERO, 4.));
    render_pools_and_parcels(
        &mut frame,
        &water,
        0.2,
        ACTIVE_CELL_LAYER,
        water_colors(1.),
        1,
    );
    let mut filled = 0.;
    for primitive in frame.layers.iter().flat_map(|l| &l.primitives) {
        let RenderPrimitive::Polygon(poly) = primitive else {
            panic!("pool polygon")
        };
        let points: Vec<_> = poly.points.iter().map(|p| Vec2::new(p.x, p.y)).collect();
        assert!(
            points
                .iter()
                .all(|p| (0.0..=1.6).contains(&p.x) && p.y <= 0.051)
        );
        assert!(area(&points) > 0.);
        assert!(points.iter().all(|p| p.x <= 0.551) || points.iter().all(|p| p.x >= 1.049));
        if poly.fill.as_ref().unwrap().color == WATER_COLOR {
            filled += area(&points);
        }
    }
    assert!((filled - (1.6 - 0.5) * 0.05).abs() < 1e-5);
}

#[test]
fn rendered_water_area_matches_visible_volume_and_keeps_dry_gaps_clear() {
    use engine_water::{Boundary, PoolSpec, WaterConfig, WaterProfile, WaterWorld};

    // Two pools separated by a dry gap + a stepped bed + narrow-channel drop +
    // released wet sheet + continuous stream.
    let mut world = WaterWorld::new(
        WaterProfile::CandidateV1.apply(WaterConfig {
            exit_y: -40.0,
            max_parcels: 128,
            reserved_release_parcels: 16,
            ..WaterConfig::default()
        }),
        vec![
            PoolSpec {
                left: -12.0,
                column_width: 2.0,
                bed: vec![0.0, 0.0, 1.5, 0.0, 0.0],
                boundaries: [Boundary::Closed, Boundary::Spill { lip: 0.0 }],
            },
            PoolSpec {
                left: 6.0,
                column_width: 2.0,
                bed: vec![-12.0; 4],
                boundaries: [Boundary::Closed; 2],
            },
            PoolSpec {
                left: 2.0,
                column_width: 2.0,
                bed: vec![6.0; 2],
                boundaries: [Boundary::Closed; 2],
            },
        ],
    )
    .unwrap();
    // Wet columns on both sides of the dry step at column 2 (bed=1.5), leaving
    // column 2 dry and [ -2..6 ] dry gap between pools 0 and 1.
    world.add_to_pool(0, -11.0, 2.0).unwrap();
    world.add_to_pool(0, -9.0, 1.8).unwrap();
    world.add_to_pool(0, -5.0, 2.2).unwrap();
    world.add_to_pool(0, -3.0, 2.4).unwrap();
    world.add_to_pool(1, 7.0, 3.0).unwrap();
    world.add_to_pool(1, 9.0, 3.2).unwrap();
    world.add_to_pool(2, 3.0, 1.6).unwrap();
    world.add_to_pool(2, 5.0, 1.4).unwrap();
    // Release pool 2 into wet sheets and inject a narrow-channel splash drop.
    world.set_pool_supports(&[true, true, false]).unwrap();
    world
        .add_falling(Parcel {
            position: Vec2::new(10.0, 2.0),
            velocity: Vec2::new(0.5, 0.0),
            volume: 0.8,
            duration: 1.0 / 60.0,
            horizontal_bounds: Some([8.0, 12.0]),
        })
        .unwrap();

    for _ in 0..20 {
        world.step(1.0 / 60.0).unwrap();
    }

    let mut frame = RenderFrame::new(Camera2::new(RenderPoint::new(0.0, 0.0), 40.0));
    render_water(&mut frame, &world, 0.2, ACTIVE_CELL_LAYER, 1.0);

    let mut rendered_base_area = 0.0;
    let mut highlight_count = 0usize;
    for layer in &frame.layers {
        for prim in &layer.primitives {
            let RenderPrimitive::Polygon(poly) = prim else {
                continue;
            };
            let pts: Vec<Vec2> = poly.points.iter().map(|p| Vec2::new(p.x, p.y)).collect();
            assert!(pts.len() >= 3 && pts.iter().all(|p| p.x.is_finite() && p.y.is_finite()));
            assert!(is_convex_polygon(&pts), "non-convex water polygon: {pts:?}");
            let a = area(&pts);
            assert!(a > 0.0, "degenerate zero-area polygon");
            let fill = poly.fill.as_ref().unwrap().color;
            if fill == WATER_COLOR {
                rendered_base_area += a;
                // Dry raised step (column 2: x in [-8, -6], y <= 1.5) must stay uncovered.
                let cx = pts.iter().map(|p| p.x).sum::<f32>() / pts.len() as f32;
                let cy = pts.iter().map(|p| p.y).sum::<f32>() / pts.len() as f32;
                assert!(
                    !((-7.8..-6.2).contains(&cx) && (0.0..1.4).contains(&cy)),
                    "rendered polygon bridged dry step at ({cx}, {cy})"
                );
            } else if fill == WATER_EDGE {
                highlight_count += 1;
            }
        }
    }

    let visible_pooled: f64 = world
        .pools()
        .iter()
        .flat_map(|p| p.columns())
        .filter(|c| visible(*c))
        .map(|c| c.volume)
        .sum();
    let expected_area = visible_pooled + world.stats().in_flight;
    assert!(
        (rendered_base_area - expected_area).abs() <= expected_area * 0.02 + 0.05,
        "rendered base area {rendered_base_area:.4} diverged from visible physical volume {expected_area:.4}"
    );
    assert!(highlight_count > 0, "expected exposed-surface highlights");
}

#[test]
fn render_water_groups_body_and_highlight_fills_into_at_most_four_contiguous_runs() {
    use engine_water::{Boundary, PoolSpec, WaterConfig, WaterProfile, WaterWorld};

    let mut world = WaterWorld::new(
        WaterProfile::CandidateV1.apply(WaterConfig {
            exit_y: -40.0,
            max_parcels: 128,
            ..WaterConfig::default()
        }),
        vec![PoolSpec {
            left: -20.0,
            column_width: 2.0,
            bed: vec![0.0; 20],
            boundaries: [Boundary::Closed; 2],
        }],
    )
    .unwrap();
    for i in 0..20 {
        world.add_to_pool(0, -19.0 + i as f64 * 2.0, 4.0).unwrap();
    }
    for i in 0..30 {
        world
            .add_falling(Parcel {
                position: Vec2::new(-15.0 + i as f32, 12.0),
                velocity: Vec2::new(0.0, -8.0),
                volume: 1.5,
                duration: 1.0 / 60.0,
                horizontal_bounds: None,
            })
            .unwrap();
    }

    let mut frame = RenderFrame::new(Camera2::new(RenderPoint::new(0.0, 0.0), 40.0));
    render_water(&mut frame, &world, 0.2, ACTIVE_CELL_LAYER, 1.0);

    let fills: Vec<RenderColor> = frame
        .layers
        .iter()
        .flat_map(|layer| &layer.primitives)
        .filter_map(|p| match p {
            RenderPrimitive::Polygon(poly) => poly.fill.map(|f| f.color),
            _ => None,
        })
        .collect();
    let mut color_runs = Vec::new();
    for color in fills {
        if color_runs.last().copied() != Some(color) {
            color_runs.push(color);
        }
    }
    assert_eq!(
        color_runs,
        vec![WATER_COLOR, WATER_EDGE, WATER_COLOR, WATER_EDGE],
        "water polygons must group into [pool bodies, pool edges, parcel bodies, parcel highlights]"
    );
}
