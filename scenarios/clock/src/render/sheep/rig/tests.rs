use super::*;
use engine_common::{RenderFrame, RenderPrimitive, RenderRect};

#[test]
fn a_planted_hoof_stays_put_in_both_directions() {
    for style in [Style::Eager, Style::Steady, Style::Sleepy] {
        for alternate in [true, false] {
            let phase = if alternate { PI } else { 0.0 };
            for offset in [-1.25, -0.5, 0.0, 0.5, 1.25] {
                let angle = phase + TAU * offset * PIXEL / style.stride_length();
                let gait = Gait::new(style, angle, 1.0);
                let support = gait.step(alternate);
                assert_eq!(support.y, 0.0);
                assert!((support.x + offset).abs() < 1e-5);
                assert!(gait.step(!alternate).y > 0.5);
                assert_eq!(Gait::new(style, angle, 0.0).step(alternate), Vec2::ZERO);
            }
        }
    }
}

/// Inspect the rectangles after projection, in sprite pixels.
fn parts(facing: f32, draw: impl FnOnce(&mut Drawing<'_>)) -> Vec<RenderRect> {
    let mut frame = RenderFrame::default();
    draw(&mut Drawing {
        frame: &mut frame,
        origin: Vec2::ZERO,
        facing,
        opacity: 1.0,
    });
    frame.layers[0]
        .primitives
        .iter()
        .map(|item| {
            let RenderPrimitive::Polygon(polygon) = item else {
                panic!("expected pixel blocks")
            };
            let point = |index: usize| {
                let p = polygon.points[index];
                engine_common::RenderPoint::new(p.x / PIXEL, p.y / PIXEL)
            };
            let rect = RenderRect {
                min: point(0),
                max: point(2),
            };
            assert!(rect.width() > 0.0 && rect.height() > 0.0 && rect.min.y >= 0.0);
            rect
        })
        .collect()
}

fn overlaps(a: RenderRect, b: RenderRect) -> bool {
    a.min.x < b.max.x && a.max.x > b.min.x && a.min.y < b.max.y && a.max.y > b.min.y
}

#[test]
fn adjacent_rows_share_an_edge_as_the_coat_squashes_and_the_head_bobs() {
    use super::super::{ART, Pose, draw};

    // Paint one solid column in each of the tail, fleece and head.
    for col in [0, 6, 14] {
        let blocks = parts(-1.0, |d| {
            let pose = Pose {
                center: Vec2::new(5.0, 91.7),
                facing: d.facing,
                gait: Gait::default(),
                spring: 0.0,
                chin: -1.3,
                blink: false,
                bell: 0.0,
                tuck: 0.4,
                lift: 0.8,
                squash: 0.75,
                opacity: 1.0,
            };
            draw(d.frame, pose, |_, x, _| {
                (x == col).then_some(RenderColor::GREEN)
            });
        });
        let rows = &blocks[blocks.len() - ART.len()..];
        for pair in rows.windows(2) {
            assert_eq!(pair[0].min.y, pair[1].max.y);
        }
    }
}

#[test]
fn all_four_hooves_stay_joined_through_the_trot_fold_and_landing() {
    for (bottom, tuck, lift) in [
        (3.0, 0.0, 0.0),
        (4.0, 0.0, 0.0),
        (2.3, 0.4, 0.94),
        (3.0, 1.0, 0.8),
        (3.0, 1.0, 0.0),
        (3.0, 1.0, -0.8),
        (3.0, 0.35, -0.95),
        (1.7, 0.0, 0.0),
    ] {
        for tick in 0..64 {
            let gait = Gait::new(Style::Steady, tick as f32 * TAU / 64.0, 1.0);
            let blocks = parts(1.0, |d| d.legs(gait, bottom, tuck, lift));
            let (legs, extra) = blocks.as_chunks::<4>();
            assert!(extra.is_empty());
            assert_eq!(legs.len(), 4);
            for leg in legs {
                // Each leg runs from the fleece through the knee and shin to the hoof.
                assert!(leg[0].max.y > bottom + 1.0 && leg[0].min.x < 11.0 && leg[0].max.x > 3.0);
                assert!(leg.windows(2).all(|pair| overlaps(pair[0], pair[1])));
            }
            for [rear_leg, foreleg] in legs.as_chunks::<2>().0 {
                let hind = rear_leg[3];
                let front = foreleg[3];
                assert!(hind.max.x < front.min.x);
                if tuck == 1.0 {
                    assert!(hind.min.y > 0.0 && front.min.y > 0.0);
                    // Hind feet trail on ascent, forefeet reach down on descent.
                    let difference = front.min.y - hind.min.y;
                    if lift == 0.0 {
                        assert!(difference.abs() < 1e-5);
                    } else {
                        assert!(difference * lift > 0.0);
                    }
                }
            }
        }
    }
}

#[test]
fn the_collar_stays_under_the_throat_and_the_bell_swings_below_it() {
    for (bottom, head) in [(3.0, 0.0), (3.0, -1.7), (3.0, 1.85), (1.7, -1.45)] {
        for swing in [-1.0, 0.0, 1.0] {
            let right = parts(1.0, |d| d.bell(bottom, head, swing));
            let left = parts(-1.0, |d| d.bell(bottom, head, swing));
            let collar = right[0];
            assert!(collar.min.x >= 11.0 && collar.max.x <= 13.0);
            assert!(collar.max.y > bottom + 1.0 + head);
            for (r, l) in right.iter().zip(&left) {
                assert!((r.min.x + l.max.x - 20.0).abs() < 1e-5);
                assert_eq!(r.min.y, l.min.y);
            }
            let rim = right
                .iter()
                .max_by(|a, b| a.width().total_cmp(&b.width()))
                .unwrap();
            let center = |r: RenderRect| (r.min.x + r.max.x) * 0.5;
            assert!((center(*rim) - center(collar) - swing).abs() < 0.1);
            assert!(rim.max.y < collar.min.y && rim.min.y > 0.0);
            assert!(overlaps(collar, right[1]));
        }
    }
}
