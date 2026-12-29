//! Diagnostics copy the last completed publication and the corresponding
//! ledger. Inspecting a blade never casts a ray or credits its root.
use super::*;
use engine_core::lighting;
use serde_json::{Value, json};

#[derive(Clone)]
pub(super) struct Sample {
    tick: u64,
    rays: u64,
    shoots: BTreeMap<u64, lighting::Exposure>,
    plans: BTreeMap<plants::OrganismId, plants::Plan>,
}

impl Sample {
    pub(super) fn new(
        light: &PlantLight<'_, '_>,
        before: &plants::Observation,
        plans: BTreeMap<plants::OrganismId, plants::Plan>,
    ) -> Self {
        let tick = light.tick();
        let shoots = before
            .tissues
            .iter()
            .filter(|t| t.health > 0 && t.role == Role::Shoot)
            .map(|t| {
                (
                    t.id,
                    light.diagnostic(t, tick).expect("same publication").clone(),
                )
            })
            .collect();
        Self {
            tick,
            rays: light.work.rays,
            shoots,
            plans,
        }
    }
}

impl Trial {
    pub(crate) fn origins(&self) -> impl Iterator<Item = (u64, [i32; 2])> + '_ {
        self.patches.iter().map(|(id, policy)| (*id, policy.origin))
    }

    pub(crate) fn sunlight(&self, id: u64) -> Option<&lighting::Exposure> {
        self.last.as_ref()?.shoots.get(&id)
    }

    /// Compact machine-readable report for scenario observations and CLI status.
    pub fn inspection(&self) -> Value {
        let o = self.observe();
        let cells: Vec<_> = o.tissues.iter().map(|t| {
            let mut cell = json!({
                "id": t.id, "organism": t.organism, "cell": t.cell, "role": t.role,
                "size": t.size, "health": t.health, "stores": t.stores,
                "shade_ticks": t.shade_ticks, "development": t.development, "shortage_ticks": t.shortage_ticks,
                "support": t.support.map(|s|[s.body,s.generation]), "landed": self.landed(t.id),
                "pose": self.pose(t.id),
            });
            if let Some(sun) = self.sunlight(t.id) {
                cell["sun"] = json!({
                    "intensity": sun.intensity,
                    "blocker": sun.first_blocker.map(|id| [id.0, id.1]),
                });
            }
            if let Some(root) = o.ledger.roots.get(&t.id) {
                cell["root"] = json!({
                    "contact": root.eligible, "offered": root.offered, "accepted": root.accepted,
                });
            }
            cell
        }).collect();
        let patches: Vec<_> = self.origins().map(|(id, origin)| {
            let plan = self.last.as_ref().and_then(|s| s.plans.get(&id));
            let step = plan.and_then(|p| p.decisions.last()).map(|d| json!({
                "parent": d.parent, "cell": d.cell, "role": d.role, "reason": format!("{:?}",d.limit),
            }));
            json!({"organism": id, "origin": origin, "decision": step})
        }).collect();
        let mut report = json!({
            "tick": o.tick, "placement": self.placement, "patches": patches, "tissues": cells,
            "damage":self.damage_stats(), "hits":self.hits,
            "cut": self.cut_started(), "chipped": self.chipped(),
            "transfer": {"severed":self.carriers.severed, "crushed":self.carriers.crushed,
                "lost":self.carriers.lost, "released": self.carriers.released,
                "deposited": self.carriers.deposited, "clippings": self.carriers.clips.len(),
                "landed":self.carriers.clips.iter().filter(|c|c.landed()).count()},
            "connections": o.connections, "retired": self.retired, "source": [0,1],
            "sample_tick": self.last.as_ref().map(|s| s.tick),
            "rays": self.last.as_ref().map_or(0,|s| s.rays), "refused": self.refused,
            "intake": o.ledger.intake, "maintenance": o.ledger.maintenance, "growth": o.ledger.growth,
            "results": o.ledger.results.iter().map(|r|format!("{r:?}")).collect::<Vec<_>>(),
        });
        if let Some(roots) = &self.recovery {
            report["recovery"] = roots.inspect();
        }
        if self.flowering {
            let seeds = &o.grass_seeds;
            report["seeds"] = json!({
                "head": seeds.head.as_ref().map(|h| json!({
                    "shoot": h.shoot, "stage": h.stage(o.tick), "age": o.tick - h.started,
                })),
                "pending": seeds.pending.as_ref().map(|s| json!({
                    "parent": s.parent, "support": [s.grass.support.body, s.grass.support.generation],
                    "from": s.from, "cell": s.grass.origin, "age": o.tick - s.released,
                    "moist_ticks": s.moist_ticks, "stores": s.grass.traits.starting_reserves,
                })),
                "parents": o.parents, "sprouted": seeds.sprouted, "expired": seeds.expired,
            });
        }
        report
    }
}
