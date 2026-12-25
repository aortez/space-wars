//! Loose grass uses the room's gravity and the existing material transforms.
//! A group keeps its own offsets in flight and retires only after the plants
//! runtime has paid for and attached its new root.
use super::*;
use crate::grass::surfaces::Surface;
use plants::grass::{
    rooting::{self, Point, Points, Recovery, Site},
    transfer::Destination,
};

const ROW: i32 = SOIL_DEPTH_CELLS as i32 - 1;

#[derive(Clone)]
struct Member {
    id: u64,
    delta: [i32; 2],
}

#[derive(Clone)]
struct Piece {
    members: Vec<Member>,
    position: Vec2,
    velocity: Vec2,
    angle: f32,
    row: i32,
    // Contact in the material frame, independent of the arena and event.
    rest: Option<(i32, f32)>,
}

impl Piece {
    fn position(&self, delta: [i32; 2]) -> Vec2 {
        self.position
            + Vec2::new(delta[0] as f32, delta[1] as f32).rotate_radians(self.angle)
                * SOIL_CELL_SIZE
    }

    fn interrupt(&mut self, policy: &mut Recovery) {
        self.rest = None;
        for m in &self.members {
            policy.interrupt(m.id);
        }
    }

    fn follow(&mut self, soil: &SoilHabitat) -> Option<()> {
        let (x, offset) = self.rest?;
        let surface = soil.bank(x)?;
        let center = soil.world_point([x, self.row])?;
        // An upright clipping can't bridge two separating panels.
        for m in &self.members {
            let cell = [x + m.delta[0], self.row + m.delta[1]];
            soil.bank(cell[0])?;
            let expected = center
                + Vec2::new(m.delta[0] as f32, m.delta[1] as f32).rotate_radians(surface.angle)
                    * soil.cell();
            if (soil.world_point(cell)? - expected).length() > SOIL_EDGE_SLACK {
                return None;
            }
        }
        self.angle = surface.angle;
        self.position = center + Vec2::X.rotate_radians(self.angle) * offset;
        Some(())
    }

    // Intersect the path with a soil row in each floor panel's own frame.
    // A fast glancing pass keeps its tangential motion. First impact never
    // earns a whole frame of contact time.
    fn fly(&mut self, soil: &SoilHabitat, previous: &[Surface], dt: f32) {
        let gravity = Vec2::Y * -engine_rapier::SURFACE_GRAVITY;
        let start = self.position;
        self.position += (self.velocity + gravity * (0.5 * dt)) * dt;
        self.velocity += gravity * dt;
        let level = soil.surface_line() + (self.row as f32 - ROW as f32 - 0.5) * soil.cell();
        let mut first = 2.;
        let mut hit = None;
        for surface in &soil.surfaces {
            let old = previous
                .iter()
                .find(|old| old.left == surface.left && old.right == surface.right)
                .unwrap_or(surface);
            let a = old.unmap(start);
            let b = surface.unmap(self.position);
            if a.y < level - SOIL_EDGE_SLACK || b.y > level || a.y <= b.y {
                continue;
            }
            let u = ((a.y - level) / (a.y - b.y)).max(0.);
            let x = a.x + (b.x - a.x) * u;
            let col = soil.column_at(x);
            if u < first && soil.bank(col) == Some(*surface) {
                first = u;
                let at = Vec2::new(x, level);
                let carried = (surface.map(at) - old.map(at)) / dt;
                hit = Some((surface, col, x, carried));
            }
        }
        let Some((surface, col, x, carried)) = hit else {
            return;
        };
        let tangent = Vec2::X.rotate_radians(surface.angle);
        let normal = Vec2::Y.rotate_radians(surface.angle);
        let relative = self.velocity - carried;
        let along = relative.dot(tangent);
        let brake = relative.dot(normal).abs();
        self.position = surface.map(Vec2::new(x, level));
        self.angle = surface.angle;
        if along.abs() > brake + rooting::MAX_SPEED * soil.cell() {
            self.velocity = carried + tangent * (along - along.signum() * brake);
            return;
        }
        let center = soil.world_point([col, self.row]).unwrap();
        self.rest = Some((col, (self.position - center).dot(tangent)));
        self.velocity = carried;
    }
}

#[derive(Default)]
pub(crate) struct Clippings {
    policy: Recovery,
    pieces: Vec<Piece>,
    points: Points,
    previous: Vec<Surface>,
    // Keep the actual landing offset on a successful purchase.
    offsets: BTreeMap<u64, f32>,
    pub(crate) recovered: u64,
    active: bool,
}

impl Clippings {
    pub(super) fn offset(&self, id: u64) -> f32 {
        self.offsets.get(&id).copied().unwrap_or(0.)
    }

    pub(crate) fn len(&self) -> usize {
        self.pieces.iter().map(|p| p.members.len()).sum()
    }
    pub(crate) fn contacts(&self) -> usize {
        self.points.values().filter(|p| p.soil.is_some()).count()
    }
    pub(crate) fn pose(&self, id: u64) -> Option<(Vec2, f32)> {
        self.pieces.iter().find_map(|p| {
            let member = p.members.iter().find(|m| m.id == id)?;
            Some((p.position(member.delta), p.angle))
        })
    }
    pub(crate) fn attempt(&self, id: u64) -> Option<&rooting::Attempt> {
        self.policy.attempt(id)
    }
    pub(crate) fn cell(&self, id: u64) -> Option<[i32; 2]> {
        self.points.get(&id).map(|p| p.site.cell)
    }

    fn retire(&mut self, ids: &[u64]) {
        for id in ids {
            self.policy.interrupt(*id);
            self.points.remove(id);
        }
        self.pieces.retain_mut(|p| {
            p.members.retain(|m| !ids.contains(&m.id));
            !p.members.is_empty()
        });
    }

    pub(super) fn revalidate(&mut self, soil: &SoilHabitat, removed: &[u64]) {
        for id in removed {
            self.offsets.remove(id);
        }
        if self.pieces.is_empty() {
            return;
        }
        self.retire(removed);
        for p in &mut self.pieces {
            if p.rest.is_some() && p.follow(soil).is_none() {
                p.interrupt(&mut self.policy);
                for m in &p.members {
                    self.points.remove(&m.id);
                }
            }
        }
    }
}

fn traits() -> Traits {
    Traits {
        max_tissues: MAX_GRASS_TISSUES,
        ..Traits::default()
    }
}

impl ClockPlants {
    /// A cut can strand a runner or blade with no living root even if the
    /// dirt under it survived. Keep all finite shares and the original IDs.
    pub(super) fn release(
        &mut self,
        soil: &SoilHabitat,
        lifted: &[u64],
        velocity: Vec2,
        elapsed: u128,
    ) {
        let old = self.plants.observe();
        let transfer = self.plants.transfer_ground_plants(|t| {
            if lifted.contains(&t.id) {
                Destination::Free
            } else {
                Destination::Attached(t.support.unwrap(), t.cell)
            }
        });
        if transfer.released.is_empty() {
            return;
        }
        let env = HostEnvironment::new(
            soil,
            self.availability,
            BTreeMap::new(),
            None,
            None,
            BTreeSet::new(),
        );
        let clips = &mut self.clips;
        if !clips.active && elapsed != 0 {
            // Prime the already elapsed fraction of the host's single tick.
            let part = Duration::from_nanos(elapsed as u64);
            clips
                .policy
                .advance_on(&self.plants, &traits(), |_| &env, &clips.points, part, part)
                .unwrap();
        }
        if !clips.active {
            clips.previous.clone_from(&soil.surfaces);
        }
        clips.active = true;
        for group in transfer.released {
            let tissue = |id: &u64| old.tissues.iter().find(|t| t.id == *id).unwrap();
            let base = group.iter().map(tissue).min_by_key(|t| t.cell[1]).unwrap();
            let Some(position) = soil.world_point(base.cell) else {
                self.plants.remove_many(&group).unwrap();
                continue;
            };
            let angle = soil.surface_at(base.cell[0]).unwrap().angle;
            let offset = clips.offset(base.id);
            let position = position + Vec2::X.rotate_radians(angle) * offset;
            for id in &group {
                clips.offsets.remove(id);
            }
            let kicked = group.iter().any(|id| lifted.contains(id));
            let row = if base.role == Role::Shoot {
                ROW + 1
            } else {
                ROW
            };
            let members = group
                .iter()
                .map(|id| {
                    let t = tissue(id);
                    let e = env.exposure(t);
                    if e.dirt_contact {
                        clips.policy.release(t, [e.nutrients, e.water]);
                    }
                    Member {
                        id: *id,
                        delta: [t.cell[0] - base.cell[0], t.cell[1] - base.cell[1]],
                    }
                })
                .collect();
            let resting = !kicked && base.cell[1] == row && soil.bank(base.cell[0]).is_some();
            clips.pieces.push(Piece {
                members,
                position,
                angle,
                row,
                velocity: if kicked { velocity } else { Vec2::ZERO },
                rest: resting.then_some((base.cell[0], offset)),
            });
        }
    }

    pub(crate) fn advance_clips(
        &mut self,
        soil: &SoilHabitat,
        physical: Duration,
        biology: Duration,
    ) {
        let clips = &mut self.clips;
        if !clips.active {
            return;
        }
        let env = HostEnvironment::new(
            soil,
            self.availability,
            BTreeMap::new(),
            self.lit_columns.as_deref(),
            None,
            BTreeSet::new(),
        );
        let mut gone = Vec::new();
        clips.points.clear();
        for p in &mut clips.pieces {
            if p.rest.is_none() {
                p.fly(soil, &clips.previous, physical.as_secs_f32());
                if p.position.y < soil.surface_line() - 60. * soil.cell() {
                    gone.extend(p.members.iter().map(|m| m.id));
                }
                continue;
            }
            if p.follow(soil).is_none() {
                p.interrupt(&mut clips.policy);
                continue;
            }
            let (x, offset) = p.rest.unwrap();
            for m in &p.members {
                let cell = [x + m.delta[0], p.row + m.delta[1]];
                let site = Site {
                    support: soil.material_support(),
                    cell,
                    up: [0, 1],
                };
                // The clamped contact is stationary in the material frame.
                // The upper row and the tip must both be real, retained dirt.
                let dirt = env.roots.space_available(cell, Role::Root, 1);
                clips.points.insert(
                    m.id,
                    Point {
                        site,
                        offset: Vec2::X * (offset / soil.cell()),
                        relative_speed: 0.,
                        soil: dirt.then_some(self.availability),
                    },
                );
            }
        }
        clips.previous.clone_from(&soil.surfaces);
        if !gone.is_empty() {
            clips.retire(&gone);
            self.plants.remove_many(&gone).unwrap();
        }
        clips
            .policy
            .advance_on(
                &self.plants,
                &traits(),
                |_| &env,
                &clips.points,
                physical,
                biology,
            )
            .expect("one Clock physiology interval");
    }
}

impl Clippings {
    pub(super) fn tick(
        &mut self,
        plants: &mut Plants,
        env: &impl Environment,
        intents: &[plants::Intent],
        room: usize,
        tick: u64,
    ) {
        if !self.active {
            plants
                .tick(tick, false, 1, intents, env)
                .expect("shared paid Clock physiology");
            return;
        }
        // The grass budget counts every loose piece. At most one ready
        // component gets the remaining work slot, after ordinary growth.
        let mut traits = traits();
        if room == 0 {
            traits.max_tissues = 0;
        }
        let parent = self.policy.ready(&traits, tick).map(|(id, _)| id);
        let groups = self
            .policy
            .tick_on(plants, &traits, intents, env, &self.points, parent)
            .expect("one paid Clock physiology tick");
        for group in groups {
            for &id in &group {
                self.offsets
                    .insert(id, self.points[&id].offset.x * SOIL_CELL_SIZE);
            }
            self.recovered += 1;
            self.retire(&group);
        }
        self.active = !self.pieces.is_empty();
    }

    pub(super) fn exposure(&self, t: &Tissue, e: Exposure) -> Exposure {
        if t.support.is_some() {
            e
        } else {
            self.policy.exposure(t, e)
        }
    }
}

#[cfg(test)]
mod tests;
