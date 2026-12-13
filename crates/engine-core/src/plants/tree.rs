//! A tree's growth policy. Every growth point of the tree bids at every
//! decision, whether or not the tree can afford it. The world measures each
//! point's neighboring cells first, checks the winning bids and turns them
//! into ordinary runtime intents. A brain sees one point's `View` at a time,
//! so a trained model can stand in for the hand-written `Conifer`. See
//! `docs/plants.md`.
use super::*;
use std::cmp::Reverse;

/// Garden Lab's seed, and the tick its conifer is saved at.
pub const GROWN_SEED: u64 = 42;
pub const GROWN_TICK: u64 = 600;

pub const GROWN_CONIFER: &str = include_str!("../../assets/grown-conifer.json");

/// The saved conifer.
pub fn grown_conifer() -> Established {
    serde_json::from_str(GROWN_CONIFER).expect("the saved conifer")
}

/// Fallen pieces still use their original growth cells until all their
/// tissue dies. Return the spent organisms and the tissue to retire, so
/// the host can keep the physical wood without reserving those cells.
pub fn withered_fragments(
    o: &Observation,
    fragments: impl IntoIterator<Item = OrganismId>,
) -> (BTreeSet<OrganismId>, Vec<TissueId>) {
    let mut withered: BTreeSet<_> = fragments.into_iter().collect();
    for t in &o.tissues {
        if t.health > 0 {
            withered.remove(&t.organism);
        }
    }
    let gone = o
        .tissues
        .iter()
        .filter(|t| withered.contains(&t.organism))
        .map(|t| t.id)
        .collect();
    (withered, gone)
}

/// Tree policy version 1.
pub const POLICY: u64 = 0x7472_6565_0000_0001;
/// The most empty cells a host measures light at per decision: one lighting
/// query batch.
pub const MAX_PROBES: usize = crate::lighting::MAX_RECEIVERS;
/// The most cells a seed may drift across, and fall.
const MAX_DRIFT: u16 = 64;
const MAX_FALL: usize = 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Traits {
    pub identity: u64,
    /// One decision per this many fixed ticks; physiology still runs.
    pub decision_interval_ticks: u16,
    /// Winning bids that become intents at each decision.
    pub bids_per_decision: usize,
    /// The tree's own living and dead tissue on its support.
    pub max_tissues: usize,
    pub root_size: u16,
    pub wood_size: u16,
    pub needle_size: u16,
    /// Foliage, the summed sizes of living needles, that each size of wood
    /// supplies beyond it. As in the pipe model, a stem's cross-section
    /// follows the foliage it feeds, so wood must thicken before needles
    /// beyond it grow or mature further.
    pub foliage_per_wood_size: u16,
    /// Thousandths of the light crossing a cell of wood, or of needles, that
    /// gets through. By default a branch takes a quarter and a cluster of
    /// needles two fifths.
    pub wood_transmits: u16,
    pub needle_transmits: u16,
    /// The size the tree grows a cone at. A cone ripens to size three before
    /// it drops with its seed.
    pub cone_size: u16,
    /// The most living cones the tree carries at once.
    pub max_cones: u16,
    /// The most organisms grown from the tree's seeds that hold tissue at
    /// once, living or dead.
    pub max_offspring: u16,
    /// The most cells the wind carries a falling seed to either side.
    pub seed_drift: u16,
    /// A seed sprouts only into a cell lit at least `sprout_light`, from dirt
    /// watered at least `sprout_water`, both in thousandths.
    pub sprout_light: u16,
    pub sprout_water: u16,
    /// The finite reserves each seed holds: the planted seed's, and those of
    /// each seed a cone drops, which the tree's stores pay for.
    pub starting_reserves: Resources,
}
impl Default for Traits {
    fn default() -> Self {
        Self {
            identity: 1,
            decision_interval_ticks: 1,
            bids_per_decision: 4,
            max_tissues: 160,
            root_size: 2,
            wood_size: 1,
            needle_size: 1,
            foliage_per_wood_size: 6,
            wood_transmits: 750,
            needle_transmits: 600,
            cone_size: 1,
            max_cones: 2,
            max_offspring: 3,
            seed_drift: 8,
            sprout_light: 400,
            sprout_water: 250,
            starting_reserves: [40; 3],
        }
    }
}
impl Traits {
    fn foliage_capacity(&self, wood_size: u16) -> u16 {
        wood_size.saturating_mul(self.foliage_per_wood_size)
    }

    /// The size the tree grows a new tissue of this role at.
    fn size(&self, role: Role) -> u16 {
        match role {
            Role::Root => self.root_size,
            Role::Wood => self.wood_size,
            Role::Cone => self.cone_size,
            _ => self.needle_size,
        }
    }
}

/// What a growth point is, from where it sits in the tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// The trunk's top.
    Leader,
    Trunk,
    BranchTip,
    Branch,
    RootTip,
    Root,
    Needle,
    Cone,
}
const KINDS: [Kind; 8] = [
    Kind::Leader,
    Kind::Trunk,
    Kind::BranchTip,
    Kind::Branch,
    Kind::RootTip,
    Kind::Root,
    Kind::Needle,
    Kind::Cone,
];

/// What already holds a cell: this tree's tissue by role, or another plant's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holder {
    Wood,
    Needle,
    Root,
    Cone,
    Other,
}

/// The whole tree, as every point's view shares it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Whole {
    /// Living tissue's stores and their capacity.
    pub stores: Resources,
    pub capacity: Resources,
    /// Intake this tick's exposures offer, and the upkeep its living tissue owes.
    pub intake: Resources,
    pub upkeep: Resources,
    /// Living tissue short of resources, and living needles in shade.
    pub short: u16,
    pub shaded: u16,
    /// Living needles and their summed sizes, living wood and roots, and dead
    /// tissue of every role.
    pub needles: u16,
    pub foliage: u16,
    /// How much living foliage a fully thickened trunk can supply.
    pub max_foliage: u16,
    pub wood: u16,
    pub roots: u16,
    pub dead: u16,
    pub max_tissues: u16,
    /// Living cones, and organisms grown from the tree's seeds, with the
    /// most of each the world allows.
    pub cones: u16,
    pub max_cones: u16,
    pub offspring: u16,
    pub max_offspring: u16,
    /// The highest wood above the origin, and the deepest root below it.
    pub height: i32,
    pub depth: i32,
    /// The tree's balance, while the host holds its wood as bodies.
    pub balance: Option<Balance>,
}

/// Maintenance and growth slow together. Dim crowns still collect light
/// between charges. Dormant crowns close and draw only on stored energy.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Metabolism {
    #[default]
    Active,
    Dim(u64),
    Dormant,
}
impl Metabolism {
    /// Ten or fewer full charges during 4,800 dark steps.
    const DORMANT_INTERVAL: u64 = 512;

    pub(super) fn charge(self, tick: u64) -> bool {
        match self {
            Self::Active => true,
            Self::Dim(interval) => tick.is_multiple_of(interval),
            Self::Dormant => tick.is_multiple_of(Self::DORMANT_INTERVAL),
        }
    }
}

impl Whole {
    /// Use the same current exposures in growth decisions and in the
    /// runtime, which assesses each live connected component separately.
    pub(super) fn sample(&mut self, c: &Config, t: &Tissue, e: Exposure) {
        add(&mut self.stores, t.stores);
        add(&mut self.upkeep, c.maintenance(t.role, t.size));
        let size = u64::from(t.size);
        match t.role {
            Role::Root if e.dirt_contact => {
                for (i, fraction) in [e.nutrients, e.water].into_iter().enumerate() {
                    self.intake[i] +=
                        c.root_intake_per_size[i] * size * u64::from(fraction.min(1000)) / 1000;
                }
            }
            Role::Shoot => {
                self.intake[2] +=
                    c.shoot_energy_per_size * size * u64::from(e.light.min(1000)) / 1000;
                self.needles = self.needles.saturating_add(1);
                self.shaded = self
                    .shaded
                    .saturating_add(u16::from(e.light < c.local_light_threshold));
            }
            Role::Wood => self.wood = self.wood.saturating_add(1),
            _ => {}
        }
    }

    /// Local shadows still cost individual needles. Only an energy deficit
    /// across most of a rooted crown slows the whole tree. Losing root
    /// supply or the last full charge ends rest, so darkness can still kill.
    pub(super) fn metabolism(&self) -> Metabolism {
        if self.wood == 0
            || self.shaded <= self.needles / 2
            || self.intake[0] == 0
            || self.intake[1] == 0
            || self.intake[2] >= self.upkeep[2]
            || self.stores[2] < self.upkeep[2]
        {
            Metabolism::Active
        } else if self.shaded == self.needles || self.intake[2] == 0 {
            Metabolism::Dormant
        } else {
            // Budget half the available light for rebuilding reserves.
            // Powers of two keep charge boundaries aligned as light varies.
            let steps = self.upkeep[2].div_ceil(self.intake[2]);
            let interval = steps.saturating_mul(2).min(Metabolism::DORMANT_INTERVAL);
            Metabolism::Dim(interval.next_power_of_two())
        }
    }
}

/// The most a load reads, in thousandths of the safe load: ten times it.
pub const MAX_LOAD: u16 = 10_000;

/// A tree's balance, as the host measured its body for one decision: how it
/// leans, where its weight lies and how its roots hold it. Lengths are in
/// thousandths of a cell, and loads in thousandths of the safe load, at most
/// `MAX_LOAD`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Balance {
    /// The angle from local up, against gravity, to the tree's up, in
    /// milliradians, positive toward the tree's side: its positive across.
    /// `None` where gravity is too weak to tell down.
    pub lean: Option<i16>,
    /// Where the center of the weight its roots hold up lies from the trunk's
    /// foot: up, against gravity, and across it, positive on the tree's side.
    /// `None` where gravity is too weak to tell down.
    pub center: Option<[i32; 2]>,
    /// That weight's mass: the wood with what grows on it and what lies
    /// fastened on it, each as gravity draws it, in thousandths of the host's
    /// unit of mass. It is in the host's units, so the encoder leaves it out;
    /// the loads it puts on the hinges and anchors read instead.
    pub mass: u32,
    /// Roots whose anchors hold the tree in the dirt, the most loaded anchor's
    /// load and the most loaded hinge's in the tree's wood.
    pub anchors: u16,
    pub anchor_load: u16,
    pub hinge_load: u16,
    /// The capacity the anchors have left, summed, in thousandths of one
    /// fresh anchor's.
    pub capacity: u32,
    /// Anchors loaded past their safe load now, and roots that have let go
    /// of the dirt for good.
    pub failing: u16,
    pub lost: u16,
}

/// What holds one point, as the host measured it: wood's hinge to the wood it
/// grew from, or for the trunk's foot to the roots, and a root's anchor in the
/// dirt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hold {
    /// Its load in thousandths of its safe load, at most `MAX_LOAD`.
    pub load: u16,
    /// The share of its capacity it has left, in thousandths.
    pub integrity: u16,
}

/// A host's measure of its trees' bodies for one decision: each tree's
/// balance by its organism, and each tissue's hold. Empty while no tree's
/// wood is a body.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mechanics {
    pub balance: BTreeMap<OrganismId, Balance>,
    pub holds: BTreeMap<TissueId, Hold>,
}

/// One growth point: a tissue of the tree, living or dead.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Point {
    pub tissue: TissueId,
    pub kind: Kind,
    pub alive: bool,
    /// Whether it grew from another tissue, and so can be shed.
    pub attached: bool,
    /// Cells along the tree's up from its origin, and across from its axis.
    pub height: i32,
    pub across: i32,
    pub size: u16,
    pub health: u16,
    pub shade_ticks: u32,
    pub shortage_ticks: u32,
    /// Consecutive ticks a root has gone without dirt contact, counted while it
    /// lives; zero for every other role.
    pub bare_ticks: u32,
    /// A living needle's light this tick; `None` for every other point.
    pub light: Option<u16>,
    /// For a branch tip, light one cell above its next outward step.
    /// None if the site is blocked or was not measured this tick.
    pub extension_light: Option<u16>,
    /// Living needles, their foliage and dead tissue from this point outward,
    /// itself included.
    pub needles_beyond: u16,
    pub foliage_beyond: u16,
    pub dead_beyond: u16,
    /// The foliage wood supplies at its size; `None` unless wood.
    pub carry: Option<u16>,
    /// The least more foliage any wood from the seed out to this point can
    /// supply; `None` when no wood lies on the way.
    pub headroom: Option<u16>,
    /// Paid progress toward the next size, and that size's target if it can develop.
    pub development: Resources,
    pub target: Option<Resources>,
    /// Its hinge or anchor, while the host holds it as a body.
    pub hold: Option<Hold>,
}

/// One neighboring cell of a point, measured by the world before it bids.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub cell: [i32; 2],
    /// The step in the tree's frame: along its up, and away from (1) or
    /// toward (-1) its axis.
    pub along: i8,
    pub outward: i8,
    pub holder: Option<Holder>,
    /// Whether the world would place wood, a needle, a root or a cone here
    /// now, before cost.
    pub open: [bool; 4],
    /// Light measured at the empty cell, if the host probed it.
    pub light: Option<u16>,
    /// Nutrient and water supply fractions a root would take here, if dirt.
    pub soil: Option<[u16; 2]>,
}

/// Everything a brain sees when one point bids. Candidates are the point's
/// four neighbors in the tree's frame: up, down, and either side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub whole: Whole,
    pub point: Point,
    pub candidates: [Candidate; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Wait,
    /// Grow wood, a needle or a root into the best candidate the world accepts.
    Grow(Role),
    /// Pay toward the point's next size: wood thickens, needles mature.
    Thicken,
    /// Drop the point and everything beyond it.
    Shed,
    /// Drop a ripe cone with its seed, which the wind carries to the ground.
    Release,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bid {
    pub action: Action,
    /// Higher bids are taken first; ties go to the lower tissue ID.
    pub priority: i16,
    /// Candidate indices in the order to try; the world takes the first it accepts.
    pub ranking: Vec<usize>,
}
impl Bid {
    pub fn wait() -> Self {
        Self {
            action: Action::Wait,
            priority: 0,
            ranking: Vec::new(),
        }
    }
}

/// Why the world turned a bid down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Dead,
    /// Needles and cones grow nothing, roots grow roots, only the seed starts
    /// a trunk, wood grows wood, needles and cones, and only a cone drops a
    /// seed.
    Role,
    /// The tree, its cones, its offspring or the world's organisms are at
    /// their limit.
    Population,
    /// No ranked candidate is open, another bid claimed it first, or the
    /// wind would carry a seed where it cannot lie.
    Space,
    /// Wood on the way already supplies all the foliage its size allows.
    Load,
    Size,
    /// Too little light: a needle's own, or at the cell a seed sprouts into.
    Shade,
    Shortage,
    /// A tissue that grew from nothing cannot be shed.
    Seed,
    /// Only a ripe cone drops its seed.
    Unripe,
    /// A seed sprouts only from dirt watered at least `sprout_water`.
    Dry,
    /// Shed earlier in this decision.
    Shed,
    /// The tree's connected stores cannot pay for it after the bids before it.
    Resource,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Waited,
    /// The bid became an intent, into the given candidate when it grows.
    Won(Option<usize>),
    /// Higher bids spent the decision's budget first.
    Outbid,
    Refused(Refusal),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub view: View,
    pub bid: Bid,
    pub outcome: Outcome,
}

/// One decision: its intents, and every point's view, bid and outcome in
/// tissue order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Round {
    pub waiting: Option<Limit>,
    pub intents: Vec<Intent>,
    pub records: Vec<Record>,
}

/// What the host measures for the tree: at empty cells for its candidates,
/// and of its body where the host holds its wood as bodies.
pub trait Senses {
    /// Light at an empty cell this tick, if the host probed it.
    fn light(&self, cell: [i32; 2]) -> Option<u16>;
    /// Nutrient and water supply fractions a root would take at this cell,
    /// if it is eligible dirt.
    fn soil(&self, cell: [i32; 2]) -> Option<[u16; 2]>;
    /// A tree's balance, by its organism. A host that holds no tree as a body
    /// measures none.
    fn balance(&self, _organism: OrganismId) -> Option<Balance> {
        None
    }
    /// What holds a tissue, if the host holds it as a body.
    fn hold(&self, _tissue: TissueId) -> Option<Hold> {
        None
    }
}

/// Decides one point's bid from its view alone.
pub trait TreeBrain {
    fn bid(&mut self, view: &View) -> Bid;
}

fn slot(role: Role) -> Option<usize> {
    match role {
        Role::Wood => Some(0),
        Role::Shoot => Some(1),
        Role::Root => Some(2),
        Role::Cone => Some(3),
        Role::Runner | Role::Moss => None,
    }
}

fn step(cell: [i32; 2], delta: [i32; 2]) -> Option<[i32; 2]> {
    Some([
        cell[0].checked_add(delta[0])?,
        cell[1].checked_add(delta[1])?,
    ])
}

fn count(n: usize) -> u16 {
    n.min(usize::from(u16::MAX)) as u16
}

/// At most `budget` of the cells, in cell order: a window that moves with the
/// tick, so every cell is measured within a few decisions.
fn rotate(cells: Vec<[i32; 2]>, tick: u64, budget: usize) -> Vec<[i32; 2]> {
    if cells.len() <= budget {
        return cells;
    }
    let start = (tick as usize).wrapping_mul(budget) % cells.len();
    let mut chosen: Vec<_> = (0..budget)
        .map(|i| cells[(start + i) % cells.len()])
        .collect();
    chosen.sort_unstable();
    chosen
}

/// A fixed integer hash, so the wind blows alike on every platform.
fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

/// The tree's own tissue as it grew. Growth joins each new, higher ID to its
/// parent, so a pass in descending ID order meets every child before its
/// parent.
struct Shape<'a> {
    tissues: BTreeMap<TissueId, &'a Tissue>,
    parent: BTreeMap<TissueId, TissueId>,
    children: BTreeMap<TissueId, Vec<TissueId>>,
    /// Living needles, their foliage and dead tissue from each tissue
    /// outward, itself included.
    beyond: BTreeMap<TissueId, [u16; 3]>,
}
impl Shape<'_> {
    /// A tissue and the tissues it grew from, back to the seed.
    fn path(&self, id: TissueId) -> impl Iterator<Item = TissueId> + '_ {
        std::iter::successors(Some(id), |id| self.parent.get(id).copied())
    }

    /// A tissue and everything that grew from it.
    fn subtree(&self, id: TissueId) -> Vec<TissueId> {
        let mut all = vec![id];
        let mut cursor = 0;
        while cursor < all.len() {
            all.extend(self.children.get(&all[cursor]).into_iter().flatten());
            cursor += 1;
        }
        all
    }

    /// The living tissue a living tissue's pooled stores are keyed by: the
    /// first of its component, where living connections end at dead tissue.
    fn component(&self, id: TissueId) -> TissueId {
        self.path(id)
            .take_while(|id| self.tissues[id].health > 0)
            .last()
            .unwrap_or(id)
    }
}

/// What one decision has committed so far.
struct Decision {
    budget: usize,
    population: usize,
    total: usize,
    claimed: BTreeSet<[i32; 2]>,
    gone: BTreeSet<TissueId>,
    pools: BTreeMap<TissueId, Resources>,
    spent: BTreeMap<TissueId, Resources>,
    /// Foliage this decision grows beyond each wood tissue.
    added: BTreeMap<TissueId, u16>,
    /// Living cones, the tree's offspring and the world's organisms,
    /// counting what this decision has committed.
    cones: u16,
    offspring: u16,
    organisms: usize,
    intents: Vec<Intent>,
}

/// A tree is the organism of this policy whose tissue holds its origin on its
/// support: the seed, planted or dropped by a cone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tree {
    pub traits: Traits,
    /// The seed's cell in the support's local frame.
    pub origin: [i32; 2],
    /// Cardinal biological up in the support's local cell frame, from host gravity.
    pub up: [i32; 2],
    pub support: Support,
}
impl Tree {
    pub fn new(
        traits: Traits,
        origin: [i32; 2],
        up: [i32; 2],
        support: Support,
    ) -> Result<Self, Rejection> {
        if ![[1, 0], [-1, 0], [0, 1], [0, -1]].contains(&up)
            || traits.decision_interval_ticks == 0
            || traits.bids_per_decision == 0
            || traits.max_tissues == 0
            || traits.max_tissues > 1024
            || traits.foliage_per_wood_size == 0
            || [
                traits.root_size,
                traits.wood_size,
                traits.needle_size,
                traits.cone_size,
            ]
            .contains(&0)
            || traits.wood_transmits >= 1000
            || traits.needle_transmits >= 1000
            || traits.seed_drift > MAX_DRIFT
            || traits.sprout_light > 1000
            || traits.sprout_water > 1000
        {
            return Err(Rejection::Invalid);
        }
        Ok(Self {
            traits,
            origin,
            up,
            support,
        })
    }

    /// Deliberate planting is a host action, never invoked by the growth
    /// policy: one root at the origin holding the seed's reserves.
    pub fn plant(
        &self,
        plants: &mut Plants,
        env: &impl Environment,
    ) -> Result<TissueId, Rejection> {
        plants.seed(
            POLICY,
            Role::Root,
            self.traits.root_size,
            self.origin,
            Some(self.support),
            self.traits.starting_reserves,
            env,
        )
    }

    fn side(&self) -> [i32; 2] {
        [self.up[1], -self.up[0]]
    }

    /// Up, down, and the two sides, in the support's local frame.
    fn steps(&self) -> [[i32; 2]; 4] {
        let side = self.side();
        [self.up, self.up.map(|v| -v), side, side.map(|v| -v)]
    }

    /// A cell's height along up from the origin, and its offset across.
    fn frame(&self, cell: [i32; 2]) -> [i32; 2] {
        let d = [0, 1].map(|i| i64::from(cell[i]) - i64::from(self.origin[i]));
        let side = self.side();
        let dot = |axis: [i32; 2]| {
            (d[0] * i64::from(axis[0]) + d[1] * i64::from(axis[1]))
                .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
        };
        [dot(self.up), dot(side)]
    }

    /// The share of the light crossing a tissue that gets through, for the
    /// host's light publication. The tree's wood and needles let some
    /// through; anything else, another plant's tissue included, none.
    pub fn transmits(&self, t: &Tissue) -> f32 {
        if t.policy != POLICY || t.support != Some(self.support) {
            return 0.0;
        }
        let thousandths = match t.role {
            Role::Wood => self.traits.wood_transmits,
            Role::Shoot => self.traits.needle_transmits,
            _ => 0,
        };
        f32::from(thousandths) / 1000.0
    }

    /// The organism whose tissue holds the tree's origin, if any.
    pub fn organism(&self, o: &Observation) -> Option<OrganismId> {
        o.tissues
            .iter()
            .find(|t| {
                t.cell == self.origin && t.policy == POLICY && t.support == Some(self.support)
            })
            .map(|t| t.organism)
    }

    /// The tree's tissue: its organism's, on its support, of the roles a
    /// tree grows.
    pub fn own<'a>(&self, o: &'a Observation) -> impl Iterator<Item = &'a Tissue> {
        let support = Some(self.support);
        let organism = self.organism(o);
        o.tissues.iter().filter(move |t| {
            Some(t.organism) == organism
                && t.policy == POLICY
                && t.support == support
                && matches!(t.role, Role::Root | Role::Wood | Role::Shoot | Role::Cone)
        })
    }

    fn shape<'a>(&self, o: &'a Observation) -> Shape<'a> {
        let tissues: BTreeMap<TissueId, &Tissue> = self.own(o).map(|t| (t.id, t)).collect();
        let mut parent = BTreeMap::new();
        let mut children: BTreeMap<TissueId, Vec<TissueId>> = BTreeMap::new();
        for &(a, b) in &o.connections {
            if tissues.contains_key(&a) && tissues.contains_key(&b) {
                parent.insert(b, a);
                children.entry(a).or_default().push(b);
            }
        }
        let mut beyond: BTreeMap<TissueId, [u16; 3]> = BTreeMap::new();
        for t in tissues.values().rev() {
            let needle = t.health > 0 && t.role == Role::Shoot;
            let mut sum = [
                u16::from(needle),
                if needle { t.size } else { 0 },
                u16::from(t.health == 0),
            ];
            for child in children.get(&t.id).into_iter().flatten() {
                let c = beyond[child];
                sum = std::array::from_fn(|i| sum[i].saturating_add(c[i]));
            }
            beyond.insert(t.id, sum);
        }
        Shape {
            tissues,
            parent,
            children,
            beyond,
        }
    }

    fn carry(&self, t: &Tissue) -> Option<u16> {
        (t.role == Role::Wood).then(|| self.traits.foliage_capacity(t.size))
    }

    /// The least more foliage the wood from the seed out to a tissue can
    /// supply, counting the foliage this decision has already grown.
    fn headroom(
        &self,
        shape: &Shape,
        id: TissueId,
        added: &BTreeMap<TissueId, u16>,
    ) -> Option<u16> {
        shape
            .path(id)
            .filter_map(|id| {
                let carry = self.carry(shape.tissues[&id])?;
                let load =
                    shape.beyond[&id][1].saturating_add(added.get(&id).copied().unwrap_or(0));
                Some(carry.saturating_sub(load))
            })
            .min()
    }

    /// Empty air cells beside living wood and roots, plus the needle sites
    /// above branch extensions. Beyond `MAX_PROBES` the set rotates with the
    /// tick, so every cell is measured within a few decisions.
    pub fn probes(&self, o: &Observation, env: &impl Environment) -> Vec<[i32; 2]> {
        rotate(
            self.probe_cells(o, env).into_iter().collect(),
            o.tick,
            MAX_PROBES,
        )
    }

    fn probe_cells(&self, o: &Observation, env: &impl Environment) -> BTreeSet<[i32; 2]> {
        let occupied: BTreeSet<[i32; 2]> = o.tissues.iter().map(|t| t.cell).collect();
        let mut cells = BTreeSet::new();
        for t in self
            .own(o)
            .filter(|t| t.health > 0 && matches!(t.role, Role::Wood | Role::Root))
        {
            if let Some(needle) = self.extension_needle(t, env, |c| occupied.contains(c)) {
                cells.insert(needle);
            }
            for delta in self.steps() {
                let Some(cell) = step(t.cell, delta) else {
                    continue;
                };
                if !occupied.contains(&cell)
                    && env.support_valid(Some(self.support), cell)
                    && env.space_available(cell, Role::Shoot, self.traits.needle_size)
                {
                    cells.insert(cell);
                }
            }
        }
        cells
    }

    /// The next needle on a horizontal branch sits diagonally from its
    /// current tip, outside the four cells that can grow this tick.
    fn extension_needle(
        &self,
        t: &Tissue,
        env: &impl Environment,
        occupied: impl Fn(&[i32; 2]) -> bool,
    ) -> Option<[i32; 2]> {
        if t.role != Role::Wood || t.health == 0 {
            return None;
        }
        let side = self.frame(t.cell)[1].signum();
        if side == 0 {
            return None;
        }
        let wood = step(t.cell, self.side().map(|v| v * side))?;
        let needle = step(wood, self.up)?;
        for (cell, role) in [(wood, Role::Wood), (needle, Role::Shoot)] {
            if occupied(&cell)
                || !env.support_valid(Some(self.support), cell)
                || !env.space_available(cell, role, self.traits.size(role))
            {
                return None;
            }
        }
        Some(needle)
    }

    /// Every point's view, in tissue order.
    pub fn views(
        &self,
        o: &Observation,
        env: &impl Environment,
        senses: &impl Senses,
    ) -> Vec<View> {
        self.survey(o, env, senses).1
    }

    fn survey<'a>(
        &self,
        o: &'a Observation,
        env: &impl Environment,
        senses: &impl Senses,
    ) -> (Shape<'a>, Vec<View>) {
        let shape = self.shape(o);
        let exposure: BTreeMap<TissueId, Exposure> = shape
            .tissues
            .values()
            .filter(|t| t.health > 0)
            .map(|t| (t.id, env.exposure(t)))
            .collect();
        let mut whole = self.whole(o, &shape, &exposure);
        whole.balance = self.organism(o).and_then(|id| senses.balance(id));
        let holders: BTreeMap<[i32; 2], Holder> = o
            .tissues
            .iter()
            .map(|t| {
                let holder = match (shape.tissues.contains_key(&t.id), t.role) {
                    (true, Role::Wood) => Holder::Wood,
                    (true, Role::Shoot) => Holder::Needle,
                    (true, Role::Root) => Holder::Root,
                    (true, Role::Cone) => Holder::Cone,
                    _ => Holder::Other,
                };
                (t.cell, holder)
            })
            .collect();
        let none = BTreeMap::new();
        let views = shape
            .tissues
            .values()
            .map(|t| {
                let [height, across] = self.frame(t.cell);
                let grew = |role: Role, on_axis: bool| {
                    shape.children.get(&t.id).into_iter().flatten().any(|c| {
                        let child = shape.tissues[c];
                        child.role == role && (!on_axis || self.frame(child.cell)[1] == 0)
                    })
                };
                let kind = match t.role {
                    Role::Wood if across == 0 && !grew(Role::Wood, true) => Kind::Leader,
                    Role::Wood if across == 0 => Kind::Trunk,
                    Role::Wood if !grew(Role::Wood, false) => Kind::BranchTip,
                    Role::Wood => Kind::Branch,
                    Role::Root if !grew(Role::Root, false) => Kind::RootTip,
                    Role::Root => Kind::Root,
                    Role::Cone => Kind::Cone,
                    _ => Kind::Needle,
                };
                let light = (t.health > 0 && t.role == Role::Shoot)
                    .then(|| exposure[&t.id].light)
                    .filter(|light| *light <= 1000);
                let [needles_beyond, foliage_beyond, dead_beyond] = shape.beyond[&t.id];
                let point = Point {
                    tissue: t.id,
                    kind,
                    alive: t.health > 0,
                    attached: shape.parent.contains_key(&t.id),
                    height,
                    across,
                    size: t.size,
                    health: t.health,
                    shade_ticks: t.shade_ticks,
                    shortage_ticks: t.shortage_ticks,
                    bare_ticks: t.bare_ticks,
                    light,
                    extension_light: self
                        .extension_needle(t, env, |c| holders.contains_key(c))
                        .and_then(|cell| senses.light(cell)),
                    needles_beyond,
                    foliage_beyond,
                    dead_beyond,
                    carry: self.carry(t),
                    headroom: self.headroom(&shape, t.id, &none),
                    development: t.development,
                    target: o.config.development_target(t.role, t.size),
                    hold: senses.hold(t.id),
                };
                let candidates = self.steps().map(|delta| {
                    let Some(cell) = step(t.cell, delta) else {
                        return Candidate {
                            cell: t.cell,
                            along: 0,
                            outward: 0,
                            holder: None,
                            open: [false; 4],
                            light: None,
                            soil: None,
                        };
                    };
                    let [h, a] = self.frame(cell);
                    let holder = holders.get(&cell).copied();
                    let open = [Role::Wood, Role::Shoot, Role::Root, Role::Cone].map(|role| {
                        holder.is_none()
                            && env.support_valid(Some(self.support), cell)
                            && env.space_available(cell, role, self.traits.size(role))
                    });
                    Candidate {
                        cell,
                        along: (h - height).signum() as i8,
                        outward: (a.abs() - across.abs()).signum() as i8,
                        holder,
                        open,
                        light: holder.is_none().then(|| senses.light(cell)).flatten(),
                        soil: holder.is_none().then(|| senses.soil(cell)).flatten(),
                    }
                });
                View {
                    whole: whole.clone(),
                    point,
                    candidates,
                }
            })
            .collect();
        (shape, views)
    }

    fn whole(
        &self,
        o: &Observation,
        shape: &Shape,
        exposure: &BTreeMap<TissueId, Exposure>,
    ) -> Whole {
        let c = &o.config;
        let organism = self.organism(o);
        let mut whole = Whole {
            max_tissues: count(self.traits.max_tissues),
            max_foliage: self.traits.foliage_capacity(c.max_size),
            max_cones: self.traits.max_cones,
            offspring: count(o.parents.values().filter(|p| Some(**p) == organism).count()),
            max_offspring: self.traits.max_offspring,
            ..Whole::default()
        };
        for t in shape.tissues.values() {
            if t.health == 0 {
                whole.dead = whole.dead.saturating_add(1);
                continue;
            }
            let [height, _] = self.frame(t.cell);
            whole.sample(c, t, exposure[&t.id]);
            add(
                &mut whole.capacity,
                scaled(c.capacity_per_size[t.role.index()], t.size),
            );
            whole.short = whole.short.saturating_add(u16::from(t.shortage_ticks > 0));
            match t.role {
                Role::Shoot => {
                    whole.foliage = whole.foliage.saturating_add(t.size);
                }
                Role::Wood => {
                    whole.height = whole.height.max(height);
                }
                Role::Cone => whole.cones = whole.cones.saturating_add(1),
                _ => {
                    whole.roots = whole.roots.saturating_add(1);
                    whole.depth = whole.depth.max(-height);
                }
            }
        }
        whole
    }

    /// Ask every point for its bid, then take the bids from the highest down:
    /// the world refuses what it cannot place or the tree cannot afford, and
    /// turns the rest into intents until the decision's budget is spent.
    /// Costs are advisory; runtime admission after upkeep is final.
    pub fn plan(
        &self,
        o: &Observation,
        env: &impl Environment,
        senses: &impl Senses,
        brain: &mut impl TreeBrain,
    ) -> Round {
        self.plan_within(o, env, senses, brain, o.config.max_intents)
    }

    /// A plan of at most `budget` intents, for a tick the tree shares.
    pub fn plan_within(
        &self,
        o: &Observation,
        env: &impl Environment,
        senses: &impl Senses,
        brain: &mut impl TreeBrain,
        budget: usize,
    ) -> Round {
        if !o
            .tick
            .is_multiple_of(u64::from(self.traits.decision_interval_ticks))
        {
            return Round {
                waiting: Some(Limit::Cadence),
                ..Round::default()
            };
        }
        let (shape, views) = self.survey(o, env, senses);
        if views.first().is_some_and(|v| {
            let metabolism = v.whole.metabolism();
            metabolism == Metabolism::Dormant || !metabolism.charge(o.tick + 1)
        }) {
            return Round {
                waiting: Some(Limit::Cadence),
                ..Round::default()
            };
        }
        let bids: Vec<Bid> = views.iter().map(|view| brain.bid(view)).collect();
        let mut order: Vec<usize> = (0..views.len()).collect();
        order.sort_by_key(|&i| (Reverse(bids[i].priority), views[i].point.tissue));
        let mut d = Decision {
            budget: self.traits.bids_per_decision.min(budget),
            population: views.len(),
            total: o.tissues.len(),
            claimed: BTreeSet::new(),
            gone: BTreeSet::new(),
            pools: component_pools(o),
            spent: BTreeMap::new(),
            added: BTreeMap::new(),
            cones: views.first().map_or(0, |v| v.whole.cones),
            offspring: views.first().map_or(0, |v| v.whole.offspring),
            organisms: o
                .tissues
                .iter()
                .map(|t| t.organism)
                .collect::<BTreeSet<_>>()
                .len(),
            intents: Vec::new(),
        };
        let mut outcomes = vec![Outcome::Waited; views.len()];
        for i in order {
            outcomes[i] = self.resolve(o, env, &shape, &views[i], &bids[i], &mut d);
        }
        Round {
            waiting: None,
            intents: d.intents,
            records: views
                .into_iter()
                .zip(bids)
                .zip(outcomes)
                .map(|((view, bid), outcome)| Record { view, bid, outcome })
                .collect(),
        }
    }

    fn resolve(
        &self,
        o: &Observation,
        env: &impl Environment,
        shape: &Shape,
        view: &View,
        bid: &Bid,
        d: &mut Decision,
    ) -> Outcome {
        let p = &view.point;
        if bid.action == Action::Wait {
            return Outcome::Waited;
        }
        if d.budget == 0 {
            return Outcome::Outbid;
        }
        if d.gone.contains(&p.tissue) {
            return Outcome::Refused(Refusal::Shed);
        }
        if bid.action == Action::Shed {
            if !p.attached {
                return Outcome::Refused(Refusal::Seed);
            }
            d.gone.extend(shape.subtree(p.tissue));
            d.intents.push(Intent::Shed { tissue: p.tissue });
            d.budget -= 1;
            return Outcome::Won(None);
        }
        if !p.alive {
            return Outcome::Refused(Refusal::Dead);
        }
        let t = shape.tissues[&p.tissue];
        let proposal = match bid.action {
            Action::Grow(role) => self.grow(o, env, t, view, bid, role, d),
            Action::Release => self.release(o, env, t, p, d),
            _ => self.thicken(env, t, p),
        };
        let (cost, intent) = match proposal {
            Ok(proposal) => proposal,
            Err(refusal) => return Outcome::Refused(refusal),
        };
        // New and maturing needles add foliage the wood behind them supplies.
        let foliage = match intent {
            Intent::Grow {
                role: Role::Shoot,
                size,
                ..
            } => size,
            Intent::Develop { .. } if p.kind == Kind::Needle => 1,
            _ => 0,
        };
        if foliage > 0
            && self
                .headroom(shape, p.tissue, &d.added)
                .is_some_and(|room| room < foliage)
        {
            return Outcome::Refused(Refusal::Load);
        }
        let group = shape.component(p.tissue);
        let spent = d.spent.get(&group).copied().unwrap_or_default();
        if (0..3).any(|r| d.pools[&p.tissue][r].saturating_sub(spent[r]) < cost[r]) {
            return Outcome::Refused(Refusal::Resource);
        }
        add(d.spent.entry(group).or_default(), cost);
        d.budget -= 1;
        for id in shape.path(p.tissue) {
            if foliage > 0 && shape.tissues[&id].role == Role::Wood {
                let added = d.added.entry(id).or_default();
                *added = added.saturating_add(foliage);
            }
        }
        let mut chosen = None;
        match intent {
            Intent::Grow { cell, role, .. } => {
                d.claimed.insert(cell);
                d.population += 1;
                d.total += 1;
                d.cones += u16::from(role == Role::Cone);
                chosen = view.candidates.iter().position(|c| c.cell == cell);
            }
            Intent::Release { cell, .. } => {
                // The cone leaves the tree, and its seed is a new organism.
                d.claimed.insert(cell);
                d.population -= 1;
                d.cones -= 1;
                d.offspring += 1;
                d.organisms += 1;
            }
            _ => {}
        }
        d.intents.push(intent);
        Outcome::Won(chosen)
    }

    #[allow(clippy::too_many_arguments)]
    fn grow(
        &self,
        o: &Observation,
        env: &impl Environment,
        t: &Tissue,
        view: &View,
        bid: &Bid,
        role: Role,
        d: &Decision,
    ) -> Result<(Resources, Intent), Refusal> {
        let p = &view.point;
        let slot = slot(role).ok_or(Refusal::Role)?;
        let sprout = role == Role::Wood && !p.attached;
        let allowed = match p.kind {
            Kind::Needle | Kind::Cone => false,
            Kind::Root | Kind::RootTip => role == Role::Root || sprout,
            Kind::Leader | Kind::Trunk | Kind::BranchTip | Kind::Branch => role != Role::Root,
        };
        if !allowed {
            return Err(Refusal::Role);
        }
        if d.population >= self.traits.max_tissues
            || d.total >= o.config.max_tissues
            || (role == Role::Cone && d.cones >= self.traits.max_cones)
        {
            return Err(Refusal::Population);
        }
        let size = self.traits.size(role);
        if size > o.config.max_size {
            return Err(Refusal::Size);
        }
        let candidate = bid
            .ranking
            .iter()
            .filter_map(|&i| view.candidates.get(i))
            .find(|c| c.open[slot] && !d.claimed.contains(&c.cell))
            .ok_or(Refusal::Space)?;
        let cell = candidate.cell;
        if sprout {
            // A seed sprouts only into light, from watered dirt. A cell the
            // host did not measure this tick waits for a reading.
            if candidate
                .light
                .is_none_or(|light| light < self.traits.sprout_light)
            {
                return Err(Refusal::Shade);
            }
            if env.exposure(t).water < self.traits.sprout_water {
                return Err(Refusal::Dry);
            }
        }
        Ok((
            scaled(o.config.growth_per_size[role.index()], size),
            Intent::Grow {
                parent: p.tissue,
                role,
                size,
                cell,
                support: Some(self.support),
            },
        ))
    }

    /// A ripe cone drops, and the tree's stores pay its seed's reserves.
    fn release(
        &self,
        o: &Observation,
        env: &impl Environment,
        t: &Tissue,
        p: &Point,
        d: &Decision,
    ) -> Result<(Resources, Intent), Refusal> {
        if p.kind != Kind::Cone {
            return Err(Refusal::Role);
        }
        if p.target.is_some() {
            return Err(Refusal::Unripe);
        }
        if d.offspring >= self.traits.max_offspring || d.organisms >= o.config.max_organisms {
            return Err(Refusal::Population);
        }
        let cell = self
            .landing(o, env, t)
            .filter(|cell| !d.claimed.contains(cell))
            .ok_or(Refusal::Space)?;
        let stores = self.traits.starting_reserves;
        Ok((
            stores,
            Intent::Release {
                cone: t.id,
                role: Role::Root,
                size: self.traits.root_size,
                cell,
                support: Some(self.support),
                stores,
            },
        ))
    }

    /// Where a cone's seed lands: the wind carries it up to `seed_drift`
    /// cells across, drawn from the runtime's seed, the tick and the cone,
    /// and it falls straight down through air and plants alike to the first
    /// cell that is not air. It lands only on free dirt; anywhere else the
    /// cone keeps its seed for another gust.
    pub fn landing(
        &self,
        o: &Observation,
        env: &impl Environment,
        cone: &Tissue,
    ) -> Option<[i32; 2]> {
        let reach = u64::from(self.traits.seed_drift);
        let draw = mix(o.seed ^ mix(o.tick ^ mix(cone.id)));
        let drift = (draw % (2 * reach + 1)) as i32 - reach as i32;
        let air = |cell| {
            env.support_valid(Some(self.support), cell)
                && env.space_available(cell, Role::Shoot, self.traits.needle_size)
        };
        let mut cell = step(cone.cell, self.side().map(|v| v * drift))?;
        if !air(cell) {
            return None;
        }
        let down = self.up.map(|v| -v);
        for _ in 0..MAX_FALL {
            cell = step(cell, down)?;
            if !air(cell) {
                let free = o.tissues.iter().all(|t| t.cell != cell);
                return (free
                    && env.support_valid(Some(self.support), cell)
                    && env.space_available(cell, Role::Root, self.traits.root_size))
                .then_some(cell);
            }
        }
        None
    }

    fn thicken(
        &self,
        env: &impl Environment,
        t: &Tissue,
        p: &Point,
    ) -> Result<(Resources, Intent), Refusal> {
        let target = p.target.ok_or(Refusal::Size)?;
        if p.shade_ticks > 0 {
            return Err(Refusal::Shade);
        }
        if p.shortage_ticks > 0 {
            return Err(Refusal::Shortage);
        }
        if !env.space_available(t.cell, t.role, t.size.saturating_add(1)) {
            return Err(Refusal::Space);
        }
        Ok((
            std::array::from_fn(|i| u64::from(p.development[i] < target[i])),
            Intent::Develop { tissue: p.tissue },
        ))
    }
}

/// The trees of this policy on one support: those a host planted, and those
/// grown from their seeds. A seed a grove tree's cone drops becomes a tree of
/// its own with its parent's traits, and a tree whose tissue has all died is
/// cleared away. Every tree bids to the same brain.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Grove {
    pub trees: Vec<Tree>,
}

/// What one tending did: the organisms of the seeds it took in as trees,
/// and of the trees it cleared away.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tending {
    pub adopted: Vec<OrganismId>,
    pub cleared: Vec<OrganismId>,
}

impl Grove {
    /// Each tree's organism, for the trees with tissue.
    pub fn owners(&self, o: &Observation) -> BTreeMap<OrganismId, &Tree> {
        self.trees
            .iter()
            .filter_map(|tree| Some((tree.organism(o)?, tree)))
            .collect()
    }

    /// Cells to measure light at for every tree. A seed's are measured at
    /// every decision; beyond `MAX_PROBES`, the rest rotate with the tick.
    pub fn probes(&self, o: &Observation, env: &impl Environment) -> Vec<[i32; 2]> {
        let (mut seeds, mut rest) = (BTreeSet::new(), BTreeSet::new());
        for tree in &self.trees {
            let cells = tree.probe_cells(o, env);
            if tree.own(o).any(|t| t.role == Role::Wood) {
                rest.extend(cells);
            } else {
                seeds.extend(cells);
            }
        }
        let seeds: Vec<_> = seeds.into_iter().take(MAX_PROBES).collect();
        let rest = rest.into_iter().filter(|c| !seeds.contains(c)).collect();
        let mut chosen = rotate(rest, o.tick, MAX_PROBES - seeds.len());
        chosen.extend(seeds);
        chosen.sort_unstable();
        chosen
    }

    /// Every tree's decision, in the grove's order, with at most `budget`
    /// intents among them: the share of the tick's intents the host leaves
    /// the grove.
    pub fn plan(
        &self,
        o: &Observation,
        env: &impl Environment,
        senses: &impl Senses,
        brain: &mut impl TreeBrain,
        budget: usize,
    ) -> Vec<Round> {
        let mut left = budget.min(o.config.max_intents);
        self.trees
            .iter()
            .map(|tree| {
                let round = tree.plan_within(o, env, senses, brain, left);
                left -= round.intents.len();
                round
            })
            .collect()
    }

    /// After a tick: each seed a grove tree released becomes a tree, and the
    /// trees whose tissue has all died are removed with their tissue.
    pub fn tend(&mut self, plants: &mut Plants) -> Result<Tending, Rejection> {
        let o = plants.observe();
        let parents: BTreeMap<OrganismId, Tree> = self
            .owners(&o)
            .into_iter()
            .map(|(organism, tree)| (organism, tree.clone()))
            .collect();
        let mut tending = Tending::default();
        for t in &o.tissues {
            let Some(parent) = o.parents.get(&t.organism).and_then(|p| parents.get(p)) else {
                continue;
            };
            if t.policy == POLICY
                && !parents.contains_key(&t.organism)
                && !tending.adopted.contains(&t.organism)
            {
                tending.adopted.push(t.organism);
                self.trees.push(Tree {
                    origin: t.cell,
                    ..parent.clone()
                });
            }
        }
        let mut dead = Vec::new();
        self.trees.retain(|tree| {
            let own: Vec<&Tissue> = tree.own(&o).collect();
            let alive = own.iter().any(|t| t.health > 0);
            if !alive {
                tending.cleared.extend(own.first().map(|t| t.organism));
                dead.extend(own.iter().map(|t| t.id));
            }
            alive
        });
        if !dead.is_empty() {
            plants.remove_many(&dead)?;
        }
        Ok(tending)
    }
}

/// The hand-written conifer brain. The leader climbs while energy keeps up,
/// branches come out in tiers and reach further the lower they sit, needles
/// go where the light is and mature there, roots grow when water or
/// nutrients run short, wood thickens as the needles beyond it fill what it
/// supplies, and shaded needles, root tips kept out of the dirt, dead tissue
/// and bare tips in shade are dropped. A bare tip under another plant waits
/// for it to give way. While its wood is physical, wood whose hinge is
/// strained thickens ahead of the needles, branches and cones the tree would
/// grow, and the tree spreads its canopy no further until no hinge or anchor
/// is strained, though a seedling with no needle yet still climbs past the
/// blades around it. While an anchor is strained, the only root it drops is
/// a living tip kept out of the dirt. Once grown, with stores to spare, it
/// hangs cones below its branch tips, ripens them and drops them with their
/// seeds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conifer {
    /// Height of the lowest branch tier, and the cells between tiers.
    pub first_tier: i32,
    pub tier_spacing: i32,
    /// The leader stops climbing at this height, and roots at this depth.
    pub max_height: i32,
    pub max_depth: i32,
    /// The least light worth growing a needle into.
    pub needle_light: u16,
    /// Shade ticks a needle is kept before it is dropped.
    pub needle_shade_ticks: u32,
    /// The least supply of what the tree runs short of, in thousandths, that
    /// a root grows another into from less than the margin, once the tree's
    /// store of it is under half. `u16::MAX` grows none that way.
    pub root_soil: u16,
    /// Ticks a root tip is kept out of the dirt before it is dropped.
    pub root_bare_ticks: u32,
    /// The least load at which a hinge or anchor is strained, in thousandths
    /// of its safe load.
    pub strain: u16,
    /// The least load at which a root's own anchor has it grow another root
    /// beside it, in thousandths of its safe load. `u16::MAX` grows none.
    pub brace: u16,
}
impl Default for Conifer {
    fn default() -> Self {
        Self {
            first_tier: 3,
            tier_spacing: 2,
            max_height: 14,
            max_depth: 6,
            needle_light: 400,
            needle_shade_ticks: 5,
            // Half the supply: under the default physiology, a root there
            // takes up at least half again the water and nutrients it costs.
            root_soil: 500,
            root_bare_ticks: 5,
            // Half the safe load: a factor of safety of two.
            strain: 500,
            // A root whose own anchor is strained.
            brace: 500,
        }
    }
}

const UP: usize = 0;
const DOWN: usize = 1;
const SIDES: [usize; 2] = [2, 3];
/// A needle's full size: the runtime matures shoots to size three.
pub const MATURE: u16 = 3;

fn grow(role: Role, priority: i16, ranking: Vec<usize>) -> Bid {
    Bid {
        action: Action::Grow(role),
        priority,
        ranking,
    }
}

fn act(action: Action, priority: i16) -> Bid {
    Bid {
        action,
        priority,
        ranking: Vec::new(),
    }
}

fn best(options: Vec<Bid>) -> Bid {
    options
        .into_iter()
        .max_by_key(|bid| bid.priority)
        .unwrap_or_else(Bid::wait)
}

impl Conifer {
    /// A resource runs short when this tick's intake would not cover upkeep
    /// with an eighth and two to spare.
    fn short(w: &Whole, r: usize) -> bool {
        w.intake[r] < w.upkeep[r] + w.upkeep[r] / 8 + 2
    }

    /// Forecast the energy surplus per step at the current light.
    /// A dim crown gathers light between bills. Counting the entire bill
    /// against one step of income would prevent even a full tree ripening
    /// a cone. The runtime still charges every unit before buying growth.
    fn net(w: &Whole) -> i64 {
        let upkeep = match w.metabolism() {
            Metabolism::Dim(interval) => w.upkeep[2].div_ceil(interval),
            _ => w.upkeep[2],
        };
        w.intake[2] as i64 - upkeep as i64
    }

    /// The surplus the tree keeps before it builds wood it will not need yet.
    fn margin(w: &Whole) -> i64 {
        6 + w.upkeep[2] as i64 / 4
    }

    fn stores_half_full(w: &Whole) -> bool {
        (0..3).all(|r| w.stores[r] * 2 >= w.capacity[r])
    }

    /// More than the tree can use: energy coming in beyond upkeep, and every
    /// store at least half full.
    fn plenty(w: &Whole) -> bool {
        Self::net(w) > 0 && Self::stores_half_full(w)
    }

    /// Open candidates for this role, brightest first.
    fn by_light(view: &View, role: Role, picks: &[usize], least: Option<u16>) -> Vec<usize> {
        let slot = slot(role).unwrap_or(0);
        let mut ranked: Vec<usize> = picks
            .iter()
            .copied()
            .filter(|&i| {
                let c = &view.candidates[i];
                c.open[slot] && least.is_none_or(|least| c.light.is_some_and(|l| l >= least))
            })
            .collect();
        ranked.sort_by_key(|&i| Reverse(view.candidates[i].light.unwrap_or(0)));
        ranked
    }

    /// A needle in the brightest open candidate lit enough, while the wood
    /// behind the point can supply more foliage.
    fn needle(&self, view: &View, picks: &[usize]) -> Option<Bid> {
        if view.point.headroom == Some(0) {
            return None;
        }
        let ranking = Self::by_light(view, Role::Shoot, picks, Some(self.needle_light));
        let light = view.candidates[*ranking.first()?].light.unwrap_or(0);
        let need = if Self::short(&view.whole, 2) { 200 } else { 0 };
        Some(grow(
            Role::Shoot,
            300 + need + (light.min(1000) / 10) as i16,
            ranking,
        ))
    }

    /// Wood thickens once the foliage beyond it fills what it supplies.
    fn thicken(p: &Point) -> Option<Bid> {
        (p.target.is_some() && p.foliage_beyond >= p.carry?).then(|| act(Action::Thicken, 450))
    }

    /// Whether any of the tree's hinges or anchors is strained.
    fn strained(&self, w: &Whole) -> bool {
        w.balance
            .is_some_and(|b| b.hinge_load.max(b.anchor_load) >= self.strain)
    }

    /// Whether any of the tree's anchors is strained.
    fn anchoring(&self, w: &Whole) -> bool {
        w.balance.is_some_and(|b| b.anchor_load >= self.strain)
    }

    /// Wood whose own hinge is strained thickens ahead of every needle,
    /// branch and cone the tree would grow: a thicker beam's hinge is
    /// stronger.
    fn reinforce(&self, p: &Point) -> Option<Bid> {
        (p.target.is_some() && p.hold.is_some_and(|h| h.load >= self.strain))
            .then(|| act(Action::Thicken, 650))
    }

    fn root(&self, view: &View) -> Bid {
        let (w, p) = (&view.whole, &view.point);
        // The seed starts the trunk straight up.
        if !p.attached && w.wood == 0 {
            return grow(Role::Wood, 1000, vec![UP]);
        }
        // A root kept out of the dirt takes nothing up and holds nothing, yet
        // costs its upkeep, so it is dropped, even while an anchor is
        // strained. A root goes with everything beyond it, so only a tip is
        // dropped: one that joins roots still in the dirt to the tree stays.
        if p.kind == Kind::RootTip && p.attached && p.bare_ticks > self.root_bare_ticks {
            return act(Action::Shed, 500);
        }
        let plenty = |r: usize| w.intake[r] >= 2 * (w.upkeep[r] + 2);
        if p.kind == Kind::RootTip
            && p.attached
            && plenty(0)
            && plenty(1)
            && Self::net(w) < Self::margin(w)
            && !self.anchoring(w)
        {
            // Roots cost energy they never return: with water and nutrients
            // to spare and energy tight, the tree drops a root tip, but not
            // while an anchor is strained and it needs every root it has.
            return act(Action::Shed, 150);
        }
        // A root grows another when water or nutrients run short, from the
        // margin, into dirt that supplies some of what runs short: in dirt
        // that supplies none, as in a drought, a new root would take up
        // nothing. A tree paying for roots that take up nothing can be short
        // without the margin, so once its store of what runs short is under
        // half, a root grows another from the surplus a branch grows from,
        // though only into dirt that supplies at least `root_soil` of it,
        // where a new root takes up more than it costs. A root whose own
        // anchor carries `brace` or more grows another beside it, short or
        // not, from that surplus too, so that the two share what it carried:
        // a tree that has lost roots can be short without the margin.
        let short = |r: usize| Self::short(w, r);
        let thirst = (short(0) || short(1)) && Self::net(w) >= Self::margin(w);
        let draining =
            Self::net(w) >= 3 && (0..2).any(|r| short(r) && w.stores[r] * 2 < w.capacity[r]);
        let brace = Self::net(w) >= 3 && p.hold.is_some_and(|h| h.load >= self.brace);
        if !thirst && !draining && !brace {
            return Bid::wait();
        }
        let mut ranking: Vec<usize> = [DOWN, SIDES[0], SIDES[1]]
            .into_iter()
            .filter(|&i| {
                let c = &view.candidates[i];
                c.open[2] && p.height + i32::from(c.along) >= -self.max_depth
            })
            .collect();
        if ranking.is_empty() {
            return Bid::wait();
        }
        // Richer soil first, and down before the sides.
        ranking.sort_by_key(|&i| {
            Reverse(
                view.candidates[i]
                    .soil
                    .map_or(0, |s| u32::from(s[0]) + u32::from(s[1])),
            )
        });
        let tip = if p.kind == Kind::RootTip { 20 } else { 0 };
        let need = 700 + tip + (-p.height).clamp(0, 20) as i16;
        // The candidates whose dirt supplies at least `least` thousandths of
        // each resource that runs short.
        let supplying = |least: u16| -> Vec<usize> {
            ranking
                .iter()
                .copied()
                .filter(|&i| {
                    view.candidates[i]
                        .soil
                        .is_some_and(|s| (0..2).all(|r| !short(r) || s[r] >= least))
                })
                .collect()
        };
        if thirst {
            let feeding = supplying(1);
            if !feeding.is_empty() {
                return grow(Role::Root, need, feeding);
            }
        }
        if draining {
            let rich = supplying(self.root_soil);
            if !rich.is_empty() {
                return grow(Role::Root, need, rich);
            }
        }
        if brace {
            // After wood that thickens for strain, and ahead of every needle,
            // branch and cone.
            return grow(Role::Root, 640, ranking);
        }
        Bid::wait()
    }

    fn trunk(&self, view: &View) -> Bid {
        let (w, p) = (&view.whole, &view.point);
        if w.needles == 0 {
            // The first needle goes beside the trunk. Hemmed in on both sides,
            // as among grass blades, the leader climbs past them first rather
            // than cap itself with a needle.
            let ranking = Self::by_light(view, Role::Shoot, &SIDES, None);
            if ranking.is_empty() && p.kind == Kind::Leader && view.candidates[UP].open[0] {
                return grow(Role::Wood, 1000, vec![UP]);
            }
            let ranking = if ranking.is_empty() {
                Self::by_light(view, Role::Shoot, &[UP], None)
            } else {
                ranking
            };
            return grow(Role::Shoot, 1000, ranking);
        }
        let tier = p.height >= self.first_tier
            && (p.height - self.first_tier) % self.tier_spacing.max(1) == 0;
        // A strained tree grows no wood that would spread its canopy.
        let strained = self.strained(w);
        let mut options = Vec::new();
        if p.kind == Kind::Leader {
            if p.height >= self.max_height {
                // A full-height leader tops itself with a needle.
                options.extend(self.needle(view, &[UP]));
            } else if !strained
                && p.foliage_beyond >= MATURE * p.needles_beyond
                && Self::net(w) >= Self::margin(w)
            {
                // Climbing adds no light by itself, and the needles grown
                // beside the next leader shade the ones beside this one. It
                // waits for those to mature and for a surplus, and comes after
                // the branches it makes room for.
                options.push(grow(Role::Wood, 280, vec![UP]));
            }
            if !tier {
                options.extend(self.needle(view, &SIDES));
            }
        }
        // Tier heights keep their sides for branches, which sprout once the
        // leader is a tier above. Wood earns nothing, so branches grow from a
        // surplus that can keep them and the needles they carry.
        if tier && !strained && Self::net(w) >= 3 && w.height >= p.height + self.tier_spacing {
            let ranking = Self::by_light(view, Role::Wood, &SIDES, None);
            if !ranking.is_empty() {
                let lower = (self.max_height - p.height).clamp(0, 50) as i16;
                options.push(grow(Role::Wood, 330 + lower, ranking));
            }
        }
        options.extend(Self::thicken(p));
        options.extend(self.reinforce(p));
        best(options)
    }

    fn branch(&self, view: &View) -> Bid {
        let (w, p) = (&view.whole, &view.point);
        let tip = p.kind == Kind::BranchTip;
        // A tier reaches one cell, plus one for each tier spacing of trunk
        // above it.
        let reach = 1 + (w.height - p.height) / self.tier_spacing.max(1);
        let extend = (0..4).find(|&i| {
            let c = &view.candidates[i];
            tip && c.along == 0
                && c.outward == 1
                && c.open[0]
                && p.across.abs() < reach
                && c.light.is_none_or(|l| l >= self.needle_light / 2)
        });
        let mut options = Vec::new();
        // The host rotates its probes. An unmeasured step is still a
        // possible way out of shade, but wait for a reading to pay for it.
        // At full reach the branch also needs light for its last needle.
        let last = p.across.abs() == reach - 1;
        let lit = p.extension_light.is_some_and(|l| l >= self.needle_light);
        // Young wood can thicken to supply a new fan. Once even the
        // thickest trunk is full, wait for foliage to fall. The route
        // outward stays open so the waiting tip needn't be shed.
        if let Some(out) = extend.filter(|&i| {
            view.candidates[i].light.is_some()
                && w.foliage < w.max_foliage
                && (!last || lit)
                && Self::net(w) >= 3
                && !self.strained(w)
        }) {
            // Lower tiers first, so they stay wider than the tiers above.
            let lower = (self.max_height - p.height).clamp(0, 50) as i16;
            options.push(grow(Role::Wood, 300 + lower, vec![out]));
        }
        options.extend(self.needle(view, &[UP]));
        options.extend(Self::thicken(p));
        options.extend(self.reinforce(p));
        // A grown tree with plenty hangs cones below its branch tips, the
        // highest first, while its seeds may still find room.
        if tip
            && w.height >= self.max_height
            && w.cones < w.max_cones
            && w.offspring < w.max_offspring
            && Self::plenty(w)
            && view.candidates[DOWN].open[slot(Role::Cone).unwrap_or(0)]
        {
            let high = p.height.clamp(0, 50) as i16;
            options.push(grow(Role::Cone, 200 + high, vec![DOWN]));
        }
        // Dark above a tip: shade, or the tree's own tissue. Another plant
        // above it is not: the cell the tip grew into stays as open and lit
        // as it was, so a tip shed from under the plant would grow back at
        // once and pay for its wood again each time.
        let up = &view.candidates[UP];
        // While the whole crown is dim, an otherwise healthy tip at full
        // reach can wait for daylight. Judge local shade again once the
        // tree is active, or sooner if any store drops below half.
        let wait = p.across.abs() == reach
            && p.health == 100
            && Self::stores_half_full(w)
            && matches!(w.metabolism(), Metabolism::Dim(_));
        let dark = up.holder.is_some_and(|h| h != Holder::Other)
            || (!wait && up.light.is_some_and(|l| l < self.needle_light));
        if options.is_empty()
            && tip
            && extend.is_none()
            && dark
            && p.needles_beyond == 0
            && p.dead_beyond == 0
            && p.across.abs() > 1
        {
            // A bare tip in shade with nowhere to reach is dropped, back to
            // the stub beside the trunk. The stub waits: shed, it would sprout
            // again into the same shade.
            return act(Action::Shed, 100);
        }
        best(options)
    }

    /// A cone ripens while the tree has plenty, and drops once ripe while
    /// the tree's seeds may still find room.
    fn cone(view: &View) -> Bid {
        let (w, p) = (&view.whole, &view.point);
        if p.target.is_none() {
            return if w.offspring < w.max_offspring {
                act(Action::Release, 240)
            } else {
                Bid::wait()
            };
        }
        if p.shortage_ticks == 0 && Self::plenty(w) {
            act(Action::Thicken, 220)
        } else {
            Bid::wait()
        }
    }
}
impl TreeBrain for Conifer {
    fn bid(&mut self, view: &View) -> Bid {
        let (w, p) = (&view.whole, &view.point);
        if !p.alive {
            // Dead tissue holds its cell and feeds nothing. A dead root can
            // still anchor the tree, so none is dropped while an anchor is
            // strained.
            let holding = matches!(p.kind, Kind::Root | Kind::RootTip) && self.anchoring(w);
            return if p.attached && !holding {
                act(Action::Shed, 100)
            } else {
                Bid::wait()
            };
        }
        match p.kind {
            // A needle kept in shade costs upkeep it cannot repay.
            Kind::Needle if p.shade_ticks > self.needle_shade_ticks && p.attached => {
                act(Action::Shed, 500)
            }
            Kind::Needle
                if p.target.is_some()
                    && p.shade_ticks == 0
                    && p.shortage_ticks == 0
                    && p.headroom != Some(0) =>
            {
                let need = if Self::short(w, 2) { 200 } else { 0 };
                act(Action::Thicken, 260 + need)
            }
            Kind::Needle => Bid::wait(),
            Kind::Cone => Self::cone(view),
            Kind::Root | Kind::RootTip => self.root(view),
            Kind::Leader | Kind::Trunk => self.trunk(view),
            Kind::Branch | Kind::BranchTip => self.branch(view),
        }
    }
}

/// Encoder version 4 adds the light above a branch's next outward step.
/// A view encodes as `COMMON` features of the tree and the point,
/// then `PER_CANDIDATE` features for each of the four candidates in view
/// order, then `BALANCE` features of the tree's balance and the point's hold.
/// Values lie in -1..=1. A reading the world did not take encodes as zero
/// beside a zero "known" flag, never as darkness, drought or a tree standing
/// straight. A lean, and the center's offset across, read both as their size
/// and toward the point's side, since the point's own place reads only as its
/// distance across: a root reads the tree leaning away from it as negative.
pub const ENCODER: u32 = 4;
pub const COMMON: usize = 47;
pub const PER_CANDIDATE: usize = 17;
pub const BALANCE: usize = 16;
pub const INPUTS: usize = COMMON + 4 * PER_CANDIDATE + BALANCE;

pub fn encode(view: &View) -> [f32; INPUTS] {
    let (w, p) = (&view.whole, &view.point);
    let fraction = |a: u64, b: u64| {
        if b == 0 {
            0.0
        } else {
            (a as f32 / b as f32).min(1.0)
        }
    };
    let scale = |v: f32, by: f32| (v / by).clamp(-1.0, 1.0);
    let per_mille = |v: u16| f32::from(v.min(1000)) / 1000.0;
    let per_tree = |n: u16| fraction(u64::from(n), u64::from(w.max_tissues));
    let flag = |b: bool| if b { 1.0 } else { 0.0 };
    let mut x = Vec::with_capacity(INPUTS);
    // The whole tree: 18 features.
    for r in 0..3 {
        x.push(fraction(w.stores[r], w.capacity[r]));
    }
    for r in 0..3 {
        let net = w.intake[r] as f32 - w.upkeep[r] as f32;
        x.push(scale(net, w.upkeep[r].max(1) as f32));
    }
    let living = w.needles.saturating_add(w.wood).saturating_add(w.roots);
    x.push(fraction(u64::from(w.short), u64::from(living)));
    x.push(fraction(u64::from(w.shaded), u64::from(w.needles)));
    for n in [
        w.needles,
        w.wood,
        w.roots,
        w.dead,
        living.saturating_add(w.dead),
    ] {
        x.push(per_tree(n));
    }
    x.push(fraction(
        u64::from(w.foliage),
        u64::from(w.needles) * u64::from(MATURE),
    ));
    x.push(scale(w.height as f32, 32.0));
    x.push(scale(w.depth as f32, 16.0));
    x.push(fraction(u64::from(w.cones), u64::from(w.max_cones)));
    x.push(fraction(u64::from(w.offspring), u64::from(w.max_offspring)));
    // The point: 29 features.
    for kind in KINDS {
        x.push(flag(p.kind == kind));
    }
    x.push(flag(p.alive));
    x.push(flag(p.attached));
    x.push(scale(p.height as f32, 32.0));
    x.push(scale(p.across.abs() as f32, 16.0));
    x.push(scale(f32::from(p.size), 16.0));
    x.push(f32::from(p.health.min(100)) / 100.0);
    x.push(flag(p.shade_ticks > 0));
    x.push(flag(p.shortage_ticks > 0));
    x.push(flag(p.light.is_some()));
    x.push(p.light.map_or(0.0, per_mille));
    x.push(scale(f32::from(p.needles_beyond), 64.0));
    x.push(fraction(
        u64::from(p.foliage_beyond),
        u64::from(p.needles_beyond) * u64::from(MATURE),
    ));
    x.push(scale(f32::from(p.dead_beyond), 64.0));
    x.push(flag(p.carry.is_some()));
    x.push(p.carry.map_or(0.0, |carry| {
        fraction(u64::from(p.foliage_beyond), u64::from(carry))
    }));
    x.push(flag(p.headroom.is_some()));
    x.push(p.headroom.map_or(0.0, |h| scale(f32::from(h), 32.0)));
    x.push(flag(p.target.is_some()));
    x.push(p.target.map_or(0.0, |target| {
        fraction(p.development.iter().sum(), target.iter().sum())
    }));
    x.push(flag(p.extension_light.is_some()));
    x.push(p.extension_light.map_or(0.0, per_mille));
    // Each candidate: 17 features.
    for c in &view.candidates {
        for holder in [
            None,
            Some(Holder::Wood),
            Some(Holder::Needle),
            Some(Holder::Root),
            Some(Holder::Cone),
            Some(Holder::Other),
        ] {
            x.push(flag(c.holder == holder));
        }
        for open in c.open {
            x.push(flag(open));
        }
        x.push(f32::from(c.along));
        x.push(f32::from(c.outward));
        x.push(flag(c.light.is_some()));
        x.push(c.light.map_or(0.0, per_mille));
        x.push(flag(c.soil.is_some()));
        let soil = c.soil.unwrap_or([0; 2]);
        x.push(per_mille(soil[0]));
        x.push(per_mille(soil[1]));
    }
    // The tree's balance and the point's hold: 16 features. A lean reads
    // over π/16, about 11 degrees, by which a tree on its roots is going
    // over; the center over 16 cells up and one across; and a load over
    // twice the safe one.
    let side = p.across.signum() as f32;
    let lean = w.balance.and_then(|b| b.lean);
    let center = w.balance.and_then(|b| b.center);
    x.push(flag(w.balance.is_some()));
    x.push(flag(lean.is_some()));
    let lean = lean.map_or(0.0, |v| f32::from(v) / 1000.0);
    let over = std::f32::consts::PI / 16.0;
    x.push(scale(lean.abs(), over));
    x.push(scale(lean * side, over));
    let [up, across] = center.map_or([0.0; 2], |c| c.map(|v| v as f32 / 1000.0));
    x.push(scale(up, 16.0));
    x.push(scale(across.abs(), 1.0));
    x.push(scale(across * side, 1.0));
    let load = |v: u16| scale(f32::from(v) / 1000.0, 2.0);
    let b = w.balance.unwrap_or_default();
    let roots = u64::from(w.roots);
    x.push(fraction(u64::from(b.anchors), roots));
    x.push(load(b.anchor_load));
    x.push(load(b.hinge_load));
    x.push(fraction(u64::from(b.failing), u64::from(b.anchors)));
    x.push(fraction(u64::from(b.lost), roots));
    x.push(fraction(u64::from(b.capacity), roots * 1000));
    x.push(flag(p.hold.is_some()));
    let hold = p.hold.unwrap_or_default();
    x.push(load(hold.load));
    x.push(per_mille(hold.integrity));
    debug_assert_eq!(x.len(), INPUTS);
    std::array::from_fn(|i| x[i])
}

#[cfg(test)]
mod tree_policy_contract;
