//! Counting Sheep. The host supplies the floor and advances the arena once
//! between intent and observation. Rendering only ever sees completed steps.

mod actor;
mod personality;

use engine_core::Vec2;
use engine_rapier::world::{
    BodyId, BodyKind, BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec, PhysicsId,
    PhysicsWorld,
};

use super::{EventPhase, FIXED_HZ};
use crate::{
    arena::{
        ClockArena, Owner, Population,
        ids::canonical::{SHEEP, SHEEP_FENCE},
    },
    chess::stage::{self, Area, Scene},
    layout::Layout,
};
use actor::Intent;
pub(crate) use actor::{Landing, Sheep};
use engine_common::{
    ClockEventKind, ClockSheepEnding as Ending, ClockSheepMotion, ClockSheepState,
};
pub(crate) use personality::{Approach, NAP, Style};
use personality::{BIGGEST, ORDINARY};

const HZ: u64 = FIXED_HZ as u64;
const DT: f32 = 1.0 / FIXED_HZ as f32;
pub(crate) const VISIT_TICKS: u64 = 30 * HZ;
const SETUP: u64 = HZ;
const DEPART: u64 = VISIT_TICKS - 5 * HZ;
const PACK: u64 = HZ;
const OWNER: Owner = Owner::Event(ClockEventKind::CountingSheep);
pub(crate) const BUDGET: Population = Population::new(FLOCK + 1, FLOCK + 1);

pub(crate) const FLOCK: usize = 6;
pub(crate) const HALF: Vec2 = Vec2::new(3.4, 2.55);
pub(crate) const FENCE_HALF: f32 = 2.0;
pub(crate) const FENCE_HEIGHT: f32 = 2.0;
const FENCE: BodyId = BodyId::new(PhysicsId::new(SHEEP_FENCE.start), BodyRole::PRIMARY);

#[derive(Clone, Copy, Debug)]
pub(crate) struct Course {
    pub fence_x: f32,
    pub ground: f32,
    pub edge: f32,
    pub direction: f32,
    high: bool,
}

impl Course {
    /// Signed distance along the run, with the fence at zero.
    fn along(self, x: f32) -> f32 {
        (x - self.fence_x) * self.direction
    }

    fn place_fence(self, world: &mut PhysicsWorld, height: f32) {
        let position = Vec2::new(self.fence_x, self.ground + height - FENCE_HEIGHT * 0.5);
        if world.motion(FENCE).is_some() {
            assert!(world.set_pose(FENCE, position, 0.0, true));
        } else {
            assert!(world.insert_body(
                FENCE,
                BodySpec {
                    kind: BodyKind::Fixed,
                    position,
                    ..BodySpec::default()
                },
                &[ColliderSpec::cuboid(
                    ColliderId::new(FENCE.entity, ColliderRole::PRIMARY, 0),
                    FENCE_HALF,
                    FENCE_HEIGHT * 0.5,
                )],
            ));
        }
    }

    /// Prefer a clear center, even if that means a modest leap. Only take
    /// the high jumps where their whole arc fits under the clock.
    pub(crate) fn find(scene: &Scene<'_>, seed: u64) -> Option<Self> {
        let direction = if seed & 1 == 0 { 1.0 } else { -1.0 };
        let base = Self {
            fence_x: 0.0,
            ground: scene.layout.floor_y,
            edge: scene.layout.bounds_max.x,
            direction,
            high: false,
        };
        // Never trade away the landing or the departure to fit a wider view.
        if base.entry_interval() < 2 * HZ + HZ / 4 {
            return None;
        }
        for offset in [0.0, -15.0, 15.0] {
            for high in [true, false] {
                let course = Self {
                    fence_x: direction * offset,
                    high,
                    ..base
                };
                if course.clear(scene, &[]) {
                    return Some(course);
                }
            }
        }
        None
    }

    fn clear(self, scene: &Scene<'_>, own: &[PhysicsId]) -> bool {
        let layout = scene.layout;
        let face = stage::face(layout);
        let letters = stage::letters(layout);
        let span = |x, half, height| {
            Area::new(
                Vec2::new(x - half, self.ground),
                Vec2::new(x + half, self.ground + height),
            )
        };
        let walk = span(0.0, self.edge, HALF.y * 2.0 + 0.5);
        let max = if self.high { BIGGEST } else { ORDINARY };
        let (_, lead) = max.launch(engine_rapier::SURFACE_GRAVITY);
        let jump = span(
            self.fence_x,
            (lead + HALF.x + 0.5).max(14.0),
            HALF.y * 2.0 + max.rise + 0.5,
        );
        // The score plate is inset into the frame directly below the fence.
        layout.floor_y == self.ground
            && layout.bounds_max.x == self.edge
            && self.ground - layout.bounds_min.y >= 4.5
            && scene.supports(walk)
            && [walk, jump].into_iter().all(|area| {
                !area.overlaps(face) && !area.overlaps(letters) && scene.clear_but(area, own)
            })
    }

    /// Budget for a sheep crossing the whole floor at the ordinary pace
    /// with a little under half a second to spare before the fence packs up.
    fn entry_interval(self) -> u64 {
        let journey = (2.0 * (self.edge + HALF.x) / ORDINARY.pace * HZ as f32).ceil() as u64;
        (VISIT_TICKS - PACK - SETUP).saturating_sub(journey + 28) / (FLOCK as u64 - 1)
    }
}

/// Only the host advances the procession and its individual pauses. Once a
/// sheep has exited we keep its last sample for diagnostics, never its body.
pub(crate) struct Visit {
    pub course: Course,
    pub tick: u64,
    pub flock: Vec<Sheep>,
    pub fence_height: f32,
    pub last_crossing: Option<u64>,
    pub last_knock: Option<u64>,
    cast: [Style; FLOCK],
    finish: u64,
    interrupted: Option<Ending>,
}

impl Visit {
    pub(crate) fn new(arena: &mut ClockArena, layout: Layout, course: Course, seed: u64) -> Self {
        arena.claim_resident(OWNER, layout);
        Self {
            course,
            tick: 0,
            flock: Vec::with_capacity(FLOCK),
            fence_height: 0.0,
            last_crossing: None,
            last_knock: None,
            cast: personality::cast(seed, course),
            finish: VISIT_TICKS,
            interrupted: None,
        }
    }

    pub fn phase(&self) -> EventPhase {
        if self.tick >= self.finish - PACK {
            EventPhase::Closing
        } else if self.interrupted.is_some() || self.tick >= DEPART {
            EventPhase::Leaving
        } else if self.tick < SETUP {
            EventPhase::Opening
        } else {
            EventPhase::Running
        }
    }

    pub fn phase_tick(&self) -> u64 {
        match self.phase() {
            EventPhase::Opening => self.tick,
            EventPhase::Running => self.tick - SETUP,
            EventPhase::Closing => self.tick - (self.finish - PACK),
            _ => self
                .tick
                .saturating_sub(DEPART.min(self.finish - PACK - HZ)),
        }
    }

    pub fn crossed(&self) -> usize {
        self.flock.iter().filter(|s| s.cleared).count()
    }

    pub fn present(&self) -> impl Iterator<Item = &Sheep> {
        self.flock.iter().filter(|s| !s.exited)
    }

    pub fn needs_check(&self) -> bool {
        self.interrupted.is_none()
            && self.tick < VISIT_TICKS - PACK
            && (self.tick.is_multiple_of(6) || self.admission_due(self.tick + 1))
    }

    fn admission_due(&self, tick: u64) -> bool {
        let number = self.flock.len();
        if number == FLOCK {
            return false;
        }
        let last = self.cast[FLOCK - 1];
        // Let five pass before the last one peeks in. A short beat of
        // empty doorway after the fifth crossing sells the hesitation.
        if number == FLOCK - 1 && last == Style::Peek {
            return self.crossed() == number
                && self.last_crossing.is_some_and(|t| tick >= t + HZ / 5);
        }
        // Space the faster procession at 2.5 seconds. In the other lineups,
        // start the cautious and sleepy sheep earlier to cover the time
        // they spend inspecting the fence or taking a slow approach.
        let interval = match last {
            Style::Peek | Style::Doze => 5 * HZ / 2,
            _ => self.course.entry_interval(),
        };
        let early = match self.cast[number] {
            Style::Cautious => 100,
            Style::Sleepy => 55,
            _ => 0,
        };
        tick >= SETUP + number as u64 * interval - early
    }

    /// Recheck the original route in place. A plant or a falling resident has
    /// priority. Don't look for a new position under sheep already in flight.
    pub fn clear(&self, scene: &Scene<'_>) -> bool {
        let own: [PhysicsId; FLOCK + 1] = std::array::from_fn(|i| {
            if i == 0 {
                FENCE.entity
            } else {
                PhysicsId::new(SHEEP.start + i as u64 - 1)
            }
        });
        self.course.clear(scene, &own)
    }

    pub fn blocked(&mut self) {
        self.interrupted = Some(Ending::Blocked);
        self.finish = self.finish.min(self.tick + HZ + PACK);
    }

    /// Only an exceptional departure can leave a sheep inside the room.
    pub fn opacity(&self) -> f32 {
        if self.interrupted.is_none() {
            1.0
        } else {
            ((self.finish - self.tick) as f32 / PACK as f32).min(1.0)
        }
    }

    pub fn drive(&mut self, arena: &mut ClockArena) {
        let world = arena.held_mut(OWNER).expect("the flock holds the arena");
        self.tick += 1;
        if self.tick >= DEPART && self.crossed() != FLOCK && self.interrupted.is_none() {
            self.interrupted = Some(Ending::TimedOut);
        }
        if self.tick == self.finish - PACK && self.present().next().is_some() {
            self.interrupted.get_or_insert(Ending::TimedOut);
        }
        let rise = (self.tick as f32 / SETUP as f32).min(1.0);
        let fall = ((self.finish - self.tick) as f32 / PACK as f32).min(1.0);
        let t = rise.min(fall);
        let height = FENCE_HEIGHT * t * t * (3.0 - 2.0 * t);
        // A resident arriving during setup must never have the rest of
        // the fence raised into it. Only allow the rail to retract.
        let height = if self.interrupted.is_some() {
            height.min(self.fence_height)
        } else {
            height
        };
        if self.fence_height != height {
            self.fence_height = height;
            self.course.place_fence(world, height);
        }
        if self.interrupted.is_none()
            && self.admission_due(self.tick)
            && self.present().count() < 4
            && self
                .present()
                .all(|s| s.at.x * self.course.direction > -self.course.edge + 14.0)
        {
            let index = self.flock.len();
            self.flock
                .push(Sheep::enter(world, self.course, index, self.cast[index]));
        }
        let mut ahead: Option<&Sheep> = None;
        for s in self.flock.iter_mut().filter(|s| !s.exited) {
            let x = self.course.along(s.at.x);
            // A runner needs the whole approach plus room to brake. The
            // ones coming to a deliberate stop can walk in a little sooner.
            let wait = ahead.is_some_and(|front| {
                self.course.along(front.at.x) - x < 13.0
                    || (!s.style.stops_at_fence() && !front.cleared && x >= -30.0)
            });
            // A lost route might be blocked on the exit side. Brake the
            // whole queue, including anyone already past the fence. A body
            // still in the air finishes its arc before it can brake.
            let intent = if wait || self.interrupted.is_some() {
                Intent::Wait
            } else if s.cleared {
                Intent::Leave
            } else if x < -20.0 || ahead.is_some_and(|front| !front.landed) {
                Intent::Walk
            } else {
                Intent::Jump
            };
            s.drive(world, self.course, intent, DT);
            ahead = Some(s);
        }
    }

    pub fn observe(&mut self, arena: &mut ClockArena) -> bool {
        let world = arena.held_mut(OWNER).expect("the flock holds the arena");
        for s in self.flock.iter_mut().filter(|s| !s.exited) {
            let cleared = s.cleared;
            let touching = s.on_rail;
            s.observe(world, self.course, DT);
            if !touching && s.on_rail {
                self.last_knock = Some(self.tick);
            }
            if s.cleared && !cleared {
                self.last_crossing = Some(self.tick);
            }
            if s.exited {
                world.remove_entity(s.id.entity);
            }
        }
        self.tick >= self.finish
    }

    pub fn release(&self, arena: &mut ClockArena) {
        arena.release(OWNER);
    }

    pub fn diagnostics(&self, retired: bool) -> ClockSheepState {
        let mm = |v: f32| (v * 1000.0).round() as i32;
        let exited = self.flock.iter().filter(|s| s.exited).count();
        let ending = retired.then(|| {
            if self.tick < self.finish {
                Ending::Cancelled
            } else if let Some(reason) = self.interrupted {
                reason
            } else if self.crossed() == FLOCK && exited == FLOCK {
                Ending::Completed
            } else {
                Ending::TimedOut
            }
        });
        ClockSheepState {
            phase: if retired {
                "finished"
            } else {
                self.phase().as_str()
            }
            .to_owned(),
            ticks: self.tick,
            moving_right: self.course.direction > 0.0,
            fence_x_mm: mm(self.course.fence_x),
            fence_height_mm: if retired {
                0
            } else {
                mm(self.fence_height) as u32
            },
            admitted: self.flock.len() as u8,
            crossed: self.crossed() as u8,
            exited: exited as u8,
            ending,
            flock: self
                .flock
                .iter()
                .enumerate()
                .map(|(index, s)| ClockSheepMotion {
                    number: index as u8 + 1,
                    position_mm: [mm(s.at.x), mm(s.at.y)],
                    velocity_mm_s: [mm(s.velocity.x), mm(s.velocity.y)],
                    grounded: s.grounded,
                    in_flight: s.airborne,
                    attempts: s.attempts,
                    cleared: s.cleared,
                    landed: s.landed,
                    blocked: s.blocked,
                    exited: s.exited,
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests;
