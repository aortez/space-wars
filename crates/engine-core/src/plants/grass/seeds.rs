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
    /// Delivered seeds stay on their own soil. Only the wind seed can be picked up.
    pub sown: Vec<Seed>,
    // Reserve the offspring identity for each paid seed still in a pocket.
    in_transit: Vec<OrganismId>,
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
    /// A hand-sown seed starts on the ground without a flowering shoot.
    pub shoot_size: u16,
    pub released: u64,
    pub moist_ticks: u8,
    pub grass: Grass,
}

impl Seeds {
    fn leave_pocket(&mut self, parent: OrganismId) -> bool {
        let Some(i) = self.in_transit.iter().position(|id| *id == parent) else {
            return false;
        };
        self.in_transit.swap_remove(i);
        true
    }

    pub fn deliveries(&self) -> usize {
        self.in_transit.len() + self.sown.len()
    }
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
        if self.shoot_size == 0 {
            return 1.;
        }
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
        let seed = self.grass_seeds.pending.take()?;
        self.grass_seeds.in_transit.push(seed.parent);
        Some(seed)
    }

    /// A carrier lost during play no longer reserves a place for offspring.
    pub fn lose_carried_grass_seed(&mut self, parent: OrganismId) {
        if self.grass_seeds.leave_pocket(parent) {
            add(&mut self.ledger.loss, RESERVES);
        }
    }

    /// Check the actual soil and space for a blade before relinquishing a seed.
    /// Moisture and light are survival conditions, checked after planting.
    pub fn can_sow_grass(
        &self,
        parent: OrganismId,
        grass: &Grass,
        env: &impl Environment,
        support_limit: usize,
    ) -> bool {
        self.grass_seeds.in_transit.contains(&parent)
            && grass.traits.starting_reserves == RESERVES
            && !self
                .grass_seeds
                .sown
                .iter()
                .chain(&self.grass_seeds.pending)
                .any(|seed| {
                    seed.grass.support == grass.support && seed.grass.origin == grass.origin
                })
            && self.grass_site(grass, env, support_limit).is_some()
    }

    /// Move an already paid seed onto a new support with a fresh soak and lifetime.
    pub fn sow_grass(
        &mut self,
        parent: OrganismId,
        grass: Grass,
        env: &impl Environment,
        support_limit: usize,
    ) -> bool {
        if !self.can_sow_grass(parent, &grass, env, support_limit) {
            return false;
        }
        self.grass_seeds.leave_pocket(parent);
        self.grass_seeds.sown.push(Seed {
            parent,
            from: grass.origin,
            shoot_size: 0,
            released: self.tick,
            moist_ticks: 0,
            grass,
        });
        true
    }

    /// Once after upkeep and ordinary growth. The host supplies the parent's
    /// policy and wind projected along its local right axis, in [-1, 1].
    pub fn reproduce_grass(
        &mut self,
        env: &impl Environment,
        support_limit: usize,
        policy: impl Fn(&Tissue) -> Option<(Grass, f32)>,
    ) -> Option<(OrganismId, Grass)> {
        self.reproduce_grass_at(|_| env, support_limit, policy)
    }

    /// A multi-planet bed evaluates each seed in its own local environment.
    /// Test deliveries in planting order, then the loose seed. All can soak
    /// and expire on the same tick, but only one can take root.
    pub fn reproduce_grass_at<E: Environment>(
        &mut self,
        landing: impl Fn(&Grass) -> E,
        support_limit: usize,
        policy: impl Fn(&Tissue) -> Option<(Grass, f32)>,
    ) -> Option<(OrganismId, Grass)> {
        if self.grass_seeds.checked_at == self.tick {
            return None;
        }
        self.grass_seeds.checked_at = self.tick;
        let mut sown = std::mem::take(&mut self.grass_seeds.sown);
        let mut pending = self.grass_seeds.pending.take();
        let mut child = None;
        let mut waiting = |seed: &mut Seed| {
            if self.tick - seed.released >= LIFETIME {
                add(&mut self.ledger.loss, seed.grass.traits.starting_reserves);
                self.grass_seeds.expired += 1;
                return false;
            }
            let env = landing(&seed.grass);
            let Some(root) = self.grass_seedling(seed, &env, support_limit, self.tick) else {
                seed.moist_ticks = 0;
                return true;
            };
            seed.moist_ticks = (seed.moist_ticks + 1).min(SOAK);
            if seed.moist_ticks < SOAK || child.is_some() {
                return true;
            }
            let id = root.organism;
            if self.place_seed(root, &env).is_err() {
                return true;
            }
            self.parents.insert(id, seed.parent);
            self.grass_seeds.sprouted += 1;
            child = Some((id, seed.grass.clone()));
            false
        };
        sown.retain_mut(&mut waiting);
        self.grass_seeds.pending = pending.take_if(waiting);
        self.grass_seeds.sown = sown;
        self.advance_grass_head(support_limit, policy);
        child
    }

    /// A host with a shared growth slot reserves only the germination tick.
    pub fn grass_seed_ready(&self, env: &impl Environment, support_limit: usize) -> bool {
        self.grass_seed_ready_at(|_| env, support_limit)
    }

    pub fn grass_seed_ready_at<E: Environment>(
        &self,
        landing: impl Fn(&Grass) -> E,
        support_limit: usize,
    ) -> bool {
        self.grass_seeds
            .sown
            .iter()
            .chain(&self.grass_seeds.pending)
            .any(|seed| {
                seed.moist_ticks + 1 >= SOAK
                    && self
                        .grass_seedling(
                            seed,
                            &landing(&seed.grass),
                            support_limit,
                            self.tick.saturating_add(1),
                        )
                        .is_some()
            })
    }

    // Reserves support germination. Light and nutrients become important
    // through the new organism's normal intake, upkeep and stress rules.
    fn grass_seedling(
        &self,
        seed: &Seed,
        env: &impl Environment,
        support_limit: usize,
        tick: u64,
    ) -> Option<Tissue> {
        let age = tick - seed.released;
        if (seed.shoot_size > 0 && age < FLIGHT) || age >= LIFETIME {
            return None;
        }
        let root = self.grass_site(&seed.grass, env, support_limit)?;
        let e = env.exposure(&root);
        (e.dirt_contact && (1..=1000).contains(&e.water)).then_some(root)
    }

    fn grass_site(
        &self,
        g: &Grass,
        env: &impl Environment,
        support_limit: usize,
    ) -> Option<Tissue> {
        let blade = [
            g.origin[0].checked_add(g.up[0])?,
            g.origin[1].checked_add(g.up[1])?,
        ];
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
                + self.grass_seeds.deliveries()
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
