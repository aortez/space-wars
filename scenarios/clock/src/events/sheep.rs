//! Counting Sheep. The host supplies the floor and advances the arena once
//! between intent and observation. Rendering only ever sees completed steps.

mod actor;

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
use actor::{Intent, PACE, RISE, Sheep};
use engine_common::{
    ClockEventKind, ClockSheepEnding as Ending, ClockSheepMotion, ClockSheepState,
};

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

    /// Same sheep, stride and jump in meters in every room. Shift just the
    /// fence if an overhead obstacle leaves the ground clear.
    pub(crate) fn find(scene: &Scene<'_>, seed: u64) -> Option<Self> {
        let direction = if seed & 1 == 0 { 1.0 } else { -1.0 };
        let base = Self {
            fence_x: 0.0,
            ground: scene.layout.floor_y,
            edge: scene.layout.bounds_max.x,
            direction,
        };
        // Never trade away the landing or the departure to fit a wider view.
        if base.entry_interval() < 2 * HZ + HZ / 4 {
            return None;
        }
        [0.0, -15.0, 15.0]
            .map(|offset| Self {
                fence_x: direction * offset,
                ..base
            })
            .into_iter()
            .find(|course| course.clear(scene, &[]))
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
        let jump = span(self.fence_x, 14.0, HALF.y * 2.0 + RISE + 0.5);
        // The score plate is inset into the frame directly below the fence.
        layout.floor_y == self.ground
            && layout.bounds_max.x == self.edge
            && self.ground - layout.bounds_min.y >= 4.5
            && scene.supports(walk)
            && [walk, jump].into_iter().all(|area| {
                !area.overlaps(face) && !area.overlaps(letters) && scene.clear_but(area, own)
            })
    }

    /// Space out the flock without changing its speed. Keep a small margin
    /// before the fence packs up, including the tail leaving the far edge.
    fn entry_interval(self) -> u64 {
        let journey = (2.0 * (self.edge + HALF.x) / PACE * HZ as f32).ceil() as u64;
        (VISIT_TICKS - PACK - SETUP).saturating_sub(journey + 8) / (FLOCK as u64 - 1)
    }

    fn entry(self, number: usize) -> u64 {
        // A few unequal beats keep the procession from marching in lockstep.
        let offset = [0, -9, 6, 0, -12, 0][number];
        (SETUP + number as u64 * self.entry_interval()).saturating_add_signed(offset)
    }
}

/// No independent timer per sheep. Only the host advances this visit. Once a
/// sheep has exited we keep its last sample for diagnostics, never its body.
pub(crate) struct Visit {
    pub course: Course,
    pub tick: u64,
    pub flock: Vec<Sheep>,
    pub fence_height: f32,
    pub last_crossing: Option<u64>,
    finish: u64,
    interrupted: Option<Ending>,
}

impl Visit {
    pub(crate) fn new(arena: &mut ClockArena, layout: Layout, course: Course) -> Self {
        arena.claim_resident(OWNER, layout);
        Self {
            course,
            tick: 0,
            flock: Vec::with_capacity(FLOCK),
            fence_height: 0.0,
            last_crossing: None,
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
        self.flock.len() < FLOCK && tick >= self.course.entry(self.flock.len())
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
            && self
                .present()
                .all(|s| s.at.x * self.course.direction > -self.course.edge + 14.0)
        {
            self.flock
                .push(Sheep::enter(world, self.course, self.flock.len()));
        }
        let mut ahead: Option<(f32, bool)> = None;
        for s in self.flock.iter_mut().filter(|s| !s.exited) {
            let x = self.course.along(s.at.x);
            // Keep a braking distance, and leave the run-up open until
            // the previous jumper has regained the ground.
            let wait =
                ahead.is_some_and(|(front, landed)| front - x < 12.0 || (!landed && x >= -24.0));
            let intent = if wait || (!s.cleared && self.interrupted.is_some()) {
                Intent::Wait
            } else if s.cleared {
                Intent::Leave
            } else if x < -20.0 {
                Intent::Walk
            } else {
                Intent::Jump
            };
            s.drive(world, self.course, intent, DT);
            ahead = Some((x, s.landed));
        }
    }

    pub fn observe(&mut self, arena: &mut ClockArena) -> bool {
        let world = arena.held_mut(OWNER).expect("the flock holds the arena");
        for s in self.flock.iter_mut().filter(|s| !s.exited) {
            let cleared = s.cleared;
            s.observe(world, self.course, DT);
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
