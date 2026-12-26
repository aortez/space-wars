//! Fireside Cocoa: the duck and the crow gather by a small stone hearth below
//! the digits to warm up, sip steaming hot cocoa and toast a marshmallow.
//!
//! Both birds enter and leave through the room's own ways — the duck through
//! the hinged wooden door on its side carrying the firewood and kettle tray,
//! and the crow flying in over the opposite rail — with real bodies in
//! `ClockArena` so the corner lamps naturally perceive their arrival and
//! departure. When a resident evergreen stands in the room, the hearth prefers
//! a clear spot right beside it.

use std::f32::consts::PI;

use engine_common::ClockEventKind;
use engine_core::Vec2;
use engine_rapier::world::{
    BodyId, BodyKind, BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec, CollisionGroups,
    PhysicsId, PhysicsWorld,
};
use rand::{Rng, SeedableRng, rngs::StdRng};

use super::{EventPhase, FIXED_HZ};
use crate::arena::{
    ClockArena, Owner, Population,
    ids::canonical::{COCOA_CROW, COCOA_DUCK, COCOA_HEARTH},
};
use crate::events::duck::flaps::DoorPanel;
use crate::layout::Layout;

/// Total duration of a Fireside Cocoa visit: 55 seconds.
pub const VISIT_TICKS: u64 = 55 * FIXED_HZ as u64;
/// Cooldown before another automatic Fireside Cocoa visit.
pub const REUSE_TICKS: u64 = 60 * FIXED_HZ as u64;

const ARRIVE_END: u64 = 7 * FIXED_HZ as u64;
const LIGHT_END: u64 = 10 * FIXED_HZ as u64;
const COZY_END: u64 = 45 * FIXED_HZ as u64;
const EMBERS_END: u64 = 49 * FIXED_HZ as u64;

/// Standard Spacewars duck radius (15/11 m = 1.3636 m) and crow pitch in meters.
pub(crate) const DUCK_RADIUS: f32 = 15.0 / 11.0;
pub(crate) const CROW_PITCH: f32 = crate::layout::PITCH;

const HEARTH_ENTITY: PhysicsId = PhysicsId::new(COCOA_HEARTH.start);
const DUCK_ENTITY: PhysicsId = PhysicsId::new(COCOA_DUCK.start);
const CROW_ENTITY: PhysicsId = PhysicsId::new(COCOA_CROW.start);

const HEARTH_BODY: BodyId = BodyId::new(HEARTH_ENTITY, BodyRole::PRIMARY);
const DUCK_BODY: BodyId = BodyId::new(DUCK_ENTITY, BodyRole::PRIMARY);
const CROW_BODY: BodyId = BodyId::new(CROW_ENTITY, BodyRole::PRIMARY);

const HEARTH_HALF: Vec2 = Vec2::new(3.4, 0.72);
const DUCK_SEAT_OFFSET: f32 = 7.4;
const CROW_SEAT_OFFSET: f32 = 7.2;
const DOOR_HEIGHT_RADII: f32 = 4.25;

pub(crate) const BUDGET: Population = Population::new(3, 3);

/// Cozy vignette currently playing during the main fireside phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vignette {
    Relax,
    DuckSip,
    CrowSip,
    ToastMarshmallow,
    SharedNod,
}

/// Snapshot of a bird's visual pose for the renderer.
#[derive(Clone, Copy, Debug)]
pub(crate) struct BirdPose {
    pub position: Vec2,
    pub facing: f32,
    pub stride: f32,
    pub lean: f32,
    pub hop: f32,
    pub wing: Option<f32>,
    pub pecking: bool,
    pub present: bool,
}

/// One Fireside Cocoa visit in the Clock's shared arena.
pub(crate) struct CocoaVisit {
    layout: Layout,
    pub tick: u64,
    pub seed: u64,
    /// World x center of the stone hearth ring on `layout.floor_y`.
    pub hearth_x: f32,
    /// Side the duck enters from (`-1.0` = left doorway, `+1.0` = right doorway).
    /// Crow enters from the opposite side (`-duck_side`).
    pub duck_side: f32,
    /// Openness of the duck's hinged wooden door, `0.0..=1.0`.
    door_open: f32,
    pub duck: BirdPose,
    pub crow: BirdPose,
    /// Whether the duck is currently carrying the firewood/kettle tray.
    pub carrying_tray: bool,
    /// Whether the hearthstones, logs and mugs are set out on the floor.
    pub hearth_placed: bool,
    /// Whether the mugs and copper kettle are set out beside the hearth.
    pub mugs_placed: bool,
    /// Flame intensity (`0.0..=1.0`), ramping up in Lighting and down in Embers.
    pub fire_intensity: f32,
    /// Glowing ember bed warmth (`0.0..=1.0`), lingering after flames die down.
    pub ember_glow: f32,
    /// Smoke wisp factor (`0.0..=1.0`) as the coals cool.
    pub smoke_level: f32,
    /// How far the marshmallow roasting twig is extended (`0.0..=1.0`).
    pub toast_reach: f32,
    /// How golden-brown the marshmallow has toasted (`0.0..=1.0`).
    pub toast_brown: f32,
    /// Lift of the duck's / crow's mug while sipping (`0.0..=1.0`).
    pub duck_mug_lift: f32,
    pub crow_mug_lift: f32,
    pub vignette: Vignette,
}

impl CocoaVisit {
    pub fn new(arena: &mut ClockArena, layout: Layout, seed: u64, evergreen_xs: &[f32]) -> Self {
        let mut rng = StdRng::seed_from_u64(seed ^ 0xc0ca_f14e_2026_1225);
        let (hearth_x, duck_side) = choose_hearth_stage(layout, &mut rng, evergreen_xs);

        let floor_y = layout.floor_y;
        let duck_outside_x = if duck_side < 0.0 {
            layout.bounds_min.x - DUCK_RADIUS * 3.6
        } else {
            layout.bounds_max.x + DUCK_RADIUS * 3.6
        };
        let crow_cruise_y = (floor_y + 11.5)
            .min(layout.face_origin.y - 3.5)
            .max(floor_y + 6.0);
        let crow_outside_x = if duck_side < 0.0 {
            layout.bounds_max.x + CROW_PITCH * 2.4
        } else {
            layout.bounds_min.x - CROW_PITCH * 2.4
        };

        let duck_start = Vec2::new(duck_outside_x, floor_y + DUCK_RADIUS);
        let crow_start = Vec2::new(crow_outside_x, crow_cruise_y);

        let world = arena.claim_resident(Owner::Event(ClockEventKind::Cocoa), layout);
        insert_bodies(
            world,
            Vec2::new(hearth_x, floor_y + HEARTH_HALF.y),
            duck_start,
            crow_start,
        );

        Self {
            layout,
            tick: 0,
            seed,
            hearth_x,
            duck_side,
            door_open: 0.0,
            duck: BirdPose {
                position: duck_start,
                facing: -duck_side,
                stride: 0.0,
                lean: 0.0,
                hop: 0.0,
                wing: None,
                pecking: false,
                present: true,
            },
            crow: BirdPose {
                position: crow_start,
                facing: duck_side,
                stride: 0.0,
                lean: 0.0,
                hop: 0.0,
                wing: Some(0.0),
                pecking: false,
                present: true,
            },
            carrying_tray: true,
            hearth_placed: false,
            mugs_placed: false,
            fire_intensity: 0.0,
            ember_glow: 0.0,
            smoke_level: 0.0,
            toast_reach: 0.0,
            toast_brown: 0.0,
            duck_mug_lift: 0.0,
            crow_mug_lift: 0.0,
            vignette: Vignette::Relax,
        }
    }

    pub fn phase(&self) -> EventPhase {
        match self.tick {
            t if t < ARRIVE_END => EventPhase::Arriving,
            t if t < LIGHT_END => EventPhase::Opening,
            t if t < COZY_END => EventPhase::Presenting,
            t if t < EMBERS_END => EventPhase::Clearing,
            _ => EventPhase::Leaving,
        }
    }

    pub fn phase_tick(&self) -> u64 {
        match self.tick {
            t if t < ARRIVE_END => t,
            t if t < LIGHT_END => t - ARRIVE_END,
            t if t < COZY_END => t - LIGHT_END,
            t if t < EMBERS_END => t - COZY_END,
            t => t - EMBERS_END,
        }
    }

    pub fn floor_y(&self) -> f32 {
        self.layout.floor_y
    }

    pub fn duck_seat_x(&self) -> f32 {
        self.hearth_x + self.duck_side * DUCK_SEAT_OFFSET
    }

    pub fn crow_seat_x(&self) -> f32 {
        self.hearth_x - self.duck_side * CROW_SEAT_OFFSET
    }

    /// Hinged wooden doorway on the duck's side while it enters or exits.
    pub fn door(&self) -> Option<DoorPanel> {
        if self.door_open <= 0.005 {
            return None;
        }
        let bottom = self.layout.floor_y;
        let top = bottom + DUCK_RADIUS * DOOR_HEIGHT_RADII;
        let inward = -self.duck_side;
        let edge = if self.duck_side < 0.0 {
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

    pub fn step(&mut self, arena: &mut ClockArena) -> bool {
        self.update_choreography();
        if let Some(world) = arena.world_mut() {
            world.set_next_kinematic_pose(DUCK_BODY, self.duck.position, 0.0);
            world.set_next_kinematic_pose(
                CROW_BODY,
                Vec2::new(self.crow.position.x, self.crow.position.y + 1.15),
                0.0,
            );
        }
        self.tick += 1;
        self.tick >= VISIT_TICKS
    }

    pub fn observe(&mut self, _arena: &mut ClockArena) -> bool {
        self.tick >= VISIT_TICKS
    }

    pub fn release(&mut self, arena: &mut ClockArena) {
        arena.release(Owner::Event(ClockEventKind::Cocoa));
    }

    fn update_choreography(&mut self) {
        let t = self.tick;
        let floor_y = self.layout.floor_y;
        let duck_seat_x = self.duck_seat_x();
        let crow_seat_x = self.crow_seat_x();
        let duck_place_x = self.hearth_x + self.duck_side * 3.8;
        let duck_outside_x = if self.duck_side < 0.0 {
            self.layout.bounds_min.x - DUCK_RADIUS * 3.6
        } else {
            self.layout.bounds_max.x + DUCK_RADIUS * 3.6
        };
        let duck_door_x = if self.duck_side < 0.0 {
            self.layout.bounds_min.x + self.layout.frame_width
        } else {
            self.layout.bounds_max.x - self.layout.frame_width
        };
        let crow_cruise_y = (floor_y + 11.5)
            .min(self.layout.face_origin.y - 3.5)
            .max(floor_y + 6.0);
        let crow_outside_x = if self.duck_side < 0.0 {
            self.layout.bounds_max.x + CROW_PITCH * 2.4
        } else {
            self.layout.bounds_min.x - CROW_PITCH * 2.4
        };

        // Reset transient cozy signals each tick before computing active phase.
        self.duck.lean = 0.0;
        self.duck.hop = 0.0;
        self.duck.stride = 0.0;
        self.crow.lean = 0.0;
        self.crow.hop = 0.0;
        self.crow.pecking = false;
        self.crow.wing = None;
        self.toast_reach = 0.0;
        self.toast_brown = 0.0;
        self.duck_mug_lift = 0.0;
        self.crow_mug_lift = 0.0;
        self.vignette = Vignette::Relax;

        // --- DUCK MOTION & PROPS ---
        if t < 280 {
            // Walk in from doorway carrying kindling & kettle tray to hearth edge.
            let u = smoothstep((t as f32 - 24.0) / 245.0);
            let x = lerp(duck_outside_x, duck_place_x, u);
            self.duck.position = Vec2::new(x, floor_y + DUCK_RADIUS);
            self.duck.facing = -self.duck_side;
            self.duck.stride = if (24..270).contains(&t) {
                ((t / 6) % 2) as f32
            } else {
                0.0
            };
            self.carrying_tray = true;
            self.hearth_placed = false;
            self.mugs_placed = false;
        } else if t < 330 {
            // Lean gently to set down stone hearth, logs and tray.
            let u = (t - 280) as f32 / 50.0;
            self.duck.position = Vec2::new(duck_place_x, floor_y + DUCK_RADIUS);
            self.duck.facing = -self.duck_side;
            self.duck.lean = libm::sinf(u * PI) * 0.75;
            self.carrying_tray = u < 0.5;
            self.hearth_placed = u >= 0.45;
            self.mugs_placed = false;
        } else if t < ARRIVE_END {
            // Step back smoothly to seat facing the fire.
            let u = smoothstep((t - 330) as f32 / (ARRIVE_END - 330) as f32);
            let x = lerp(duck_place_x, duck_seat_x, u);
            self.duck.position = Vec2::new(x, floor_y + DUCK_RADIUS);
            self.duck.facing = -self.duck_side;
            self.duck.stride = if u > 0.05 && u < 0.92 {
                ((t / 6) % 2) as f32
            } else {
                0.0
            };
            self.carrying_tray = false;
            self.hearth_placed = true;
            self.mugs_placed = u > 0.55;
        } else if t < EMBERS_END {
            self.hearth_placed = true;
            self.carrying_tray = false;
            self.mugs_placed = t < COZY_END + 140;
            self.duck.position = Vec2::new(duck_seat_x, floor_y + DUCK_RADIUS);
            self.duck.facing = -self.duck_side;
            if t >= COZY_END + 140 {
                // Step up briefly at end of Embers to pack up the tray.
                let u = smoothstep(
                    (t - (COZY_END + 140)) as f32 / (EMBERS_END - (COZY_END + 140)) as f32,
                );
                self.duck.position.x = lerp(duck_seat_x, duck_place_x, u);
                self.duck.stride = if u > 0.05 && u < 0.85 {
                    ((t / 6) % 2) as f32
                } else {
                    0.0
                };
                if u > 0.75 {
                    self.duck.lean = libm::sinf((u - 0.75) / 0.25 * PI) * 0.6;
                    self.carrying_tray = u > 0.88;
                }
            }
        } else {
            // Turn and walk cleanly back out through the hinged wooden door,
            // leaving the final second for the door to close smoothly behind.
            let leave_t = t - EMBERS_END;
            let u = smoothstep((leave_t as f32 - 15.0) / 225.0);
            let x = lerp(duck_place_x, duck_outside_x, u);
            self.duck.position = Vec2::new(x, floor_y + DUCK_RADIUS);
            self.duck.facing = self.duck_side;
            self.duck.stride = if u > 0.02 && u < 0.96 {
                ((t / 6) % 2) as f32
            } else {
                0.0
            };
            self.carrying_tray = true;
            self.hearth_placed = leave_t < 24;
            self.mugs_placed = false;
        }

        // Hinged door opens smoothly ahead of both the duck and its carried
        // tray so neither clips the moving wooden panel on entry or exit, and
        // closes once the duck and tray clear the outer rail on departure.
        let door_margin = DUCK_RADIUS * 12.0;
        let cleared_outside = t >= EMBERS_END
            && (self.duck.position.x * self.duck_side)
                >= (self.layout.bounds_max.x + DUCK_RADIUS * 3.0);
        let near_door = !cleared_outside
            && (self.duck.position.x - duck_door_x).abs() < door_margin
            && !(ARRIVE_END..EMBERS_END).contains(&t);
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

        // --- CROW FLIGHT & PERCHING ---
        if t < 365 {
            let u = smoothstep((t as f32 - 40.0) / 315.0);
            let x = lerp(crow_outside_x, crow_seat_x, u);
            // Smooth descending glide curve into its floor seat.
            let glide = smoothstep(((u - 0.55) / 0.45).clamp(0.0, 1.0));
            let bob = (1.0 - glide) * libm::sinf(t as f32 * 0.14) * 0.9;
            let y = lerp(crow_cruise_y, floor_y, glide) + bob;
            self.crow.position = Vec2::new(x, y);
            self.crow.facing = self.duck_side;
            if t >= 40 && u < 0.985 {
                self.crow.wing = Some(libm::sinf(t as f32 * 0.42));
            }
        } else if t < EMBERS_END + 30 {
            self.crow.position = Vec2::new(crow_seat_x, floor_y);
            self.crow.facing = self.duck_side;
        } else {
            let fly_t = t - (EMBERS_END + 30);
            let u = smoothstep(fly_t as f32 / 260.0);
            let climb = smoothstep((u / 0.45).clamp(0.0, 1.0));
            let x = lerp(crow_seat_x, crow_outside_x, u);
            let bob = climb * libm::sinf(t as f32 * 0.15) * 0.85;
            let y = lerp(floor_y, crow_cruise_y, climb) + bob;
            self.crow.position = Vec2::new(x, y);
            self.crow.facing = -self.duck_side;
            self.crow.wing = Some(libm::sinf(t as f32 * 0.45));
        }

        // --- FIRE INTENSITY, EMBERS & COZY VIGNETTES ---
        if t < ARRIVE_END {
            self.fire_intensity = 0.0;
            self.ember_glow = 0.0;
            self.smoke_level = 0.0;
        } else if t < LIGHT_END {
            let u = (t - ARRIVE_END) as f32 / (LIGHT_END - ARRIVE_END) as f32;
            // Duck leans in briefly to spark the kindling.
            if u < 0.42 {
                self.duck.lean = libm::sinf((u / 0.42) * PI) * 0.82;
            }
            let kindle = smoothstep(((u - 0.22) / 0.78).clamp(0.0, 1.0));
            self.fire_intensity = kindle;
            self.ember_glow = (kindle * 1.15).min(1.0);
            self.smoke_level = (1.0 - kindle) * kindle * 0.8;
        } else if t < COZY_END {
            let cozy_t = t - LIGHT_END;
            self.fire_intensity = 1.0;
            self.ember_glow = 1.0;
            self.smoke_level = 0.0;
            self.step_cozy_vignette(cozy_t);
        } else if t < EMBERS_END {
            let u = (t - COZY_END) as f32 / (EMBERS_END - COZY_END) as f32;
            self.fire_intensity = (1.0 - smoothstep((u / 0.58).clamp(0.0, 1.0))).max(0.0);
            self.ember_glow = (1.0 - smoothstep(((u - 0.35) / 0.65).clamp(0.0, 1.0))).max(0.0);
            self.smoke_level = libm::sinf(u * PI).clamp(0.0, 1.0) * 0.9;
        } else {
            self.fire_intensity = 0.0;
            self.ember_glow = 0.0;
            self.smoke_level = 0.0;
        }
    }

    /// Alternating cozy beats: duck sips, crow sips, duck toasts marshmallow, shared nod.
    fn step_cozy_vignette(&mut self, cozy_t: u64) {
        // 7 cycles of 5.0s each across the 35s cozy window.
        const CYCLE: u64 = 5 * FIXED_HZ as u64;
        let slot = (cozy_t / CYCLE) as usize;
        let local = (cozy_t % CYCLE) as f32 / CYCLE as f32;
        let offset = (self.seed % 2) as usize;
        let pattern = [
            Vignette::DuckSip,
            Vignette::CrowSip,
            Vignette::ToastMarshmallow,
            Vignette::SharedNod,
            Vignette::CrowSip,
            Vignette::ToastMarshmallow,
            Vignette::DuckSip,
        ];
        let vignette = pattern[(slot + offset) % pattern.len()];
        self.vignette = vignette;
        match vignette {
            Vignette::Relax => {}
            Vignette::DuckSip => {
                if local < 0.58 {
                    let s = libm::sinf(local / 0.58 * PI);
                    self.duck.lean = s * 0.85;
                    self.duck_mug_lift = smoothstep((s * 1.25).clamp(0.0, 1.0));
                } else if local < 0.72 {
                    // Contented little warm hop after sipping!
                    let h = libm::sinf((local - 0.58) / 0.14 * PI);
                    self.duck.hop = h * 1.1;
                }
            }
            Vignette::CrowSip => {
                if local < 0.58 {
                    let s = libm::sinf(local / 0.58 * PI);
                    self.crow.lean = s * 0.88;
                    self.crow.pecking = s > 0.78;
                    self.crow_mug_lift = smoothstep((s * 1.25).clamp(0.0, 1.0));
                } else if local < 0.72 {
                    let h = libm::sinf((local - 0.58) / 0.14 * PI);
                    self.crow.hop = h * 1.4;
                }
            }
            Vignette::ToastMarshmallow => {
                // Extend roasting stick over the flame, hold while marshmallow
                // turns golden-brown, then retract and enjoy a happy hop!
                if local < 0.18 {
                    self.toast_reach = smoothstep(local / 0.18);
                    self.duck.lean = self.toast_reach * 0.45;
                } else if local < 0.72 {
                    self.toast_reach = 1.0;
                    self.duck.lean = 0.45 + 0.08 * libm::sinf((local - 0.18) * 14.0);
                    self.toast_brown = smoothstep(((local - 0.22) / 0.46).clamp(0.0, 1.0));
                } else if local < 0.86 {
                    let retract = 1.0 - smoothstep((local - 0.72) / 0.14);
                    self.toast_reach = retract;
                    self.toast_brown = 1.0;
                    self.duck.lean = retract * 0.45;
                } else {
                    let h = libm::sinf((local - 0.86) / 0.14 * PI);
                    self.duck.hop = h * 1.3;
                    self.crow.hop = h * 0.9;
                }
            }
            Vignette::SharedNod => {
                let bob = if local < 0.35 {
                    libm::sinf(local / 0.35 * PI)
                } else if local > 0.45 && local < 0.80 {
                    libm::sinf((local - 0.45) / 0.35 * PI)
                } else {
                    0.0
                };
                self.duck.lean = bob * 0.38;
                self.crow.lean = bob * 0.42;
                if local > 0.82 && local < 0.96 {
                    let h = libm::sinf((local - 0.82) / 0.14 * PI);
                    self.duck.hop = h * 0.8;
                    self.crow.hop = h * 1.0;
                }
            }
        }
    }
}

fn insert_bodies(world: &mut PhysicsWorld, hearth: Vec2, duck: Vec2, crow: Vec2) {
    let hearth_col = ColliderSpec {
        solver_groups: CollisionGroups::NONE,
        ..ColliderSpec::cuboid(
            ColliderId::new(HEARTH_ENTITY, ColliderRole::PRIMARY, 0),
            HEARTH_HALF.x,
            HEARTH_HALF.y,
        )
    };
    assert!(world.insert_body(
        HEARTH_BODY,
        BodySpec {
            kind: BodyKind::Fixed,
            position: hearth,
            ..Default::default()
        },
        &[hearth_col],
    ));

    let duck_col = ColliderSpec {
        collision_groups: crate::arena::BIRD,
        solver_groups: CollisionGroups::NONE,
        ..ColliderSpec::ball(
            ColliderId::new(DUCK_ENTITY, ColliderRole::PRIMARY, 0),
            DUCK_RADIUS,
        )
    };
    assert!(world.insert_body(
        DUCK_BODY,
        BodySpec {
            kind: BodyKind::KinematicPosition,
            position: duck,
            lock_rotation: true,
            can_sleep: false,
            ..Default::default()
        },
        &[duck_col],
    ));

    let crow_col = ColliderSpec {
        collision_groups: crate::arena::BIRD,
        solver_groups: CollisionGroups::NONE,
        ..ColliderSpec::ball(ColliderId::new(CROW_ENTITY, ColliderRole::PRIMARY, 0), 1.15)
    };
    assert!(world.insert_body(
        CROW_BODY,
        BodySpec {
            kind: BodyKind::KinematicPosition,
            position: Vec2::new(crow.x, crow.y + 1.15),
            lock_rotation: true,
            can_sleep: false,
            ..Default::default()
        },
        &[crow_col],
    ));
}

/// Choose a cozy hearth center on `floor_y` and which side the duck enters from.
/// Prefers setting up right beside a resident evergreen when one is planted.
fn choose_hearth_stage(layout: Layout, rng: &mut StdRng, evergreen_xs: &[f32]) -> (f32, f32) {
    let min_x = layout.bounds_min.x + layout.frame_width + 13.0;
    let max_x = layout.bounds_max.x - layout.frame_width - 13.0;
    let duck_side = if rng.random_bool(0.5) { -1.0 } else { 1.0 };

    // Prefer a spot beside a resident evergreen so firelight warms the lit tree.
    if let Some(&tree_x) = evergreen_xs.first() {
        let offsets = if tree_x < 0.0 {
            [19.5_f32, -19.5, 25.0, -25.0]
        } else {
            [-19.5_f32, 19.5, -25.0, 25.0]
        };
        for offset in offsets {
            let x = tree_x + offset;
            if x >= min_x && x <= max_x && evergreen_xs.iter().all(|&tx| (x - tx).abs() >= 17.0) {
                // Have the duck enter from the clearer side away from the tree.
                let side = if x > tree_x { 1.0 } else { -1.0 };
                return (x, side);
            }
        }
    }

    let choices = [0.0_f32, -12.0, 12.0, -22.0, 22.0];
    let pick = choices[rng.random_range(0..choices.len())].clamp(min_x, max_x);
    (pick, duck_side)
}

fn smoothstep(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ClockAction, ClockConfig, ClockDate, ClockReading, ClockScenario, ClockState};
    use engine_common::{ClockEventProfile, ClockThemeChoice, Scenario};
    use std::time::Duration;

    const FRAME: Duration = Duration::from_nanos(16_666_667);

    fn clock(aspect_ratio: f32, tree: bool) -> ClockState {
        let mut s = ClockScenario::init(
            ClockConfig {
                aspect_ratio,
                event_profile: ClockEventProfile::Off,
                theme: ClockThemeChoice::Christmas,
                ..Default::default()
            },
            42,
        );
        ClockScenario::step(
            &mut s,
            &[ClockAction::set_reading(
                ClockReading::new(21, 34, 0)
                    .unwrap()
                    .with_date(ClockDate::new(2026, 12, 24).unwrap()),
            )],
            Duration::ZERO,
        );
        if tree {
            s.admit_evergreen().unwrap();
        }
        s
    }

    #[test]
    fn fireside_cocoa_full_visit_choreography_bodies_and_clean_release() {
        for (aspect, tree) in [
            (800.0 / 480.0, false),
            (4.0 / 3.0, true),
            (480.0 / 800.0, false),
        ] {
            let mut s = clock(aspect, tree);
            s.preview_event(ClockEventKind::Cocoa);
            assert_eq!(s.event_kind(), Some(ClockEventKind::Cocoa));
            assert_eq!(s.event_phase(), Some(EventPhase::Arriving));

            let mut saw_door = false;
            let mut saw_lighting = false;
            let mut saw_fire = false;
            let mut saw_duck_sip = false;
            let mut saw_crow_sip = false;
            let mut saw_toast = false;
            let mut saw_embers = false;
            let mut saw_leaving = false;

            for _ in 0..VISIT_TICKS {
                if let Some(crate::events::ActiveEvent::Cocoa(visit)) = &s.active_event {
                    saw_door |= visit.door().is_some();
                    saw_lighting |= visit.phase() == EventPhase::Opening;
                    saw_fire |= visit.fire_intensity > 0.9;
                    saw_duck_sip |=
                        visit.vignette == Vignette::DuckSip && visit.duck_mug_lift > 0.5;
                    saw_crow_sip |=
                        visit.vignette == Vignette::CrowSip && visit.crow_mug_lift > 0.5;
                    saw_toast |=
                        visit.vignette == Vignette::ToastMarshmallow && visit.toast_brown > 0.5;
                    saw_embers |= visit.phase() == EventPhase::Clearing && visit.smoke_level > 0.2;
                    saw_leaving |= visit.phase() == EventPhase::Leaving;
                    if visit.tick == LIGHT_END + 120 {
                        // All 3 bodies live in the arena during the cozy phase and frame renders.
                        let world = s.arena.world().unwrap();
                        let count = world
                            .entity_ids()
                            .filter(|id| {
                                COCOA_HEARTH.contains(&id.value())
                                    || COCOA_DUCK.contains(&id.value())
                                    || COCOA_CROW.contains(&id.value())
                            })
                            .count();
                        assert_eq!(count, 3, "aspect={aspect} tree={tree}");
                        let frame = ClockScenario::render_frame(&s);
                        assert!(!frame.layers.is_empty());
                    }
                }
                ClockScenario::step(&mut s, &[], FRAME);
            }

            assert!(saw_door, "door never opened (aspect={aspect})");
            assert!(saw_lighting && saw_fire, "fire never lit");
            assert!(saw_duck_sip && saw_crow_sip, "both birds should sip cocoa");
            assert!(saw_toast, "marshmallow toast vignette missing");
            assert!(saw_embers && saw_leaving, "burn-down and departure missing");
            assert_eq!(s.event_kind(), None, "visit should finish cleanly");
            if let Some(world) = s.arena.world() {
                assert!(!world.entity_ids().any(|id| {
                    COCOA_HEARTH.contains(&id.value())
                        || COCOA_DUCK.contains(&id.value())
                        || COCOA_CROW.contains(&id.value())
                }));
            }
        }
    }

    #[test]
    fn fireside_cocoa_prefers_spot_beside_resident_evergreen_and_cleans_up_on_interrupt() {
        let mut s = clock(4.0 / 3.0, true);
        let tree_x = s
            .arena
            .world()
            .unwrap()
            .motion(s.grove[0].ball())
            .unwrap()
            .position
            .x;
        s.preview_event(ClockEventKind::Cocoa);
        let hearth_x = match &s.active_event {
            Some(crate::events::ActiveEvent::Cocoa(visit)) => visit.hearth_x,
            _ => panic!("expected cocoa visit"),
        };
        let dist = (hearth_x - tree_x).abs();
        assert!(
            (15.0..=26.0).contains(&dist),
            "hearth ({hearth_x:.1}) should sit cozily beside evergreen ({tree_x:.1}), dist={dist:.1}"
        );
        // Interrupt mid-visit and ensure all cocoa bodies vanish cleanly while evergreen stays.
        for _ in 0..800 {
            ClockScenario::step(&mut s, &[], FRAME);
        }
        s.preview_event(ClockEventKind::ColorCycle);
        assert_eq!(s.event_kind(), Some(ClockEventKind::ColorCycle));
        let world = s.arena.world().unwrap();
        assert!(!world.entity_ids().any(|id| {
            COCOA_HEARTH.contains(&id.value())
                || COCOA_DUCK.contains(&id.value())
                || COCOA_CROW.contains(&id.value())
        }));
        assert!(s.evergreen().is_some());
    }

    #[test]
    fn cocoa_door_clears_duck_and_tray_on_entry_and_exit() {
        for aspect in [800.0 / 480.0, 4.0 / 3.0, 16.0 / 9.0] {
            let layout = Layout::new(aspect);
            let inner_edge = layout.bounds_max.x - layout.frame_width;
            for seed in [1_u64, 7, 19] {
                let mut s = ClockScenario::init(
                    ClockConfig {
                        aspect_ratio: aspect,
                        event_profile: ClockEventProfile::Off,
                        ..Default::default()
                    },
                    seed,
                );
                ClockScenario::step(
                    &mut s,
                    &[ClockAction::set_reading(
                        ClockReading::new(20, 30, 0).unwrap(),
                    )],
                    Duration::ZERO,
                );
                s.preview_event(ClockEventKind::Cocoa);
                for _ in 0..VISIT_TICKS {
                    if let Some(crate::events::ActiveEvent::Cocoa(visit)) = &s.active_event {
                        let door_x = visit.duck_side * inner_edge;
                        let duck_reach = if visit.carrying_tray {
                            DUCK_RADIUS * 1.95 + 1.35
                        } else {
                            DUCK_RADIUS
                        };
                        let leading_x = visit.duck.position.x + visit.duck.facing * duck_reach;
                        let trailing_x = visit.duck.position.x - visit.duck.facing * DUCK_RADIUS;
                        let span_min = leading_x.min(trailing_x);
                        let span_max = leading_x.max(trailing_x);
                        let in_doorway = (door_x - 1.2..=door_x + 1.2).contains(&span_min)
                            || (door_x - 1.2..=door_x + 1.2).contains(&span_max)
                            || (span_min <= door_x && span_max >= door_x);
                        if in_doorway {
                            assert!(
                                visit.door_open >= 0.98,
                                "aspect={aspect} seed={seed} tick={} door_open={} while duck/tray crosses doorway (span={span_min:.2}..{span_max:.2}, door={door_x:.2})",
                                visit.tick,
                                visit.door_open
                            );
                        }
                        if visit.tick == VISIT_TICKS - 1 {
                            assert!(
                                visit.door().is_none(),
                                "aspect={aspect} seed={seed}: exit door snapped shut at end (door_open={})",
                                visit.door_open
                            );
                        }
                    }
                    ClockScenario::step(&mut s, &[], FRAME);
                }
            }
        }
    }

    #[test]
    fn next_reports_crow_blocker_when_only_cocoa_is_enabled() {
        let events = engine_common::ClockEvents {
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
            cocoa: true,
            life: false,
            santa: false,
            new_year: false,
            counting_sheep: false,
            calendar: false,
            night_sky: false,
        };
        let mut s = ClockScenario::init(
            ClockConfig {
                aspect_ratio: 800.0 / 480.0,
                event_profile: ClockEventProfile::Off,
                events,
                ..Default::default()
            },
            11,
        );
        ClockScenario::step(
            &mut s,
            &[
                ClockAction::set_reading(ClockReading::new(9, 34, 0).unwrap()),
                ClockAction::preview_event(ClockEventKind::Crow),
            ],
            Duration::ZERO,
        );
        for _ in 0..30 {
            ClockScenario::step(&mut s, &[], FRAME);
        }
        assert!(s.crow_state().is_some());
        ClockScenario::step(&mut s, &[ClockAction::next_event()], Duration::ZERO);
        let (notice, _) = s.event_notice.expect("expected notice from Next");
        assert_ne!(notice, "No events enabled");
        assert_eq!(notice, "Crow is already visiting");

        // Inverse case (N3): when Cocoa is active and only Crow is enabled,
        // Next must also report the Crow/Cocoa blocker rather than "No events enabled".
        let mut crow_only = events;
        crow_only.cocoa = false;
        crow_only.life = false;
        crow_only.counting_sheep = false;
        crow_only.crow = true;
        let mut inv = ClockScenario::init(
            ClockConfig {
                aspect_ratio: 800.0 / 480.0,
                event_profile: ClockEventProfile::Off,
                events: crow_only,
                ..Default::default()
            },
            11,
        );
        ClockScenario::step(
            &mut inv,
            &[
                ClockAction::set_reading(ClockReading::new(9, 34, 0).unwrap()),
                ClockAction::preview_event(ClockEventKind::Cocoa),
            ],
            Duration::ZERO,
        );
        for _ in 0..30 {
            ClockScenario::step(&mut inv, &[], FRAME);
        }
        assert_eq!(inv.event_kind(), Some(ClockEventKind::Cocoa));
        ClockScenario::step(&mut inv, &[ClockAction::next_event()], Duration::ZERO);
        let (inv_notice, _) = inv.event_notice.expect("expected notice from Next");
        assert_ne!(inv_notice, "No events enabled");
        assert_eq!(inv_notice, "Crow is already visiting");
    }

    #[test]
    fn cocoa_blocks_crow_symmetrically_and_allows_tanks_replacement() {
        let mut s = clock(800.0 / 480.0, false);
        s.preview_event(ClockEventKind::Cocoa);
        assert_eq!(s.event_kind(), Some(ClockEventKind::Cocoa));
        // Symmetric standalone rule: Cocoa blocks Crow just as Crow blocks Cocoa.
        assert!(s.event_blocked_by_crow(ClockEventKind::Crow));
        s.preview_event(ClockEventKind::Crow);
        assert!(
            s.crow_state().is_none(),
            "second crow must not enter alongside Cocoa's crow"
        );
        // Outgoing Cocoa bodies must not prevent Tanks from replacing Cocoa.
        for target_tick in [0_usize, 620, 3250] {
            let mut probe = clock(800.0 / 480.0, false);
            probe.preview_event(ClockEventKind::Cocoa);
            for _ in 0..target_tick {
                ClockScenario::step(&mut probe, &[], FRAME);
            }
            assert_eq!(
                probe.event_blocked_by_arena(ClockEventKind::Tanks),
                None,
                "Tanks should be eligible to replace Cocoa at tick {target_tick}"
            );
            assert!(probe.event_refusal(ClockEventKind::Tanks).is_none());
        }
        // Replacing Cocoa with Tanks succeeds cleanly.
        s.preview_event(ClockEventKind::Tanks);
        assert_eq!(s.event_kind(), Some(ClockEventKind::Tanks));
    }

    #[test]
    fn cocoa_crow_keeps_green_scarf_while_sipping() {
        let mut s = clock(800.0 / 480.0, false);
        s.preview_event(ClockEventKind::Cocoa);
        let mut saw_sipping_scarf = false;
        for _ in 0..COZY_END {
            if let Some(crate::events::ActiveEvent::Cocoa(visit)) = &s.active_event
                && visit.vignette == Vignette::CrowSip
                && visit.crow_mug_lift > 0.5
            {
                let frame = ClockScenario::render_frame(&s);
                let green_pixels = frame
                    .layers
                    .iter()
                    .filter(|layer| layer.z == crate::render::CREATURE_LAYER)
                    .flat_map(|layer| &layer.primitives)
                    .filter(|p| {
                        let engine_common::RenderPrimitive::Polygon(poly) = p else {
                            return false;
                        };
                        poly.fill.is_some_and(|f| {
                            (f.color.r - 0.14).abs() < 0.08
                                && (f.color.g - 0.68).abs() < 0.12
                                && (f.color.b - 0.32).abs() < 0.08
                        })
                    })
                    .count();
                assert!(
                    green_pixels >= 2,
                    "crow scarf vanished during sipping pose (tick={})",
                    visit.tick
                );
                saw_sipping_scarf = true;
                break;
            }
            ClockScenario::step(&mut s, &[], FRAME);
        }
        assert!(saw_sipping_scarf, "never reached crow sipping pose");
    }
}
