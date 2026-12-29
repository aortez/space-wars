//! Shared, headless plant physiology. See `docs/plants.md` for units and order.
use std::collections::{BTreeMap, BTreeSet};

mod established;
pub mod grass;
pub mod moss;
pub mod tree;

pub use established::{Admitted, Established, EstablishedTissue};

pub type TissueId = u64;
pub type OrganismId = u64;
/// Nutrients, water, chemical energy, in abstract integer resource units.
pub type Resources = [u64; 3];

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Role {
    Root,
    Runner,
    Shoot,
    /// Thin photosynthetic surface tissue with capped passive supply from an
    /// eligible solid surface instead of roots.
    Moss,
    /// Trunk and branch tissue: it gathers nothing and needs no light, stores
    /// reserves, shades like a blade and thickens by paid development.
    Wood,
    /// A tree's seed-bearing tissue. It gathers nothing and needs no light,
    /// ripens by paid development to size three, and once ripe drops with its
    /// seed: see `Intent::Release`.
    Cone,
}
impl Role {
    /// Position in the role-ordered `Config` tables.
    pub fn index(self) -> usize {
        match self {
            Self::Root => 0,
            Self::Runner => 1,
            Self::Shoot => 2,
            Self::Moss => 3,
            Self::Wood => 4,
            Self::Cone => 5,
        }
    }
}

/// Opaque reference into the host's canonical physics world. The host validates
/// generation/liveness and attachment; this module creates no physics bodies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Support {
    pub body: u64,
    pub generation: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tissue {
    pub id: TissueId,
    pub organism: OrganismId,
    pub policy: u64,
    pub role: Role,
    pub cell: [i32; 2],
    pub size: u16,
    /// Paid resource units toward the next size; never transferable.
    pub development: Resources,
    /// Lifetime development spending, including completed size increments.
    pub invested: Resources,
    pub support: Option<Support>,
    pub health: u16,
    pub shortage_ticks: u32,
    pub shade_ticks: u32,
    /// Consecutive ticks a root has gone without dirt contact, counted while it
    /// lives. Unlike shade, it does no damage: a policy may drop the root.
    pub bare_ticks: u32,
    /// Canonical capacity-weighted share of its connected component's stores.
    pub stores: Resources,
    pub allocation: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub identity: u64,
    pub max_tissues: usize,
    pub max_organisms: usize,
    pub max_intents: usize,
    pub max_size: u16,
    /// Role-ordered tables: root, runner, shoot, moss, wood, cone.
    pub capacity_per_size: [Resources; 6],
    pub maintenance_per_size: [Resources; 6],
    /// How deep wood's living layer, its sapwood, reaches in from its sides,
    /// in thousandths of the width of a size-one segment. A segment of size
    /// n is a square beam √n such widths across. Only its sapwood pays
    /// upkeep: the heartwood within is structural and pays none. At 500 a
    /// size-one segment is all sapwood; at `u16::MAX` so is every segment up
    /// to size 17,179.
    pub sapwood: u16,
    pub growth_per_size: [Resources; 6],
    /// A shoot's or a cone's development target per added size. Wood
    /// thickens toward its own `growth_per_size` instead, so a thickened
    /// segment has cost what building it at that size would have.
    pub development_per_size: Resources,
    pub root_intake_per_size: Resources,
    pub shoot_energy_per_size: u64,
    pub local_light_threshold: u16,
    /// Moss surface supply per size per tick at full availability; no energy.
    pub moss_intake_per_size: Resources,
    /// Moss energy per size per tick once light reaches `moss_light_saturation`.
    pub moss_energy_per_size: u64,
    pub moss_light_saturation: u16,
    /// Moss local light deficit threshold, separate from the shoot threshold.
    pub moss_light_threshold: u16,
    pub grace_ticks: u32,
    pub damage_per_tick: u16,
    pub recovery_per_tick: u16,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            identity: 1,
            max_tissues: 256,
            max_organisms: 64,
            max_intents: 16,
            max_size: 16,
            capacity_per_size: [[20; 3], [10; 3], [20; 3], [24; 3], [20; 3], [10; 3]],
            maintenance_per_size: [
                [1, 1, 1],
                [1, 1, 1],
                [1, 2, 2],
                [1, 1, 1],
                [1, 1, 1],
                [1, 1, 1],
            ],
            sapwood: 500,
            growth_per_size: [[3; 3], [2; 3], [4; 3], [20; 3], [2, 2, 6], [2, 2, 4]],
            development_per_size: [4; 3],
            root_intake_per_size: [4, 3, 0],
            shoot_energy_per_size: 8,
            local_light_threshold: 250,
            moss_intake_per_size: [2, 2, 0],
            moss_energy_per_size: 2,
            moss_light_saturation: 50,
            moss_light_threshold: 25,
            grace_ticks: 3,
            damage_per_tick: 20,
            recovery_per_tick: 10,
        }
    }
}
impl Config {
    /// The paid target for a tissue's next size, or `None` when it cannot
    /// develop: shoots mature and cones ripen to size three, and wood thickens
    /// to `max_size`.
    pub fn development_target(&self, role: Role, size: u16) -> Option<Resources> {
        if size >= self.max_size {
            return None;
        }
        match role {
            Role::Shoot | Role::Cone if size < 3 => Some(self.development_per_size),
            Role::Wood => Some(self.growth_per_size[Role::Wood.index()]),
            _ => None,
        }
    }

    /// The part of a tissue's size that is alive and pays upkeep: all of it
    /// but wood's heartwood. A segment of size n and sapwood d widths deep
    /// has heartwood √n − 2d widths across, so its sapwood is
    /// n − (√n − 2d)² = 4d(√n − d), rounded up.
    pub fn living_size(&self, role: Role, size: u16) -> u16 {
        if role != Role::Wood {
            return size;
        }
        let depth = u64::from(self.sapwood);
        // √n in thousandths of a width, rounded down.
        let width = (1_000_000 * u64::from(size)).isqrt();
        if width <= 2 * depth {
            return size;
        }
        // Since (√n − 2d)² ≥ 0, this is at most n.
        (4 * depth * (width - depth)).div_ceil(1_000_000) as u16
    }

    /// The upkeep a living tissue of this role and size owes each tick.
    pub fn maintenance(&self, role: Role, size: u16) -> Resources {
        scaled(
            self.maintenance_per_size[role.index()],
            self.living_size(role, size),
        )
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rejection {
    Invalid,
    Dead,
    Space,
    Support,
    Unaffordable,
    Shade,
    TissueLimit,
    OrganismLimit,
    WorkLimit,
    Stale,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UptakeZero {
    NoContact,
    SupplyOrRounding,
    Capacity,
}

/// Passive nutrient/water contact supply for one living absorbing tissue.
/// Energy is never part of contact supply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContactIntake {
    pub eligible: bool,
    pub offered: Resources,
    pub accepted: Resources,
    pub overflow: Resources,
    pub zero: [Option<UptakeZero>; 2],
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ledger {
    pub tick: u64,
    pub intake: Resources,
    pub roots: BTreeMap<TissueId, ContactIntake>,
    /// Moss surface supply, recorded separately from root dirt contact.
    pub surfaces: BTreeMap<TissueId, ContactIntake>,
    pub maintenance: Resources,
    pub unmet: Resources,
    pub growth: Resources,
    pub loss: Resources,
    pub results: Vec<Result<(), Rejection>>,
    pub waiting: BTreeMap<TissueId, WaitReason>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitReason {
    Idle,
    Shortage,
    Shade,
    Dead,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Intent {
    Grow {
        parent: TissueId,
        role: Role,
        size: u16,
        cell: [i32; 2],
        support: Option<Support>,
    },
    /// Pay at most one unit of each resource toward the tissue's next size: a
    /// shoot's maturation, up to size three, or wood's thickening.
    Develop { tissue: TissueId },
    /// Relative maintenance priority inside a living component; does not waive costs.
    Allocate { tissue: TissueId, priority: u16 },
    /// Drop a tissue, living or dead, and everything that grew from it; their
    /// shares of the stores are lost, as a removal's are. A tissue joined to
    /// nothing it grew from, such as a seed, cannot be shed.
    Shed { tissue: TissueId },
    /// A ripe cone with nothing grown from it drops with its seed. The cone
    /// leaves the tree, and its share of the stores stays with the tissue it
    /// grew on. The seed starts a new organism of the cone's policy at `cell`:
    /// one tissue of `role` and `size` holding `stores`, which the cone's
    /// connected stores pay. The seed's tissue costs nothing more, since the
    /// cone paid for it as it ripened. The runtime does not trace the seed's
    /// fall: the policy that releases it chooses the cell.
    Release {
        cone: TissueId,
        role: Role,
        size: u16,
        cell: [i32; 2],
        support: Option<Support>,
        stores: Resources,
    },
}

/// Inputs come from bounded host adapters, never from the plant brain. Light is
/// 0..=1000; soil supply fractions bound passive uptake independently per resource.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Exposure {
    pub dirt_contact: bool,
    /// Living moss touching an eligible solid surface of its own support.
    pub surface_contact: bool,
    pub nutrients: u16,
    pub water: u16,
    pub light: u16,
}
pub trait Environment {
    fn exposure(&self, tissue: &Tissue) -> Exposure;
    fn space_available(&self, cell: [i32; 2], role: Role, size: u16) -> bool;
    /// A single plant tick may contain growth on several cropped fields
    /// with the same cell coordinates. Single-field environments need no override.
    fn space_available_on(
        &self,
        _support: Option<Support>,
        cell: [i32; 2],
        role: Role,
        size: u16,
    ) -> bool {
        self.space_available(cell, role, size)
    }
    fn support_valid(&self, support: Option<Support>, cell: [i32; 2]) -> bool;
}
impl<E: Environment + ?Sized> Environment for &E {
    fn exposure(&self, tissue: &Tissue) -> Exposure {
        (**self).exposure(tissue)
    }
    fn space_available(&self, cell: [i32; 2], role: Role, size: u16) -> bool {
        (**self).space_available(cell, role, size)
    }
    fn space_available_on(
        &self,
        support: Option<Support>,
        cell: [i32; 2],
        role: Role,
        size: u16,
    ) -> bool {
        (**self).space_available_on(support, cell, role, size)
    }
    fn support_valid(&self, support: Option<Support>, cell: [i32; 2]) -> bool {
        (**self).support_valid(support, cell)
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observation {
    pub tick: u64,
    pub seed: u64,
    pub config: Config,
    pub tissues: Vec<Tissue>,
    pub connections: Vec<(TissueId, TissueId)>,
    /// Parent of each seed-grown organism, while the offspring has tissue.
    pub parents: BTreeMap<OrganismId, OrganismId>,
    pub grass_seeds: grass::Seeds,
    pub ledger: Ledger,
}
pub trait PlantBrain {
    fn decide(&mut self, observation: &Observation) -> Vec<Intent>;
}

/// A policy candidate's first refusal in its checked order, or its proposal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Limit {
    Cadence,
    Shade,
    Shortage,
    /// The parent is recovering from damage and waits before spending.
    Damage,
    Occupied,
    Size,
    Spread,
    Space,
    Support,
    Population,
    Work,
    Resource,
    Proposed,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decision {
    pub available: Resources,
    pub cost: Resources,
    pub size: u16,
    pub parent: TissueId,
    pub role: Role,
    pub cell: [i32; 2],
    pub limit: Limit,
}
/// Advisory policy output; runtime admission and post-upkeep costs are final.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub waiting: Option<Limit>,
    pub intents: Vec<Intent>,
    pub decisions: Vec<Decision>,
}

/// Each living tissue's connected component pool, built once per plan rather
/// than walking the graph for every candidate. Severed components never share
/// purchasing power.
fn component_pools(o: &Observation) -> BTreeMap<TissueId, Resources> {
    let mut neighbors: BTreeMap<TissueId, Vec<TissueId>> = o
        .tissues
        .iter()
        .filter(|t| t.health > 0)
        .map(|t| (t.id, Vec::new()))
        .collect();
    for (a, b) in &o.connections {
        if neighbors.contains_key(a) && neighbors.contains_key(b) {
            neighbors.get_mut(a).unwrap().push(*b);
            neighbors.get_mut(b).unwrap().push(*a);
        }
    }
    let mut pools = BTreeMap::new();
    for id in neighbors.keys() {
        if pools.contains_key(id) {
            continue;
        }
        let mut group = BTreeSet::new();
        let mut pending = vec![*id];
        while let Some(current) = pending.pop() {
            if group.insert(current) {
                pending.extend(&neighbors[&current]);
            }
        }
        let mut pool = [0; 3];
        for t in o.tissues.iter().filter(|t| group.contains(&t.id)) {
            add(&mut pool, t.stores);
        }
        for member in group {
            pools.insert(member, pool);
        }
    }
    pools
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plants {
    config: Config,
    seed: u64,
    tick: u64,
    next_tissue: u64,
    next_organism: u64,
    tissues: BTreeMap<TissueId, Tissue>,
    edges: BTreeSet<(TissueId, TissueId)>,
    /// Each released organism's parent, kept while it has tissue.
    parents: BTreeMap<OrganismId, OrganismId>,
    grass_seeds: grass::Seeds,
    ledger: Ledger,
}
fn add(a: &mut Resources, b: Resources) {
    for i in 0..3 {
        a[i] += b[i];
    }
}
fn scaled(a: Resources, size: u16) -> Resources {
    a.map(|v| v * u64::from(size))
}
fn edge(a: u64, b: u64) -> (u64, u64) {
    (a.min(b), a.max(b))
}
impl Plants {
    pub fn new(config: Config, seed: u64) -> Result<Self, Rejection> {
        // Hard safety ceilings keep arithmetic and all graph walks bounded.
        if config.max_tissues == 0
            || config.max_tissues > 1024
            || config.max_organisms == 0
            || config.max_organisms > config.max_tissues
            || config.max_intents > 1024
            || config.max_size == 0
            || config.sapwood == 0
            || config.local_light_threshold > 1000
            || config.grace_ticks == u32::MAX
            || config.damage_per_tick == 0
            || config.damage_per_tick > 100
            || config.recovery_per_tick > 100
            || config
                .capacity_per_size
                .iter()
                .chain(config.maintenance_per_size.iter())
                .chain(config.growth_per_size.iter())
                .flatten()
                .any(|v| *v > 1_000_000)
            || config.root_intake_per_size.iter().any(|v| *v > 1_000_000)
            || config
                .development_per_size
                .iter()
                .any(|v| *v == 0 || *v > 1_000_000)
            || config.shoot_energy_per_size > 1_000_000
            || config.root_intake_per_size[2] != 0
            || config.moss_intake_per_size.iter().any(|v| *v > 1_000_000)
            || config.moss_intake_per_size[2] != 0
            || config.moss_energy_per_size > 1_000_000
            || !(1..=1000).contains(&config.moss_light_saturation)
            || config.moss_light_threshold > 1000
            || config
                .growth_per_size
                .iter()
                .any(|v| v.iter().any(|x| *x == 0))
            || config
                .maintenance_per_size
                .iter()
                .any(|v| v.iter().any(|x| *x == 0))
        {
            return Err(Rejection::Invalid);
        }
        Ok(Self {
            config,
            seed,
            tick: 0,
            next_tissue: 1,
            next_organism: 1,
            tissues: BTreeMap::new(),
            edges: BTreeSet::new(),
            parents: BTreeMap::new(),
            grass_seeds: grass::Seeds::default(),
            ledger: Ledger::default(),
        })
    }
    pub fn observe(&self) -> Observation {
        Observation {
            tick: self.tick,
            seed: self.seed,
            config: self.config.clone(),
            tissues: self.tissues.values().cloned().collect(),
            connections: self.edges.iter().copied().collect(),
            parents: self.parents.clone(),
            grass_seeds: self.grass_seeds.clone(),
            ledger: self.ledger.clone(),
        }
    }
    fn capacity(&self, id: u64) -> Resources {
        let t = &self.tissues[&id];
        if t.health == 0 {
            [0; 3]
        } else {
            scaled(self.config.capacity_per_size[t.role.index()], t.size)
        }
    }
    fn components(&self) -> Vec<Vec<u64>> {
        let mut remaining: BTreeSet<_> = self
            .tissues
            .values()
            .filter(|t| t.health > 0)
            .map(|t| t.id)
            .collect();
        let mut result = Vec::new();
        while let Some(first) = remaining.pop_first() {
            let mut group = vec![first];
            let mut cursor = 0;
            while cursor < group.len() {
                let id = group[cursor];
                cursor += 1;
                for &(a, b) in &self.edges {
                    let neighbor = if a == id {
                        b
                    } else if b == id {
                        a
                    } else {
                        continue;
                    };
                    if remaining.remove(&neighbor) {
                        group.push(neighbor);
                    }
                }
            }
            group.sort_unstable();
            result.push(group);
        }
        result
    }
    fn total(&self, group: &[u64]) -> Resources {
        let mut total = [0; 3];
        for id in group {
            add(&mut total, self.tissues[id].stores);
        }
        total
    }
    /// Deterministic largest-prefix rounding: each resource remainder goes in ID
    /// order, never past capacity. Called before any topology edit, so severing
    /// retains exactly the former capacity-weighted shares in each new component.
    fn distribute(&mut self, group: &[u64], total: Resources) {
        let mut capacity = [0; 3];
        for id in group {
            add(&mut capacity, self.capacity(*id));
        }
        let kept = std::array::from_fn::<_, 3, _>(|i| total[i].min(capacity[i]));
        for i in 0..3 {
            self.ledger.loss[i] += total[i] - kept[i];
        }
        let mut assigned = [0; 3];
        for id in group {
            let cap = self.capacity(*id);
            let share = std::array::from_fn(|i| {
                if capacity[i] == 0 {
                    0
                } else {
                    ((u128::from(kept[i]) * u128::from(cap[i])) / u128::from(capacity[i])) as u64
                }
            });
            self.tissues.get_mut(id).unwrap().stores = share;
            add(&mut assigned, share);
        }
        for id in group {
            let cap = self.capacity(*id);
            let t = self.tissues.get_mut(id).unwrap();
            for i in 0..3 {
                let extra = (kept[i] - assigned[i]).min(cap[i] - t.stores[i]);
                t.stores[i] += extra;
                assigned[i] += extra;
            }
        }
    }
    fn normalize(&mut self) {
        for group in self.components() {
            let total = self.total(&group);
            self.distribute(&group, total);
        }
    }
    fn organism_count(&self) -> usize {
        self.tissues
            .values()
            .map(|t| t.organism)
            .collect::<BTreeSet<_>>()
            .len()
    }
    /// Explicit finite initial endowment, only for a NEW organism. Dead organisms
    /// cannot be revived through this API; IDs are never reused.
    pub fn seed(
        &mut self,
        policy: u64,
        role: Role,
        size: u16,
        cell: [i32; 2],
        support: Option<Support>,
        stores: Resources,
        env: &impl Environment,
    ) -> Result<TissueId, Rejection> {
        let seed = self.seedling(policy, role, size, cell, support, stores);
        self.place_seed(seed, env)
    }
    /// A prospective root can be sampled at its actual site before it owns an ID.
    fn seedling(
        &self,
        policy: u64,
        role: Role,
        size: u16,
        cell: [i32; 2],
        support: Option<Support>,
        stores: Resources,
    ) -> Tissue {
        Tissue {
            id: self.next_tissue,
            organism: self.next_organism,
            policy,
            role,
            cell,
            size,
            development: [0; 3],
            invested: [0; 3],
            support,
            health: 100,
            shortage_ticks: 0,
            shade_ticks: 0,
            bare_ticks: 0,
            stores,
            allocation: 0,
        }
    }
    fn place_seed(&mut self, seed: Tissue, env: &impl Environment) -> Result<TissueId, Rejection> {
        let Tissue {
            role,
            size,
            cell,
            support,
            stores,
            id,
            organism,
            ..
        } = seed;
        self.validate_site(role, size, cell, support, env)?;
        if self.organism_count() >= self.config.max_organisms {
            return Err(Rejection::OrganismLimit);
        }
        if self.tissues.len() >= self.config.max_tissues {
            return Err(Rejection::TissueLimit);
        }
        let cap = scaled(self.config.capacity_per_size[role.index()], size);
        if (0..3).any(|i| stores[i] > cap[i]) {
            return Err(Rejection::Invalid);
        }
        let next = id.checked_add(1).ok_or(Rejection::Invalid)?;
        self.next_organism = organism.checked_add(1).ok_or(Rejection::Invalid)?;
        self.next_tissue = next;
        self.tissues.insert(id, seed);
        Ok(id)
    }
    fn validate_site(
        &self,
        role: Role,
        size: u16,
        cell: [i32; 2],
        support: Option<Support>,
        env: &impl Environment,
    ) -> Result<(), Rejection> {
        if size == 0 || size > self.config.max_size {
            return Err(Rejection::Invalid);
        }
        if self
            .tissues
            .values()
            .any(|t| t.cell == cell && t.support == support)
            || !env.space_available_on(support, cell, role, size)
        {
            return Err(Rejection::Space);
        }
        if !env.support_valid(support, cell) {
            return Err(Rejection::Support);
        }
        Ok(())
    }
    fn apply(&mut self, intent: &Intent, env: &impl Environment) -> Result<(), Rejection> {
        match *intent {
            Intent::Develop { tissue } => {
                let t = self.tissues.get(&tissue).ok_or(Rejection::Invalid)?.clone();
                if t.health == 0 {
                    return Err(Rejection::Dead);
                }
                let target = self
                    .config
                    .development_target(t.role, t.size)
                    .ok_or(Rejection::Invalid)?;
                // Use this tick's physiology result: no additional exposure query,
                // and connected sunlight cannot waive the shoot's local deficit.
                if t.shade_ticks != 0 {
                    return Err(Rejection::Shade);
                }
                if t.shortage_ticks != 0 {
                    return Err(Rejection::Unaffordable);
                }
                if !env.support_valid(t.support, t.cell) {
                    return Err(Rejection::Support);
                }
                if !env.space_available_on(t.support, t.cell, t.role, t.size + 1) {
                    return Err(Rejection::Space);
                }
                let cost = std::array::from_fn(|i| u64::from(t.development[i] < target[i]));
                let group = self
                    .components()
                    .into_iter()
                    .find(|g| g.contains(&tissue))
                    .unwrap();
                let total = self.total(&group);
                if (0..3).any(|i| total[i] < cost[i]) {
                    return Err(Rejection::Unaffordable);
                }
                let next = self.tissues.get_mut(&tissue).unwrap();
                add(&mut next.development, cost);
                add(&mut next.invested, cost);
                if next.development == target {
                    next.size += 1;
                    next.development = [0; 3];
                }
                add(&mut self.ledger.growth, cost);
                self.distribute(&group, std::array::from_fn(|i| total[i] - cost[i]));
                Ok(())
            }
            Intent::Allocate { tissue, priority } => {
                let t = self.tissues.get_mut(&tissue).ok_or(Rejection::Invalid)?;
                if t.health == 0 {
                    return Err(Rejection::Dead);
                }
                t.allocation = priority;
                Ok(())
            }
            Intent::Shed { tissue } => {
                // Growth joins each new, higher ID to its parent, so a tissue's
                // parent is its one lower-ID neighbor, and walking only to higher
                // IDs visits exactly what grew from it.
                if !self.edges.iter().any(|&(_, child)| child == tissue) {
                    return Err(Rejection::Invalid);
                }
                let mut shed = vec![tissue];
                let mut cursor = 0;
                while cursor < shed.len() {
                    let id = shed[cursor];
                    cursor += 1;
                    shed.extend(
                        self.edges
                            .iter()
                            .filter(|&&(parent, _)| parent == id)
                            .map(|&(_, child)| child),
                    );
                }
                self.remove_many(&shed)
            }
            Intent::Release {
                cone,
                role,
                size,
                cell,
                support,
                stores,
            } => {
                let c = self.tissues.get(&cone).ok_or(Rejection::Invalid)?.clone();
                if c.health == 0 {
                    return Err(Rejection::Dead);
                }
                // A tissue's children have higher IDs, so an edge that starts
                // at the cone leads to something grown from it.
                if c.role != Role::Cone
                    || self.config.development_target(c.role, c.size).is_some()
                    || self.edges.iter().any(|&(a, _)| a == cone)
                {
                    return Err(Rejection::Invalid);
                }
                self.validate_site(role, size, cell, support, env)?;
                if self.organism_count() >= self.config.max_organisms {
                    return Err(Rejection::OrganismLimit);
                }
                let cap = scaled(self.config.capacity_per_size[role.index()], size);
                if (0..3).any(|i| stores[i] > cap[i]) {
                    return Err(Rejection::Invalid);
                }
                let group = self
                    .components()
                    .into_iter()
                    .find(|g| g.contains(&cone))
                    .unwrap();
                let total = self.total(&group);
                if (0..3).any(|i| total[i] < stores[i]) {
                    return Err(Rejection::Unaffordable);
                }
                let id = self.next_tissue;
                let organism = self.next_organism;
                self.next_tissue = id.checked_add(1).ok_or(Rejection::Invalid)?;
                self.next_organism = organism.checked_add(1).ok_or(Rejection::Invalid)?;
                let rest: Vec<_> = group.into_iter().filter(|t| *t != cone).collect();
                self.tissues.remove(&cone);
                self.edges.retain(|&(a, b)| a != cone && b != cone);
                self.distribute(&rest, std::array::from_fn(|i| total[i] - stores[i]));
                self.tissues.insert(
                    id,
                    Tissue {
                        id,
                        organism,
                        policy: c.policy,
                        role,
                        cell,
                        size,
                        development: [0; 3],
                        invested: [0; 3],
                        support,
                        health: 100,
                        shortage_ticks: 0,
                        shade_ticks: 0,
                        bare_ticks: 0,
                        stores,
                        allocation: 0,
                    },
                );
                self.parents.insert(organism, c.organism);
                self.prune();
                Ok(())
            }
            Intent::Grow { .. } => self.grow(intent, None, env),
        }
    }

    // Normally the parent's own frame. Grass recovery validates the entire
    // component in its new frame before presenting the parent here. Only a
    // successful purchase lets it publish that placement.
    fn grow(
        &mut self,
        intent: &Intent,
        placement: Option<(Support, [i32; 2])>,
        env: &impl Environment,
    ) -> Result<(), Rejection> {
        let Intent::Grow {
            parent,
            role,
            size,
            cell,
            support,
        } = *intent
        else {
            return Err(Rejection::Invalid);
        };
        let mut p = self.tissues.get(&parent).ok_or(Rejection::Invalid)?.clone();
        if p.health == 0 {
            return Err(Rejection::Dead);
        }
        if let Some((ground, at)) = placement {
            p.support = Some(ground);
            p.cell = at;
        }
        if matches!(p.policy, grass::POLICY | moss::POLICY) && p.support != support {
            return Err(Rejection::Support);
        }
        let distance = (i64::from(p.cell[0]) - i64::from(cell[0])).abs()
            + (i64::from(p.cell[1]) - i64::from(cell[1])).abs();
        if distance != 1 {
            return Err(Rejection::Invalid);
        }
        self.validate_site(role, size, cell, support, env)?;
        if self.tissues.len() >= self.config.max_tissues {
            return Err(Rejection::TissueLimit);
        }
        let group = self
            .components()
            .into_iter()
            .find(|g| g.contains(&parent))
            .unwrap();
        let total = self.total(&group);
        let cost = scaled(self.config.growth_per_size[role.index()], size);
        if (0..3).any(|i| total[i] < cost[i]) {
            return Err(Rejection::Unaffordable);
        }
        let id = self.next_tissue;
        let next = id.checked_add(1).ok_or(Rejection::Invalid)?;
        let left = std::array::from_fn(|i| total[i] - cost[i]);
        self.next_tissue = next;
        self.tissues.insert(
            id,
            Tissue {
                id,
                organism: p.organism,
                policy: p.policy,
                role,
                cell,
                size,
                development: [0; 3],
                invested: [0; 3],
                support,
                health: 100,
                shortage_ticks: 0,
                shade_ticks: 0,
                bare_ticks: 0,
                stores: [0; 3],
                allocation: 0,
            },
        );
        self.edges.insert(edge(parent, id));
        add(&mut self.ledger.growth, cost);
        let mut grown = group;
        grown.push(id);
        grown.sort_unstable();
        self.distribute(&grown, left);
        Ok(())
    }
    /// Growth is only committed during tick(), after maintenance, never directly
    /// by a brain. Requests beyond max_intents reject the whole input batch.
    pub fn tick(
        &mut self,
        expected_tick: u64,
        paused: bool,
        elapsed_ticks: u8,
        intents: &[Intent],
        env: &impl Environment,
    ) -> Result<(), Rejection> {
        if paused || elapsed_ticks == 0 {
            return Ok(());
        }
        if elapsed_ticks != 1 {
            return Err(Rejection::Invalid);
        }
        if expected_tick != self.tick || self.tick == u64::MAX {
            return Err(Rejection::Stale);
        }
        if intents.len() > self.config.max_intents {
            return Err(Rejection::WorkLimit);
        }
        // Validate all host samples before mutating any state.
        let mut samples = BTreeMap::new();
        for t in self.tissues.values().filter(|t| t.health > 0) {
            let e = env.exposure(t);
            if e.nutrients > 1000 || e.water > 1000 || e.light > 1000 {
                return Err(Rejection::Invalid);
            }
            samples.insert(t.id, e);
        }
        self.tick += 1;
        self.ledger = Ledger {
            tick: self.tick,
            ..Ledger::default()
        };
        self.normalize();
        for group in self.components() {
            let mut pool = self.total(&group);
            let mut capacity = [0; 3];
            let mut crown =
                (self.tissues[&group[0]].policy == tree::POLICY).then(tree::Whole::default);
            for id in &group {
                add(&mut capacity, self.capacity(*id));
                if let Some(crown) = &mut crown {
                    crown.sample(&self.config, &self.tissues[id], samples[id]);
                }
            }
            let metabolism = crown.map(|c| c.metabolism()).unwrap_or_default();
            for id in &group {
                let t = &self.tissues[id];
                let e = samples[id];
                // Passive contact supply: roots from dirt, moss from any eligible surface.
                let contact = match t.role {
                    Role::Root => Some((e.dirt_contact, self.config.root_intake_per_size)),
                    Role::Moss => Some((e.surface_contact, self.config.moss_intake_per_size)),
                    Role::Runner | Role::Shoot | Role::Wood | Role::Cone => None,
                };
                let mut intake = [0; 3];
                if let Some((true, rates)) = contact {
                    for (i, fraction) in [e.nutrients, e.water].into_iter().enumerate() {
                        intake[i] = rates[i] * u64::from(t.size) * u64::from(fraction) / 1000;
                    }
                }
                if let Some((eligible, _)) = contact {
                    let accepted =
                        std::array::from_fn(|i| intake[i].min(capacity[i].saturating_sub(pool[i])));
                    let record = ContactIntake {
                        zero: std::array::from_fn(|i| {
                            if !eligible {
                                Some(UptakeZero::NoContact)
                            } else if intake[i] == 0 {
                                Some(UptakeZero::SupplyOrRounding)
                            } else if accepted[i] == 0 {
                                Some(UptakeZero::Capacity)
                            } else {
                                None
                            }
                        }),
                        eligible,
                        offered: intake,
                        accepted,
                        overflow: std::array::from_fn(|i| intake[i] - accepted[i]),
                    };
                    if t.role == Role::Root {
                        self.ledger.roots.insert(*id, record);
                    } else {
                        self.ledger.surfaces.insert(*id, record);
                    }
                }
                intake[2] = match t.role {
                    Role::Shoot if metabolism == tree::Metabolism::Dormant => 0,
                    Role::Shoot => {
                        self.config.shoot_energy_per_size * u64::from(t.size) * u64::from(e.light)
                            / 1000
                    }
                    // Shade-adapted response: full yield from the saturation level upward.
                    Role::Moss => {
                        let saturation = u64::from(self.config.moss_light_saturation);
                        self.config.moss_energy_per_size
                            * u64::from(t.size)
                            * u64::from(e.light).min(saturation)
                            / saturation
                    }
                    Role::Root | Role::Runner | Role::Wood | Role::Cone => 0,
                };
                add(&mut pool, intake);
                add(&mut self.ledger.intake, intake);
            }
            // Intake is bounded by current capacity BEFORE paying maintenance.
            self.distribute(&group, pool);
            pool = self.total(&group);
            let mut order = group.clone();
            order.sort_by_key(|id| (std::cmp::Reverse(self.tissues[id].allocation), *id));
            for id in order {
                let t = self.tissues.get_mut(&id).unwrap();
                t.bare_ticks = if t.role == Role::Root && !samples[&id].dirt_contact {
                    t.bare_ticks.saturating_add(1)
                } else {
                    0
                };
                if !metabolism.charge(self.tick) {
                    t.shade_ticks = 0;
                    self.ledger.waiting.insert(id, WaitReason::Idle);
                    continue;
                }
                let cost = self.config.maintenance(t.role, t.size);
                let mut shortage = false;
                for i in 0..3 {
                    let paid = cost[i].min(pool[i]);
                    pool[i] -= paid;
                    self.ledger.maintenance[i] += paid;
                    self.ledger.unmet[i] += cost[i] - paid;
                    shortage |= paid < cost[i];
                }
                t.shortage_ticks = if shortage {
                    t.shortage_ticks.saturating_add(1)
                } else {
                    0
                };
                let threshold = match t.role {
                    Role::Shoot => Some(self.config.local_light_threshold),
                    Role::Moss => Some(self.config.moss_light_threshold),
                    Role::Root | Role::Runner | Role::Wood | Role::Cone => None,
                };
                let shade = metabolism == tree::Metabolism::Active
                    && threshold.is_some_and(|limit| samples[&id].light < limit);
                t.shade_ticks = if shade {
                    t.shade_ticks.saturating_add(1)
                } else {
                    0
                };
                let old_health = t.health;
                if t.shortage_ticks > self.config.grace_ticks
                    || t.shade_ticks > self.config.grace_ticks
                {
                    t.health = t.health.saturating_sub(self.config.damage_per_tick);
                } else if !shortage && !shade {
                    t.health = (t.health + self.config.recovery_per_tick).min(100);
                }
                let dying = t.health == 0;
                if dying {
                    t.health = old_health;
                }
                self.ledger.waiting.insert(
                    id,
                    if dying {
                        WaitReason::Dead
                    } else if shade {
                        WaitReason::Shade
                    } else if shortage {
                        WaitReason::Shortage
                    } else {
                        WaitReason::Idle
                    },
                );
            }
            // Shares at the moment of death are lost; surviving shares are
            // retained, then re-pooled only over the remaining live connections.
            // Use pre-death capacities to avoid moving a dying bridge's reserves.
            self.distribute(&group, pool);
            for id in &group {
                if self.ledger.waiting.get(id) == Some(&WaitReason::Dead) {
                    let t = self.tissues.get_mut(id).unwrap();
                    t.health = 0;
                    add(&mut self.ledger.loss, t.stores);
                    t.stores = [0; 3];
                }
            }
        }
        self.normalize();
        for intent in intents {
            let result = self.apply(intent, env);
            self.ledger.results.push(result);
        }
        for t in self.tissues.values().filter(|t| t.health == 0) {
            self.ledger.waiting.insert(t.id, WaitReason::Dead);
        }
        Ok(())
    }
    /// External damage/topology events occur between ticks. Their loss is
    /// inspectable immediately in the current ledger, before its next reset.
    /// Cutting/crushing reduces health; a killed tissue loses its canonical share.
    /// Dead cells remain occupied until the host explicitly removes them.
    pub fn damage(&mut self, id: TissueId, amount: u16) -> Result<(), Rejection> {
        self.damage_many(&[id], amount)
    }

    /// One simultaneous event. Settle stores once before any tissue dies,
    /// so rounding after an earlier loss cannot change a later victim's share.
    pub fn damage_many(&mut self, ids: &[TissueId], amount: u16) -> Result<(), Rejection> {
        if amount > 100 || ids.iter().any(|id| !self.tissues.contains_key(id)) {
            return Err(Rejection::Invalid);
        }
        if amount == 0 || ids.is_empty() {
            return Ok(());
        }
        self.normalize();
        for id in ids.iter().collect::<BTreeSet<_>>() {
            let t = self.tissues.get_mut(id).unwrap();
            t.health = t.health.saturating_sub(amount);
            if t.health == 0 {
                add(&mut self.ledger.loss, t.stores);
                t.stores = [0; 3];
            }
        }
        self.normalize();
        Ok(())
    }
    pub fn sever(&mut self, a: u64, b: u64) -> Result<(), Rejection> {
        if !self.edges.contains(&edge(a, b)) {
            return Err(Rejection::Invalid);
        }
        self.normalize();
        self.edges.remove(&edge(a, b));
        self.normalize();
        Ok(())
    }
    /// Severs `a` from `b`, as `sever` does, and makes the tissue still
    /// connected to `b` an organism of its own: a fragment of the same policy
    /// with no lineage. It keeps its share of the stores and pays its upkeep
    /// from them, and no brain that keeps to its own organism grows it.
    /// Returns the new organism.
    pub fn detach(&mut self, a: TissueId, b: TissueId) -> Result<OrganismId, Rejection> {
        if !self.edges.contains(&edge(a, b)) {
            return Err(Rejection::Invalid);
        }
        if self.organism_count() >= self.config.max_organisms {
            return Err(Rejection::OrganismLimit);
        }
        let organism = self.next_organism;
        self.next_organism = organism.checked_add(1).ok_or(Rejection::Invalid)?;
        self.sever(a, b)?;
        let mut fragment = vec![b];
        let mut cursor = 0;
        while cursor < fragment.len() {
            let id = fragment[cursor];
            cursor += 1;
            for &(x, y) in &self.edges {
                let next = if x == id {
                    y
                } else if y == id {
                    x
                } else {
                    continue;
                };
                if !fragment.contains(&next) {
                    fragment.push(next);
                }
            }
        }
        for id in fragment {
            self.tissues.get_mut(&id).unwrap().organism = organism;
        }
        Ok(organism)
    }
    pub fn remove(&mut self, id: u64) -> Result<(), Rejection> {
        self.remove_many(&[id])
    }
    /// Simultaneous cutting loses the pre-cut shares, independent of ID order.
    pub fn remove_many(&mut self, ids: &[TissueId]) -> Result<(), Rejection> {
        let ids: BTreeSet<_> = ids.iter().copied().collect();
        if ids.iter().any(|id| !self.tissues.contains_key(id)) {
            return Err(Rejection::Invalid);
        }
        self.normalize();
        for id in &ids {
            let t = self.tissues.remove(id).unwrap();
            add(&mut self.ledger.loss, t.stores);
        }
        self.edges
            .retain(|(a, b)| !ids.contains(a) && !ids.contains(b));
        self.normalize();
        self.prune();
        Ok(())
    }
    /// Lineage lasts while an organism has tissue.
    fn prune(&mut self) {
        let present: BTreeSet<OrganismId> = self.tissues.values().map(|t| t.organism).collect();
        self.parents.retain(|child, _| present.contains(child));
        if self
            .grass_seeds
            .head
            .as_ref()
            .is_some_and(|h| !self.tissues.contains_key(&h.shoot))
        {
            self.grass_seeds.head = None;
        }
    }
    pub fn resize_storage(&mut self, id: u64, size: u16) -> Result<(), Rejection> {
        if size == 0 || size > self.config.max_size {
            return Err(Rejection::Invalid);
        }
        let t = self.tissues.get(&id).ok_or(Rejection::Invalid)?;
        // Shrink only: growing biomass must use a paid growth intent.
        if size > t.size || t.health == 0 {
            return Err(Rejection::Invalid);
        }
        self.normalize();
        self.tissues.get_mut(&id).unwrap().size = size;
        self.normalize();
        Ok(())
    }
}
#[cfg(test)]
mod tests;
