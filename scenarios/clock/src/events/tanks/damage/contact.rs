//! A loose piece in the duel's one contact pass, then the effects of shells
//! that stopped on it. A hard landing and a direct hit have separate budgets.
use super::*;
use engine_material::{Region, Section, point_velocity};
use engine_rapier::{
    cannon,
    world::{
        loading::charges::{ContactSurface, ContactSurfaces, Depth},
        weapon::{Reachable, Recipient, Recipients, body_push, bought},
    },
};
use scenario_scorched_earth::host::{HostError, Impact};

// A square of rock with one metre of depth into the screen.
const THICKNESS: f32 = 1.0;
// One third of a full payload after pushing, accumulated over direct
// strikes. A glancing hit stops less. This is a Clock gameplay choice.
const BREAK_WORK: f32 = cannon::PAYLOAD / 3.0;

impl Crack {
    // Each cut is half as long in a quarter, through the same depth of rock.
    fn cost(self) -> f32 {
        BREAK_WORK / (1u32 << self.depth) as f32
    }

    fn next(self) -> Option<Self> {
        let depth = self.depth + 1;
        (depth < MAX_SPLITS).then_some(Self {
            depth,
            ..Self::default()
        })
    }
}

fn index_of(entity: PhysicsId) -> Option<usize> {
    canonical::TANKS_CELLS
        .contains(&entity.value())
        .then(|| (entity.value() - canonical::TANKS_CELLS.start) as usize)
}

impl ContactSurfaces for Damage {
    fn surface(&self, source: ContactSource) -> Option<ContactSurface> {
        let side = if source.region.id.entity == super::super::digits::BODY {
            2.0 * CELL_HALF * self.pitch
        } else {
            // A slot can be reused mid-fight. Check the binding's generation.
            self.blocks
                .get(index_of(source.region.id.entity)?)?
                .as_ref()
                .filter(|b| b.contact == source)?
                .side
        };
        Some(ContactSurface {
            region: Region::new(ROCK, side * side * THICKNESS).ok()?,
            thickness: THICKNESS,
            depth: Depth::Patch(Some(side)),
            // A corner still bears on a finite patch of the soil.
            radius: Some(side / 16.0),
        })
    }

    // Loose blocks only split from direct shell hits, and standing face cells
    // knock loose by physical impact impulse. Pricing them as shielded rock
    // still lets tank armor and frames absorb their own shares of a strike.
    fn protected(&self, _source: ContactSource) -> bool {
        true
    }
    fn absorb(&mut self, _source: ContactSource, _work: f32) {}
}

// A shell hits the actual square. Its burst sees the inscribed circle, the
// same approximation the duel makes for cover from other solid bodies.
struct Cover(Vec<Reachable>);

impl Recipients for Cover {
    fn near(&self, center: Vec2, radius: f32) -> Vec<Reachable> {
        self.0
            .iter()
            .copied()
            .filter(|c| c.center.distance_to(center) <= radius + c.radius)
            .collect()
    }

    fn region(&self, _key: u64) -> Option<(Region, Section)> {
        None
    }
    fn absorb(&mut self, _key: u64, _work: f32) {}
}

impl Damage {
    /// First strike, current center and fraction of the way to splitting.
    pub fn cracks(&self) -> impl Iterator<Item = (Vec2, Vec2, f32)> + '_ {
        self.blocks.iter().flatten().filter_map(|b| {
            let crack = b.crack?;
            (crack.work > 0.0).then(|| {
                (
                    b.position + crack.local.rotate_radians(b.angle),
                    b.position,
                    crack.work / crack.cost(),
                )
            })
        })
    }

    pub fn finish_step(
        &mut self,
        world: &mut PhysicsWorld,
        duel: &mut HostedDuel,
        surfaces: &mut SurfaceLedger,
    ) -> Result<(), HostError> {
        let mut cover = Cover(Vec::new());
        if duel.active_shells() > 0 {
            // The drawing still describes the last tick. Use the solved poses.
            for (index, block) in self.blocks.iter().enumerate() {
                let Some(block) = block else { continue };
                let id = body(index);
                cover.0.push(Reachable {
                    recipient: Recipient::Unmodeled(id),
                    center: world.motion(id).expect("a loose cell").position,
                    radius: block.side * 0.5,
                    thickness: THICKNESS,
                });
            }
        }
        duel.finish_step_among(world, &mut cover, self)?;
        if self.blocks.iter().all(Option::is_none) {
            return Ok(());
        }
        for hit in duel.impacts() {
            self.strike(world, duel.placement(), hit);
        }
        // All the rays above saw the same bodies, including simultaneous
        // strikes. Replace a broken cell only once, after both have landed.
        if !duel.impacts().is_empty() {
            for index in 0..self.blocks.len() {
                if let Some(crack) = self.blocks[index].as_ref().and_then(|b| b.crack)
                    && crack.work >= crack.cost()
                {
                    self.split(
                        world,
                        surfaces,
                        index,
                        crack.work - crack.cost(),
                        duel.placement().debris_speed(),
                    );
                }
            }
        }
        Ok(())
    }

    /// Spend each piece's share once, first on motion, then on a crack
    /// in the cell the shell actually struck.
    fn strike(&mut self, world: &mut PhysicsWorld, placement: &Placement, hit: &Impact) {
        let impulse = placement.debris_impulse(hit.point);
        for &(id, share) in &hit.intercepted {
            let energy = share * placement.scale.powi(4);
            let Some((delta, cost)) = body_push(world, id, impulse) else {
                continue;
            };
            let paid = cost.min(energy);
            if paid > 0.0 {
                world.apply_velocity_delta(id, bought(delta, cost, paid), true);
            }
            if id.entity == hit.collider.entity
                && let Some(index) = index_of(id.entity)
                && let Some(crack) = self.blocks[index].as_mut().and_then(|b| b.crack.as_mut())
            {
                if crack.work == 0.0 {
                    let pose = world.motion(id).unwrap();
                    crack.local = (hit.point - pose.position).rotate_radians(-pose.angle);
                }
                crack.work += energy - paid;
            }
        }
    }

    /// The original 12 slots stay available for new cells, even while a
    /// broken cell is in play.
    pub(super) fn spare_slot(&mut self) -> usize {
        if let Some(free) = self.blocks[MAX_LOOSE..].iter().position(Option::is_none) {
            return MAX_LOOSE + free;
        }
        assert!(self.blocks.len() < MAX_BLOCKS);
        self.blocks.push(None);
        self.blocks.len() - 1
    }

    pub(super) fn split(
        &mut self,
        world: &mut PhysicsWorld,
        surfaces: &mut SurfaceLedger,
        index: usize,
        surplus: f32,
        speed_limit: f32,
    ) {
        let block = self.blocks[index].take().unwrap();
        let id = body(index);
        let motion = world.motion(id).unwrap();
        let mass = world.body_mass(id).unwrap();
        let side = block.side * 0.5;
        let crack = block.crack.expect("a breakable piece").next();
        // Equal opposite kicks, paid from the work left after the break.
        // The pieces spread no faster than the duel's ordinary debris.
        let speed = (2.0 * surplus / mass).sqrt().min(speed_limit);
        assert!(world.remove_entity(id.entity));
        for k in 0..4 {
            let at = if k == 0 { index } else { self.spare_slot() };
            let offset = Vec2::new(
                if k & 1 == 0 { -0.5 } else { 0.5 },
                if k & 2 == 0 { -0.5 } else { 0.5 },
            )
            .rotate_radians(motion.angle)
                * side;
            let position = motion.position + offset;
            let linear_velocity =
                point_velocity(motion.linear_velocity, motion.angular_velocity, offset)
                    + offset.normalized() * speed;
            let contact = insert_block(
                world,
                at,
                side,
                BodyMotion {
                    position,
                    linear_velocity,
                    ..motion
                },
            );
            let surface = if k == 0 {
                block.surface
            } else {
                surfaces.admit(block.home.0, block.home.1, SurfaceSource::Rigid)
            };
            let clearing = if block.clearing.is_empty() {
                Vec::new()
            } else {
                let half = side * 0.5;
                let square = vec![
                    Vec2::new(-half, -half),
                    Vec2::new(half, -half),
                    Vec2::new(half, half),
                    Vec2::new(-half, half),
                ];
                let child_entity = body(at).entity;
                let overlapping: Vec<PhysicsId> = world
                    .current_polygon_obstacles(
                        position,
                        motion.angle,
                        &[square],
                        CollisionGroups::new(u32::MAX, !crate::arena::SPIDER_SURFACE),
                        &[child_entity],
                    )
                    .into_iter()
                    .next()
                    .map(|(_, blockers)| blockers.into_iter().map(|c| c.entity).collect())
                    .unwrap_or_default();
                let mut kept = Vec::new();
                for &actor in &block.clearing {
                    if overlapping.contains(&actor) && world.add_pass_through(child_entity, actor) {
                        kept.push(actor);
                    }
                }
                kept
            };
            self.blocks[at] = Some(Block {
                home: block.home,
                surface,
                contact,
                side,
                crack,
                position,
                angle: motion.angle,
                clearing,
            });
        }
    }
}
