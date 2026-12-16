//! Code-native pixel silhouettes for the Duck and Crow chess avatars, shared
//! identically across raster and vector render backends.

use engine_common::{Fill, RenderColor, RenderFrame, RenderPoint, RenderPolygon, RenderPrimitive};

/// The two chess birds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Bird {
    Duck,
    Crow,
}

impl Bird {
    pub const fn other(self) -> Self {
        match self {
            Self::Duck => Self::Crow,
            Self::Crow => Self::Duck,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Duck => "Duck",
            Self::Crow => "Crow",
        }
    }
}

/// Upright art grid heights in art pixels (including feet).
pub const DUCK_ROWS: f32 = 9.0;
pub const CROW_ROWS: f32 = 11.0;

const DUCK_ART: [&str; 8] = [
    "       YYYY  ",
    "      YYYYY  ",
    "      YYKYYOO",
    "     YYYYYOO ",
    " YY YYYYYY   ",
    "YYYYYYYYYY   ",
    " YYYYYYYY    ",
    "  YYYYYY     ",
];
const DUCK_MIDDLE: f32 = 6.0;
const DUCK_LEAN: [f32; 8] = [2.0, 2.0, 2.0, 2.0, 1.0, 0.0, 0.0, 0.0];
const DUCK_DIP: [f32; 8] = [1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0];

const DUCK_YELLOW: RenderColor = RenderColor::rgb(1.0, 0.85, 0.12);
const DUCK_ORANGE: RenderColor = RenderColor::rgb(1.0, 0.48, 0.08);
const DUCK_EYE: RenderColor = RenderColor::rgb(0.018, 0.025, 0.055);

const CROW_STANDING: [&str; 11] = [
    "        OOOO  ",
    "       OBBBBK ",
    "       OBWBBKK",
    "      OBBBBKK ",
    "     OBBBBBO  ",
    " OOOBBBBBBO   ",
    "OBBBBBBBBBO   ",
    " OOBBBBBBO    ",
    "   OOOOOO     ",
    "     K K      ",
    "    KK KK     ",
];
const CROW_PECKING: [&str; 11] = [
    "              ",
    "              ",
    "              ",
    "      OOOOO   ",
    " OOO OBBBBBOO ",
    "OBBBBBBBBBBBBO",
    " OOBBBBBBBBWBO",
    "   OBBBBBOBBBO",
    "    OOOOO KBBO",
    "     K K  KKK ",
    "    KK KK  K  ",
];
const CROW_FEET: f32 = 7.0;
const CROW_LEAN: [f32; 11] = [2.0, 2.0, 2.0, 2.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
const CROW_DIP: [f32; 11] = [1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
const CROW_WING: [(f32, f32); 4] = [(-3.0, 5.0), (-7.0, 7.0), (-1.0, 6.0), (1.0, 4.0)];
const CROW_WING_BEAT: f32 = 6.0;

const CROW_OUTLINE: RenderColor = RenderColor::rgb(0.35, 0.40, 0.51);
const CROW_BLACK: RenderColor = RenderColor::rgb(0.08, 0.105, 0.18);
const CROW_EYE: RenderColor = RenderColor::rgb(0.9, 0.94, 1.0);
const CROW_HORN: RenderColor = RenderColor::rgb(0.48, 0.51, 0.57);

/// Pose of a standalone Duck avatar grounded at `foot` with upright height
/// `height` (in world units, y up).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DuckPose {
    pub foot: RenderPoint,
    pub height: f32,
    pub facing_right: bool,
    /// Head lean in the facing direction, `0.0..=1.0`.
    pub lean: f32,
    /// Vertical lift off the ground, in art pixels.
    pub hop: f32,
}

/// Pose of a standalone Crow avatar grounded at `foot` with upright height
/// `height` (in world units, y up).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CrowPose {
    pub foot: RenderPoint,
    pub height: f32,
    pub facing_right: bool,
    /// Head bowed down toward the ground (used for defeated pose).
    pub pecking: bool,
    /// Optional spread wing flap in `-1.0..=1.0`.
    pub wing: Option<f32>,
    /// Head lean in the facing direction, `0.0..=1.0`.
    pub lean: f32,
    /// Vertical lift off the ground, in art pixels.
    pub hop: f32,
}

/// Draws the Duck silhouette onto `frame` at layer `layer`.
pub fn draw_duck(frame: &mut RenderFrame, layer: i32, pose: &DuckPose) {
    if !pose.height.is_finite() || pose.height <= 0.0 {
        return;
    }
    let pixel = pose.height / DUCK_ROWS;
    let lean = pose.lean.clamp(0.0, 1.0);
    let rise = pose.hop * pixel;
    let facing = if pose.facing_right { 1.0 } else { -1.0 };

    for (row, cells) in DUCK_ART.into_iter().enumerate() {
        let shift_x = lean * DUCK_LEAN[row] * pixel;
        let shift_y = lean * DUCK_DIP[row] * pixel;
        for (column, cell) in cells.bytes().enumerate() {
            let color = match cell {
                b'Y' => DUCK_YELLOW,
                b'O' => DUCK_ORANGE,
                b'K' => DUCK_EYE,
                _ => continue,
            };
            let offset_x = (column as f32 - DUCK_MIDDLE) * pixel + shift_x;
            let x0 = pose.foot.x
                + if facing > 0.0 {
                    offset_x
                } else {
                    -offset_x - pixel
                };
            let y0 = pose.foot.y + (8 - row) as f32 * pixel + rise - shift_y;
            push_rect(frame, layer, x0, y0, x0 + pixel, y0 + pixel, color);
        }
    }
    // Two feet standing at `foot.y + rise`.
    for x in [-2.0, 1.0] {
        let offset_x = x * pixel;
        let x0 = pose.foot.x
            + if facing > 0.0 {
                offset_x
            } else {
                -offset_x - pixel * 2.0
            };
        let y0 = pose.foot.y + rise;
        push_rect(
            frame,
            layer,
            x0,
            y0,
            x0 + pixel * 2.0,
            y0 + pixel,
            DUCK_ORANGE,
        );
    }
}

/// Draws the Crow silhouette onto `frame` at layer `layer`.
pub fn draw_crow(frame: &mut RenderFrame, layer: i32, pose: &CrowPose) {
    if !pose.height.is_finite() || pose.height <= 0.0 {
        return;
    }
    let pixel = pose.height / CROW_ROWS;
    let mirror = if pose.facing_right { 1.0 } else { -1.0 };
    let rows = if pose.pecking {
        CROW_PECKING
    } else {
        CROW_STANDING
    };
    let lean = if pose.pecking {
        0.0
    } else {
        pose.lean.clamp(0.0, 1.0)
    };
    let transform = |x: f32, y: f32| {
        RenderPoint::new(
            pose.foot.x + mirror * x * pixel,
            pose.foot.y + (y + pose.hop) * pixel,
        )
    };

    if let Some(flap) = pose.wing {
        let [shoulder, tip, trailing, leading] = CROW_WING;
        frame.push_primitive(
            layer,
            RenderPrimitive::Polygon(RenderPolygon {
                points: vec![
                    transform(shoulder.0, shoulder.1),
                    transform(tip.0, tip.1 + flap * CROW_WING_BEAT),
                    transform(trailing.0, trailing.1),
                    transform(leading.0, leading.1),
                ],
                fill: Some(Fill::new(CROW_OUTLINE)),
                stroke: None,
            }),
        );
    }

    for (row, pattern) in rows.into_iter().enumerate() {
        let across = lean * CROW_LEAN[row];
        let down = lean * CROW_DIP[row];
        for (column, ink) in pattern.bytes().enumerate() {
            let color = match ink {
                b'O' => CROW_OUTLINE,
                b'B' => CROW_BLACK,
                b'W' => CROW_EYE,
                b'K' => CROW_HORN,
                _ => continue,
            };
            let a = transform(
                column as f32 - CROW_FEET + across,
                (rows.len() - row - 1) as f32 - down,
            );
            let b = transform(
                column as f32 - (CROW_FEET - 1.0) + across,
                (rows.len() - row) as f32 - down,
            );
            push_rect(frame, layer, a.x.min(b.x), a.y, a.x.max(b.x), b.y, color);
        }
    }
}

fn push_rect(
    frame: &mut RenderFrame,
    layer: i32,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    color: RenderColor,
) {
    frame.push_primitive(
        layer,
        RenderPrimitive::Polygon(RenderPolygon::filled(
            vec![
                RenderPoint::new(x0, y0),
                RenderPoint::new(x1, y0),
                RenderPoint::new(x1, y1),
                RenderPoint::new(x0, y1),
            ],
            color,
        )),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds(frame: &RenderFrame) -> (f32, f32, f32, f32) {
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for layer in &frame.layers {
            for primitive in &layer.primitives {
                if let RenderPrimitive::Polygon(polygon) = primitive {
                    for p in &polygon.points {
                        min_x = min_x.min(p.x);
                        min_y = min_y.min(p.y);
                        max_x = max_x.max(p.x);
                        max_y = max_y.max(p.y);
                    }
                }
            }
        }
        (min_x, min_y, max_x, max_y)
    }

    #[test]
    fn duck_and_crow_ground_at_foot_and_respond_to_lean_hop_mirror_and_wing() {
        let mut duck = RenderFrame::default();
        draw_duck(
            &mut duck,
            1,
            &DuckPose {
                foot: RenderPoint::new(100.0, 50.0),
                height: 45.0,
                facing_right: true,
                lean: 0.0,
                hop: 0.0,
            },
        );
        let (x0, y0, x1, y1) = bounds(&duck);
        assert!((y0 - 50.0).abs() < 1e-4);
        assert!((y1 - 95.0).abs() < 1e-4);

        let mut hopped = RenderFrame::default();
        draw_duck(
            &mut hopped,
            1,
            &DuckPose {
                foot: RenderPoint::new(100.0, 50.0),
                height: 45.0,
                facing_right: true,
                lean: 1.0,
                hop: 2.0,
            },
        );
        let (_, hy0, hx1, _) = bounds(&hopped);
        assert!((hy0 - 60.0).abs() < 1e-4, "2 art pixels of 5 px each");
        assert!(hx1 > x1 + 9.0, "leaning reaches bill forward");
        assert!(x0 < 100.0);

        let mut crow = RenderFrame::default();
        draw_crow(
            &mut crow,
            1,
            &CrowPose {
                foot: RenderPoint::new(200.0, 50.0),
                height: 55.0,
                facing_right: false,
                pecking: false,
                wing: Some(1.0),
                lean: 0.0,
                hop: 0.0,
            },
        );
        let (cx0, cy0, cx1, cy1) = bounds(&crow);
        assert!((cy0 - 50.0).abs() < 1e-4);
        assert!(cy1 > 105.0, "raised wing rises above head");
        assert!(cx0 < 200.0 && cx1 > 200.0);
    }
}
