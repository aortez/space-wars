//! Two established conifers on the ordinary hills. Each has its own meter
//! lattice and plant ledger. The duel owns every body and steps them once.
use super::*;
use engine_core::plants::{
    Admitted, Established, Intent,
    tree::{self, Conifer, Senses, Tree},
};
use engine_rapier::{
    grass::transfer::{Sample, Transfers},
    plant_light::TerrainCanopy,
    tree as structure,
    world::{JointId, JointRole},
};
use std::collections::BTreeSet;
use transfer::vector as cell;

mod biology;
mod combat;
mod physics;
mod support;
#[cfg(test)]
mod tests;

pub(crate) const SITES: usize = 2;
const MAX_WOOD: usize = 96;
const MAX_ROOTS: usize = 35;
const MAX_FOLIAGE: usize = 64;
// A blast can put hundreds of wood contacts ahead of the wheel supports
// in the shared solver batches. Reserve eight extra visits per wood slot.
pub(super) const CONTACT_BUDGET: usize =
    engine_rapier::grass::damage::CONTACT_BUDGET + 8 * SITES * MAX_WOOD;
const STREAM: u64 = 0x5343_5049_4e45_5301;
// Standalone only, far above the duel's sequential round and grain IDs.
const FIRST_PLATE: u64 = 1 << 40;
const CLEARANCE: f32 = 7.5;

pub(crate) fn needle_radius(t: &Tissue) -> f32 {
    0.4 * f32::from(t.size).sqrt()
}

#[derive(Clone, Default)]
pub(crate) struct Grove {
    pub(crate) trees: Vec<Pine>,
    placement: Placement,
    combat: combat::Combat,
    pub(crate) last_hit: Option<(&'static str, u64)>,
    pub(crate) cuts: u8,
    pub(crate) wood_hits: u64,
}

#[derive(Clone)]
pub(crate) struct Pine {
    pub(crate) origin: Vec2,
    plate: BodyId,
    plants: Plants,
    crown: engine_rapier::grass::damage::Damage,
    tree: Tree,
    brain: Conifer,
    imported: Admitted,
    pub(crate) wood: BTreeMap<u64, Branch>,
    pub(crate) roots: Vec<Tissue>,
    pub(crate) root_links: Vec<(u64, u64)>,
    pub(crate) anchors: BTreeMap<u64, JointId>,
    trace: Transfers,
    pulled: BTreeSet<u64>,
    pub(crate) balance: tree::Balance,
    pub(crate) shaded: usize,
    queries: usize,
    deferred: u64,
    breaks: u64,
    pub(crate) spent: plants::Resources,
}

#[derive(Clone)]
pub(crate) struct Branch {
    pub(crate) body: BodyId,
    parent: u64,
    source: Option<engine_rapier::world::loading::ContactSource>,
    material: engine_material::Region,
    pub(crate) shape: structure::Shape,
    pub(crate) foliage: Vec<Tissue>,
    pub(crate) alive: bool,
}

#[derive(Clone, Copy)]
struct Frame {
    at: Vec2,
    angle: f32,
}

impl Frame {
    fn of(world: &PhysicsWorld, body: BodyId) -> Self {
        let m = world.motion(body).expect("owned tree or hill");
        Self {
            at: m.position,
            angle: m.angle,
        }
    }
    fn point(self, v: Vec2) -> Vec2 {
        self.at + v.rotate_radians(self.angle)
    }
    fn local(self, v: Vec2) -> Vec2 {
        (v - self.at).rotate_radians(-self.angle)
    }
}

impl Grove {
    pub(super) fn plant(duel: &Duel, world: &mut PhysicsWorld, grass: &Trial) -> Self {
        let mut grove = Self::default();
        let Some(soil) = ground(duel, world) else {
            return grove;
        };
        let stock = tree::grown_conifer();
        let mut rng = seeded_rng(duel.seed ^ STREAM);
        let width = soil.terrain.width() as i32;
        let half = width / 2;
        let bed = grass.observe();
        for slot in 0..SITES {
            let start = (random_unit_f32(&mut rng) * half as f32) as i32;
            // One search per half. Prefer an existing blade under the outer
            // crown, then try every other column in the same seeded order.
            let mut columns: Vec<_> = (0..half)
                .map(|n| {
                    let offset = 1 + (start + n) % half;
                    half + if slot == 0 { -offset } else { offset }
                })
                .collect();
            columns.sort_by_key(|x| {
                !bed.tissues
                    .iter()
                    .any(|t| t.role == Role::Shoot && (7..=11).contains(&(t.cell[0] - x).abs()))
            });
            'search: for x in columns {
                grove.placement.attempts += 1;
                let local_x = soil.terrain.cell_center(CellCoord::new(x, 0)).x;
                if local_x.abs() < CLEARANCE
                    || local_x.abs() > half as f32 * CELL_SIZE - CLEARANCE
                    || duel.tanks.iter().enumerate().any(|(i, tank)| {
                        (world.motion(tank.body).unwrap().position.x - local_x).abs()
                            < CLEARANCE + 2.
                            || (duel.barrel(world, i).muzzle.x - local_x).abs() < CLEARANCE
                    })
                {
                    grove.placement.occupied += 1;
                    continue;
                }
                let Some(y) = (0..soil.terrain.height() as i32)
                    .rev()
                    .find(|&y| soil.soil([x, y]).is_some())
                else {
                    grove.placement.no_shelf += 1;
                    continue;
                };
                // The heel may be one extra dirt cell deep on a slope.
                for depth in [0, 1] {
                    let origin = world_point(
                        &soil,
                        soil.terrain.cell_center(CellCoord::new(x, y - depth)),
                    );
                    let env = biology::Habitat::new(
                        Land::new(duel, world),
                        Pine::plate_id(slot),
                        Frame {
                            at: origin,
                            angle: 0.,
                        },
                        &grass.carriers,
                    );
                    if !stock
                        .tissues
                        .iter()
                        .filter(|t| t.role == Role::Root)
                        .all(|t| env.soil(t.cell).is_some())
                    {
                        continue;
                    }
                    if let Some(pine) = Pine::admit(slot, &env, &stock) {
                        grove.trees.push(pine);
                        break 'search;
                    }
                    grove.placement.refused += 1;
                    continue 'search;
                }
                grove.placement.no_shelf += 1;
            }
        }
        grove.sync(world);
        grove
    }

    pub(crate) fn foliage_lost(&self) -> usize {
        self.combat.lost
    }

    pub(super) fn inspection(&self) -> serde_json::Value {
        use serde_json::json;
        let trees: Vec<_> = self.trees.iter().map(|p| {
            let o = p.plants.observe();
            let [hill, pieces, loose] = p.support_counts();
            let stores: plants::Resources = std::array::from_fn(|i| o.tissues.iter().map(|t| t.stores[i]).sum());
            json!({
                "origin":[p.origin.x,p.origin.y], "age": tree::GROWN_TICK + o.tick, "tick":o.tick,
                "initial_stores":p.imported.reserves,"stores":stores,"intake":o.ledger.intake,
                "maintenance":o.ledger.maintenance,"growth":o.ledger.growth,"spent":p.spent,
                "loss":o.ledger.loss,"wood":p.wood.len(), "roots":p.roots.len(), "foliage":p.foliage_count(),
                "live_wood":p.wood.values().filter(|b| b.alive).count(),
                "hill":hill, "pieces":pieces, "loose":loose,
                "anchors":p.anchors.len(),"pulled":p.pulled.len(),"breaks":p.breaks,
                "mass_kg":p.balance.mass,"lean_mrad":p.balance.lean,
                "hinge_load":p.balance.hinge_load,"root_load":p.balance.anchor_load,
                "shaded":p.shaded,"queries":p.queries,"deferred":p.deferred,
            })
        }).collect();
        json!({"cuts":self.cuts,"wood_hits":self.wood_hits, "last_hit":self.last_hit, "weapon_work":self.combat.weapon_work,
            "push_energy":self.combat.push_energy, "crown_work":self.combat.crown_work,
            "contact_work":self.combat.contact_work, "foliage_lost":self.foliage_lost(), "target":SITES,"skipped":SITES-trees.len(),"placement":self.placement,"trees":trees,
            "limits_per_tree":{"wood":MAX_WOOD,"roots":MAX_ROOTS,"foliage":MAX_FOLIAGE,
                "queries":MAX_FOLIAGE + tree::MAX_PROBES,"organisms":MAX_WOOD+1}})
    }
}

impl Pine {
    fn plate_id(slot: usize) -> BodyId {
        BodyId::new(
            PhysicsId::new(FIRST_PLATE + (slot * (MAX_WOOD + 1)) as u64),
            BodyRole::PRIMARY,
        )
    }

    fn admit(slot: usize, env: &biology::Habitat<'_, '_>, stock: &Established) -> Option<Self> {
        let count = |role| stock.tissues.iter().filter(|t| t.role == role).count();
        if stock.policy != tree::POLICY
            || count(Role::Root) > MAX_ROOTS
            || count(Role::Wood) > MAX_WOOD
            || count(Role::Shoot) + count(Role::Cone) > MAX_FOLIAGE
        {
            return None;
        }
        // All tissue cells share the plate's lifetime and meter lattice.
        // Only the individually traced grips refer to external bodies.
        let support = env.support;
        let tree = Tree::new(Default::default(), [0, 0], [0, 1], support).ok()?;
        let config = plants::Config {
            max_tissues: MAX_ROOTS + MAX_WOOD + MAX_FOLIAGE,
            // Every hinge can break, including at the wood cap.
            max_organisms: MAX_WOOD + 1,
            ..plants::grass::physiology()
        };
        let mut plants = Plants::new(config, tree::GROWN_SEED).ok()?;
        let imported = plants.admit(stock, [0, 0], Some(support), env).ok()?;
        let mut pine = Self {
            origin: env.frame.at,
            plate: Self::plate_id(slot),
            crown: engine_rapier::grass::damage::Damage::new(&plants, host::SHELL_QUERY),
            plants,
            tree,
            imported,
            brain: Conifer::default(),
            wood: BTreeMap::new(),
            root_links: Vec::new(),
            roots: Vec::new(),
            anchors: BTreeMap::new(),
            trace: Transfers::default(),
            pulled: BTreeSet::new(),
            balance: Default::default(),
            shaded: 0,
            queries: 0,
            deferred: 0,
            breaks: 0,
            spent: [0; 3],
        };
        pine.trace_growth(env, &pine.plants.observe());
        Some(pine)
    }

    pub(crate) fn support_counts(&self) -> [usize; 3] {
        let mut counts = [0; 3];
        for s in &self.trace.0 {
            counts[if s.loose {
                2
            } else {
                usize::from(s.body != GROUND)
            }] += 1;
        }
        counts
    }

    pub(crate) fn pulled(&self) -> usize {
        self.pulled.len()
    }
    pub(crate) fn breaks(&self) -> u64 {
        self.breaks
    }

    fn foliage_count(&self) -> usize {
        self.wood.values().map(|b| b.foliage.len()).sum()
    }

    pub(crate) fn root_position(&self, world: &PhysicsWorld, t: &Tissue) -> Vec2 {
        Frame::of(world, self.plate).point(cell(t.cell))
    }
}
