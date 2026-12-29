//! Natural hill surfaces and the mixed trial's three small starter mats.
//! The shared policy chooses every subsequent purchase.
use super::*;
use engine_rapier::moss::Anchor;
use plants::moss::{self, Moss};

const STREAM: u64 = 0x5343_4d4f_5353_0001;
const REACH: i32 = 6;

/// Only the hill supplied by this host can offer new sites. A fixture
/// with an exposed rock layer can explicitly name its local rock material.
#[derive(Clone, Copy)]
pub(super) struct Hill {
    pub support: Support,
    pub rock: Option<MaterialId>,
}

const FACES: [[i32; 2]; 8] = [
    [0, 1],
    [-1, 0],
    [1, 0],
    [0, -1],
    [-1, 1],
    [1, 1],
    [-1, -1],
    [1, -1],
];

pub(super) fn material(r: &RootUptake<'_>, [x, y]: [i32; 2]) -> Option<MaterialId> {
    let at = CellCoord::new(x, y);
    let source = r
        .geometry
        .source_cell(r.terrain, r.terrain.cell_center(at))?;
    (source == at).then_some(r.terrain.cell(at)?.material)
}

impl Hill {
    pub fn contact(self, r: &RootUptake<'_>, cell: [i32; 2]) -> Option<Anchor> {
        // Cropping removes the air beyond a fragment's last row. Its
        // surface is still real. Keep the original hill's finite boundary.
        if !r.support_valid(Some(self.support), cell)
            || (r.assembly.body().entity == GROUND
                && r.terrain.cell(CellCoord::new(cell[0], cell[1])).is_none())
            || engine_rapier::moss::contact(r.terrain, r.geometry, cell)
                != engine_rapier::root_uptake::ContactReason::Eligible
        {
            return None;
        }
        // Choose one actual solid neighbor, preferring the upper surface,
        // then the other faces, then a corner. Never sum their supplies.
        for offset in FACES {
            let base = [cell[0] - offset[0], cell[1] - offset[1]];
            if let Some(id) = material(r, base)
                && (id == DIRT || Some(id) == self.rock)
            {
                return Some(Anchor {
                    up: offset,
                    material: id,
                    buried: false,
                    loose: false,
                });
            }
        }
        None
    }

    pub fn fits(self, r: &RootUptake<'_>, cell: [i32; 2]) -> bool {
        let Some(face) = self.contact(r, cell) else {
            return false;
        };
        let (sample, up) = pose(r, cell, face);
        let Some(m) = r.world.motion(r.assembly.body()) else {
            return false;
        };
        let center = sample + up * (CELL_SIZE * (0.18 - face.reach()));
        r.world.current_cuboid_is_clear(
            m.position + center.rotate_radians(m.angle),
            m.angle - Vec2::new(up.y, -up.x).angle_radians(),
            Vec2::new(0.5, 0.18) * CELL_SIZE,
            CollisionGroups::ALL,
            &[r.assembly.body().entity],
        )
    }
}

/// Optical sample and outward normal in the material frame.
pub(super) fn pose(r: &RootUptake<'_>, cell: [i32; 2], face: Anchor) -> (Vec2, Vec2) {
    let [x, y] = face.source(cell);
    let base = CellCoord::new(x, y);
    let up = transfer::vector(face.up).normalized();
    let half = up * (face.reach() * CELL_SIZE);
    let top = r.terrain.cell_center(base) + half;
    let foot = r
        .geometry
        .project_source_surface(r.terrain, base, top, up)
        .map_or(top, |p| p.0);
    (foot + half, up)
}

#[derive(Clone, Serialize)]
pub(super) struct Patch {
    pub grass: u64,
    pub organism: u64,
    pub origin: [i32; 2],
    pub tissues: Vec<u64>,
    pub reserves: plants::Resources,
    pub age: u64,
}

/// Trial close-up of the last hard hit. Offsets are in the fixed
/// hill's frame, taken from committed grain transfers on that step.
#[derive(Clone)]
pub(crate) struct ImpactSite {
    pub point: Vec2,
    pub last_tissue: u64,
    pub displaced: Vec<Vec2>,
}

#[derive(Clone)]
pub(super) struct Bed {
    pub hill: Hill,
    pub policy: Option<Moss>,
    pub patches: Vec<Patch>,
    pub placement: Placement,
    pub last: plants::Plan,
    pub simultaneous: u64,
    pub impact: Option<ImpactSite>,
    pub displaced: Vec<Vec2>,
}

impl Trial {
    pub(crate) fn mixed(&self) -> bool {
        self.moss.is_some()
    }

    pub(crate) fn moss_impact(&self) -> Option<&ImpactSite> {
        self.moss.as_ref()?.impact.as_ref()
    }

    pub(crate) fn moss_neighbor(&self, grass: u64) -> Option<u64> {
        self.moss
            .as_ref()?
            .patches
            .iter()
            .find(|p| p.grass == grass)
            .map(|p| p.organism)
    }

    pub(crate) fn moss_anchor(&self, t: &Tissue) -> Option<Anchor> {
        t.support?;
        self.carriers.mats.get(&t.id).copied()
    }

    pub(crate) fn moss_foot(&self, t: &Tissue) -> Option<(Vec2, Vec2, bool)> {
        let p = self.pose(t.id)?;
        let anchor = self.carriers.mats.get(&t.id)?;
        if anchor.buried && t.support.is_some() {
            return None;
        }
        Some((
            p.position - p.up * (anchor.reach() * CELL_SIZE),
            p.up,
            !anchor.up.contains(&0),
        ))
    }

    pub(super) fn establish_moss(
        &mut self,
        duel: &Duel,
        r: &RootUptake<'_>,
        rock: Option<MaterialId>,
    ) {
        let support = r.assembly.plant_support();
        let hill = Hill { support, rock };
        let mut bed = Bed {
            hill,
            policy: None,
            patches: vec![],
            placement: Placement::default(),
            last: Default::default(),
            simultaneous: 0,
            impact: None,
            displaced: vec![],
        };
        let mut env = Habitat::new(Land::new(duel, r.world), &self.carriers);
        env.hill = Some(hill);
        let mut rng = seeded_rng(duel.seed ^ STREAM);
        let traits = moss::Traits::default();
        let pair = moss::established_pair([0, 1], traits.starting_reserves);
        for (grass, founder) in &self.patches {
            let [x, y] = founder.origin;
            let side = if random_unit_f32(&mut rng) < 0.5 {
                -1
            } else {
                1
            };
            // Try both sides before moving farther from the blades. Keep
            // the entire pair on one shelf, within two steps of its height.
            'shelf: for distance in 2..=REACH {
                for direction in [side, -side] {
                    let left = x + direction * distance + direction.min(0);
                    for row in [y, y + 1, y - 1, y + 2, y - 2] {
                        bed.placement.attempts += 1;
                        let cells = [[left, row + 1], [left + 1, row + 1]];
                        if !cells
                            .iter()
                            .all(|&cell| hill.contact(r, cell).is_some_and(|f| f.up == [0, 1]))
                        {
                            bed.placement.no_shelf += 1;
                            continue;
                        }
                        if cells.iter().any(|&cell| {
                            let foot = foot(r, cell);
                            duel.tanks.iter().enumerate().any(|(i, tank)| {
                                r.world
                                    .motion(tank.body)
                                    .unwrap()
                                    .position
                                    .distance_to(foot)
                                    < 2.5
                                    || duel.barrel(r.world, i).muzzle.distance_to(foot) < 1.5
                            })
                        }) {
                            bed.placement.occupied += 1;
                            continue;
                        }
                        let origin = cells[0];
                        let Ok(batch) = self.plants.admit(&pair, origin, Some(support), &env)
                        else {
                            bed.placement.refused += 1;
                            continue;
                        };
                        bed.policy.get_or_insert_with(|| {
                            Moss::new(traits.clone(), origin, support).unwrap()
                        });
                        bed.patches.push(Patch {
                            grass: *grass,
                            organism: batch.organism,
                            origin,
                            tissues: batch.tissues,
                            reserves: batch.reserves,
                            age: pair.age,
                        });
                        break 'shelf;
                    }
                }
            }
        }
        self.moss = Some(bed);
    }
}

impl Bed {
    pub fn plan(
        &mut self,
        before: &plants::Observation,
        env: &Habitat<'_, '_, '_>,
        light: &PlantLight<'_, '_>,
        intents: &mut Vec<plants::Intent>,
    ) {
        let Some(policy) = &self.policy else { return };
        // The turn and population budget are for the entire hill. Splitting
        // a mat cannot multiply either. Loose grains sustain existing tissue
        // but never provide a second growth surface.
        let mut seen = std::collections::BTreeSet::new();
        let supports: Vec<_> = before
            .tissues
            .iter()
            .filter(|t| t.role == Role::Moss && t.health > 0)
            .filter_map(|t| t.support)
            .filter(|s| seen.insert(s.body) && env.land.field(s.body).is_some())
            .collect();
        self.last = Default::default();
        let turn = before.tick / u64::from(policy.traits.growth_interval_ticks);
        for n in 0..supports.len() {
            let mut local = policy.clone();
            local.support = supports[(turn as usize + n) % supports.len()];
            let elsewhere = before
                .tissues
                .iter()
                .filter(|t| t.role == Role::Moss && t.support != Some(local.support))
                .count();
            local.traits.max_tissues = policy.traits.max_tissues.saturating_sub(elsewhere);
            let hill = Hill {
                support: local.support,
                ..self.hill
            };
            let field = env.land.field(local.support.body).unwrap();
            let mut plan = local.plan_with_surface(
                before,
                env,
                |id| {
                    !env.carriers.mats[&id].buried
                        && before
                            .tissues
                            .iter()
                            .find(|t| t.id == id)
                            .and_then(|t| light.diagnostic(t, light.tick()).ok())
                            .is_some_and(|sun| {
                                sun.intensity >= f32::from(before.config.moss_light_threshold)
                            })
                },
                |parent, cell| {
                    hill.contact(&field, cell).is_some_and(|next| {
                        env.carriers.mats[&parent.id].touches(parent.cell, next, cell)
                    })
                },
            );
            self.last.decisions.append(&mut plan.decisions);
            self.last.waiting = plan.waiting;
            if !plan.intents.is_empty() || self.last.waiting.is_some() {
                self.last.intents = plan.intents;
                break;
            }
        }
        let Some(claim @ plants::Intent::Grow { cell, support, .. }) = self.last.intents.first()
        else {
            return;
        };
        if intents.iter().any(|i| matches!(i, plants::Intent::Grow {cell: c, support: s, ..} if c == cell && s == support)) {
            self.simultaneous += 1;
        }
        // Rotate first refusal on each growth opportunity. The one shared
        // ledger validates each site again before charging either component.
        intents.insert(
            if turn.is_multiple_of(2) {
                0
            } else {
                intents.len()
            },
            claim.clone(),
        );
    }
}
