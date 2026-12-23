//! A recovered step can outlast the changing digit that dropped it.
//! Plan from the sighting, check again at the wood and after recharging.
use super::*;
use repair::Recall;

impl Trip {
    pub(in crate::stranded::scavenging) fn storage(&self) -> Option<Block> {
        match self.recall {
            Some(Recall::Returning { storage }) => storage,
            _ => None,
        }
    }

    /// A later relocation of the finished step does not restart the job.
    pub(super) fn storage_above(&self) -> Option<Block> {
        let site = self.site?;
        self.storage().filter(|roof| {
            matches!(self.plan, Plan::FlyBase { .. })
                && site.key[0] == roof.key[0]
                && site.feet.y < roof.feet.y
        })
    }

    pub(in crate::stranded::scavenging) fn plan_storage(
        self,
        pilot: &Stranded,
        world: &PhysicsWorld,
        mass: f32,
        height: f32,
        sites: &[Block],
    ) -> Option<Self> {
        let Plan::FindBase { original, .. } = self.plan else {
            return None;
        };
        // Favor the driest landing that would have kept the top clear
        // for an entire shower. Use total loaded energy to break ties.
        sites
            .iter()
            .copied()
            .filter_map(|roof| {
                let (stable, protection) = pilot.shelter.build_preference(roof, self.wood);
                let [left, right] = pilot.shelter.depths(roof)?;
                let peak = left.min(right);
                if roof.key[0] == original.key[0]
                    || !stable
                    || protection < Protection::Untested
                    || peak >= height
                {
                    return None;
                }
                let route = Self {
                    recall: Some(Recall::Returning {
                        storage: Some(roof),
                    }),
                    ..self
                };
                let goal = roof.feet.x + LANDING_OFFSET * if left < right { -1. } else { 1. };
                let direct = Self {
                    site: Some(roof),
                    goal,
                    ..route
                };
                if let Some(cost) = direct.storage_cost(pilot, world, roof, mass, sites) {
                    return Some((direct, peak, cost));
                }
                sites
                    .iter()
                    .copied()
                    .filter(|b| b.key[0] == roof.key[0] && b.feet.y < roof.feet.y)
                    .filter_map(|base| {
                        let stop = Self {
                            site: Some(base),
                            goal: base.feet.x,
                            ..route
                        };
                        let cost = stop.storage_cost(pilot, world, roof, mass, sites)?;
                        Some((stop, peak, cost))
                    })
                    .min_by(|a, b| a.2.total_cmp(&b.2))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.2.total_cmp(&b.2)))
            .map(|(trip, ..)| trip)
    }

    /// Both legs must leave the landing reserve. The first estimate
    /// uses the sighting. At pickup use the position the pilot sees now.
    pub(in crate::stranded::scavenging) fn storage_cost(
        self,
        pilot: &Stranded,
        world: &PhysicsWorld,
        roof: Block,
        mass: f32,
        sites: &[Block],
    ) -> Option<f32> {
        let (Plan::FindBase { log, .. } | Plan::FlyBase { log }) = self.plan else {
            return None;
        };
        let base = self.site?;
        if !sites.contains(&base) || !pilot.clear_perch(world, &base) {
            return None;
        }
        let cost = self.lift_cost(world, pilot, mass, pilot.layout.floor_y)?;
        if base == roof {
            return Some(cost);
        }
        if !sites.contains(&roof) || !pilot.clear_perch(world, &roof) {
            return None;
        }
        // Estimate the new stance at the intended set-down point.
        let staged = Self {
            at: self.goal,
            plan: Plan::FlyBase { log },
            ..self
        };
        let (_, second) = staged.upper_lift(pilot, world, roof, mass)?;
        Some(cost + second)
    }

    fn upper_lift(
        self,
        pilot: &Stranded,
        world: &PhysicsWorld,
        roof: Block,
        mass: f32,
    ) -> Option<(Self, f32)> {
        let [left, right] = pilot.shelter.depths(roof)?;
        self.move_to(
            pilot,
            world,
            roof,
            if left < right { -1. } else { 1. },
            mass,
        )
    }

    pub(super) fn finish_storage(
        self,
        pilot: &Stranded,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        roof: Block,
    ) -> Option<Self> {
        let piece = offcut(around.grove, self.wood)?;
        let [left, right] = pilot.shelter.depths(roof)?;
        if !blocks(pilot.layout, around.surfaces).contains(&roof)
            || !pilot.accessible_cover(world, &roof, around)
            || left.min(right) >= 2. * piece.half.x.min(piece.half.y)
        {
            return None;
        }
        let (next, _) = self.upper_lift(pilot, world, roof, world.body_mass(self.wood)?)?;
        Some(next)
    }
}

impl Stranded {
    /// Only curtail floor outings for a loose, usable step that last
    /// shower could have lifted even on the drier side of its ledge.
    pub(in crate::stranded) fn has_floating_risk(
        &self,
        world: &PhysicsWorld,
        blocks: &[Block],
        around: Surroundings<'_>,
    ) -> bool {
        self.shelter.steps().any(|(wood, site)| {
            self.shelter.delivery(wood).and_then(|t| t.storage()) == Some(site)
                && !site.braced(world, wood)
                && self
                    .step_landing(world, blocks, around, site, wood)
                    .is_some()
                && world
                    .body_solid_bounds(wood)
                    .is_some_and(|(low, high)| self.could_float(world, site, wood, high.x - low.x))
        })
    }
}
