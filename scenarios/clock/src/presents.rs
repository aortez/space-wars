//! Persistent physical Christmas presents left in `ClockArena` by Santa Duck.
//!
//! Lifecycle across Christmas Day:
//! 1. **Overnight (`Dec 25 00:00–08:59`)**: Presents remain wrapped and
//!    protected from floor drains and newly raised Duck course banks. If the
//!    Clock boots or restarts on Dec 25 before 14:00, presents are restored
//!    automatically beneath the tree.
//! 2. **Christmas Morning (`Dec 25 09:00–13:59`, or manual preview)**: Contact
//!    with any visiting Duck (AI or player), Crow, or Stranded Spaceling pops a
//!    wrapped present open with a flying ribboned lid and confetti burst. Once
//!    opened, boxes stay live physical rigid bodies that can be bumped around,
//!    tumbled, or knocked off cliffs/pits.
//! 3. **2:00 PM Cleanup (`Dec 25 14:00+`, or manual decay)**: Any presents
//!    still in the room crumble smoothly into `CLOCK_DIRT` in `SoilHabitat` at
//!    their resting positions.

use std::f32::consts::TAU;

use engine_common::ClockPresentsState;
use engine_core::Vec2;
use engine_rapier::world::{
    BodyId, BodyKind, BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec, CollisionGroups,
    PhysicsId, PhysicsWorld,
};

use crate::{
    arena::{ClockArena, Owner, Population, ids::canonical::PRESENTS},
    calendar::ClockDate,
    layout::Layout,
};

/// Maximum wrapped gift boxes held in `ClockArena` at once.
pub const MAX_PRESENTS: usize = 5;

/// Unwrapping flourish duration (0.75 s at 60 Hz).
pub const OPENING_TICKS: u16 = 45;
/// Crumble-to-dirt duration (1.0 s at 60 Hz).
pub const DIRT_TICKS: u16 = 60;
/// Local hour on December 25 when visitor contact begins unwrapping presents.
pub const UNWRAP_HOUR: u8 = 9;
/// Local hour on December 25 when remaining presents turn into soil dirt.
pub const DIRT_HOUR: u8 = 14;
/// Live-clock settle delay (5 s at 60 Hz) before Dec 25 reboot restoration
/// claims `Owner::Presents`, keeping initial `Duration::ZERO` syncs and
/// immediate startup pause/configuration changes arena-free.
pub const REBOOT_RESTORE_DELAY_TICKS: u64 = 5 * 60;

const DT: f32 = 1.0 / 60.0;
const MAX_CONFETTI: usize = 72;
const MAX_DIRT_MOTES: usize = 48;

pub(crate) const BUDGET: Population = Population::new(MAX_PRESENTS, MAX_PRESENTS);

/// Festive wrapping paper and ribbon color themes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PresentStyle {
    CrimsonGold,
    PineCream,
    MidnightSilver,
    GoldHolly,
    PlumChampagne,
}

impl PresentStyle {
    pub(crate) const ALL: [Self; 5] = [
        Self::CrimsonGold,
        Self::PineCream,
        Self::MidnightSilver,
        Self::GoldHolly,
        Self::PlumChampagne,
    ];
}

/// Lifecycle stage of one physical gift box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PresentState {
    /// Wrapped and protected overnight until 9:00 AM on Dec 25 (or preview).
    Wrapped,
    /// Actively popping open after a visitor touched it.
    Opening { tick: u16 },
    /// Opened physical box that visitors can bump, tumble, or knock off cliffs.
    Opened,
    /// Crumbling smoothly into floor soil dirt at 2:00 PM on Dec 25 (or manual decay).
    TurningToDirt { delay: u16, tick: u16 },
}

/// One physical gift box residing in `ClockArena`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Present {
    pub slot: usize,
    pub half: Vec2,
    pub style: PresentStyle,
    pub state: PresentState,
    /// Brief golden shimmer right after Santa sets this present down.
    pub sparkle_ticks: u16,
}

impl Present {
    pub(crate) fn entity_id(self) -> PhysicsId {
        PhysicsId::new(PRESENTS.start + self.slot as u64)
    }

    pub(crate) fn body_id(self) -> BodyId {
        BodyId::new(self.entity_id(), BodyRole::PRIMARY)
    }

    pub(crate) fn is_wrapped(self) -> bool {
        matches!(self.state, PresentState::Wrapped)
    }
}

/// Decorative ribboned lid launched upward when a visitor opens a present.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FlyingLid {
    pub pos: Vec2,
    pub vel: Vec2,
    pub angle: f32,
    pub spin: f32,
    pub half_x: f32,
    pub half_y: f32,
    pub style: PresentStyle,
    pub age: u16,
    pub life: u16,
}

/// Festive paper confetti / ribbon spark bursting from an opened present.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Confetti {
    pub pos: Vec2,
    pub vel: Vec2,
    pub angle: f32,
    pub spin: f32,
    pub color_idx: u8,
    pub size: f32,
    pub age: u16,
    pub life: u16,
}

/// Earthy crumb flaking off a box as it turns into soil dirt.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DirtMote {
    pub pos: Vec2,
    pub vel: Vec2,
    pub size: f32,
    pub age: u16,
    pub life: u16,
}

/// Collection of persistent Christmas presents and their short-lived visual
/// unwrapping / dirt-crumble particles.
#[derive(Default)]
pub(crate) struct Presents {
    items: Vec<Present>,
    placed_on: Option<ClockDate>,
    unwrap_preview: bool,
    decay_preview: bool,
    pub lids: Vec<FlyingLid>,
    pub confetti: Vec<Confetti>,
    pub dirt_motes: Vec<DirtMote>,
    effect_seq: u32,
}

impl Presents {
    pub(crate) fn len(&self) -> usize {
        self.items.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub(crate) fn has_effects(&self) -> bool {
        !self.lids.is_empty() || !self.confetti.is_empty() || !self.dirt_motes.is_empty()
    }

    pub(crate) fn unwrap_preview_enabled(&self) -> bool {
        self.unwrap_preview
    }

    pub(crate) fn decay_preview_requested(&self) -> bool {
        self.decay_preview
    }

    pub(crate) fn enable_unwrap_preview(&mut self) {
        self.unwrap_preview = true;
    }

    pub(crate) fn request_decay_preview(&mut self) {
        self.decay_preview = true;
    }

    pub(crate) fn snapshot(&self, unwrap_ready: bool) -> Option<ClockPresentsState> {
        if self.items.is_empty() && !self.unwrap_preview {
            return None;
        }
        let mut state = ClockPresentsState {
            total: self.items.len(),
            unwrap_ready,
            ..ClockPresentsState::default()
        };
        for item in &self.items {
            match item.state {
                PresentState::Wrapped => state.wrapped += 1,
                PresentState::Opening { .. } => state.opening += 1,
                PresentState::Opened => state.opened += 1,
                PresentState::TurningToDirt { .. } => state.turning_to_dirt += 1,
            }
        }
        Some(state)
    }

    /// Spawn one physical gift box into `Owner::Presents`. Returns its body id
    /// if a free slot was available and insertion succeeded.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn spawn(
        &mut self,
        arena: &mut ClockArena,
        layout: Layout,
        half: Vec2,
        position: Vec2,
        angle: f32,
        velocity: Vec2,
        angular_velocity: f32,
        style: PresentStyle,
        placed_on: Option<ClockDate>,
    ) -> Option<BodyId> {
        let slot = (0..MAX_PRESENTS).find(|&s| self.items.iter().all(|p| p.slot != s))?;
        let present = Present {
            slot,
            half,
            style,
            state: PresentState::Wrapped,
            sparkle_ticks: 90,
        };
        let entity = present.entity_id();
        let body = present.body_id();
        let collider = ColliderId::new(entity, ColliderRole::PRIMARY, 0);
        let world = if arena.holds(Owner::Presents) {
            arena.held_mut(Owner::Presents)?
        } else {
            arena.claim_resident(Owner::Presents, layout)
        };
        let mut spec = ColliderSpec::cuboid(collider, half.x, half.y);
        spec.density = 0.08;
        spec.friction = 0.72;
        spec.restitution = 0.14;
        spec.collision_groups = CollisionGroups::ALL;
        let inserted = world.insert_body(
            body,
            BodySpec {
                kind: BodyKind::Dynamic,
                position,
                angle,
                linear_velocity: velocity,
                angular_velocity,
                linear_damping: 0.25,
                angular_damping: 0.45,
                ccd_enabled: true,
                ..BodySpec::default()
            },
            &[spec],
        );
        if !inserted {
            if self.items.is_empty() {
                arena.release(Owner::Presents);
            }
            return None;
        }
        if self.placed_on.is_none() {
            self.placed_on = placed_on;
        }
        self.items.push(present);
        Some(body)
    }

    /// Lift any present trapped inside a newly raised Duck custom-course bank
    /// cleanly onto the bank's top surface, and move any still-`Wrapped`
    /// present sitting over a newly opened course pit onto the nearest solid
    /// bank so overnight/unopened gifts are never swallowed before a visitor
    /// reaches them. `Opening` and `Opened` boxes pushed past a cliff edge
    /// fall freely into the pit.
    pub(crate) fn lift_onto_slabs(
        &self,
        arena: &mut ClockArena,
        layout: Layout,
        slabs: &[(Vec2, Vec2)],
    ) {
        if self.items.is_empty() || slabs.is_empty() {
            return;
        }
        let Some(world) = arena.held_mut(Owner::Presents) else {
            return;
        };
        for present in &self.items {
            let body = present.body_id();
            let Some(motion) = world.motion(body) else {
                continue;
            };
            if motion.position.y < layout.floor_y - 0.5 && !present.is_wrapped() {
                continue;
            }
            let margin = present.half.x * 0.80;
            let mut target_y: Option<f32> = None;
            let mut supported = false;
            for &(min, max) in slabs {
                let inside_x =
                    motion.position.x >= min.x + 0.05 && motion.position.x <= max.x - 0.05;
                if motion.position.x >= min.x + margin && motion.position.x <= max.x - margin {
                    supported = true;
                }
                let trapped =
                    motion.position.y - present.half.y < max.y - 0.10 && motion.position.y > min.y;
                if inside_x && trapped {
                    let top = max.y + present.half.y + 0.04;
                    target_y = Some(target_y.map_or(top, |prev| prev.max(top)));
                }
            }
            if let Some(new_y) = target_y {
                let pos = Vec2::new(motion.position.x, new_y);
                world.set_pose(body, pos, motion.angle * 0.25, true);
                world.set_velocity(
                    body,
                    Vec2::new(
                        motion.linear_velocity.x * 0.5,
                        motion.linear_velocity.y.max(0.0),
                    ),
                    motion.angular_velocity * 0.25,
                    true,
                );
            } else if present.is_wrapped() && !supported {
                // Keep untouched wrapped gifts on the nearest solid ground bank
                // instead of dropping them down a newly spawned course pit.
                let mut best: Option<(f32, f32, f32)> = None;
                for &(min, max) in slabs {
                    // Prefer floor-anchored ground banks (`min.y <= floor_y`).
                    if min.y > layout.floor_y + 1.0 {
                        continue;
                    }
                    let lo = (min.x + margin + 0.35).min((min.x + max.x) * 0.5);
                    let hi = (max.x - margin - 0.35).max((min.x + max.x) * 0.5);
                    let clamped_x = motion.position.x.clamp(lo, hi);
                    let dist = (clamped_x - motion.position.x).abs();
                    if best.is_none_or(|(_, _, bd)| dist < bd) {
                        best = Some((clamped_x, max.y + present.half.y + 0.04, dist));
                    }
                }
                if let Some((safe_x, safe_y, _)) = best {
                    world.set_pose(body, Vec2::new(safe_x, safe_y), 0.0, true);
                    world.set_velocity(body, Vec2::ZERO, 0.0, true);
                }
            }
        }
    }

    /// Protect overnight `Wrapped` presents from falling through an open
    /// Rain or Meltdown floor drain. Uses live panel poses so boxes resting on
    /// sloped responsive panels are never teleported upward, and relocates
    /// only when a box loses support over an open drain gap. Once `Opened`
    /// after 9 AM, boxes remain free to be bumped off cliffs or down pits.
    pub(crate) fn protect_wrapped_from_drain(
        &self,
        arena: &mut ClockArena,
        layout: Layout,
        surfaces: &[crate::grass::surfaces::Surface],
    ) {
        if self.items.is_empty() || surfaces.is_empty() {
            return;
        }
        let Some(world) = arena.held_mut(Owner::Presents) else {
            return;
        };
        let panels: Vec<(Vec2, Vec2)> = surfaces
            .iter()
            .filter(|s| s.left < s.right)
            .map(|s| {
                let a = s.map(Vec2::new(s.left, layout.floor_y));
                let b = s.map(Vec2::new(s.right, layout.floor_y));
                if a.x <= b.x { (a, b) } else { (b, a) }
            })
            .filter(|(a, b)| b.x - a.x > 0.2)
            .collect();
        if panels.is_empty() {
            return;
        }
        let panel_y_at = |a: Vec2, b: Vec2, x: f32| -> f32 {
            let span = (b.x - a.x).max(1e-4);
            let u = ((x - a.x) / span).clamp(0.0, 1.0);
            a.y + (b.y - a.y) * u
        };
        for present in &self.items {
            if !present.is_wrapped() {
                continue;
            }
            let body = present.body_id();
            let Some(motion) = world.motion(body) else {
                continue;
            };
            let margin = present.half.x * 0.75;
            let supported = panels.iter().any(|&(a, b)| {
                if motion.position.x < a.x + margin || motion.position.x > b.x - margin {
                    return false;
                }
                let surface_y = panel_y_at(a, b, motion.position.x);
                motion.position.y - present.half.y >= surface_y - 0.35
            });
            if supported {
                continue;
            }
            let mut best_x = motion.position.x;
            let mut best_y = layout.floor_y;
            let mut best_dist = f32::INFINITY;
            for &(a, b) in &panels {
                let lo = (a.x + margin + 0.25).min((a.x + b.x) * 0.5);
                let hi = (b.x - margin - 0.25).max((a.x + b.x) * 0.5);
                let clamped = motion.position.x.clamp(lo, hi);
                let dist = (clamped - motion.position.x).abs();
                if dist < best_dist {
                    best_dist = dist;
                    best_x = clamped;
                    best_y = panel_y_at(a, b, clamped);
                }
            }
            let safe_y = motion.position.y.max(best_y + present.half.y + 0.04);
            world.set_pose(body, Vec2::new(best_x, safe_y), motion.angle * 0.4, true);
            world.set_velocity(
                body,
                Vec2::new(0.0, motion.linear_velocity.y.max(0.0)),
                motion.angular_velocity * 0.3,
                true,
            );
        }
    }

    /// Advance unwrapping animations, visitor contact detection, cliff
    /// retirement, and 2:00 PM turn-to-dirt crumble. Returns world-space `x`
    /// coordinates of boxes that just finished turning to dirt so `ClockState`
    /// can deposit real `CLOCK_DIRT` into `SoilHabitat`.
    pub(crate) fn step(
        &mut self,
        arena: &mut ClockArena,
        layout: Layout,
        visitors: &[(Vec2, f32)],
        can_unwrap: bool,
        trigger_dirt: bool,
    ) -> Vec<f32> {
        self.step_effects(layout.floor_y);
        let mut dirt_xs = Vec::new();
        if self.items.is_empty() {
            self.decay_preview = false;
            return dirt_xs;
        }
        let Some(world) = arena.held_mut(Owner::Presents) else {
            self.items.clear();
            self.placed_on = None;
            self.unwrap_preview = false;
            self.decay_preview = false;
            return dirt_xs;
        };

        if trigger_dirt {
            for item in &mut self.items {
                if !matches!(item.state, PresentState::TurningToDirt { .. }) {
                    item.state = PresentState::TurningToDirt {
                        delay: (item.slot as u16) * 10,
                        tick: 0,
                    };
                }
            }
        }

        let floor_cutoff = layout.bounds_min.y - 6.0;
        let mut i = 0;
        while i < self.items.len() {
            self.items[i].sparkle_ticks = self.items[i].sparkle_ticks.saturating_sub(1);
            let present = self.items[i];
            let body = present.body_id();
            let Some(motion) = world.motion(body) else {
                self.items.swap_remove(i);
                continue;
            };
            if motion.position.y < floor_cutoff {
                world.remove_entity(present.entity_id());
                self.items.swap_remove(i);
                continue;
            }

            match present.state {
                PresentState::Wrapped => {
                    if can_unwrap {
                        let box_r = present.half.x.max(present.half.y);
                        if let Some(&(v_pos, _)) = visitors.iter().find(|&&(v_pos, v_r)| {
                            (motion.position - v_pos).length() <= box_r + v_r
                        }) {
                            self.items[i].state = PresentState::Opening { tick: 0 };
                            let away = (motion.position.x - v_pos.x).signum();
                            let dir = if away == 0.0 { 1.0 } else { away };
                            world.set_velocity(
                                body,
                                Vec2::new(
                                    motion.linear_velocity.x + dir * 1.4,
                                    motion.linear_velocity.y.max(0.0) + 3.1,
                                ),
                                motion.angular_velocity + dir * 2.0,
                                true,
                            );
                            self.spawn_unwrap_burst(present, motion.position, motion.angle, dir);
                        }
                    }
                    i += 1;
                }
                PresentState::Opening { tick } => {
                    let next = tick.saturating_add(1);
                    if next >= OPENING_TICKS {
                        self.items[i].state = PresentState::Opened;
                    } else {
                        self.items[i].state = PresentState::Opening { tick: next };
                    }
                    i += 1;
                }
                PresentState::Opened => {
                    i += 1;
                }
                PresentState::TurningToDirt { delay, tick } => {
                    if delay > 0 {
                        self.items[i].state = PresentState::TurningToDirt {
                            delay: delay - 1,
                            tick,
                        };
                        i += 1;
                    } else {
                        let next = tick.saturating_add(1);
                        if next.is_multiple_of(4) {
                            self.spawn_dirt_motes(motion.position, present.half);
                        }
                        // Settle gently onto the floor as the box crumbles into earth.
                        world.set_velocity(
                            body,
                            motion.linear_velocity * 0.82,
                            motion.angular_velocity * 0.75,
                            true,
                        );
                        if next >= DIRT_TICKS {
                            dirt_xs.push(motion.position.x);
                            world.remove_entity(present.entity_id());
                            self.items.swap_remove(i);
                        } else {
                            self.items[i].state = PresentState::TurningToDirt {
                                delay: 0,
                                tick: next,
                            };
                            i += 1;
                        }
                    }
                }
            }
        }

        if self.items.is_empty() {
            self.placed_on = None;
            self.unwrap_preview = false;
            self.decay_preview = false;
            arena.release(Owner::Presents);
        }
        dirt_xs
    }

    fn next_unit(&mut self) -> f32 {
        self.effect_seq = self.effect_seq.wrapping_add(1);
        let mut x = self.effect_seq.wrapping_mul(0x9e37_79b9);
        x ^= x >> 16;
        x = x.wrapping_mul(0x7feb_352d);
        x ^= x >> 15;
        (x & 0x00ff_ffff) as f32 / (1u32 << 24) as f32
    }

    fn spawn_unwrap_burst(&mut self, present: Present, pos: Vec2, angle: f32, dir: f32) {
        let up = Vec2::new(-libm::sinf(angle), libm::cosf(angle));
        let lid_pos = pos + up * (present.half.y * 0.9);
        let lid_vx = dir * 3.8 + (self.next_unit() - 0.5) * 2.0;
        let lid_vy = 9.8 + self.next_unit() * 2.5;
        let lid_spin = -dir * (6.5 + self.next_unit() * 3.5);
        self.lids.push(FlyingLid {
            pos: lid_pos,
            vel: Vec2::new(lid_vx, lid_vy),
            angle,
            spin: lid_spin,
            half_x: present.half.x * 1.04,
            half_y: (present.half.y * 0.30).max(0.22),
            style: present.style,
            age: 0,
            life: 72,
        });

        for k in 0..16u8 {
            if self.confetti.len() >= MAX_CONFETTI {
                self.confetti.remove(0);
            }
            let spread = (self.next_unit() - 0.5) * 1.4;
            let a = std::f32::consts::FRAC_PI_2 + spread;
            let speed = 5.5 + self.next_unit() * 6.5;
            let ox = (self.next_unit() - 0.5) * present.half.x;
            let c_angle = self.next_unit() * TAU;
            let c_spin = (self.next_unit() - 0.5) * 14.0;
            let c_size = 0.16 + self.next_unit() * 0.14;
            let c_life = 52 + (self.next_unit() * 28.0) as u16;
            self.confetti.push(Confetti {
                pos: lid_pos + Vec2::new(ox, 0.0),
                vel: Vec2::new(libm::cosf(a) * speed, libm::sinf(a) * speed),
                angle: c_angle,
                spin: c_spin,
                color_idx: k % 6,
                size: c_size,
                age: 0,
                life: c_life,
            });
        }
    }

    fn spawn_dirt_motes(&mut self, pos: Vec2, half: Vec2) {
        for _ in 0..2 {
            if self.dirt_motes.len() >= MAX_DIRT_MOTES {
                self.dirt_motes.remove(0);
            }
            let ox = (self.next_unit() - 0.5) * 2.1 * half.x;
            let oy = (self.next_unit() - 0.3) * 1.5 * half.y;
            let vx = (self.next_unit() - 0.5) * 1.6;
            let vy = 0.8 + self.next_unit() * 1.4;
            let size = 0.11 + self.next_unit() * 0.12;
            let life = 32 + (self.next_unit() * 18.0) as u16;
            self.dirt_motes.push(DirtMote {
                pos: pos + Vec2::new(ox, oy),
                vel: Vec2::new(vx, vy),
                size,
                age: 0,
                life,
            });
        }
    }

    fn step_effects(&mut self, floor_y: f32) {
        let g = engine_rapier::SURFACE_GRAVITY;
        for lid in &mut self.lids {
            lid.age = lid.age.saturating_add(1);
            lid.vel.y -= g * DT;
            lid.vel *= 0.985;
            lid.pos += lid.vel * DT;
            lid.angle += lid.spin * DT;
            if lid.pos.y < floor_y + lid.half_y {
                lid.pos.y = floor_y + lid.half_y;
                lid.vel.y = lid.vel.y.abs() * 0.28;
                lid.vel.x *= 0.72;
                lid.spin *= 0.65;
            }
        }
        self.lids.retain(|l| l.age < l.life);

        for c in &mut self.confetti {
            c.age = c.age.saturating_add(1);
            c.vel.y -= g * 0.48 * DT;
            c.vel *= 0.96;
            c.pos += c.vel * DT;
            c.angle += c.spin * DT;
        }
        self.confetti
            .retain(|c| c.age < c.life && c.pos.y >= floor_y - 1.0);

        for m in &mut self.dirt_motes {
            m.age = m.age.saturating_add(1);
            m.vel.y -= g * 0.68 * DT;
            m.pos += m.vel * DT;
            if m.pos.y < floor_y {
                m.pos.y = floor_y;
                m.vel = Vec2::ZERO;
            }
        }
        self.dirt_motes.retain(|m| m.age < m.life);
    }

    /// Assign an expiration anchor date to presents created while time was
    /// unknown once a trusted calendar reading arrives.
    pub(crate) fn adopt_date_if_missing(&mut self, date: ClockDate) {
        if !self.items.is_empty() && self.placed_on.is_none() {
            self.placed_on = Some(date);
        }
    }

    /// Whether the current calendar date is past the retention window for
    /// these presents. Christmas Eve / Christmas Day presents stay through
    /// December 25 (turning to dirt at 14:00) and clear if the clock jumps
    /// straight to December 26 (or later). Manual previews on other dates stay
    /// for that day and clear when the date advances.
    pub(crate) fn should_expire(&self, date: ClockDate) -> bool {
        let Some(placed) = self.placed_on else {
            return false;
        };
        let keep_until = if placed.month() == 12 && matches!(placed.day(), 24 | 25) {
            ClockDate::new(placed.year(), 12, 25).unwrap_or(placed)
        } else {
            placed
        };
        date.ordinal() > keep_until.ordinal()
    }

    /// Remove every present body, clear transient effects, and release
    /// `Owner::Presents`.
    pub(crate) fn clear(&mut self, arena: &mut ClockArena) {
        if let Some(world) = arena.held_mut(Owner::Presents) {
            for present in &self.items {
                world.remove_entity(present.entity_id());
            }
        }
        self.items.clear();
        self.lids.clear();
        self.confetti.clear();
        self.dirt_motes.clear();
        self.placed_on = None;
        self.unwrap_preview = false;
        self.decay_preview = false;
        if arena.holds(Owner::Presents) {
            arena.release(Owner::Presents);
        }
    }

    /// Live rigid-body poses for rendering and inspection.
    pub(crate) fn poses<'a>(
        &'a self,
        world: &'a PhysicsWorld,
    ) -> impl Iterator<Item = (Present, Vec2, f32)> + 'a {
        self.items.iter().filter_map(|&present| {
            let motion = world.motion(present.body_id())?;
            Some((present, motion.position, motion.angle))
        })
    }
}
