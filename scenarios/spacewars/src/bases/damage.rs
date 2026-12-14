//! A base has one region. Each adapter reports the irreversible work it
//! actually delivered. Retirement waits until all sources have finished.

use super::*;
use crate::{
    Allegiance, Color, DebrisKind, DebrisState, SpacewarsState,
    physics::PhysicsLifecycle,
    surface_sortie::asteroids,
    tanks::{TANK_HEALTH, TankDamage, TankDamageCause},
};
use engine_material::Impact;
use engine_rapier::world::loading::EpisodeId;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DamageSource {
    Laser {
        shooter: usize,
    },
    Shot {
        shell: u64,
        side: Option<Allegiance>,
    },
    Blast {
        shell: u64,
        side: Option<Allegiance>,
    },
    Impact {
        other: PhysicsId,
        episode: EpisodeId,
        load: Impact,
        width: f32,
        peak_stress: f32,
    },
    Load {
        other: PhysicsId,
        episode: EpisodeId,
        force: f32,
        width: f32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BaseDamage {
    pub id: BaseId,
    pub tick: u64,
    pub source: DamageSource,
    pub work: f64,
    pub integrity: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BaseLoss {
    pub home: usize,
    pub last_hit: BaseDamage,
    pub motion: BodyMotion,
    pub pieces: usize,
    /// Final economic balance. No inventory transfers to the wreckage.
    pub lost: stores::BaseStores,
}

impl Bases {
    pub(crate) fn begin_step(&mut self, tick: u64, debris: &mut [DebrisState]) {
        self.damage.clear();
        self.losses.clear();
        if self.wrecks.is_empty() {
            return;
        }
        // A piece may already have worn away or left the arena.
        let mut live = BTreeMap::new();
        for piece in debris {
            if let Some(&since) = self.wrecks.get(&piece.physics_id) {
                if tick.saturating_sub(since) >= asteroids::MAX_AGE_TICKS {
                    piece.dead = true;
                } else if !piece.dead {
                    live.insert(piece.physics_id, since);
                }
            }
        }
        self.wrecks = live;
    }

    pub(crate) fn wreck_count(&self) -> usize {
        self.wrecks.len()
    }

    pub(crate) fn regions(&self) -> Vec<(u64, Region)> {
        self.live
            .values()
            .map(|b| (b.id.entity().value(), b.region))
            .collect()
    }

    pub(crate) fn charge(&mut self, id: BaseId, tick: u64, source: DamageSource, work: f32) {
        if work <= 0.0 {
            return;
        }
        let Some(b) = self
            .live
            .values_mut()
            .find(|b| b.id == id && !b.region.failed())
        else {
            return;
        };
        let before = b.region.remaining_precise();
        b.region.absorb(work).expect("work from the material law");
        let damage = BaseDamage {
            id,
            tick,
            source,
            work: before - b.region.remaining_precise(),
            integrity: b.region.normalized_health(),
        };
        b.last_damage = Some(damage);
        self.damage.push(damage);
    }
}

impl SpacewarsState {
    /// Resolve the loss against the actual failing body, after all ordinary
    /// hits but before retiring either actor. A lethal hit on the tank has
    /// already spent its armor and so keeps its own cause of death.
    pub(crate) fn destroy_unfinished_tanks(&mut self) {
        let p = &mut self.physics;
        let failed: Vec<_> = p
            .tanks
            .assembling()
            .filter_map(|(id, site)| {
                let base = p.bases.live.get(&site.home)?;
                (base.id == site.base && base.region.failed()).then_some(id)
            })
            .collect();
        for id in failed {
            p.tanks.damage(
                id,
                TankDamage {
                    tick: self.tick + 1,
                    cause: TankDamageCause::BaseDestroyed,
                    amount: TANK_HEALTH,
                    source: None,
                },
            );
        }
    }

    fn wreck_room(&self) -> usize {
        let occupied = self
            .debris
            .iter()
            .filter(|d| !d.dead && d.kind != DebrisKind::Shell)
            .count();
        asteroids::MAX_LIVE.saturating_sub(occupied)
    }

    /// Repeatable builds share the base rubble budget and expiry. Reserve
    /// IDs now, keeping the normal next-step physics admission for a tank.
    pub(crate) fn insert_outpost_tank_wreck(&mut self, at: usize, mut pieces: Vec<DebrisState>) {
        if pieces.is_empty() {
            return;
        }
        pieces.truncate(self.wreck_room());
        for piece in &mut pieces {
            piece.physics_id = self.physics.allocate_debris_id();
            self.physics
                .bases
                .wrecks
                .insert(piece.physics_id, piece.spawn_tick + 1);
        }
        self.debris.splice(at..at, pieces);
    }

    pub(crate) fn finish_base_damage(&mut self, lifecycle: &mut PhysicsLifecycle) {
        let failed: Vec<_> = self
            .physics
            .bases
            .live
            .iter()
            .filter(|(_, b)| b.region.failed())
            .map(|(&home, b)| (home, b.id, b.last_damage.unwrap()))
            .collect();
        if failed.is_empty() {
            return;
        }
        // Apply the material arena's live limit across planets. Count the
        // other physical rubble and arrivals before admitting any new piece.
        let mut slots = self.wreck_room();
        for (home, id, last_hit) in failed {
            let motion = self.physics.world.motion(id.body()).unwrap();
            let mut pieces = breakup(&self.physics.world, id, motion, slots.min(8));
            slots -= pieces.len();
            let lost = self.physics.bases.live[&home].stores.read(false);
            assert!(self.physics.retire_base(id));
            lifecycle.removed += 1;
            // Give the pieces real bodies now. A later site query must see
            // them even before the next solver step updates its broad phase.
            for piece in &mut pieces {
                piece.spawn_tick = self.tick;
            }
            self.physics
                .admit_debris(self.tick + 1, &mut pieces, lifecycle);
            for piece in &pieces {
                self.physics
                    .bases
                    .wrecks
                    .insert(piece.physics_id, self.tick + 1);
            }
            self.physics.bases.losses.push(BaseLoss {
                home,
                last_hit,
                motion,
                pieces: pieces.len(),
                lost,
            });
            self.debris.extend(pieces);
        }
    }
}

/// Split the two long beams diagonally and keep one triangular shard of
/// each pad and lintel. Even with a pilot inside, every new shape lies in
/// the old solid. Each takes its parent's velocity at its own centroid.
fn breakup(world: &PhysicsWorld, id: BaseId, motion: BodyMotion, limit: usize) -> Vec<DebrisState> {
    let mut pieces = Vec::with_capacity(limit);
    for index in [2, 3, 0, 1, 4, 5] {
        let part = PARTS[index];
        let [a, b, c, d] = part.corners();
        let count = if matches!(index, 2 | 3) { 2 } else { 1 };
        for vertices in [[a, b, c], [a, c, d]].into_iter().take(count) {
            if pieces.len() == limit {
                return pieces;
            }
            let center = crate::polygon_center(&vertices);
            let position = motion.position + center.rotate_radians(motion.angle);
            let mut piece = DebrisState::new_fragment(
                position,
                vertices.map(|v| v - center),
                world.velocity_at_point(id.body(), position).unwrap(),
                motion.angular_velocity,
                Color::scale_255(106., 139., 155.),
            );
            piece.rotation_radians = motion.angle;
            piece.inertial_mass = Some(
                4.0 * part.half.x * part.half.y * crate::integrity::BASE_FRAME.density
                    / count as f32,
            );
            pieces.push(piece);
        }
    }
    pieces
}
