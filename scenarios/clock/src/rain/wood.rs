//! Each short cut can displace runoff and intercept drops. A digit
//! pool needs one snapshot of all its pieces, even after the pilot leaves.
use super::{RainArena, RainEvent};
use crate::evergreen::Evergreen;
use engine_core::Vec2;
use engine_rapier::{
    spaceling::SpacelingSpec,
    tree::LooseWood,
    world::{BodyId, BodyKind, ColliderId, ColliderRole, PhysicsWorld},
};
use engine_water::{
    MAX_SOLID_BOXES, Pool, SolidBox, WaterWorld,
    displacement::{DisplacementBody, DisplacementBox, MAX_DISPLACERS},
};

/// Two slots always belong to the floor panels.
const PIECES: usize = MAX_SOLID_BOXES - 2;
const CONTACT_GAP: f32 = 0.01;

/// Spend spare drop colliders on supported timber with standing room
/// above the nearest collecting surface. Keep the dry timber out
/// of the pool's displacement budget until runoff reaches it.
fn roof_over(pools: &[Pool], low: Vec2, high: Vec2) -> Option<usize> {
    let (pool, bed, surface) = pools
        .iter()
        .enumerate()
        .flat_map(|(i, p)| {
            p.columns_in_range(low.x.into(), high.x.into())
                .map(move |c| (i, c.bed as f32, c.surface as f32))
        })
        .filter(|&(_, bed, _)| bed <= low.y + CONTACT_GAP)
        .max_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.2.total_cmp(&b.2)))?;
    (low.y > surface + CONTACT_GAP && low.y - bed >= 2. * SpacelingSpec::default().half_height())
        .then_some(pool)
}

#[derive(Default)]
pub(super) struct LedgeWood {
    pieces: Vec<(usize, DisplacementBox)>,
    next: Vec<(usize, DisplacementBox)>,
    roofs: Vec<(usize, SolidBox)>,
    next_roofs: Vec<(usize, SolidBox)>,
    support_queue: Vec<BodyId>,
}

impl LedgeWood {
    pub(super) fn is_empty(&self) -> bool {
        self.pieces.is_empty() && self.roofs.is_empty()
    }

    /// Disabling a pool already cleared its occupancy in the water world.
    pub(super) fn lost_support(&mut self, water: &WaterWorld) -> bool {
        let count = self.pieces.len() + self.roofs.len();
        self.pieces
            .retain(|&(pool, _)| water.pools()[pool].enabled());
        self.roofs
            .retain(|&(pool, _)| water.pools()[pool].enabled());
        self.pieces.len() + self.roofs.len() != count
    }

    /// A plank and counterweight can fall together while still touching.
    /// Follow load-bearing contacts and intact fastenings to solid ground.
    /// A tree can be much longer than the drop collider budget. Visit each
    /// body at most once even when a joint closes a loop through a contact.
    fn supported(&mut self, world: &PhysicsWorld, timber: BodyId) -> bool {
        let queue = &mut self.support_queue;
        queue.clear();
        queue.push(timber);
        let mut next = 0;
        while let Some(&body) = queue.get(next) {
            next += 1;
            let solid = ColliderId::new(body.entity, ColliderRole::PRIMARY, 0);
            let contacts = world
                .surface_contacts(solid)
                .filter(|c| c.impulses_enabled && c.normal.y > 0.8 && c.separation <= CONTACT_GAP)
                .filter_map(|c| world.collider_body(c.collider));
            let anchors = world
                .joints_on(body)
                .filter_map(|id| world.connection(id))
                .filter(|joint| joint.body == body && joint.failure.is_none())
                .map(|joint| joint.root_body);
            for parent in contacts.chain(anchors) {
                match world.body_kind(parent) {
                    Some(BodyKind::Dynamic) => {
                        if !queue.contains(&parent) {
                            queue.push(parent);
                        }
                    }
                    Some(_) => return true,
                    None => {}
                }
            }
        }
        false
    }

    fn sync(
        &mut self,
        water: &mut WaterWorld,
        floor_pools: usize,
        world: Option<&PhysicsWorld>,
        pieces: impl Iterator<Item = LooseWood>,
    ) -> bool {
        self.next.clear();
        self.next_roofs.clear();
        if let Some(world) = world {
            let pools = water.pools();
            for piece in pieces {
                let Some((low, high)) = world.body_solid_bounds(piece.body) else {
                    continue;
                };
                let Some(pose) = world.motion(piece.body) else {
                    continue;
                };
                let wet = pools
                    .iter()
                    .enumerate()
                    .skip(floor_pools)
                    .find(|(_, pool)| {
                        pool.columns_in_range(low.x.into(), high.x.into())
                            .any(|col| {
                                low.y <= col.surface as f32 + CONTACT_GAP && high.y > col.bed as f32
                            })
                    });
                if let Some((pool, _)) = wet {
                    self.next.push((
                        pool,
                        DisplacementBox {
                            center: pose.position,
                            half_extents: piece.half,
                            angle: pose.angle,
                        },
                    ));
                    if self.next.len() == PIECES {
                        break;
                    }
                } else if self.next_roofs.len() < PIECES
                    && self.supported(world, piece.body)
                    && let Some(pool) = roof_over(pools, low, high)
                    && let Ok(roof) = SolidBox::new(pose.position, piece.half, pose.angle)
                {
                    self.next_roofs.push((pool, roof));
                }
            }
            self.next.sort_by_key(|&(pool, _)| pool);
            // Keep the original order and budget for displacing wood.
            self.next_roofs.truncate(PIECES - self.next.len());
        }
        let changed = self.next_roofs != self.roofs;
        std::mem::swap(&mut self.roofs, &mut self.next_roofs);
        if self.next == self.pieces {
            return changed;
        }
        for group in self.pieces.chunk_by(|a, b| a.0 == b.0) {
            let old = group[0].0;
            if !self.next.iter().any(|&(pool, _)| pool == old) {
                water.set_displacers(old, &[]).expect("enabled ledge");
            }
        }
        for group in self.next.chunk_by(|a, b| a.0 == b.0) {
            let pool = group[0].0;
            let mut bodies = [DisplacementBody::from(group[0].1); MAX_DISPLACERS];
            let n = occupancy(&water.pools()[pool], group, &mut bodies);
            water
                .set_displacers(pool, &bodies[..n])
                .expect("flat digit pool");
        }
        std::mem::swap(&mut self.pieces, &mut self.next);
        true
    }
}

/// The engine reserves a quarter of the basin width for free flow at
/// any orientation. Excess pieces still feel buoyancy and deflect drops.
fn occupancy(
    pool: &Pool,
    pieces: &[(usize, DisplacementBox)],
    bodies: &mut [DisplacementBody],
) -> usize {
    let spec = pool.spec();
    let width = spec.column_width * spec.bed.len() as f64;
    let mut used = 0.;
    let mut count = 0;
    for &(_, shape) in pieces {
        let half = shape.half_extents;
        let diameter = 2. * libm::hypot(f64::from(half.x), half.y.into());
        if used + diameter <= 0.75 * width && count < bodies.len() {
            bodies[count] = shape.into();
            used += diameter;
            count += 1;
        }
    }
    count
}

impl RainEvent {
    pub fn sync_wood(&mut self, world: Option<&PhysicsWorld>, grove: &[Evergreen]) {
        if matches!(self.arena, RainArena::Responsive(_))
            && self.ledge_wood.sync(
                &mut self.water,
                self.surfaces.floor_pools,
                world,
                grove.iter().flat_map(Evergreen::offcuts).copied(),
            )
        {
            self.refresh_solids();
        }
    }

    pub(super) fn refresh_solids(&mut self) {
        let RainArena::Responsive(floor) = &self.arena else {
            return;
        };
        let panels = floor.shape.panel_solids(floor.opening);
        let mut solids = [panels[0]; MAX_SOLID_BOXES];
        solids[..2].copy_from_slice(&panels);
        let wood = &self.ledge_wood.pieces;
        let mut count = 2;
        for &(_, shape) in wood {
            if count < solids.len()
                && let Ok(solid) = SolidBox::new(shape.center, shape.half_extents, shape.angle)
            {
                solids[count] = solid;
                count += 1;
            }
        }
        let roofs = &self.ledge_wood.roofs;
        for &(_, roof) in roofs {
            if count < solids.len() {
                solids[count] = roof;
                count += 1;
            }
        }
        self.water.set_solid_boxes(&solids[..count]).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ClockReading, digits, layout::Layout};
    use engine_common::{ClockRainAmount, ClockTimeFormat};
    use engine_rapier::world::{BodyId, BodyRole, BodySpec, PhysicsId};

    #[test]
    fn a_pair_and_a_separate_step_displace_their_own_pools_until_they_leave() {
        let face = |minute| {
            digits::snapshot(
                ClockReading::new(18, minute, 0).unwrap(),
                ClockTimeFormat::TwentyFourHour,
            )
        };
        let mut rain = RainEvent::new(Layout::new(16. / 9.), 42, ClockRainAmount::Light, face(8));
        let floor = rain.surfaces.floor_pools;
        let mut world = PhysicsWorld::new(Default::default());
        // Pick a cell which retires on the minute change, and one which stays.
        let next = RainEvent::new(rain.layout, 42, ClockRainAmount::Light, face(1));
        let pool = |keep| {
            (floor..rain.water.pools().len())
                .find(|&i| {
                    rain.water.pools()[i].enabled() && next.water.pools()[i].enabled() == keep
                })
                .unwrap()
        };
        let [pair, single] = [false, true].map(pool);
        let mut place = |id, i: usize, x: f32| {
            let spec = rain.water.pools()[i].spec();
            let position = Vec2::new(spec.left as f32 + x, spec.bed[0] as f32 + 0.125);
            let piece = LooseWood {
                body: BodyId::new(PhysicsId::new(id), BodyRole::PRIMARY),
                half: Vec2::new(0.25, 0.125),
                rounded: false,
            };
            assert!(piece.insert(
                &mut world,
                BodySpec {
                    position,
                    ..Default::default()
                }
            ));
            rain.water.add_to_pool(i, position.x.into(), 1.).unwrap();
            piece
        };
        let a = place(1, pair, 0.5);
        let b = place(2, single, 0.5);
        let c = place(3, pair, 1.0);
        let sync = |rain: &mut RainEvent, world: &PhysicsWorld| {
            if rain
                .ledge_wood
                .sync(&mut rain.water, floor, Some(world), [a, b, c].into_iter())
            {
                rain.refresh_solids();
            }
        };
        let displaced = |rain: &RainEvent, i: usize| {
            rain.water.pools()[i]
                .columns()
                .map(|c| c.displaced)
                .sum::<f64>()
        };
        sync(&mut rain, &world);
        assert_eq!(rain.water.solid_boxes().len(), 5);
        assert!((displaced(&rain, pair) - 0.25).abs() < 1e-5);
        assert!((displaced(&rain, single) - 0.125).abs() < 1e-5);
        assert!(world.remove_entity(a.body.entity));
        sync(&mut rain, &world);
        assert!((displaced(&rain, pair) - 0.125).abs() < 1e-5);
        assert!((displaced(&rain, single) - 0.125).abs() < 1e-5);
        let mut segments = digits::create_segments();
        rain.synchronize(face(1), &mut segments);
        assert_eq!(rain.water.solid_boxes().len(), 3);
        assert!(!rain.water.pools()[pair].enabled());
        assert!((displaced(&rain, single) - 0.125).abs() < 1e-5);
        rain.sync_wood(None, &[]);
        assert_eq!(rain.water.solid_boxes().len(), 2);
        assert_eq!(displaced(&rain, single), 0.);
        let stats = rain.water.stats();
        assert!((stats.injected - stats.pooled - stats.in_flight).abs() < 1e-7);
    }
}

#[cfg(test)]
mod canopy;
