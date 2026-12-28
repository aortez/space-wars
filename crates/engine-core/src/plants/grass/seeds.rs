//! One paid grass seed per bed, held outside the tissue graph until it roots.
use super::*;
use crate::Vec2;
use rand::Rng;

pub const MAX_OFFSPRING: usize = 2;
const INTERVAL: u64 = 6;
const FLIGHT: u64 = 4;
const LIFETIME: u64 = 12;
const RESERVES: Resources = [18; 3];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seeds {
    pub pending: Option<Seed>,
    pub sprouted: u64,
    pub expired: u64,
    checked_at: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seed {
    pub parent: OrganismId,
    pub from: [i32; 2],
    pub shoot_size: u16,
    pub released: u64,
    pub grass: Grass,
}

impl Seed {
    /// The blade's light receiver, measured in the host's normal light batch
    /// before the tick on which the seed can first root.
    pub fn probe(&self, before: u64) -> Option<[i32; 2]> {
        let age = before.saturating_add(1).saturating_sub(self.released);
        (FLIGHT..LIFETIME)
            .contains(&age)
            .then(|| std::array::from_fn(|i| self.grass.origin[i] + self.grass.up[i]))
    }

    pub fn flight(&self, tick: u64, fraction: f32) -> f32 {
        ((tick.saturating_sub(self.released) as f32 + fraction) / FLIGHT as f32).min(1.)
    }

    /// Draw the same short arc in each moving support's local up direction.
    /// The host supplies the blade tip, ground point and one cell of up.
    pub fn position(&self, tick: u64, fraction: f32, tip: Vec2, ground: Vec2, up: Vec2) -> Vec2 {
        let t = self.flight(tick, fraction);
        tip * (1. - t) + ground * t + up * (5. * t * (1. - t))
    }
}

impl Plants {
    /// Call after upkeep and ordinary growth. The host supplies a fresh light
    /// reading at the pending blade, and the local policy for a candidate
    /// parent. Only this bed can redeem its pending reserves, once.
    pub fn reproduce_grass(
        &mut self,
        env: &impl Environment,
        light: u16,
        support_limit: usize,
        policy: impl Fn(&Tissue) -> Option<Grass>,
    ) -> Option<(OrganismId, Grass)> {
        if self.grass_seeds.checked_at == self.tick {
            return None;
        }
        self.grass_seeds.checked_at = self.tick;
        if let Some(seed) = &self.grass_seeds.pending {
            if self.tick - seed.released >= LIFETIME {
                add(&mut self.ledger.loss, seed.grass.traits.starting_reserves);
                self.grass_seeds.pending = None;
                self.grass_seeds.expired += 1;
                return None;
            }
            let root = self.grass_seedling(env, light, support_limit, self.tick - 1)?;
            let child = root.organism;
            self.place_seed(root, env).ok()?;
            let seed = self.grass_seeds.pending.take().unwrap();
            self.parents.insert(child, seed.parent);
            self.grass_seeds.sprouted += 1;
            return Some((child, seed.grass));
        }
        self.launch_grass_seed(support_limit, policy)?;
        None
    }

    /// Hosts with one shared growth slot can reserve it only for a viable
    /// landing. Actual admission still checks the post-growth occupancy.
    pub fn grass_seed_ready(
        &self,
        env: &impl Environment,
        light: u16,
        support_limit: usize,
    ) -> bool {
        self.grass_seedling(env, light, support_limit, self.tick)
            .is_some()
    }

    fn grass_seedling(
        &self,
        env: &impl Environment,
        light: u16,
        support_limit: usize,
        before: u64,
    ) -> Option<Tissue> {
        let seed = self.grass_seeds.pending.as_ref()?;
        let blade = seed.probe(before)?;
        let g = &seed.grass;
        if !(self.config.local_light_threshold.max(1)..=1000).contains(&light)
            || !self.grass_room(g, support_limit)
            || self
                .validate_site(
                    Role::Shoot,
                    g.traits.shoot_size,
                    blade,
                    Some(g.support),
                    env,
                )
                .is_err()
        {
            return None;
        }
        let root = self.seedling(
            POLICY,
            Role::Root,
            g.traits.root_size,
            g.origin,
            Some(g.support),
            g.traits.starting_reserves,
        );
        let e = env.exposure(&root);
        if !e.dirt_contact || !(1..=1000).contains(&e.nutrients) || !(1..=1000).contains(&e.water) {
            return None;
        }
        self.validate_site(root.role, root.size, root.cell, root.support, env)
            .ok()?;
        Some(root)
    }

    fn launch_grass_seed(
        &mut self,
        support_limit: usize,
        policy: impl Fn(&Tissue) -> Option<Grass>,
    ) -> Option<()> {
        if !self.tick.is_multiple_of(INTERVAL)
            || self
                .parents
                .keys()
                .filter(|id| {
                    self.tissues
                        .values()
                        .any(|t| t.organism == **id && t.policy == POLICY)
                })
                .count()
                >= MAX_OFFSPRING
        {
            return None;
        }
        let candidates: Vec<_> = self
            .tissues
            .values()
            .filter(|t| {
                t.policy == POLICY
                    && t.role == Role::Shoot
                    && t.size >= 2
                    && t.health == 100
                    && t.shortage_ticks == 0
                    && t.shade_ticks == 0
                    && t.support.is_some()
            })
            .collect();
        if candidates.is_empty() {
            return None;
        }
        // A dedicated draw leaves the host's actor and weather streams alone.
        let mut rng = crate::rng::seeded_rng(self.seed ^ POLICY ^ self.tick);
        let t = candidates[rng.random_range(0..candidates.len())];
        let mut grass = policy(t)?;
        if t.support != Some(grass.support) || !self.grass_room(&grass, support_limit) {
            return None;
        }
        let group = self
            .components()
            .into_iter()
            .find(|group| group.contains(&t.id))?;
        if !group
            .iter()
            .any(|id| self.tissues[id].role == Role::Root && self.tissues[id].bare_ticks == 0)
        {
            return None;
        }
        let cost = scaled(
            self.config.growth_per_size[Role::Root.index()],
            grass.traits.root_size,
        );
        let capacity = scaled(
            self.config.capacity_per_size[Role::Root.index()],
            grass.traits.root_size,
        );
        let mut pool = self.total(&group);
        for i in 0..3 {
            if RESERVES[i] > capacity[i] {
                return None;
            }
            pool[i] = pool[i].checked_sub(cost[i] + RESERVES[i])?;
        }
        let [x, y] = grass.up;
        let hop = if rng.random::<bool>() { 3 } else { -3 };
        grass.origin = [
            t.cell[0].checked_add(hop * y)?.checked_sub(x)?,
            t.cell[1].checked_sub(hop * x)?.checked_sub(y)?,
        ];
        grass.traits.starting_reserves = RESERVES;
        self.grass_seeds.pending = Some(Seed {
            parent: t.organism,
            from: t.cell,
            shoot_size: t.size,
            released: self.tick,
            grass,
        });
        self.distribute(&group, pool);
        add(&mut self.ledger.growth, cost);
        Some(())
    }

    fn grass_room(&self, grass: &Grass, limit: usize) -> bool {
        let local = self
            .tissues
            .values()
            .filter(|t| t.support == Some(grass.support));
        self.tissues.len() < self.config.max_tissues
            && self.organism_count() < self.config.max_organisms
            && local.clone().count() < limit
            && local.filter(|t| t.policy == POLICY).count() < grass.traits.max_tissues
    }
}
