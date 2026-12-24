//! The dirt load sends one physical cell down the barrel per feed cycle.
use super::*;
use engine_rapier::world::{BodyMotion, CollisionGroups};
use engine_terrain::Cell;

pub(super) fn floor(x: i32) -> i32 {
    -10 - (7 - x.abs()).clamp(0, 2)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum DirtFeed {
    Ready,
    Blocked,
    Full,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct DirtGun {
    pub dirt: bool,
    pub remaining: u16,
    pub feed: DirtFeed,
}

impl DirtGun {
    pub const STOCK: u16 = 64;
    const INTERVAL: u64 = 4;

    pub(super) fn switch(&mut self) {
        self.dirt = !self.dirt;
        self.feed = DirtFeed::Ready;
    }

    pub(super) fn new(dirt: bool) -> Self {
        Self {
            dirt,
            remaining: Self::STOCK,
            feed: DirtFeed::Ready,
        }
    }
}

impl Duel {
    pub fn dirt_guns(&self) -> Option<&[DirtGun; 2]> {
        self.response.as_ref()?.guns.as_ref()
    }

    pub(super) fn valley_gun_mut(&mut self, player: usize) -> &mut DirtGun {
        &mut self
            .response
            .as_mut()
            .and_then(|t| t.guns.as_mut())
            .expect("Valley gun")[player]
    }

    pub(crate) fn stored_cells(&self) -> u64 {
        self.dirt_guns()
            .map_or(0, |guns| guns.iter().map(|g| u64::from(g.remaining)).sum())
    }

    /// Fixed ground now above the original valley floor. A blast can remove
    /// these cells again or refill them from another part of the field.
    pub fn valley_fill(&self) -> Option<impl Iterator<Item = Vec2>> {
        self.dirt_guns()?;
        let field = &self.terrain[0].terrain;
        let width = field.width() as i32;
        Some(field.cells().iter().enumerate().filter_map(move |(i, c)| {
            if c.material == MaterialId::VOID {
                return None;
            }
            let x = i as i32 % width;
            let y = i as i32 / width;
            (y - field.height() as i32 / 2 > floor(x - width / 2))
                .then(|| field.cell_center(engine_terrain::CellCoord::new(x, y)))
        }))
    }

    fn try_feed(&mut self, physics: &mut PhysicsWorld, player: usize) -> DirtFeed {
        let tank = self.tanks[player];
        let barrel = self.barrel(physics, player);
        if self
            .barrel_sweep(physics, tank.body.entity, barrel)
            .is_some()
            || !physics.current_cuboid_is_clear(
                barrel.muzzle,
                0.,
                Vec2::new(CELL_SIZE / 2., CELL_SIZE / 2.),
                CollisionGroups::new(u32::MAX, !FINES),
                &[],
            )
        {
            return DirtFeed::Blocked;
        }
        let carriage = self.carriage(physics, tank.body).unwrap();
        let motion = BodyMotion {
            position: barrel.muzzle,
            angle: 0.,
            linear_velocity: cannon::launch_velocity(
                tank.direction(),
                tank.speed,
                barrel.pivot,
                carriage,
            ),
            angular_velocity: 0.,
        };
        let cell = Cell {
            material: DIRT,
            durability: HARDNESS,
        };
        if self.next_id >= self.placement.material_ids_end()
            || self
                .loose
                .launch_cell(
                    physics,
                    PhysicsId::new(self.next_id),
                    cell,
                    CELL_SIZE,
                    motion,
                )
                .is_err()
        {
            return DirtFeed::Full;
        }
        self.next_id += 1;
        self.tanks[player].next_shot = self.tick + DirtGun::INTERVAL;
        DirtFeed::Ready
    }

    pub(crate) fn fire_dirt(&mut self, physics: &mut PhysicsWorld, player: usize) {
        if self.dirt_guns().unwrap()[player].remaining == 0 {
            return;
        }
        let feed = self.try_feed(physics, player);
        let gun = self.valley_gun_mut(player);
        gun.feed = feed;
        if feed == DirtFeed::Ready {
            gun.remaining -= 1;
        }
    }
}
