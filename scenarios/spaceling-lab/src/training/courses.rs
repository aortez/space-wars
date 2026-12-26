//! Deterministic flat Spacewars-scale courses for unified Spaceling training
//! (T0 Footing & Stops through T4 Hand & Carry).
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
/// Required consecutive balanced ticks inside a Dwell goal (`1.5 s` at 60 Hz).
pub const DWELL_REQUIRED_TICKS: u32 = 90;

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

/// A deterministic shove trigger on Tier 3 (`SpacelingRecovery`): fires once
/// the spaceling crosses `trigger_x` on `leg` while safely grounded away from edges.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShoveTrigger {
    pub leg: u8,
    pub trigger_x: f32,
    pub direction: f32,
}

/// Real `engine_water` sunken pool basin along a flat T3 course.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WaterBasin {
    pub x0: f32,
    pub x1: f32,
    /// Submerged step shelf width at each bank edge (`y = step_y`), m.
    pub step_width: f32,
    pub step_y: f32,
    pub bed_y: f32,
    pub surface_y: f32,
}

/// Movable dynamic cargo crate + drop zone for Tier 4 (`SpacelingCarry`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CargoSpec {
    pub spawn: Vec2,
    pub drop_zone: Vec2,
    pub half_size: f32,
    pub density: f32,
}

#[derive(Debug, Clone)]
pub struct FlatCourse {
    pub pattern: SpacelingCoursePattern,
    pub entrance_right: bool,
    pub segments: Vec<DeckSegment>,
    pub boulders: Vec<Boulder>,
    /// Overhead beams (Clock digit underside clearances).
    pub overhangs: Vec<DeckSegment>,
    pub water: Option<WaterBasin>,
    pub cargo: Option<CargoSpec>,
    pub spawn: Vec2,
    pub entrance: Vec2,
    pub waypoint: Vec2,
    pub exit: Vec2,
    /// Required dwell ticks at the far waypoint (`0` = pass-through Reach order).
    pub dwell_ticks: u32,
    pub jetpack: bool,
    pub shoves: Vec<ShoveTrigger>,
}

impl FlatCourse {
    /// Builds a deterministic flat course for `(seed, pattern)`. When
    /// `entrance_right` is true, every horizontal coordinate and direction is
    /// strictly mirrored across `x = 0`.
    pub fn generate(seed: u64, pattern: SpacelingCoursePattern, entrance_right: bool) -> Self {
        let mut rng = StdRng::seed_from_u64(
            seed ^ (pattern.tier() as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15),
        );
        let mut course = match pattern {
            SpacelingCoursePattern::SpacelingFooting => build_footing(&mut rng),
            SpacelingCoursePattern::SpacelingGaps => build_gaps(&mut rng),
            SpacelingCoursePattern::SpacelingJetpack => build_jetpack(&mut rng),
            SpacelingCoursePattern::SpacelingRecovery => build_recovery(&mut rng),
            SpacelingCoursePattern::SpacelingCarry => build_carry(&mut rng),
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
        for oh in &mut self.overhangs {
            let (old0, old1) = (oh.x0, oh.x1);
            oh.x0 = -old1;
            oh.x1 = -old0;
        }
        self.overhangs.reverse();
        if let Some(w) = &mut self.water {
            let (old0, old1) = (w.x0, w.x1);
            w.x0 = -old1;
            w.x1 = -old0;
        }
        if let Some(c) = &mut self.cargo {
            c.spawn.x = -c.spawn.x;
            c.drop_zone.x = -c.drop_zone.x;
        }
        self.spawn.x = -self.spawn.x;
        self.entrance.x = -self.entrance.x;
        self.waypoint.x = -self.waypoint.x;
        self.exit.x = -self.exit.x;
        for s in &mut self.shoves {
            s.trigger_x = -s.trigger_x;
            s.direction = -s.direction;
        }
    }

    /// Returns the index of the deck segment directly beneath `x`.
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

    /// Distance from `x` to the next gap edge or step in direction `dir`,
    /// along with `(gap_width, next_top_y)`.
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

    /// Lowest overhang bottom `y` spanning `[x_min, x_max]`, if any.
    pub fn lowest_overhang_in(&self, x_min: f32, x_max: f32) -> Option<f32> {
        self.overhangs
            .iter()
            .filter(|oh| oh.x1 >= x_min && oh.x0 <= x_max)
            .map(|oh| oh.bottom_y)
            .reduce(f32::min)
    }
}

/// Tier 0 (`SpacelingFooting`): continuous stepped platforms + solid boulders
/// with ZERO bottomless pits; 50% Reach round-trip / 50% 1.5s balanced Dwell.
fn build_footing(rng: &mut StdRng) -> FlatCourse {
    let y0: f32 = 0.0;
    let y1: f32 = rng.random_range(0.50..=0.95);
    let y2: f32 = (y1 + rng.random_range(-0.55..=0.85)).clamp(0.25, 1.75);
    let y3: f32 = (y2 + rng.random_range(-0.70..=0.80)).clamp(0.35, 2.30);

    let x1: f32 = rng.random_range(-7.6..=-5.8);
    let x2: f32 = rng.random_range(-0.8..=1.2);
    let x3: f32 = rng.random_range(5.8..=7.8);

    let segments = vec![
        DeckSegment {
            x0: -ARENA_HALF_WIDTH,
            x1,
            top_y: y0,
            bottom_y: DECK_BOTTOM_Y,
        },
        DeckSegment {
            x0: x1,
            x1: x2,
            top_y: y1,
            bottom_y: DECK_BOTTOM_Y,
        },
        DeckSegment {
            x0: x2,
            x1: x3,
            top_y: y2,
            bottom_y: DECK_BOTTOM_Y,
        },
        DeckSegment {
            x0: x3,
            x1: ARENA_HALF_WIDTH,
            top_y: y3,
            bottom_y: DECK_BOTTOM_Y,
        },
    ];

    let mut boulders = Vec::new();
    for seg in [&segments[1], &segments[2]] {
        if seg.width() >= 4.8 && rng.random_bool(0.75) {
            let bw: f32 = rng.random_range(0.65..=0.85);
            let bh: f32 = rng.random_range(0.52..=0.76);
            let cx = 0.5 * (seg.x0 + seg.x1);
            boulders.push(Boulder {
                x0: cx - 0.5 * bw,
                x1: cx + 0.5 * bw,
                base_y: seg.top_y,
                top_y: seg.top_y + bh,
            });
        }
    }
    if boulders.is_empty() {
        let seg = &segments[1];
        let cx = 0.5 * (seg.x0 + seg.x1);
        boulders.push(Boulder {
            x0: cx - 0.38,
            x1: cx + 0.38,
            base_y: seg.top_y,
            top_y: seg.top_y + 0.62,
        });
    }

    let dwell_ticks = if rng.random_bool(0.5) {
        DWELL_REQUIRED_TICKS
    } else {
        0
    };

    FlatCourse {
        pattern: SpacelingCoursePattern::SpacelingFooting,
        entrance_right: false,
        segments,
        boulders,
        overhangs: Vec::new(),
        water: None,
        cargo: None,
        spawn: Vec2::new(-12.2, y0 + 0.45),
        entrance: Vec2::new(-12.4, y0 + 0.85),
        waypoint: Vec2::new(11.6, y3 + 0.85),
        exit: Vec2::new(-12.4, y0 + 0.85),
        dwell_ticks,
        jetpack: false,
        shoves: Vec::new(),
    }
}

/// Tier 1 (`SpacelingGaps`): lethal gaps (1.25 - 2.05 m), stepped platforms,
/// boulders, and Clock-style low overhang beams requiring controlled hops.
fn build_gaps(rng: &mut StdRng) -> FlatCourse {
    let g1: f32 = rng.random_range(1.25..=1.95);
    let g2: f32 = rng.random_range(1.30..=2.05);
    let y0: f32 = 0.0;
    let y1: f32 = rng.random_range(0.30..=0.85);
    let y2: f32 = (y1 + rng.random_range(-0.55..=0.75)).clamp(0.15, 1.55);
    let y3: f32 = (y2 + rng.random_range(-0.65..=0.70)).clamp(0.20, 2.00);

    let s0_end: f32 = rng.random_range(-8.4..=-7.4);
    let s1_x0 = s0_end + g1;
    let s1_x1: f32 = rng.random_range(-0.6..=0.8);
    let s2_x0 = s1_x1;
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
    if segments[1].width() >= 5.2 {
        let bw: f32 = rng.random_range(0.65..=0.80);
        let bh: f32 = rng.random_range(0.50..=0.72);
        let cx = (segments[1].x1 - 2.0).max(segments[1].x0 + 3.1);
        boulders.push(Boulder {
            x0: cx - 0.5 * bw,
            x1: cx + 0.5 * bw,
            base_y: segments[1].top_y,
            top_y: segments[1].top_y + bh,
        });
    }

    // Clock-style overhang beam over the second gap / deck giving 2.15-2.55 m
    // clearance above the higher adjoining deck (comfortably fits a controlled
    // hop while teaching awareness of overhead solid geometry).
    let deck_high = y2.max(y3);
    let clear: f32 = rng.random_range(2.15..=2.55);
    let oh_bottom = deck_high + clear;
    let overhangs = vec![DeckSegment {
        x0: s2_x1 - 1.4,
        x1: s3_x0 + 1.4,
        bottom_y: oh_bottom,
        top_y: oh_bottom + 0.65,
    }];

    let dwell_ticks = if rng.random_bool(0.4) {
        DWELL_REQUIRED_TICKS
    } else {
        0
    };

    FlatCourse {
        pattern: SpacelingCoursePattern::SpacelingGaps,
        entrance_right: false,
        segments,
        boulders,
        overhangs,
        water: None,
        cargo: None,
        spawn: Vec2::new(-12.2, y0 + 0.45),
        entrance: Vec2::new(-12.4, y0 + 0.85),
        waypoint: Vec2::new(11.6, y3 + 0.85),
        exit: Vec2::new(-12.4, y0 + 0.85),
        dwell_ticks,
        jetpack: false,
        shoves: Vec::new(),
    }
}

/// Tier 2 (`SpacelingJetpack`): 70% jetpack-equipped wide chasms + tall climbs
/// + central recharge pad; 30% unequipped jumpable steps/gaps so the policy
/// must read `has_jetpack`.
fn build_jetpack(rng: &mut StdRng) -> FlatCourse {
    if !rng.random_bool(0.70) {
        let mut c = build_gaps(rng);
        c.pattern = SpacelingCoursePattern::SpacelingJetpack;
        return c;
    }

    let chasm1: f32 = rng.random_range(4.6..=5.8);
    let chasm2: f32 = rng.random_range(3.8..=5.0);
    let s0_end: f32 = rng.random_range(-9.4..=-8.6);
    let mid_x0 = s0_end + chasm1;
    let mid_w: f32 = rng.random_range(5.0..=6.0);
    let mid_x1 = mid_x0 + mid_w;
    let far_x0 = (mid_x1 + chasm2).min(9.4);

    let y0: f32 = 0.0;
    let y1: f32 = rng.random_range(1.7..=2.5);
    let y2: f32 = rng.random_range(2.3..=3.4);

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

    let dwell_ticks = if rng.random_bool(0.5) {
        DWELL_REQUIRED_TICKS
    } else {
        0
    };

    FlatCourse {
        pattern: SpacelingCoursePattern::SpacelingJetpack,
        entrance_right: false,
        segments,
        boulders: Vec::new(),
        overhangs: Vec::new(),
        water: None,
        cargo: None,
        spawn: Vec2::new(-12.2, y0 + 0.45),
        entrance: Vec2::new(-12.4, y0 + 0.85),
        waypoint: Vec2::new(11.6, y2 + 0.85),
        exit: Vec2::new(-12.4, y0 + 0.85),
        dwell_ticks,
        jetpack: true,
        shoves: Vec::new(),
    }
}

/// Tier 3 (`SpacelingRecovery`): 55% real water basin (swimming, buoyancy,
/// bank exit + knockdown shove + Clock overhang), 45% dry jetpack/boulder/shove.
fn build_recovery(rng: &mut StdRng) -> FlatCourse {
    let dwell_ticks = if rng.random_bool(0.45) {
        DWELL_REQUIRED_TICKS
    } else {
        0
    };

    if rng.random_bool(0.55) {
        let half_pool: f32 = rng.random_range(4.4..=5.4);
        let step_w: f32 = 1.25;
        let step_y: f32 = -0.78;
        let bed_y: f32 = -2.20;
        let surface_y: f32 = -0.20;
        let jetpack = rng.random_bool(0.5);

        let segments = vec![
            DeckSegment {
                x0: -ARENA_HALF_WIDTH,
                x1: -half_pool,
                top_y: 0.0,
                bottom_y: DECK_BOTTOM_Y,
            },
            DeckSegment {
                x0: -half_pool,
                x1: -half_pool + step_w,
                top_y: step_y,
                bottom_y: DECK_BOTTOM_Y,
            },
            DeckSegment {
                x0: -half_pool + step_w,
                x1: half_pool - step_w,
                top_y: bed_y,
                bottom_y: DECK_BOTTOM_Y,
            },
            DeckSegment {
                x0: half_pool - step_w,
                x1: half_pool,
                top_y: step_y,
                bottom_y: DECK_BOTTOM_Y,
            },
            DeckSegment {
                x0: half_pool,
                x1: ARENA_HALF_WIDTH,
                top_y: 0.0,
                bottom_y: DECK_BOTTOM_Y,
            },
        ];

        // Clock-style overhang beam above the water midline so the pilot must
        // stay near the waterline instead of flying blindly over the whole pool.
        let overhangs = vec![DeckSegment {
            x0: -half_pool + 1.2,
            x1: half_pool - 1.2,
            bottom_y: 1.55,
            top_y: 2.35,
        }];

        // Knockdown shove on the dry far bank on Leg 1 (pushing toward back wall).
        let shoves = vec![ShoveTrigger {
            leg: 1,
            trigger_x: (half_pool + 3.4).min(10.6),
            direction: 1.0,
        }];

        return FlatCourse {
            pattern: SpacelingCoursePattern::SpacelingRecovery,
            entrance_right: false,
            segments,
            boulders: Vec::new(),
            overhangs,
            water: Some(WaterBasin {
                x0: -half_pool,
                x1: half_pool,
                step_width: step_w,
                step_y,
                bed_y,
                surface_y,
            }),
            cargo: None,
            spawn: Vec2::new(-12.0, 0.45),
            entrance: Vec2::new(-12.2, 0.85),
            waypoint: Vec2::new(11.6, 0.85),
            exit: Vec2::new(-12.2, 0.85),
            dwell_ticks,
            jetpack,
            shoves,
        };
    }

    // Dry shove + jetpack + boulder + overhang course.
    let chasm1: f32 = rng.random_range(4.4..=5.4);
    let gap2: f32 = rng.random_range(1.7..=2.6);
    let s0_end: f32 = rng.random_range(-8.8..=-8.0);
    let mid_x0 = s0_end + chasm1;
    let mid_w: f32 = rng.random_range(6.6..=7.6);
    let mid_x1 = mid_x0 + mid_w;
    let far_x0 = (mid_x1 + gap2).min(9.0);

    let y0: f32 = 0.0;
    let y1: f32 = rng.random_range(1.4..=2.1);
    let y2: f32 = rng.random_range(2.0..=2.8);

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
        top_y: y1 + rng.random_range(0.55..=0.78),
    }];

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
        pattern: SpacelingCoursePattern::SpacelingRecovery,
        entrance_right: false,
        segments,
        boulders,
        overhangs: Vec::new(),
        water: None,
        cargo: None,
        spawn: Vec2::new(-12.2, y0 + 0.45),
        entrance: Vec2::new(-12.4, y0 + 0.85),
        waypoint: Vec2::new(11.6, y2 + 0.85),
        exit: Vec2::new(-12.4, y0 + 0.85),
        dwell_ticks,
        jetpack: true,
        shoves,
    }
}

/// Tier 4 (`SpacelingCarry` — Option B strawman): approach a dynamic 43 kg
/// crate, grip it with the physical hand toggle, and haul/push it to the drop zone.
fn build_carry(rng: &mut StdRng) -> FlatCourse {
    let pull_back = rng.random_bool(0.5);
    let crate_x: f32 = if pull_back {
        rng.random_range(-2.0..=2.5)
    } else {
        rng.random_range(-6.5..=-3.5)
    };
    let drop_x: f32 = if pull_back {
        rng.random_range(-10.5..=-7.8)
    } else {
        rng.random_range(3.5..=7.5)
    };
    let spawn_x: f32 = if pull_back {
        crate_x - rng.random_range(3.2..=4.8)
    } else {
        -11.5
    };
    let half_size = 0.26_f32;
    let segments = vec![DeckSegment {
        x0: -ARENA_HALF_WIDTH,
        x1: ARENA_HALF_WIDTH,
        top_y: 0.0,
        bottom_y: DECK_BOTTOM_Y,
    }];
    FlatCourse {
        pattern: SpacelingCoursePattern::SpacelingCarry,
        entrance_right: false,
        segments,
        boulders: Vec::new(),
        overhangs: Vec::new(),
        water: None,
        cargo: Some(CargoSpec {
            spawn: Vec2::new(crate_x, half_size + 0.02),
            drop_zone: Vec2::new(drop_x, 0.55),
            half_size,
            // 0.16 t/m² * (0.52 m)² ≈ 0.043 t (43 kg), smoothly haulable under 2.2 kN grip.
            density: 0.16,
        }),
        spawn: Vec2::new(spawn_x, 0.45),
        entrance: Vec2::new(spawn_x, 0.85),
        waypoint: Vec2::new(crate_x, 0.55),
        exit: Vec2::new(drop_x, 0.55),
        dwell_ticks: 0,
        jetpack: false,
        shoves: Vec::new(),
    }
}
