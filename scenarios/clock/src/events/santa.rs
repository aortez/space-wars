//! Santa Duck's Christmas Eve visit: the Clock duck arrives wearing a red
//! Santa hat and carrying a gift sack through the room's hinged wooden door,
//! sets wrapped physical presents beneath any resident evergreen (or on a
//! clear stretch of the wooden floor), celebrates with a happy hop, and heads
//! back out while the presents stay behind in `ClockArena` through Christmas
//! Day.

use std::f32::consts::PI;

use engine_common::ClockEventKind;
use engine_core::Vec2;
use engine_rapier::world::{
    BodyId, BodyKind, BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec, CollisionGroups,
    PhysicsId, PhysicsWorld,
};
use rand::{Rng, SeedableRng, rngs::StdRng};

use super::{EventPhase, FIXED_HZ};
use crate::{
    ClockReading,
    arena::{ClockArena, Owner, Population, ids::canonical::SANTA_DUCK},
    calendar::ClockDate,
    events::duck::flaps::DoorPanel,
    layout::Layout,
    presents::{PresentStyle, Presents},
};

/// Total duration of Santa Duck's visit: 28 seconds.
pub const VISIT_TICKS: u64 = 28 * FIXED_HZ as u64;
/// Cooldown before another visit can start.
pub const REUSE_TICKS: u64 = 60 * FIXED_HZ as u64;

const ARRIVE_END: u64 = 330; // 5.5 s
const PLACE_END: u64 = 1110; // 18.5 s
const PRESENT_END: u64 = 1350; // 22.5 s

/// Standard Spacewars duck radius (15/11 m = 1.3636 m).
pub(crate) const DUCK_RADIUS: f32 = 15.0 / 11.0;

const DUCK_ENTITY: PhysicsId = PhysicsId::new(SANTA_DUCK.start);
const DUCK_BODY: BodyId = BodyId::new(DUCK_ENTITY, BodyRole::PRIMARY);
const DOOR_HEIGHT_RADII: f32 = 4.25;

pub(crate) const BUDGET: Population = Population::new(1, 1);

/// Whether the reading falls in the brief pre-midnight hush on Christmas Eve
/// (`Dec 24 23:59:15..=23:59:59`) when automatic periodic events hold off so
/// the room is calm for Santa's midnight arrival.
pub(crate) fn in_pre_midnight_hush(reading: ClockReading) -> bool {
    let Some(date) = reading.date() else {
        return false;
    };
    date.month() == 12
        && date.day() == 24
        && reading.hour() == 23
        && reading.minute() == 59
        && reading.second() >= 15
}

/// If the reading falls inside Santa's Christmas Eve midnight arrival window
/// (`Dec 25 00:00:00..=00:30:59`), returns the Christmas year so the clock
/// triggers Santa at most once that night (right at `00:00:00` when running
/// continuously, or upon syncing inside the window).
pub(crate) fn midnight_window_year(reading: ClockReading) -> Option<u16> {
    let date = reading.date()?;
    if date.month() == 12 && date.day() == 25 && reading.hour() == 0 && reading.minute() <= 30 {
        Some(date.year())
    } else {
        None
    }
}

/// Snapshot of Santa Duck's pose for rendering.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SantaPose {
    pub position: Vec2,
    pub facing: f32,
    pub stride: f32,
    pub lean: f32,
    pub hop: f32,
    pub present: bool,
}

/// One planned gift box that Santa will pull from his sack during `Placing`.
#[derive(Clone, Copy, Debug)]
struct GiftPlan {
    drop_x: f32,
    drop_y_offset: f32,
    half: Vec2,
    style: PresentStyle,
    angle: f32,
    spin: f32,
    placed: bool,
}

/// One sparkle burst emitted when a gift lands.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SparkleBurst {
    pub origin: Vec2,
    pub age: u16,
    pub seed: u32,
}

impl SparkleBurst {
    pub(crate) const LIFETIME: u16 = 54;
}

/// Active Santa Duck visit in the Clock's shared arena.
pub(crate) struct SantaVisit {
    layout: Layout,
    pub tick: u64,
    pub seed: u64,
    /// Side Santa enters and exits from (`-1.0` left doorway, `+1.0` right doorway).
    pub side: f32,
    /// Center X of the gift pile on `layout.floor_y`.
    pub pile_x: f32,
    /// Openness of the hinged wooden doorway on `side`, `0.0..=1.0`.
    door_open: f32,
    pub duck: SantaPose,
    /// Remaining fullness of Santa's gift sack (`1.0` full -> `0.32` empty).
    pub sack_fullness: f32,
    /// Whether Santa is carrying the sack (always true during the visit).
    pub carrying_sack: bool,
    plan: Vec<GiftPlan>,
    placed_on: Option<ClockDate>,
    pub sparkles: Vec<SparkleBurst>,
}

impl SantaVisit {
    pub(crate) fn new(
        arena: &mut ClockArena,
        layout: Layout,
        seed: u64,
        evergreens: &[(f32, usize)],
        placed_on: Option<ClockDate>,
    ) -> Self {
        let mut rng = StdRng::seed_from_u64(seed ^ 0x5a4e_7a20_2026_1225);
        let (pile_x, side) = choose_drop_stage(layout, &mut rng, evergreens);
        let plan = build_gift_plan(layout, pile_x, side, &mut rng);

        let floor_y = layout.floor_y;
        let outside_x = if side < 0.0 {
            layout.bounds_min.x - DUCK_RADIUS * 3.8
        } else {
            layout.bounds_max.x + DUCK_RADIUS * 3.8
        };
        let duck_start = Vec2::new(outside_x, floor_y + DUCK_RADIUS);

        let world = arena.claim_resident(Owner::Event(ClockEventKind::Santa), layout);
        insert_santa_body(world, duck_start);

        Self {
            layout,
            tick: 0,
            seed,
            side,
            pile_x,
            door_open: 0.0,
            duck: SantaPose {
                position: duck_start,
                facing: -side,
                stride: 0.0,
                lean: 0.0,
                hop: 0.0,
                present: true,
            },
            sack_fullness: 1.0,
            carrying_sack: true,
            plan,
            placed_on,
            sparkles: Vec::new(),
        }
    }

    pub(crate) fn phase(&self) -> EventPhase {
        match self.tick {
            t if t < ARRIVE_END => EventPhase::Arriving,
            t if t < PLACE_END => EventPhase::Placing,
            t if t < PRESENT_END => EventPhase::Presenting,
            _ => EventPhase::Leaving,
        }
    }

    pub(crate) fn phase_tick(&self) -> u64 {
        match self.tick {
            t if t < ARRIVE_END => t,
            t if t < PLACE_END => t - ARRIVE_END,
            t if t < PRESENT_END => t - PLACE_END,
            t => t - PRESENT_END,
        }
    }

    pub(crate) fn placed_count(&self) -> usize {
        self.plan.iter().filter(|g| g.placed).count()
    }
}

/// Immediately place a festive set of wrapped presents beneath the tallest
/// resident evergreen (or on a clear floor flank), used both for Dec 25 reboot
/// restoration before 14:00 and on-demand preview/CLI seeding.
pub(crate) fn seed_christmas_presents(
    arena: &mut ClockArena,
    layout: Layout,
    seed: u64,
    evergreens: &[(f32, usize)],
    placed_on: Option<ClockDate>,
    presents: &mut Presents,
) -> usize {
    let mut rng = StdRng::seed_from_u64(seed ^ 0x5a4e_7a20_2026_1225);
    let (pile_x, side) = choose_drop_stage(layout, &mut rng, evergreens);
    let plan = build_gift_plan(layout, pile_x, side, &mut rng);
    let floor_y = layout.floor_y;
    let mut placed_boxes: Vec<(Vec2, Vec2)> = Vec::with_capacity(plan.len());
    let mut placed = 0;
    for gift in plan {
        // Compute exact non-overlapping resting height: base gifts sit cleanly
        // on `floor_y`, while stacked toppers sit atop the highest supporting
        // box beneath their footprint with small clearance (zero penetration).
        let mut support_top = floor_y;
        if gift.drop_y_offset > 0.0 {
            for &(pos, half) in &placed_boxes {
                let horiz_overlap = (gift.drop_x - pos.x).abs() < (gift.half.x + half.x + 0.05);
                if horiz_overlap {
                    support_top = support_top.max(pos.y + half.y);
                }
            }
        }
        let drop_pos = Vec2::new(gift.drop_x, support_top + gift.half.y + 0.02);
        if presents
            .spawn(
                arena,
                layout,
                gift.half,
                drop_pos,
                0.0,
                Vec2::ZERO,
                0.0,
                gift.style,
                placed_on,
            )
            .is_some()
        {
            placed_boxes.push((drop_pos, gift.half));
            placed += 1;
        }
    }
    placed
}

impl SantaVisit {
    /// Hinged wooden doorway on Santa's entry/exit side.
    pub(crate) fn door(&self) -> Option<DoorPanel> {
        if self.door_open <= 0.005 {
            return None;
        }
        let bottom = self.layout.floor_y;
        let top = bottom + DUCK_RADIUS * DOOR_HEIGHT_RADII;
        let inward = -self.side;
        let edge = if self.side < 0.0 {
            self.layout.bounds_min.x
        } else {
            self.layout.bounds_max.x
        };
        Some(DoorPanel {
            bottom,
            top,
            hinge: Vec2::new(edge, top),
            angle: inward * self.door_open * std::f32::consts::FRAC_PI_2,
            width: self.layout.frame_width,
            inward,
        })
    }

    /// Advance one tick of Santa's visit, placing real physical presents into
    /// `presents` during `Placing`. Returns `true` when the visit finishes.
    pub(crate) fn step(&mut self, arena: &mut ClockArena, presents: &mut Presents) -> bool {
        self.update_choreography(arena, presents);
        if let Some(world) = arena.world_mut() {
            world.set_next_kinematic_pose(DUCK_BODY, self.duck.position, 0.0);
        }
        self.tick += 1;
        self.tick >= VISIT_TICKS
    }

    pub(crate) fn observe(&mut self, _arena: &mut ClockArena) -> bool {
        self.tick >= VISIT_TICKS
    }

    pub(crate) fn release(&mut self, arena: &mut ClockArena) {
        if let Some(world) = arena.world_mut() {
            world.remove_entity(DUCK_ENTITY);
        }
        arena.release(Owner::Event(ClockEventKind::Santa));
        self.door_open = 0.0;
        self.duck.present = false;
    }

    fn stand_x_for(&self, drop_x: f32) -> f32 {
        // Stand slightly toward the doorway side of the target drop point so
        // Santa faces the gift without stepping on boxes already placed.
        let offset = self.side * (DUCK_RADIUS * 2.55);
        let min_x = self.layout.bounds_min.x + DUCK_RADIUS * 2.2;
        let max_x = self.layout.bounds_max.x - DUCK_RADIUS * 2.2;
        (drop_x + offset).clamp(min_x, max_x)
    }

    fn admire_x(&self) -> f32 {
        let offset = self.side * 9.5;
        let min_x = self.layout.bounds_min.x + DUCK_RADIUS * 3.0;
        let max_x = self.layout.bounds_max.x - DUCK_RADIUS * 3.0;
        (self.pile_x + offset).clamp(min_x, max_x)
    }

    fn update_choreography(&mut self, arena: &mut ClockArena, presents: &mut Presents) {
        let t = self.tick;
        let floor_y = self.layout.floor_y;
        let outside_x = if self.side < 0.0 {
            self.layout.bounds_min.x - DUCK_RADIUS * 3.8
        } else {
            self.layout.bounds_max.x + DUCK_RADIUS * 3.8
        };
        let door_x = if self.side < 0.0 {
            self.layout.bounds_min.x
        } else {
            self.layout.bounds_max.x
        };
        let first_stand_x = self
            .plan
            .first()
            .map(|g| self.stand_x_for(g.drop_x))
            .unwrap_or(self.pile_x);
        let admire_x = self.admire_x();

        self.duck.stride = 0.0;
        self.duck.lean = 0.0;
        self.duck.hop = 0.0;

        // Advance active sparkle bursts.
        for burst in &mut self.sparkles {
            burst.age = burst.age.saturating_add(1);
        }
        self.sparkles.retain(|b| b.age < SparkleBurst::LIFETIME);

        if t < ARRIVE_END {
            // Walk in through the hinged wooden door, pause briefly to glance
            // up at the midnight clock face, then head to the first drop point.
            let look_x = lerp(outside_x, first_stand_x, 0.34);
            if t < 155 {
                let u = smoothstep((t as f32 - 20.0) / 135.0);
                let x = lerp(outside_x, look_x, u);
                self.duck.position = Vec2::new(x, floor_y + DUCK_RADIUS);
                self.duck.facing = -self.side;
                self.duck.stride = if u > 0.03 && u < 0.96 {
                    ((t / 6) % 2) as f32
                } else {
                    0.0
                };
            } else if t < 205 {
                // Brief curious glance up at the midnight digits.
                let u = (t - 155) as f32 / 50.0;
                self.duck.position = Vec2::new(look_x, floor_y + DUCK_RADIUS);
                self.duck.facing = -self.side;
                self.duck.lean = libm::sinf(u * PI) * 0.42;
            } else {
                let u = smoothstep((t - 205) as f32 / (ARRIVE_END - 205) as f32);
                let x = lerp(look_x, first_stand_x, u);
                self.duck.position = Vec2::new(x, floor_y + DUCK_RADIUS);
                self.duck.facing = if (first_stand_x - look_x).abs() > 0.05 {
                    (first_stand_x - look_x).signum()
                } else {
                    -self.side
                };
                self.duck.stride = if u > 0.04 && u < 0.96 {
                    ((t / 6) % 2) as f32
                } else {
                    0.0
                };
            }
        } else if t < PLACE_END {
            let count = self.plan.len().max(1);
            let place_span = PLACE_END - ARRIVE_END;
            let per_gift = place_span / count as u64;
            let local_total = t - ARRIVE_END;
            let idx = ((local_total / per_gift) as usize).min(count - 1);
            let slot_t = local_total - idx as u64 * per_gift;
            let walk_ticks = (per_gift * 42) / 100;
            let release_tick = (per_gift * 68) / 100;

            let prev_stand_x = if idx == 0 {
                first_stand_x
            } else {
                self.stand_x_for(self.plan[idx - 1].drop_x)
            };
            let target_drop_x = self.plan[idx].drop_x;
            let target_stand_x = self.stand_x_for(target_drop_x);
            let face_gift = if (target_drop_x - target_stand_x).abs() > 0.05 {
                (target_drop_x - target_stand_x).signum()
            } else {
                -self.side
            };

            if slot_t < walk_ticks {
                let u = smoothstep(slot_t as f32 / walk_ticks.max(1) as f32);
                let x = lerp(prev_stand_x, target_stand_x, u);
                self.duck.position = Vec2::new(x, floor_y + DUCK_RADIUS);
                let dx = target_stand_x - prev_stand_x;
                self.duck.facing = if dx.abs() > 0.25 {
                    dx.signum()
                } else {
                    face_gift
                };
                self.duck.stride = if dx.abs() > 0.25 && u > 0.05 && u < 0.94 {
                    ((t / 6) % 2) as f32
                } else {
                    0.0
                };
            } else {
                self.duck.position = Vec2::new(target_stand_x, floor_y + DUCK_RADIUS);
                self.duck.facing = face_gift;
                let action_span = (per_gift - walk_ticks).max(1) as f32;
                let u = (slot_t - walk_ticks) as f32 / action_span;
                // Dip/lean down to set the gift gently on the floor, then straighten.
                if u < 0.72 {
                    self.duck.lean = libm::sinf((u / 0.72) * PI) * 0.92;
                } else if u < 0.92 {
                    let h = libm::sinf(((u - 0.72) / 0.20) * PI);
                    self.duck.hop = h * 0.75;
                }

                if slot_t >= release_tick && !self.plan[idx].placed {
                    let gift = self.plan[idx];
                    let drop_pos = Vec2::new(
                        gift.drop_x,
                        floor_y + gift.half.y + 0.32 + gift.drop_y_offset,
                    );
                    let drop_vel = Vec2::new(face_gift * 0.45, -0.35);
                    if presents
                        .spawn(
                            arena,
                            self.layout,
                            gift.half,
                            drop_pos,
                            gift.angle,
                            drop_vel,
                            gift.spin,
                            gift.style,
                            self.placed_on,
                        )
                        .is_some()
                    {
                        self.plan[idx].placed = true;
                        self.sparkles.push(SparkleBurst {
                            origin: drop_pos + Vec2::new(0.0, gift.half.y * 0.4),
                            age: 0,
                            seed: (self.seed as u32).wrapping_add((idx as u32 + 1) * 7919),
                        });
                    }
                }
            }
        } else if t < PRESENT_END {
            // Step back to admire the pile of wrapped presents and give two
            // cheerful festive hops.
            let last_stand_x = self
                .plan
                .last()
                .map(|g| self.stand_x_for(g.drop_x))
                .unwrap_or(self.pile_x);
            let local = t - PRESENT_END.min(PLACE_END);
            let step_back_ticks = 85;
            if local < step_back_ticks {
                let u = smoothstep(local as f32 / step_back_ticks as f32);
                let x = lerp(last_stand_x, admire_x, u);
                self.duck.position = Vec2::new(x, floor_y + DUCK_RADIUS);
                let dx = admire_x - last_stand_x;
                self.duck.facing = if dx.abs() > 0.2 {
                    dx.signum()
                } else {
                    -self.side
                };
                self.duck.stride = if dx.abs() > 0.2 && u > 0.04 && u < 0.94 {
                    ((t / 6) % 2) as f32
                } else {
                    0.0
                };
            } else {
                self.duck.position = Vec2::new(admire_x, floor_y + DUCK_RADIUS);
                let toward_pile = (self.pile_x - admire_x).signum();
                self.duck.facing = if toward_pile != 0.0 {
                    toward_pile
                } else {
                    -self.side
                };
                let cheer = local - step_back_ticks;
                if (12..44).contains(&cheer) {
                    let u = (cheer - 12) as f32 / 32.0;
                    self.duck.hop = libm::sinf(u * PI) * 2.1;
                } else if (56..88).contains(&cheer) {
                    let u = (cheer - 56) as f32 / 32.0;
                    self.duck.hop = libm::sinf(u * PI) * 2.4;
                } else if (100..145).contains(&cheer) {
                    let u = (cheer - 100) as f32 / 45.0;
                    self.duck.lean = libm::sinf(u * PI) * 0.55;
                }
                if cheer == 18 || cheer == 64 {
                    self.sparkles.push(SparkleBurst {
                        origin: Vec2::new(self.pile_x, floor_y + 3.0),
                        age: 0,
                        seed: (self.seed as u32).wrapping_add(cheer as u32 * 3571),
                    });
                }
            }
        } else {
            // Walk back out through the hinged wooden door, with one quick
            // goodbye glance back inside near the threshold.
            let leave_t = t - PRESENT_END;
            let glance_x = lerp(admire_x, door_x, 0.72);
            if leave_t < 155 {
                let u = smoothstep(leave_t as f32 / 155.0);
                let x = lerp(admire_x, glance_x, u);
                self.duck.position = Vec2::new(x, floor_y + DUCK_RADIUS);
                self.duck.facing = self.side;
                self.duck.stride = if u > 0.03 && u < 0.96 {
                    ((t / 6) % 2) as f32
                } else {
                    0.0
                };
            } else if leave_t < 190 {
                // Quick warm look back at the tree & gifts before stepping out.
                let u = (leave_t - 155) as f32 / 35.0;
                self.duck.position = Vec2::new(glance_x, floor_y + DUCK_RADIUS);
                self.duck.facing = -self.side;
                self.duck.lean = libm::sinf(u * PI) * 0.35;
            } else {
                let u = smoothstep((leave_t - 190) as f32 / 115.0);
                let x = lerp(glance_x, outside_x, u);
                self.duck.position = Vec2::new(x, floor_y + DUCK_RADIUS);
                self.duck.facing = self.side;
                self.duck.stride = if u > 0.03 && u < 0.96 {
                    ((t / 6) % 2) as f32
                } else {
                    0.0
                };
            }
        }

        // Update sack fullness smoothly as each gift leaves the bag.
        let total = self.plan.len().max(1) as f32;
        let remaining = (self.plan.len() - self.placed_count()) as f32;
        let target_fullness = 0.34 + 0.66 * (remaining / total);
        self.sack_fullness += (target_fullness - self.sack_fullness) * 0.14;

        // Smooth hinged wooden door opening/closing ahead of Santa & his sack.
        let door_margin = DUCK_RADIUS * 12.5;
        let cleared_outside = t >= PRESENT_END + 190
            && (self.duck.position.x * self.side) >= (self.layout.bounds_max.x + DUCK_RADIUS * 3.0);
        let near_door = !cleared_outside
            && (self.duck.position.x - door_x).abs() < door_margin
            && !(ARRIVE_END..PRESENT_END).contains(&t);
        let door_target = if near_door { 1.0 } else { 0.0 };
        let door_rate = if door_target > self.door_open {
            1.0 / 20.0
        } else {
            1.0 / 24.0
        };
        if self.door_open < door_target {
            self.door_open = (self.door_open + door_rate).min(1.0);
        } else if self.door_open > door_target {
            self.door_open = (self.door_open - door_rate).max(0.0);
        }
    }
}

fn insert_santa_body(world: &mut PhysicsWorld, duck_pos: Vec2) {
    let mut duck_collider = ColliderSpec::ball(
        ColliderId::new(DUCK_ENTITY, ColliderRole::PRIMARY, 0),
        DUCK_RADIUS,
    );
    duck_collider.collision_groups = CollisionGroups::NONE;
    world.insert_body(
        DUCK_BODY,
        BodySpec {
            kind: BodyKind::KinematicPosition,
            position: duck_pos,
            ..BodySpec::default()
        },
        &[duck_collider],
    );
}

/// Choose a clear gift drop center and entry doorway side.
///
/// Prefers placing presents right beside the most mature resident evergreen
/// tree (away from the central drain aperture when possible), falling back to
/// a cozy spot along the wooden floor beneath the digits.
fn choose_drop_stage(layout: Layout, rng: &mut StdRng, evergreens: &[(f32, usize)]) -> (f32, f32) {
    let min_x = layout.bounds_min.x + 14.0;
    let max_x = layout.bounds_max.x - 14.0;
    let default_side: f32 = if rng.random_bool(0.5) { -1.0 } else { 1.0 };

    if !evergreens.is_empty() {
        let mut best_x = None;
        let mut best_score = f32::NEG_INFINITY;
        for &(tree_x, live_wood) in evergreens {
            for dir in [-1.0_f32, 1.0_f32] {
                let cand = tree_x + dir * 8.5;
                if cand < min_x || cand > max_x {
                    continue;
                }
                let wall_margin = (cand - min_x).min(max_x - cand);
                let nearest_other = evergreens
                    .iter()
                    .filter(|&&(ex, _)| (ex - tree_x).abs() > 0.5)
                    .map(|&(ex, _)| (cand - ex).abs())
                    .fold(f32::INFINITY, f32::min);
                // Avoid crowding a neighboring trunk while favoring mature decorated trees.
                let clearance = nearest_other.min(14.0);
                let maturity_bonus = (live_wood as f32).min(45.0) * 0.9;
                let drain_bonus = if cand.abs() > 8.5 { 4.0 } else { 0.0 };
                let score = wall_margin.min(18.0) + clearance + maturity_bonus + drain_bonus;
                if score > best_score {
                    best_score = score;
                    best_x = Some(cand);
                }
            }
        }
        if let Some(pile_x) = best_x {
            // Enter from the doorway with more room on the far side of the pile
            // so Santa crosses the room toward the tree cleanly.
            let side = if pile_x >= 0.0 { -1.0 } else { 1.0 };
            return (pile_x, side);
        }
    }

    // No evergreen: pick a cozy flank beneath the digits clear of the center drain.
    let width = layout.bounds_max.x - layout.bounds_min.x;
    let flank: f32 = if width >= 110.0 {
        rng.random_range(13.0..=22.0)
    } else {
        rng.random_range(6.0..=11.0)
    };
    let pile_x = (-default_side * flank).clamp(min_x, max_x);
    (pile_x, default_side)
}

/// Plan 3–4 wrapped presents in a tidy festive cluster around `pile_x`,
/// ordered from farthest to nearest relative to Santa's doorway (`side`) so
/// Santa backs away naturally as he lays each box down.
fn build_gift_plan(layout: Layout, pile_x: f32, side: f32, rng: &mut StdRng) -> Vec<GiftPlan> {
    let width = layout.bounds_max.x - layout.bounds_min.x;
    let count = if width < 95.0 { 3 } else { 4 };

    let mut styles = PresentStyle::ALL.to_vec();
    for i in (1..styles.len()).rev() {
        let j = rng.random_range(0..=i);
        styles.swap(i, j);
    }

    // Place the farthest base box first (away from `side`), then center, then
    // nearest, and finally an optional smaller topper gift settling gently atop.
    let far = -side;
    let specs: [(f32, f32, Vec2); 4] = [
        (far * 3.6, 0.0, Vec2::new(1.22, 1.05)),
        (0.0, 0.0, Vec2::new(1.32, 1.24)),
        (-far * 3.6, 0.0, Vec2::new(1.12, 0.96)),
        (far * 0.15, 2.75, Vec2::new(0.88, 0.78)),
    ];

    let min_x = layout.bounds_min.x + 6.5;
    let max_x = layout.bounds_max.x - 6.5;
    let mut plan = Vec::with_capacity(count);
    for (i, &(dx, dy, half)) in specs.iter().take(count).enumerate() {
        let jitter = rng.random_range(-0.22..=0.22);
        let drop_x = (pile_x + dx + jitter).clamp(min_x, max_x);
        let angle = rng.random_range(-0.07..=0.07);
        let spin = rng.random_range(-0.35..=0.35);
        plan.push(GiftPlan {
            drop_x,
            drop_y_offset: dy,
            half,
            style: styles[i % styles.len()],
            angle,
            spin,
            placed: false,
        });
    }
    plan
}

fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use engine_common::{
        ClockArenaOwner, ClockEventKind, ClockEventProfile, ClockEvents, ClockThemeChoice, Scenario,
    };

    use super::*;
    use crate::{ClockAction, ClockConfig, ClockDate, ClockReading, ClockScenario, ClockState};

    const DT: Duration = Duration::from_nanos(16_666_667);

    fn dated_clock(
        reading: ClockReading,
        profile: ClockEventProfile,
        aspect_ratio: f32,
        seed: u64,
    ) -> ClockState {
        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio,
                event_profile: profile,
                theme: ClockThemeChoice::Auto,
                ..ClockConfig::default()
            },
            seed,
        );
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(reading)],
            Duration::ZERO,
        );
        state
    }

    #[test]
    fn midnight_window_and_pre_midnight_hush_match_christmas_eve_only() {
        let xmas_eve = ClockDate::new(2026, 12, 24).unwrap();
        let xmas_day = ClockDate::new(2026, 12, 25).unwrap();
        let dec26 = ClockDate::new(2026, 12, 26).unwrap();
        let july = ClockDate::new(2026, 7, 25).unwrap();

        assert!(!in_pre_midnight_hush(
            ClockReading::new(23, 59, 14).unwrap().with_date(xmas_eve)
        ));
        assert!(in_pre_midnight_hush(
            ClockReading::new(23, 59, 15).unwrap().with_date(xmas_eve)
        ));
        assert!(in_pre_midnight_hush(
            ClockReading::new(23, 59, 59).unwrap().with_date(xmas_eve)
        ));
        assert!(!in_pre_midnight_hush(
            ClockReading::new(0, 0, 0).unwrap().with_date(xmas_day)
        ));

        assert_eq!(
            midnight_window_year(ClockReading::new(23, 59, 59).unwrap().with_date(xmas_eve)),
            None
        );
        assert_eq!(
            midnight_window_year(ClockReading::new(0, 0, 0).unwrap().with_date(xmas_day)),
            Some(2026)
        );
        assert_eq!(
            midnight_window_year(ClockReading::new(0, 30, 59).unwrap().with_date(xmas_day)),
            Some(2026)
        );
        assert_eq!(
            midnight_window_year(ClockReading::new(0, 31, 0).unwrap().with_date(xmas_day)),
            None
        );
        assert_eq!(
            midnight_window_year(ClockReading::new(0, 0, 0).unwrap().with_date(dec26)),
            None
        );
        assert_eq!(
            midnight_window_year(ClockReading::new(0, 0, 0).unwrap().with_date(july)),
            None
        );
    }

    #[test]
    fn santa_arrives_at_christmas_midnight_leaves_physical_presents_and_clears_on_dec26() {
        let xmas_eve = ClockDate::new(2026, 12, 24).unwrap();
        let xmas_day = ClockDate::new(2026, 12, 25).unwrap();
        let dec26 = ClockDate::new(2026, 12, 26).unwrap();

        let mut state = dated_clock(
            ClockReading::new(23, 59, 58).unwrap().with_date(xmas_eve),
            ClockEventProfile::Calm,
            1024.0 / 768.0,
            42,
        );
        // Disable DigitSlide so midnight transitions straight into Santa.
        let mut settings = state.settings();
        settings.events.digit_slide = false;
        ClockScenario::step(
            &mut state,
            &[ClockAction::configure(settings)],
            Duration::ZERO,
        );

        // Step across 23:59:58..59 on Dec 24 — pre-midnight hush keeps room quiet.
        for _ in 0..60 {
            ClockScenario::step(&mut state, &[], DT);
        }
        assert_eq!(state.event_kind(), None);

        // Strike midnight Dec 25 00:00:00 — Santa Duck arrives!
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(
                ClockReading::new(0, 0, 0).unwrap().with_date(xmas_day),
            )],
            DT,
        );
        assert_eq!(state.event_kind(), Some(ClockEventKind::Santa));
        assert_eq!(state.event_phase(), Some(EventPhase::Arriving));

        // Run through Santa's full 28-second visit.
        let mut saw_door = false;
        let mut saw_placing = false;
        let mut saw_presenting = false;
        let mut saw_leaving = false;
        for _ in 0..VISIT_TICKS + 10 {
            ClockScenario::step(&mut state, &[], DT);
            if let Some(crate::events::ActiveEvent::Santa(visit)) = &state.active_event {
                saw_door |= visit.door().is_some();
            }
            match state.event_phase() {
                Some(EventPhase::Placing) => saw_placing = true,
                Some(EventPhase::Presenting) => saw_presenting = true,
                Some(EventPhase::Leaving) => saw_leaving = true,
                _ => {}
            }
        }
        assert!(saw_door, "Santa should use the hinged wooden doorway");
        assert!(saw_placing && saw_presenting && saw_leaving);
        assert_eq!(state.event_kind(), None);

        // Four physical wrapped presents remain in Owner::Presents all Christmas Day.
        assert_eq!(state.presents_count(), 4);
        assert!(
            state
                .arena_state()
                .claims
                .iter()
                .any(|c| c.owner == ClockArenaOwner::Presents && c.resident)
        );

        // Advancing within Dec 25 (still inside 00:00..00:30 window) does NOT trigger
        // a second Santa visit in the same year, and keeps the presents all day.
        for (h, m) in [(0, 10), (9, 0), (23, 59)] {
            ClockScenario::step(
                &mut state,
                &[ClockAction::set_reading(
                    ClockReading::new(h, m, 0).unwrap().with_date(xmas_day),
                )],
                DT,
            );
            assert_eq!(state.event_kind(), None);
            assert_eq!(state.presents_count(), 4);
        }

        // Midnight Dec 26 clears the presents and releases Owner::Presents.
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(
                ClockReading::new(0, 0, 0).unwrap().with_date(dec26),
            )],
            DT,
        );
        assert_eq!(state.presents_count(), 0);
        assert!(
            state
                .arena_state()
                .claims
                .iter()
                .all(|c| c.owner != ClockArenaOwner::Presents)
        );
    }

    #[test]
    fn santa_prefers_beside_resident_evergreen_and_works_across_all_five_shapes() {
        let aspects = [
            1024.0 / 768.0, // Cabinet 4:3
            800.0 / 480.0,  // HyperPixel 5:3
            1280.0 / 720.0, // Widescreen 16:9
            480.0 / 800.0,  // Portrait 3:5
            1200.0 / 300.0, // Strip 4:1
        ];
        for (idx, aspect) in aspects.into_iter().enumerate() {
            let mut state = dated_clock(
                ClockReading::new(0, 0, 0)
                    .unwrap()
                    .with_date(ClockDate::new(2026, 12, 25).unwrap()),
                ClockEventProfile::Off,
                aspect,
                100 + idx as u64,
            );
            // Plant a resident evergreen first on the cabinet shape.
            if idx == 0 {
                ClockScenario::step(
                    &mut state,
                    &[ClockAction::preview_event(ClockEventKind::Evergreen)],
                    Duration::ZERO,
                );
                for _ in 0..120 {
                    ClockScenario::step(&mut state, &[], DT);
                }
                assert!(!state.evergreens().is_empty());
            }

            ClockScenario::step(
                &mut state,
                &[ClockAction::preview_event(ClockEventKind::Santa)],
                Duration::ZERO,
            );
            assert_eq!(state.event_kind(), Some(ClockEventKind::Santa));

            if idx == 0 {
                let world = state.arena.world().unwrap();
                let tree_xs: Vec<f32> = state
                    .grove
                    .iter()
                    .filter_map(|t| world.motion(t.ball()).map(|m| m.position.x))
                    .collect();
                if let Some(crate::events::ActiveEvent::Santa(visit)) = &state.active_event {
                    let nearest = tree_xs
                        .iter()
                        .map(|&tx| (visit.pile_x - tx).abs())
                        .fold(f32::INFINITY, f32::min);
                    assert!(
                        nearest <= 10.5,
                        "expected pile near a resident evergreen ({tree_xs:?}), got {}",
                        visit.pile_x
                    );
                }
            }

            for _ in 0..VISIT_TICKS + 5 {
                ClockScenario::step(&mut state, &[], DT);
                let _ = ClockScenario::render_frame(&state);
            }
            assert_eq!(state.event_kind(), None);
            assert!(
                (3..=4).contains(&state.presents_count()),
                "aspect={aspect} placed {} presents",
                state.presents_count()
            );
        }
    }

    #[test]
    fn santa_does_not_fire_automatically_outside_christmas_and_preview_leaves_bumpable_presents() {
        let july = ClockDate::new(2026, 7, 10).unwrap();
        let mut state = dated_clock(
            ClockReading::new(0, 0, 0).unwrap().with_date(july),
            ClockEventProfile::Demo,
            1024.0 / 768.0,
            7,
        );
        // With only Santa enabled in Demo mode in July, Santa never triggers automatically.
        let mut settings = state.settings();
        settings.events = ClockEvents {
            santa: true,
            ..ClockEvents {
                falling: false,
                color_cycle: false,
                meltdown: false,
                duck: false,
                marquee: false,
                digit_slide: false,
                rain: false,
                crow: false,
                explosion: false,
                aquarium: false,
                cell_swap: false,
                grass: false,
                slot_machine: false,
                spider: false,
                coins: false,
                tanks: false,
                chess: false,
                snow: false,
                evergreen: false,
                cocoa: false,
                life: false,
                santa: true,
                new_year: false,
                counting_sheep: false,
                calendar: false,
                night_sky: false,
            }
        };
        ClockScenario::step(
            &mut state,
            &[ClockAction::configure(settings)],
            Duration::ZERO,
        );
        for _ in 0..900 {
            ClockScenario::step(&mut state, &[], DT);
            assert_eq!(state.event_kind(), None);
        }

        // Manual preview works anytime and leaves real physical boxes that
        // coexist cleanly with a player duck and survive a resize.
        ClockScenario::step(
            &mut state,
            &[ClockAction::preview_event(ClockEventKind::Santa)],
            Duration::ZERO,
        );
        for _ in 0..VISIT_TICKS + 5 {
            ClockScenario::step(&mut state, &[], DT);
        }
        assert_eq!(state.presents_count(), 4);

        // Resize smoothly keeps the presents in the room.
        state.set_aspect_ratio(800.0 / 480.0);
        assert_eq!(state.presents_count(), 4);

        // A visiting duck can join the room alongside the presents!
        ClockScenario::step(&mut state, &[ClockAction::toggle_player_duck(1)], DT);
        assert!(state.player_duck_state().is_some());
        for _ in 0..60 {
            ClockScenario::step(&mut state, &[], DT);
        }
        assert_eq!(state.presents_count(), 4);
    }

    #[test]
    fn christmas_day_presents_stay_wrapped_overnight_unwrap_after_9am_and_turn_to_dirt_at_2pm() {
        use engine_common::ClockPresentsAction;

        let xmas = ClockDate::new(2026, 12, 25).unwrap();
        // Action encode/decode round-trip.
        for action in ClockPresentsAction::ALL {
            assert_eq!(
                ClockAction::decode(&ClockAction::presents(action)),
                Some(ClockAction::Presents(action))
            );
        }

        // 1) Reboot restoration on Dec 25 at 08:30 (before 9 AM) keeps initial
        //    `Duration::ZERO` syncs arena-free, then automatically restores
        //    wrapped presents under the tree once the brief live settle delay passes.
        let mut state = dated_clock(
            ClockReading::new(8, 30, 0).unwrap().with_date(xmas),
            ClockEventProfile::Calm,
            16.0 / 9.0,
            19,
        );
        assert!(
            state.presents_state().is_none(),
            "Duration::ZERO startup sync must not populate ClockArena"
        );
        for _ in 0..crate::presents::REBOOT_RESTORE_DELAY_TICKS {
            ClockScenario::step(&mut state, &[], DT);
        }
        let summary = state
            .presents_state()
            .expect("restored presents on Dec 25 morning");
        assert_eq!(summary.total, 4);
        assert_eq!(summary.wrapped, 4);
        assert!(!summary.unwrap_ready);

        // Before 9 AM, even touching a wrapped box keeps it wrapped.
        let layout = Layout::new(state.aspect_ratio());
        let first_pos = state
            .arena
            .world()
            .and_then(|w| state.presents.poses(w).next().map(|(_, p, _)| p))
            .unwrap();
        let dirt = state
            .presents
            .step(&mut state.arena, layout, &[(first_pos, 1.5)], false, false);
        assert!(dirt.is_empty());
        assert_eq!(state.presents_state().unwrap().wrapped, 4);

        // 2) After 9:00 AM, visitor contact pops a wrapped box open with flying
        //    lid + confetti and transitions it to Opened.
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(
                ClockReading::new(9, 15, 0).unwrap().with_date(xmas),
            )],
            Duration::ZERO,
        );
        assert!(state.presents_state().unwrap().unwrap_ready);
        let first_pos = state
            .arena
            .world()
            .and_then(|w| state.presents.poses(w).next().map(|(_, p, _)| p))
            .unwrap();
        let _ = state
            .presents
            .step(&mut state.arena, layout, &[(first_pos, 1.5)], true, false);
        assert!(!state.presents.lids.is_empty());
        assert!(!state.presents.confetti.is_empty());
        assert!(state.presents_state().unwrap().opening >= 1);
        for _ in 0..crate::presents::OPENING_TICKS + 4 {
            ClockScenario::step(&mut state, &[], DT);
            let _ = ClockScenario::render_frame(&state);
        }
        assert!(state.presents_state().unwrap().opened >= 1);

        // 3) Duck raised-bank lift keeps boxes on top of a newly raised bank,
        //    moves wrapped boxes off a newly spawned pit onto the nearest bank,
        //    while leaving opened boxes free to fall past a cliff edge.
        let bank_top = layout.floor_y + 4.5;
        let slabs = [
            (
                Vec2::new(layout.bounds_min.x, layout.bounds_min.y),
                Vec2::new(-8.0, bank_top),
            ),
            (
                Vec2::new(8.0, layout.bounds_min.y),
                Vec2::new(layout.bounds_max.x, bank_top),
            ),
        ];
        state
            .presents
            .lift_onto_slabs(&mut state.arena, layout, &slabs);
        for (p, pos, _) in state.presents.poses(state.arena.world().unwrap()) {
            if p.is_wrapped() {
                assert!(pos.x.abs() >= 8.0, "wrapped box must stay off pit: {pos:?}");
                assert!(pos.y - p.half.y >= bank_top - 0.05);
            }
        }

        // 4) At 2:00 PM (14:00), all remaining presents crumble and deposit
        //    real CLOCK_DIRT into SoilHabitat.
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(
                ClockReading::new(14, 0, 0).unwrap().with_date(xmas),
            )],
            Duration::ZERO,
        );
        let soil_before = state.grass_state().soil_added;
        for _ in 0..(crate::presents::DIRT_TICKS as usize + 65) {
            ClockScenario::step(&mut state, &[], DT);
            let _ = ClockScenario::render_frame(&state);
        }
        assert_eq!(state.presents_count(), 0);
        assert!(
            state.grass_state().soil_added > soil_before,
            "expected remaining presents to deposit real CLOCK_DIRT into soil"
        );

        // 5) Rebooting after 2:00 PM on Dec 25 does NOT re-seed presents.
        let after_2pm = dated_clock(
            ClockReading::new(15, 0, 0).unwrap().with_date(xmas),
            ClockEventProfile::Calm,
            16.0 / 9.0,
            19,
        );
        assert_eq!(after_2pm.presents_count(), 0);
    }

    #[test]
    fn manual_presents_preview_actions_seed_unwrap_and_decay_anytime() {
        use engine_common::ClockPresentsAction;

        let july = ClockDate::new(2026, 7, 10).unwrap();
        let mut state = dated_clock(
            ClockReading::new(12, 0, 0).unwrap().with_date(july),
            ClockEventProfile::Off,
            16.0 / 9.0,
            23,
        );
        assert_eq!(state.presents_count(), 0);

        // `Unwrap` seeds presents if none exist and enables morning contact immediately.
        ClockScenario::step(
            &mut state,
            &[ClockAction::presents(ClockPresentsAction::Unwrap)],
            Duration::ZERO,
        );
        let summary = state.presents_state().unwrap();
        assert_eq!(summary.total, 4);
        assert_eq!(summary.wrapped, 4);
        assert!(summary.unwrap_ready);

        // `Decay` turns all remaining boxes to real floor soil dirt on demand.
        let soil_before = state.grass_state().soil_added;
        ClockScenario::step(
            &mut state,
            &[ClockAction::presents(ClockPresentsAction::Decay)],
            Duration::ZERO,
        );
        for _ in 0..(crate::presents::DIRT_TICKS as usize + 65) {
            ClockScenario::step(&mut state, &[], DT);
            let _ = ClockScenario::render_frame(&state);
        }
        assert_eq!(state.presents_count(), 0);
        assert!(state.grass_state().soil_added > soil_before);
    }

    #[test]
    fn visiting_duck_actually_opens_presents_in_world_coordinates_after_9am() {
        let xmas = ClockDate::new(2026, 12, 25).unwrap();
        let mut state = dated_clock(
            ClockReading::new(10, 0, 0).unwrap().with_date(xmas),
            ClockEventProfile::Calm,
            16.0 / 9.0,
            4242,
        );
        for _ in 0..crate::presents::REBOOT_RESTORE_DELAY_TICKS {
            ClockScenario::step(&mut state, &[], DT);
        }
        // Dec 25 at 10:00 AM restores 4 wrapped presents and enables morning unwrapping.
        assert_eq!(state.presents_state().unwrap().wrapped, 4);
        assert!(state.presents_state().unwrap().unwrap_ready);

        // Trigger a real visiting Duck and run until it touches & unwraps presents!
        ClockScenario::step(
            &mut state,
            &[ClockAction::preview_event(ClockEventKind::Duck)],
            Duration::ZERO,
        );
        let mut saw_unwrapped = false;
        for _ in 0..1800 {
            ClockScenario::step(&mut state, &[], DT);
            if let Some(summary) = state.presents_state()
                && (summary.opening > 0 || summary.opened > 0)
            {
                saw_unwrapped = true;
                break;
            }
        }
        assert!(
            saw_unwrapped,
            "a real visiting Duck crossing the room on Christmas morning must open presents on contact"
        );
    }

    #[test]
    fn seeding_respects_arena_admission_and_life_and_has_zero_overlap() {
        use engine_common::ClockPresentsAction;

        // 1) Immediately seeded gifts have zero pairwise AABB penetration.
        let xmas = ClockDate::new(2026, 12, 25).unwrap();
        let mut state = dated_clock(
            ClockReading::new(8, 30, 0).unwrap().with_date(xmas),
            ClockEventProfile::Off,
            16.0 / 9.0,
            77,
        );
        ClockScenario::step(
            &mut state,
            &[ClockAction::presents(ClockPresentsAction::Seed)],
            Duration::ZERO,
        );
        let world = state.arena.world().expect("presents world");
        let boxes: Vec<_> = state
            .presents
            .poses(world)
            .map(|(p, pos, _)| (pos, p.half))
            .collect();
        assert_eq!(boxes.len(), 4);
        for i in 0..boxes.len() {
            for j in (i + 1)..boxes.len() {
                let dx = (boxes[i].0.x - boxes[j].0.x).abs();
                let dy = (boxes[i].0.y - boxes[j].0.y).abs();
                let ox = (boxes[i].1.x + boxes[j].1.x) - dx;
                let oy = (boxes[i].1.y + boxes[j].1.y) - dy;
                assert!(
                    ox <= 0.0 || oy <= 0.0,
                    "seeded gifts {i} and {j} overlap by ({ox:.3}, {oy:.3}) m"
                );
            }
        }

        // 2) Seeding against 3 fixture residents is cleanly refused instead of panicking.
        let mut full = ClockScenario::init(
            ClockConfig {
                aspect_ratio: 16.0 / 9.0,
                event_profile: ClockEventProfile::Calm,
                arena_fixture: crate::arena_fixture::FixtureStart::TwoOwners,
                ..ClockConfig::default()
            },
            13,
        );
        let full_layout = Layout::new(full.aspect_ratio());
        full.admit_arena_fixture(&crate::arena_fixture::ArenaFixture::default_balls(
            full_layout,
        ))
        .expect("third fixture resident fits alongside two");
        ClockScenario::step(
            &mut full,
            &[ClockAction::set_reading(
                ClockReading::new(8, 30, 0).unwrap().with_date(xmas),
            )],
            Duration::ZERO,
        );
        assert!(full.presents_blocked_by_arena().is_some());
        ClockScenario::step(
            &mut full,
            &[ClockAction::presents(ClockPresentsAction::Seed)],
            Duration::ZERO,
        );
        assert_eq!(full.presents_count(), 0);
        // Automatic reboot restoration also skips cleanly without panicking.
        for _ in 0..(crate::presents::REBOOT_RESTORE_DELAY_TICKS + 10) {
            ClockScenario::step(&mut full, &[], DT);
        }
        assert_eq!(full.presents_count(), 0);

        // 3) Seeding during Game of Life leaves the suspended arena untouched.
        let mut life = dated_clock(
            ClockReading::new(12, 0, 0).unwrap().with_date(xmas),
            ClockEventProfile::Off,
            16.0 / 9.0,
            15,
        );
        ClockScenario::step(
            &mut life,
            &[ClockAction::preview_event(ClockEventKind::Life)],
            Duration::ZERO,
        );
        assert!(life.life_active());
        ClockScenario::step(
            &mut life,
            &[ClockAction::presents(ClockPresentsAction::Seed)],
            Duration::ZERO,
        );
        assert_eq!(life.presents_count(), 0);
        assert_eq!(life.body_count(), 0);
    }

    #[test]
    fn interrupted_santa_recovers_on_christmas_morning_and_dec26_mid_visit_expires() {
        let xmas = ClockDate::new(2026, 12, 25).unwrap();
        let dec26 = ClockDate::new(2026, 12, 26).unwrap();

        // 1) Interrupt automatic Santa at 00:00:01 before any gift is placed.
        let mut state = dated_clock(
            ClockReading::new(0, 0, 1).unwrap().with_date(xmas),
            ClockEventProfile::Calm,
            16.0 / 9.0,
            42,
        );
        ClockScenario::step(&mut state, &[], DT);
        assert_eq!(state.event_kind(), Some(ClockEventKind::Santa));
        // Replace Santa immediately before placement completes.
        ClockScenario::step(
            &mut state,
            &[ClockAction::preview_event(ClockEventKind::ColorCycle)],
            Duration::ZERO,
        );
        assert_eq!(state.presents_count(), 0);
        // Step through ColorCycle until idle, then advance clock to 09:00 AM.
        for _ in 0..900 {
            ClockScenario::step(&mut state, &[], DT);
            if state.event_kind().is_none() {
                break;
            }
        }
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(
                ClockReading::new(9, 0, 0).unwrap().with_date(xmas),
            )],
            Duration::ZERO,
        );
        for _ in 0..(crate::presents::REBOOT_RESTORE_DELAY_TICKS + 10) {
            ClockScenario::step(&mut state, &[], DT);
        }
        assert_eq!(
            state.presents_count(),
            4,
            "Christmas morning recovery must restore gifts if midnight Santa was interrupted before delivery"
        );

        // 2) Advancing date straight to Dec 26 while Santa is placing clears expired gifts on finish.
        let mut visit = dated_clock(
            ClockReading::new(0, 0, 0).unwrap().with_date(xmas),
            ClockEventProfile::Off,
            16.0 / 9.0,
            42,
        );
        ClockScenario::step(
            &mut visit,
            &[ClockAction::preview_event(ClockEventKind::Santa)],
            Duration::ZERO,
        );
        // Step partway through placement (at least 1 gift placed).
        for _ in 0..500 {
            ClockScenario::step(&mut visit, &[], DT);
        }
        assert!(visit.presents_count() > 0);
        ClockScenario::step(
            &mut visit,
            &[ClockAction::set_reading(
                ClockReading::new(0, 0, 1).unwrap().with_date(dec26),
            )],
            Duration::ZERO,
        );
        for _ in 0..1400 {
            ClockScenario::step(&mut visit, &[], DT);
            if visit.event_kind().is_none() {
                break;
            }
        }
        assert_eq!(visit.event_kind(), None);
        assert_eq!(
            visit.presents_count(),
            0,
            "presents placed before a mid-visit jump to Dec 26 must expire once Santa finishes"
        );
    }

    #[test]
    fn drain_protection_does_not_teleport_presents_resting_on_sloped_rain_panels() {
        use engine_common::ClockPresentsAction;

        let xmas = ClockDate::new(2026, 12, 25).unwrap();
        let mut state = dated_clock(
            ClockReading::new(8, 30, 0).unwrap().with_date(xmas),
            ClockEventProfile::Off,
            16.0 / 9.0,
            42,
        );
        ClockScenario::step(
            &mut state,
            &[ClockAction::presents(ClockPresentsAction::Seed)],
            Duration::ZERO,
        );
        for _ in 0..60 {
            ClockScenario::step(&mut state, &[], DT);
        }
        ClockScenario::step(
            &mut state,
            &[ClockAction::preview_event(ClockEventKind::Rain)],
            Duration::ZERO,
        );
        let mut prev_ys: Vec<Option<f32>> = vec![None; 5];
        let mut upward_jumps = 0usize;
        for _ in 0..1500 {
            ClockScenario::step(&mut state, &[], DT);
            if let Some(world) = state.arena.world() {
                for (present, pos, _) in state.presents.poses(world) {
                    if let Some(prev_y) = prev_ys[present.slot]
                        && pos.y - prev_y > 0.15
                    {
                        upward_jumps += 1;
                    }
                    prev_ys[present.slot] = Some(pos.y);
                }
            }
        }
        assert!(
            upward_jumps <= 4,
            "wrapped presents resting on sloped Rain panels must not repeatedly teleport upward (got {upward_jumps})"
        );
    }
}
