//! Walking and tucking change the drawing only. Both the score and the body
//! centers come from the arena, including in the frames around touch-down.

use super::{CREATURE_LAYER, RenderColor, RenderFrame, RenderPoint, Vec2, creature_art, rectangle};
use crate::{
    events::sheep::{FENCE_HALF, FENCE_HEIGHT, HALF, Style, Visit},
    layout::Layout,
};

mod motion;

pub(super) const PIXEL: f32 = 2.0 * HALF.x / 20.0;
pub(super) const ART: [&str; 12] = [
    "......OOO.....OOO...",
    "...OOOHHHOOO.OHHHO..",
    "..OHHHWWWWHHOHWWWHo.",
    "..OHWWWWWWWWWWSWWSo.",
    ".OHWWWWSWWWooossOooo",
    "OoWWWSWWWWopPDddDdPo",
    "oHSWWWWWWWSooDdHkDDo",
    "OoWWWWWSWSWSODdWkDdo",
    "..OSWWWWWWWSODppDoko",
    "..OsSWWSSWSsOoDddoo.",
    "...OossSSsoO..osso..",
    ".....OOOOO..........",
];

const INK: RenderColor = RenderColor::rgb(0.10, 0.09, 0.16);
const FACE: RenderColor = RenderColor::rgb(0.25, 0.23, 0.34);
const HOOF: RenderColor = RenderColor::rgb(0.51, 0.48, 0.57);
const GOLD: RenderColor = RenderColor::rgb(1.0, 0.72, 0.21);
const LIGHT: RenderColor = RenderColor::rgb(1.0, 0.96, 0.77);

pub(super) fn color(cell: u8) -> Option<RenderColor> {
    Some(match cell {
        b'O' => INK,
        b'o' => HOOF,
        b'H' => RenderColor::WHITE,
        b'W' => RenderColor::rgb(1.0, 0.96, 0.85),
        b'S' => RenderColor::rgb(0.88, 0.83, 0.77),
        b's' => RenderColor::rgb(0.66, 0.61, 0.68),
        b'd' => FACE,
        b'D' => RenderColor::rgb(0.34, 0.32, 0.46),
        b'k' => RenderColor::rgb(0.045, 0.035, 0.09),
        b'p' => RenderColor::rgb(0.97, 0.54, 0.48),
        b'P' => RenderColor::rgb(0.75, 0.33, 0.39),
        _ => return None,
    })
}

/// Tint only the stock wool. The eye has a cream glint and the ear has
/// a pink lining, even on a charcoal sheep.
fn fleece(style: Style, row: usize, col: usize, cell: u8) -> Option<RenderColor> {
    if col >= 11 && row >= 4 {
        return color(cell);
    }
    // A pale forelock is the first thing visible in the dark doorway.
    if matches!(style, Style::Peek | Style::Doze) && col >= 13 && row <= 3 {
        return match cell {
            b'H' => Some(RenderColor::WHITE),
            b'W' => Some(RenderColor::rgb(0.81, 0.84, 0.94)),
            b'S' => Some(RenderColor::rgb(0.62, 0.64, 0.77)),
            _ => color(cell),
        };
    }
    Some(match (style, cell) {
        (Style::Cautious, b'H') => RenderColor::rgb(1.0, 0.95, 0.81),
        (Style::Cautious, b'W') => RenderColor::rgb(0.96, 0.76, 0.52),
        (Style::Cautious, b'S') => RenderColor::rgb(0.82, 0.58, 0.43),
        (Style::Cautious, b's') => RenderColor::rgb(0.60, 0.41, 0.39),
        (Style::Sleepy, b'W') => RenderColor::rgb(0.78, 0.81, 0.94),
        (Style::Sleepy, b'S') => RenderColor::rgb(0.66, 0.68, 0.84),
        (Style::Sleepy, b's') => RenderColor::rgb(0.49, 0.50, 0.68),
        (Style::ShowOff, b'W') => RenderColor::rgb(1.0, 0.93, 0.96),
        (Style::ShowOff, b'S') => RenderColor::rgb(0.93, 0.77, 0.83),
        (Style::Peek | Style::Doze, b'H') => RenderColor::rgb(0.67, 0.67, 0.79),
        (Style::Peek | Style::Doze, b'W') => RenderColor::rgb(0.26, 0.26, 0.38),
        (Style::Peek | Style::Doze, b'S') => RenderColor::rgb(0.17, 0.16, 0.26),
        (Style::Peek | Style::Doze, b's') => INK,
        (Style::Peek | Style::Doze, b'O') => RenderColor::rgb(0.39, 0.39, 0.53),
        _ => return color(cell),
    })
}

fn block(frame: &mut RenderFrame, min: Vec2, size: Vec2, color: RenderColor) {
    frame.push_primitive(
        CREATURE_LAYER,
        rectangle(
            RenderPoint::new(min.x, min.y),
            RenderPoint::new(min.x + size.x, min.y + size.y),
            color,
            None,
        ),
    );
}

#[derive(Clone, Copy)]
struct Pose {
    center: Vec2,
    facing: f32,
    swing: f32,
    spring: f32,
    chin: f32,
    blink: bool,
    bell: f32,
    tuck: f32,
    lift: f32,
    squash: f32,
    opacity: f32,
}

fn draw(
    frame: &mut RenderFrame,
    pose: Pose,
    ink: impl Fn(usize, usize, u8) -> Option<RenderColor>,
) {
    let Pose {
        center,
        facing,
        swing,
        spring,
        chin,
        blink,
        bell,
        tuck,
        lift,
        squash,
        opacity,
    } = pose;
    let feet = center - HALF;
    let mut paint = |x: f32, y: f32, w: f32, h: f32, color: RenderColor| {
        let x = if facing > 0.0 { x } else { 20.0 - x - w };
        block(
            frame,
            feet + Vec2::new(x, y) * PIXEL,
            Vec2::new(w, h) * PIXEL,
            RenderColor {
                a: opacity,
                ..color
            },
        );
    };
    let swing = swing * (1.0 - tuck);
    let bounce = swing.abs() * spring - squash * 1.2;
    // Hold the chin up on ascent and reach the front feet out on descent.
    // Lift follows the body's vertical velocity, even on a missed jump.
    let pitch = tuck * lift;
    let head = pitch * 0.95 + chin;
    // The far pair swing opposite the near pair. Fold each knee toward
    // the belly in flight and plant each hoof before compressing the wool.
    for (x, step, inward, leg) in [
        (7.0, -swing, 1.0, FACE),
        (11.0, swing, -1.0, FACE),
        (4.0, swing, 1.0, HOOF),
        (13.0, -swing, -1.0, HOOF),
    ] {
        let dx = step * 1.45 + inward * tuck * 1.8 - pitch * 1.65;
        let lift = step.max(0.0) * 0.88 + 2.1 * tuck - inward * pitch * 0.55;
        paint(x + dx * 0.45, lift + 0.65, 1.65, 5.0 - lift, leg);
        paint(x + dx, lift, 2.0, 1.15, FACE);
    }
    let bottom = 3.0 + bounce;
    let height = 1.0 - 0.07 * squash;
    // Only close the stock eye. Don't draw a second eyelid over an
    // artist's new face or fill in a hole in their PNG.
    let blink = blink
        && (6..=7).all(|y| {
            (15..=16).all(|x| {
                let cell = ART[y].as_bytes()[x];
                ink(y, x, cell) == color(cell)
            })
        });
    let sample = |row, col, cell| {
        if blink && (6..=7).contains(&row) && (15..=16).contains(&col) {
            color(if row == 6 { b'd' } else { b'k' })
        } else {
            ink(row, col, cell)
        }
    };
    // Draw runs of equal ink, including user-painted pixels outside the
    // original outline. The first two columns carry the little tail.
    for (row, pattern) in ART.iter().enumerate() {
        let mut col = 0;
        while col < pattern.len() {
            let start = col;
            let pixel = sample(row, col, pattern.as_bytes()[col]);
            col += 1;
            while col < pattern.len()
                && !matches!(col, 2 | 11)
                && sample(row, col, pattern.as_bytes()[col]) == pixel
            {
                col += 1;
            }
            if let Some(color) = pixel {
                let bob = match start {
                    0..=1 => swing * 0.6 + tuck * 0.75 - pitch * 0.8,
                    11.. => head,
                    _ => 0.0,
                };
                let y = bottom + (11 - row) as f32 * height + bob;
                paint(start as f32, y, (col - start) as f32, height, color);
            }
        }
    }
    // The rim and clapper trail the top of the bell as it swings.
    let y = (bottom + head * 0.55 + bell.abs() * 0.38).max(0.7);
    let crown = 13.4 + bell * 0.7;
    let rim = 13.4 + bell * 1.65;
    paint(13.6, y + 2.1, 1.25, 1.25, FACE);
    paint(crown, y + 1.3, 1.8, 1.6, GOLD);
    paint((crown + rim) * 0.5 - 0.15, y + 0.9, 2.1, 1.1, GOLD);
    paint(rim - 0.6, y + 0.5, 3.0, 0.85, GOLD);
    paint(crown, y + 1.95, 0.85, 0.85, LIGHT);
    paint(rim + 0.4 + bell * 0.45, y - 0.15, 1.0, 0.65, FACE);
}

pub(super) fn preview(
    frame: &mut RenderFrame,
    options: creature_art::Pose,
    ink: impl Fn(usize, usize, u8) -> Option<RenderColor>,
) {
    let angle = options.motion.unwrap_or(0.0);
    let hop = (-libm::sinf(angle)).max(0.0);
    draw(
        frame,
        Pose {
            center: Vec2::Y * PIXEL * (hop * 2.4 - 0.5),
            facing: if options.left { -1.0 } else { 1.0 },
            swing: libm::sinf(angle * 3.0),
            spring: 0.62,
            chin: 0.0,
            blink: false,
            bell: options
                .motion
                .map_or(0.0, |a| libm::sinf(a * 3.0 - 1.4) * 0.55),
            tuck: if options.accessory {
                1.0
            } else {
                (hop * 2.5).min(1.0)
            },
            lift: if hop > 0.0 { -libm::cosf(angle) } else { 0.0 },
            squash: 0.0,
            opacity: 1.0,
        },
        ink,
    );
}

pub(super) fn render(frame: &mut RenderFrame, visit: &Visit, layout: Layout) {
    let course = visit.course;
    let alpha = visit.opacity();
    for sheep in visit.present() {
        let h = (sheep.at.y - HALF.y - course.ground).max(0.0);
        let radius = HALF.x * (0.85 - 0.07 * h).max(0.4);
        block(
            frame,
            Vec2::new(sheep.at.x - radius, course.ground - 0.3),
            Vec2::new(radius * 2.0, 0.34),
            RenderColor {
                a: 0.5 * alpha,
                ..INK
            },
        );
    }
    fence(frame, visit);
    counter(frame, visit, layout);
    creature_art::Sprite::Sheep.with_art(|art| {
        for sheep in visit.present() {
            motion::details(frame, visit, sheep);
            draw_member(frame, motion::pose(visit, sheep), sheep.style, art);
        }
    });
}

fn draw_member(
    frame: &mut RenderFrame,
    pose: Pose,
    style: Style,
    art: Option<&creature_art::Artwork>,
) {
    draw(frame, pose, |row, col, cell| match art {
        Some(art) => art.pixels()[row * ART[0].len() + col],
        None => fleece(style, row, col, cell),
    });
}

#[test]
fn a_custom_coat_and_eye_override_every_personality() {
    fn painted(style: Style, blink: bool, art: Option<&creature_art::Artwork>) -> RenderFrame {
        let mut frame = RenderFrame::default();
        let pose = Pose {
            center: Vec2::ZERO,
            facing: 1.0,
            swing: 0.0,
            spring: 0.0,
            chin: 0.0,
            blink,
            bell: 0.0,
            tuck: 0.0,
            lift: 0.0,
            squash: 0.0,
            opacity: 1.0,
        };
        draw_member(&mut frame, pose, style, art);
        frame
    }
    let stock = painted(Style::Doze, false, None);
    assert_ne!(stock, painted(Style::Doze, true, None));
    assert_ne!(stock, painted(Style::Cautious, false, None));

    let mut art = creature_art::Sprite::Sheep.original();
    art.pixels_mut()[3 * 20 + 7] = Some(RenderColor::GREEN);
    // Editing the wool leaves the template's blink intact.
    assert_ne!(
        painted(Style::Sleepy, false, Some(&art)),
        painted(Style::Sleepy, true, Some(&art))
    );
    art.pixels_mut()[6 * 20 + 16] = None;
    let expected = painted(Style::Steady, false, Some(&art));
    assert_ne!(expected, painted(Style::Steady, false, None));
    for style in [
        Style::Steady,
        Style::Eager,
        Style::Cautious,
        Style::Sleepy,
        Style::ShowOff,
        Style::Doze,
        Style::Peek,
    ] {
        assert_eq!(expected, painted(style, true, Some(&art)));
    }
}

const WOOD: RenderColor = RenderColor::rgb(0.68, 0.36, 0.16);
const EDGE: RenderColor = RenderColor::rgb(0.98, 0.68, 0.34);
const BARK: RenderColor = RenderColor::rgb(0.30, 0.13, 0.10);

fn fence(frame: &mut RenderFrame, visit: &Visit) {
    let x = visit.course.fence_x - FENCE_HALF;
    let ground = visit.course.ground;
    let bottom = ground + visit.fence_height - FENCE_HEIGHT;
    let mut wood = |left: f32, low: f32, width: f32, height: f32, color| {
        let y = (bottom + low).max(ground);
        let h = bottom + low + height - y;
        if h > 0.0 {
            block(frame, Vec2::new(x + left, y), Vec2::new(width, h), color);
        }
    };
    let width = FENCE_HALF * 2.0;
    // The posts stay rooted. A knock shakes the slats inside their frame.
    let shake = motion::rattle(visit);
    for y in [0.30, 1.08] {
        let y = y + shake;
        wood(0.0, y, width, 0.53, BARK);
        wood(0.0, y + 0.12, width, 0.41, WOOD);
        wood(0.0, y + 0.36, width, 0.17, EDGE);
    }
    let post = 0.72;
    let margin = 0.14;
    for left in [margin, width - (post + margin)] {
        wood(left, 0.0, post, 1.84, BARK);
        wood(left + 0.15, 0.0, 0.5, 1.84, WOOD);
        wood(left + 0.12, 0.0, 0.15, 1.84, EDGE);
        wood(left, 1.72, post, 0.16, EDGE);
        wood(left + 0.15, 1.87, 0.42, 0.13, LIGHT);
        for y in [0.5, 1.27] {
            wood(left + 0.25, y, 0.2, 0.2, INK);
        }
    }
}

/// A brass-edged tally inset into the wooden base. One lit stud per sheep.
/// The digit is a tiny 3 by 5 engraving, separate from the time's font.
fn counter(frame: &mut RenderFrame, visit: &Visit, layout: Layout) {
    const DIGITS: [[u8; 5]; 7] = [
        [7, 5, 5, 5, 7],
        [2, 6, 2, 2, 7],
        [7, 1, 7, 4, 7],
        [7, 1, 7, 1, 7],
        [5, 5, 7, 1, 1],
        [7, 4, 7, 1, 7],
        [7, 4, 7, 5, 7],
    ];
    if visit.fence_height <= 0.0 {
        return;
    }
    let count = visit.crossed();
    let appear = visit.fence_height / FENCE_HEIGHT;
    let pulse = visit.last_crossing.map_or(0.0, |tick| {
        (1.0 - (visit.tick - tick) as f32 / 24.0).max(0.0)
    });
    let pixel = ((layout.floor_y - layout.bounds_min.y) / 11.0).min(0.85);
    let center = Vec2::new(
        visit.course.fence_x,
        layout.floor_y - pixel * (6.0 + 6.0 * (1.0 - appear)),
    );
    let mut mark = |x, y, w, h, c: RenderColor| {
        block(
            frame,
            center + Vec2::new(x, y) * pixel,
            Vec2::new(w, h) * pixel,
            RenderColor { a: appear, ..c },
        );
    };
    mark(-12.0, -4.0, 24.0, 8.0, BARK);
    mark(-11.65, -3.75, 23.3, 7.5, EDGE);
    mark(-11.25, -3.35, 22.5, 6.7, INK);
    let bright = if pulse > 0.5 {
        RenderColor::WHITE
    } else {
        LIGHT
    };
    for (row, bits) in DIGITS[count].into_iter().enumerate() {
        // Paint the negative space too. At cabinet scale the rasterizer
        // can otherwise close up a one-cell gap between two lit strokes.
        for col in 0..3 {
            let color = if bits & (4 >> col) == 0 { INK } else { bright };
            mark(-9.7 + col as f32 * 1.3, 1.5 - row as f32, 1.3, 1.0, color);
        }
    }
    for i in 0..6 {
        let r = if i + 1 == count {
            0.53 + pulse * 0.45
        } else {
            0.53
        };
        let x = -3.7 + 2.5 * i as f32;
        mark(
            x - r,
            -r,
            2.0 * r,
            2.0 * r,
            if i < count { GOLD } else { HOOF },
        );
        if i < count {
            mark(x - r, 0.0, r, r, LIGHT);
        }
    }
}

/// Open both ends of the decorative frame as the rail rises. The actual
/// floor ends at the edge of the view, where each body enters and exits.
pub(super) fn doors(
    visit: &Visit,
    layout: Layout,
) -> [Option<crate::events::duck::flaps::DoorPanel>; 2] {
    let top = layout.floor_y + HALF.y * 2.0 + 0.85;
    let open = visit.fence_height / FENCE_HEIGHT;
    [1.0, -1.0].map(|inward| {
        (open > 0.001).then_some(crate::events::duck::flaps::DoorPanel {
            bottom: layout.floor_y,
            top,
            hinge: Vec2::new(-inward * visit.course.edge, top),
            angle: inward * open * std::f32::consts::FRAC_PI_2,
            width: layout.frame_width,
            inward,
        })
    })
}
