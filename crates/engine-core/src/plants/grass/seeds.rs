//! A mature shoot flowers once. The perennial patch can replace it through
//! ordinary paid growth. Each bed tracks one head and one loose seed.
use super::*;
use crate::Vec2;
use rand::Rng;

pub const MAX_OFFSPRING: usize = 2;
const INTERVAL: u64 = 6;
// Give runner growth and development time to replace a spent shoot before
// another draws on this bed. One flowering cycle per simulated minute.
const CYCLE: u64 = 60;
pub(super) const RIPE: u64 = 5;
pub(super) const LAST_SHED: u64 = RIPE + INTERVAL;
pub(super) const SPENT: u64 = LAST_SHED + 10;
const FLIGHT: u64 = 2;
const SOAK: u8 = 3;
const LIFETIME: u64 = 96;
const RESERVES: Resources = [18; 3];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seeds {
    pub head: Option<SeedHead>,
    pub pending: Option<Seed>,
    pub sprouted: u64,
    pub expired: u64,
    checked_at: u64,
    next_flower: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeedHead {
    pub shoot: TissueId,
    pub started: u64,
    side: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seed {
    pub parent: OrganismId,
    pub from: [i32; 2],
    pub shoot_size: u16,
    pub released: u64,
    pub moist_ticks: u8,
    pub grass: Grass,
}

impl SeedHead {
    pub fn stage(&self, tick: u64) -> &'static str {
        match tick.saturating_sub(self.started) {
            age if age < RIPE => "flowering",
            age if age < LAST_SHED => "ripe",
            _ => "withering",
        }
    }
}

impl Seed {
    pub fn flight(&self, tick: u64, fraction: f32) -> f32 {
        ((tick.saturating_sub(self.released) as f32 + fraction) / FLIGHT as f32).min(1.)
    }

    /// Draw the same short arc in each moving support's local up direction.
    /// The host supplies the blade tip, ground point and one cell of up.
    pub fn position(&self, tick: u64, fraction: f32, tip: Vec2, ground: Vec2, up: Vec2) -> Vec2 {
        let t = self.flight(tick, fraction);
        let tip = tip + up * flower::HEIGHT;
        let height = (tip - ground).dot(up.normalized());
        tip * (1. - t) + ground * t + up.normalized() * (height * t * (1. - t))
    }
}

impl Plants {
    /// The one loose seed and the plant clock driving its flight. Rendering
    /// and interactions can read both without cloning the whole bed.
    pub fn loose_grass_seed(&self) -> Option<(&Seed, u64)> {
        Some((self.grass_seeds.pending.as_ref()?, self.tick))
    }

    /// Transfer the parent's paid seed out of the bed. It can no longer
    /// germinate or expire here. Harvesting never charges the parent again.
    pub fn take_grass_seed(&mut self) -> Option<Seed> {
        self.grass_seeds.pending.take()
    }

    /// Once after upkeep and ordinary growth. The host supplies the parent's
    /// policy and wind projected along its local right axis, in [-1, 1].
    pub fn reproduce_grass(
        &mut self,
        env: &impl Environment,
        support_limit: usize,
        policy: impl Fn(&Tissue) -> Option<(Grass, f32)>,
    ) -> Option<(OrganismId, Grass)> {
        if self.grass_seeds.checked_at == self.tick {
            return None;
        }
        self.grass_seeds.checked_at = self.tick;
        let child = self.advance_grass_seed(env, support_limit);
        self.advance_grass_head(support_limit, policy);
        child
    }

    fn advance_grass_seed(
        &mut self,
        env: &impl Environment,
        support_limit: usize,
    ) -> Option<(OrganismId, Grass)> {
        let seed = self.grass_seeds.pending.as_ref()?;
        if self.tick - seed.released >= LIFETIME {
            add(&mut self.ledger.loss, seed.grass.traits.starting_reserves);
            self.grass_seeds.pending = None;
            self.grass_seeds.expired += 1;
            return None;
        }
        let root = self.grass_seedling(env, support_limit, self.tick);
        let seed = self.grass_seeds.pending.as_mut().unwrap();
        let Some(root) = root else {
            seed.moist_ticks = 0;
            return None;
        };
        seed.moist_ticks += 1;
        if seed.moist_ticks < SOAK {
            return None;
        }
        let child = root.organism;
        self.place_seed(root, env).ok()?;
        let seed = self.grass_seeds.pending.take().unwrap();
        self.parents.insert(child, seed.parent);
        self.grass_seeds.sprouted += 1;
        Some((child, seed.grass))
    }

    /// A host with a shared growth slot reserves only the germination tick.
    pub fn grass_seed_ready(&self, env: &impl Environment, support_limit: usize) -> bool {
        self.grass_seeds
            .pending
            .as_ref()
            .is_some_and(|seed| seed.moist_ticks + 1 >= SOAK)
            && self
                .grass_seedling(env, support_limit, self.tick.saturating_add(1))
                .is_some()
    }

    // Reserves support germination. Light and nutrients become important
    // through the new organism's normal intake, upkeep and stress rules.
    fn grass_seedling(
        &self,
        env: &impl Environment,
        support_limit: usize,
        tick: u64,
    ) -> Option<Tissue> {
        let seed = self.grass_seeds.pending.as_ref()?;
        if !(FLIGHT..LIFETIME).contains(&(tick - seed.released)) {
            return None;
        }
        let g = &seed.grass;
        let blade = std::array::from_fn(|i| g.origin[i] + g.up[i]);
        if !self.grass_room(g, support_limit) {
            return None;
        }
        self.validate_site(
            Role::Shoot,
            g.traits.shoot_size,
            blade,
            Some(g.support),
            env,
        )
        .ok()?;
        let root = self.seedling(
            POLICY,
            Role::Root,
            g.traits.root_size,
            g.origin,
            Some(g.support),
            g.traits.starting_reserves,
        );
        let e = env.exposure(&root);
        if !e.dirt_contact || !(1..=1000).contains(&e.water) {
            return None;
        }
        self.validate_site(root.role, root.size, root.cell, root.support, env)
            .ok()?;
        Some(root)
    }

    fn advance_grass_head(
        &mut self,
        support_limit: usize,
        policy: impl Fn(&Tissue) -> Option<(Grass, f32)>,
    ) {
        let vigorous = |t: &Tissue| {
            t.policy == POLICY
                && t.role == Role::Shoot
                && t.size >= 2
                && t.health == 100
                && t.shortage_ticks == 0
                && t.shade_ticks == 0
                && t.support.is_some()
        };
        let Some(head) = &self.grass_seeds.head else {
            if self.tick < self.grass_seeds.next_flower
                || self.tick % INTERVAL != 1
                || self.grass_seeds.pending.is_some()
            {
                return;
            }
            // A shoot already building its next size finishes that investment
            // before switching from vegetative growth to flowering.
            let candidates: Vec<_> = self
                .tissues
                .values()
                .filter(|t| vigorous(t) && t.development == [0; 3])
                .collect();
            if candidates.is_empty() {
                return;
            }
            // A dedicated draw leaves the host's actor and weather streams alone.
            let mut rng = crate::rng::seeded_rng(self.seed ^ POLICY ^ self.tick.wrapping_add(RIPE));
            let t = candidates[rng.random_range(0..candidates.len())];
            if self.grass_roots(t.id).is_some() {
                self.grass_seeds.head = Some(SeedHead {
                    shoot: t.id,
                    started: self.tick,
                    side: if rng.random() { 1 } else { -1 },
                });
            }
            return;
        };
        let age = self.tick - head.started;
        let Some(t) = self
            .tissues
            .get(&head.shoot)
            .filter(|t| t.health > 0 && t.support.is_some() && t.size >= 2)
        else {
            self.grass_seeds.head = None;
            return;
        };
        if age >= SPENT {
            // Retire only this shoot, accounting for its final share of stores.
            self.grass_seeds.next_flower = head.started.saturating_add(CYCLE);
            self.remove(t.id).expect("spent shoot still present");
        } else if matches!(age, RIPE | LAST_SHED)
            && vigorous(t)
            && self.grass_seeds.pending.is_none()
            && let Some((grass, wind)) = policy(t)
        {
            let direction = if age == RIPE { head.side } else { -head.side };
            let drift = (wind.clamp(-1., 1.) * 3.).round() as i32;
            let hop = direction * (i32::from(t.size) + 1) + drift;
            self.launch_grass_seed(t.id, grass, hop, support_limit);
        }
    }

    fn grass_roots(&self, shoot: TissueId) -> Option<Vec<TissueId>> {
        self.components().into_iter().find(|group| {
            group.contains(&shoot)
                && group.iter().any(|id| {
                    self.tissues[id].role == Role::Root && self.tissues[id].bare_ticks == 0
                })
        })
    }

    fn launch_grass_seed(
        &mut self,
        shoot: TissueId,
        mut grass: Grass,
        hop: i32,
        support_limit: usize,
    ) -> Option<()> {
        let t = &self.tissues[&shoot];
        if t.support != Some(grass.support)
            || !self.grass_room(&grass, support_limit)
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
        let group = self.grass_roots(shoot)?;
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
        let blade = [
            t.cell[0].checked_add(hop * y)?,
            t.cell[1].checked_sub(hop * x)?,
        ];
        grass.origin = [blade[0].checked_sub(x)?, blade[1].checked_sub(y)?];
        grass.traits.starting_reserves = RESERVES;
        self.grass_seeds.pending = Some(Seed {
            parent: t.organism,
            from: t.cell,
            shoot_size: t.size,
            released: self.tick,
            moist_ticks: 0,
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
