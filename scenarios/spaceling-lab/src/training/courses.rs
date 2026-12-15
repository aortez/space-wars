//! Deterministic flat Spacewars-scale courses for Spaceling Stage 1A training.
//! Every length is in meters under `engine_rapier::SURFACE_GRAVITY` (18 m/s²)
//! for the canonical 0.9 m spaceling (`walk_speed = 5 m/s`, `jump_speed = 8 m/s`).

use engine_common::SpacelingCoursePattern;
use engine_core::Vec2;
use rand::{Rng, SeedableRng, rngs::StdRng};

/// Playable horizontal half-width, m (`x` spans `[-14, +14]`).
pub const ARENA_HALF_WIDTH: f32 = 14.0;
/// Solid deck bottom for full-depth ground segments, m.
pub const DECK_BOTTOM_Y: f32 = -4.0;
/// Fall termination altitude, m.
pub const FALL_Y: f32 = -3.8;
/// Arena ceiling height, m.
pub const CEILING_Y: f32 = 12.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DeckSegment {
    pub x0: f32,
    pub x1: f32,
    pub top_y: f32,
    pub bottom_y: f32,
}

impl DeckSegment {
    pub fn width(self) -> f32 {
        self.x1 - self.x0
    }

    pub fn center(self) -> Vec2 {
        Vec2::new(
            0.5 * (self.x0 + self.x1),
            0.5 * (self.top_y + self.bottom_y),
        )
    }

    pub fn half_extents(self) -> Vec2 {
        Vec2::new(
            0.5 * (self.x1 - self.x0),
            0.5 * (self.top_y - self.bottom_y),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Boulder {
    pub x0: f32,
    pub x1: f32,
    pub base_y: f32,
    pub top_y: f32,
}

impl Boulder {
    pub fn center(self) -> Vec2 {
        Vec2::new(0.5 * (self.x0 + self.x1), 0.5 * (self.base_y + self.top_y))
    }

    pub fn half_extents(self) -> Vec2 {
        Vec2::new(0.5 * (self.x1 - self.x0), 0.5 * (self.top_y - self.base_y))
    }
}

/// A deterministic shove trigger on Tier 3 (`RoughShove`): fires once the
/// spaceling crosses `trigger_x` on `leg` while safely grounded away from edges.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShoveTrigger {
    pub leg: u8,
    pub trigger_x: f32,
    pub direction: f32,
}

#[derive(Debug, Clone)]
pub struct FlatCourse {
    pub pattern: SpacelingCoursePattern,
    pub entrance_right: bool,
    pub segments: Vec<DeckSegment>,
    pub boulders: Vec<Boulder>,
    pub spawn: Vec2,
    pub entrance: Vec2,
    pub waypoint: Vec2,
    pub exit: Vec2,
    pub jetpack: bool,
    pub shoves: Vec<ShoveTrigger>,
}

impl FlatCourse {
    /// Builds a deterministic course for `(seed, pattern)`. When
    /// `entrance_right` is true, every horizontal coordinate and direction is
    /// strictly mirrored across `x = 0` so left/right pairs are geometrically
    /// identical up to reflection.
    pub fn generate(seed: u64, pattern: SpacelingCoursePattern, entrance_right: bool) -> Self {
        let mut rng = StdRng::seed_from_u64(
            seed ^ (pattern.tier() as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15),
        );
        let mut course = match pattern {
            SpacelingCoursePattern::FlatGaps => build_flat_gaps(&mut rng),
            SpacelingCoursePattern::StepsBoulders => build_steps_boulders(&mut rng),
            SpacelingCoursePattern::PlatformsJetpack => build_platforms_jetpack(&mut rng),
            SpacelingCoursePattern::RoughShove => build_rough_shove(&mut rng),
        };
        if entrance_right {
            course.mirror_x();
        }
        course
    }

    fn mirror_x(&mut self) {
        self.entrance_right = !self.entrance_right;
        for seg in &mut self.segments {
            let (old0, old1) = (seg.x0, seg.x1);
            seg.x0 = -old1;
            seg.x1 = -old0;
        }
        self.segments.reverse();
        for b in &mut self.boulders {
            let (old0, old1) = (b.x0, b.x1);
            b.x0 = -old1;
            b.x1 = -old0;
        }
        self.boulders.reverse();
        self.spawn.x = -self.spawn.x;
        self.entrance.x = -self.entrance.x;
        self.waypoint.x = -self.waypoint.x;
        self.exit.x = -self.exit.x;
        for s in &mut self.shoves {
            s.trigger_x = -s.trigger_x;
            s.direction = -s.direction;
        }
    }

    /// Returns the index of the deck segment directly beneath `x` (checking
    /// strict interior first so contiguous step segments never alias).
    pub fn segment_at(&self, x: f32) -> Option<usize> {
        self.segments
            .iter()
            .position(|s| x >= s.x0 && x <= s.x1)
            .or_else(|| {
                self.segments
                    .iter()
                    .position(|s| x >= s.x0 - 0.16 && x <= s.x1 + 0.16)
            })
    }

    /// Returns the deck segment index ordered in the direction of travel from
    /// start (`0`) toward the far side (`segments.len() - 1`).
    pub fn ordered_segment_index(&self, x: f32, forward_sign: f32) -> Option<usize> {
        let idx = self.segment_at(x)?;
        if forward_sign >= 0.0 {
            Some(idx)
        } else {
            Some(self.segments.len() - 1 - idx)
        }
    }

    /// Distance from `x` to the next gap edge in direction `dir` (`+1` or `-1`),
    /// along with the target surface `top_y` on the far side of that gap.
    pub fn next_gap_ahead(&self, x: f32, dir: f32) -> Option<(f32, f32, f32)> {
        let idx = self.segment_at(x)?;
        let seg = self.segments[idx];
        if dir > 0.0 {
            let next = self.segments.get(idx + 1)?;
            let dist = seg.x1 - x;
            let width = (next.x0 - seg.x1).max(0.0);
            Some((dist, width, next.top_y))
        } else {
            let prev = idx.checked_sub(1).and_then(|i| self.segments.get(i))?;
            let dist = x - seg.x0;
            let width = (seg.x0 - prev.x1).max(0.0);
            Some((dist, width, prev.top_y))
        }
    }

    /// Distance from `x` to the nearest boulder blocking travel in direction `dir`,
    /// along with its top altitude.
    pub fn next_boulder_ahead(&self, x: f32, feet_y: f32, dir: f32) -> Option<(f32, f32)> {
        let mut best: Option<(f32, f32)> = None;
        for b in &self.boulders {
            if b.top_y <= feet_y + 0.1 {
                continue;
            }
            let dist = if dir > 0.0 {
                if b.x0 >= x - 0.1 {
                    b.x0 - x
                } else {
                    continue;
                }
            } else if b.x1 <= x + 0.1 {
                x - b.x1
            } else {
                continue;
            };
            if best.is_none_or(|(d, _)| dist < d) {
                best = Some((dist, b.top_y));
            }
        }
        best
    }
}

/// Tier 0: 4 flat segments separated by 3 jumpable gaps (1.3 - 2.3 m).
fn build_flat_gaps(rng: &mut StdRng) -> FlatCourse {
    let g1: f32 = rng.random_range(1.35..=2.25);
    let g2: f32 = rng.random_range(1.45..=2.35);
    let g3: f32 = rng.random_range(1.35..=2.25);
    let start_end: f32 = rng.random_range(-9.6..=-8.6);
    let far_start: f32 = rng.random_range(8.6..=9.6);
    let usable = (far_start - g3) - (start_end + g1) - g2;
    let mid_split: f32 = rng.random_range(0.42..=0.58);
    let m1_w = (usable * mid_split).max(3.6);
    let m1_x0 = start_end + g1;
    let m1_x1 = m1_x0 + m1_w;
    let m2_x0 = m1_x1 + g2;
    let m2_x1 = (far_start - g3).max(m2_x0 + 3.4);

    let segments = vec![
        DeckSegment {
            x0: -ARENA_HALF_WIDTH,
            x1: start_end,
            top_y: 0.0,
            bottom_y: DECK_BOTTOM_Y,
        },
        DeckSegment {
            x0: m1_x0,
            x1: m1_x1,
            top_y: 0.0,
            bottom_y: DECK_BOTTOM_Y,
        },
        DeckSegment {
            x0: m2_x0,
            x1: m2_x1,
            top_y: 0.0,
            bottom_y: DECK_BOTTOM_Y,
        },
        DeckSegment {
            x0: far_start,
            x1: ARENA_HALF_WIDTH,
            top_y: 0.0,
            bottom_y: DECK_BOTTOM_Y,
        },
    ];
    FlatCourse {
        pattern: SpacelingCoursePattern::FlatGaps,
        entrance_right: false,
        segments,
        boulders: Vec::new(),
        spawn: Vec2::new(-12.2, 0.45),
        entrance: Vec2::new(-12.4, 0.85),
        waypoint: Vec2::new(11.8, 0.85),
        exit: Vec2::new(-12.4, 0.85),
        jetpack: false,
        shoves: Vec::new(),
    }
}

/// Tier 1: stepped elevation segments (step <= 1.1 m, safely below 1.78 m jump apex),
/// solid boulders, and 2 moderate gaps (1.2 - 1.9 m).
fn build_steps_boulders(rng: &mut StdRng) -> FlatCourse {
    let g1: f32 = rng.random_range(1.25..=1.85);
    let g2: f32 = rng.random_range(1.25..=1.85);
    let y0: f32 = 0.0;
    let y1: f32 = rng.random_range(0.55..=1.05);
    let y2: f32 = (y1 + rng.random_range(-0.65..=0.95)).clamp(0.25, 1.95);
    let y3: f32 = (y2 + rng.random_range(-0.75..=0.85)).clamp(0.4, 2.5);

    let s0_end: f32 = rng.random_range(-8.4..=-7.4);
    let s1_x0 = s0_end + g1;
    let s1_x1: f32 = rng.random_range(-0.8..=0.6);
    let s2_x0 = s1_x1; // Contiguous step wall (zero gap) requiring a pure step jump!
    let s2_x1: f32 = rng.random_range(5.8..=7.0);
    let s3_x0 = s2_x1 + g2;

    let segments = vec![
        DeckSegment {
            x0: -ARENA_HALF_WIDTH,
            x1: s0_end,
            top_y: y0,
            bottom_y: DECK_BOTTOM_Y,
        },
        DeckSegment {
            x0: s1_x0,
            x1: s1_x1,
            top_y: y1,
            bottom_y: DECK_BOTTOM_Y,
        },
        DeckSegment {
            x0: s2_x0,
            x1: s2_x1,
            top_y: y2,
            bottom_y: DECK_BOTTOM_Y,
        },
        DeckSegment {
            x0: s3_x0,
            x1: ARENA_HALF_WIDTH,
            top_y: y3,
            bottom_y: DECK_BOTTOM_Y,
        },
    ];

    let mut boulders = Vec::new();
    // Place boulders offset toward the contiguous central step so a full-speed
    // jump over a boulder always has >= 3.6 m landing runway before either gap.
    if segments[1].width() >= 5.2 {
        let bw: f32 = rng.random_range(0.65..=0.85);
        let bh: f32 = rng.random_range(0.55..=0.80);
        let cx = (segments[1].x1 - 2.0).max(segments[1].x0 + 3.4);
        boulders.push(Boulder {
            x0: cx - 0.5 * bw,
            x1: cx + 0.5 * bw,
            base_y: segments[1].top_y,
            top_y: segments[1].top_y + bh,
        });
    }
    if segments[2].width() >= 5.2 {
        let bw: f32 = rng.random_range(0.65..=0.85);
        let bh: f32 = rng.random_range(0.55..=0.80);
        let cx = (segments[2].x0 + 2.0).min(segments[2].x1 - 3.4);
        boulders.push(Boulder {
            x0: cx - 0.5 * bw,
            x1: cx + 0.5 * bw,
            base_y: segments[2].top_y,
            top_y: segments[2].top_y + bh,
        });
    }

    FlatCourse {
        pattern: SpacelingCoursePattern::StepsBoulders,
        entrance_right: false,
        segments,
        boulders,
        spawn: Vec2::new(-12.2, y0 + 0.45),
        entrance: Vec2::new(-12.4, y0 + 0.85),
        waypoint: Vec2::new(11.8, y3 + 0.85),
        exit: Vec2::new(-12.4, y0 + 0.85),
        jetpack: false,
        shoves: Vec::new(),
    }
}

/// Tier 2: wide chasm (4.8 - 6.2 m) + elevated platforms (2.0 - 3.1 m) requiring
/// jetpack thrust and recharge on the central island.
fn build_platforms_jetpack(rng: &mut StdRng) -> FlatCourse {
    let chasm1: f32 = rng.random_range(4.8..=6.0);
    let chasm2: f32 = rng.random_range(3.6..=5.0);
    let s0_end: f32 = rng.random_range(-9.4..=-8.6);
    let mid_x0 = s0_end + chasm1;
    let mid_w: f32 = rng.random_range(5.0..=6.0);
    let mid_x1 = mid_x0 + mid_w;
    let far_x0 = (mid_x1 + chasm2).min(9.4);

    let y0: f32 = 0.0;
    let y1: f32 = rng.random_range(1.7..=2.4);
    let y2: f32 = rng.random_range(2.2..=3.2);

    let segments = vec![
        DeckSegment {
            x0: -ARENA_HALF_WIDTH,
            x1: s0_end,
            top_y: y0,
            bottom_y: DECK_BOTTOM_Y,
        },
        DeckSegment {
            x0: mid_x0,
            x1: mid_x1,
            top_y: y1,
            bottom_y: y1 - 0.85,
        },
        DeckSegment {
            x0: far_x0,
            x1: ARENA_HALF_WIDTH,
            top_y: y2,
            bottom_y: DECK_BOTTOM_Y,
        },
    ];

    FlatCourse {
        pattern: SpacelingCoursePattern::PlatformsJetpack,
        entrance_right: false,
        segments,
        boulders: Vec::new(),
        spawn: Vec2::new(-12.2, y0 + 0.45),
        entrance: Vec2::new(-12.4, y0 + 0.85),
        waypoint: Vec2::new(11.8, y2 + 0.85),
        exit: Vec2::new(-12.4, y0 + 0.85),
        jetpack: true,
        shoves: Vec::new(),
    }
}

/// Tier 3: combined boulders, stepped ledges, jetpack chasm, and seeded
/// knockdown shoves triggered on solid ground away from cliff edges.
fn build_rough_shove(rng: &mut StdRng) -> FlatCourse {
    let chasm1: f32 = rng.random_range(4.5..=5.6);
    let gap2: f32 = rng.random_range(1.8..=2.8);
    let s0_end: f32 = rng.random_range(-8.8..=-8.0);
    let mid_x0 = s0_end + chasm1;
    let mid_w: f32 = rng.random_range(6.6..=7.6);
    let mid_x1 = mid_x0 + mid_w;
    let far_x0 = (mid_x1 + gap2).min(9.0);

    let y0: f32 = 0.0;
    let y1: f32 = rng.random_range(1.4..=2.2);
    let y2: f32 = rng.random_range(2.0..=2.9);

    let segments = vec![
        DeckSegment {
            x0: -ARENA_HALF_WIDTH,
            x1: s0_end,
            top_y: y0,
            bottom_y: DECK_BOTTOM_Y,
        },
        DeckSegment {
            x0: mid_x0,
            x1: mid_x1,
            top_y: y1,
            bottom_y: DECK_BOTTOM_Y,
        },
        DeckSegment {
            x0: far_x0,
            x1: ARENA_HALF_WIDTH,
            top_y: y2,
            bottom_y: DECK_BOTTOM_Y,
        },
    ];

    let b_cx = mid_x0 + mid_w * 0.50;
    let boulders = vec![Boulder {
        x0: b_cx - 0.4,
        x1: b_cx + 0.4,
        base_y: y1,
        top_y: y1 + rng.random_range(0.55..=0.80),
    }];

    // Trigger shoves on the enclosed start deck (leg 0) and far deck (leg 1),
    // pushing toward the back wall so every knockdown is cleanly recoverable.
    let shoves = vec![
        ShoveTrigger {
            leg: 0,
            trigger_x: -10.8,
            direction: -1.0,
        },
        ShoveTrigger {
            leg: 1,
            trigger_x: 10.6,
            direction: 1.0,
        },
    ];

    FlatCourse {
        pattern: SpacelingCoursePattern::RoughShove,
        entrance_right: false,
        segments,
        boulders,
        spawn: Vec2::new(-12.2, y0 + 0.45),
        entrance: Vec2::new(-12.4, y0 + 0.85),
        waypoint: Vec2::new(11.8, y2 + 0.85),
        exit: Vec2::new(-12.4, y0 + 0.85),
        jetpack: true,
        shoves,
    }
}
