//! Look for a second refuge on another digit while loose wood is
//! still available. A high shelf may need a stop on a lower ledge.
use super::*;

impl Stranded {
    /// On leaving a new step, inspect a roof that shed a whole shower
    /// before going back to the usual outings. A survey is not evidence
    /// of dry boots. Only standing there in the rain can supply that.
    pub(in crate::stranded::scavenging) fn scout_shelter(
        &self,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
    ) -> Option<Block> {
        let step = self.occupied_step(world)?;
        let home = step.site?;
        if self.shelter.steps().len() != 1
            || self.shelter.protection(home, Some(step.wood)) != Protection::Untested
        {
            return None;
        }
        let sites = self.shelter.step_sites(self.layout, around);
        if self.has_proven_roof(world, around, &sites, home) {
            return None;
        }
        sites
            .into_iter()
            .filter_map(|site| {
                let depth = self.shelter.scout_depth(home, site)?;
                (self.accessible_cover(world, &site, around)
                    && self.clear_crossing(world, site.feet))
                .then_some((site, depth, self.departure_energy(site.feet - self.feet)))
            })
            .min_by(|a, b| {
                a.0.headroom
                    .cmp(&b.0.headroom)
                    .then_with(|| a.1.total_cmp(&b.1))
                    .then_with(|| a.2.total_cmp(&b.2))
            })
            .map(|(site, ..)| site)
            // Another digit offers a fallback through a glyph change.
            // Skip the outing if a closer or drier roof here wins.
            .filter(|site| site.key[0] != home.key[0])
    }

    /// One opportunity to fetch a spare, then one to move it upstairs.
    /// Leave the first step intact. Each leg starts with real support
    /// and a full pack. Never turn a failed second job into a floor haul.
    pub(in crate::stranded) fn consider_spare(
        &mut self,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
    ) -> bool {
        if !around.floor || around.event.is_some() || self.spaceling.energy() < 1. {
            return false;
        }
        let Some(old) = self.occupied_step(world) else {
            return false;
        };
        // Resume the latest delivery only. Returning to the first step
        // after an abandoned cut must not keep starting new cuts.
        if self
            .trip
            .is_none_or(|job| job.wood != old.wood || job.stage != Stage::Delivered)
        {
            return false;
        }
        let site = old.site.expect("standing on a step");
        // Finish storing the recovered plank before considering a new cut.
        if let Some(roof) = old.storage_above() {
            let Some(next) = old.finish_storage(self, world, around, roof) else {
                return false;
            };
            self.trip = Some(next);
            self.enter(Phase::Walking);
            return true;
        }
        let first = self.shelter.steps().find(|&(id, _)| id != old.wood);
        // The pilot has just put the old step down. Use its one
        // follow-up opportunity for the block left on the floor.
        if self.restored_step() == Some(old.wood) {
            let Some((wood, home)) = first else {
                return false;
            };
            let Some(refuge) = self.shelter.delivery(wood) else {
                return false;
            };
            return ledges::supports(world, home.ledge(), wood)
                && self.brace_step(world, around, site, old.wood, refuge);
        }
        if let Some((wood, home)) = first {
            if !ledges::supports(world, home.ledge(), wood) {
                return false;
            }
            // The cut may have rolled, the roof may have changed, or a
            // tree may have filled the gap since the first estimate.
            let Some(next) = self.higher_shelf(world, around, home, old) else {
                return self.brace_step(world, around, home, wood, old);
            };
            self.trip = Some(next);
            self.enter(Phase::Walking);
            return true;
        }
        if self.shelter.protection(site, Some(old.wood)) != Protection::Untested {
            return false;
        }
        let Some(pickup) = self.pick_wood(world, around) else {
            return false;
        };
        self.higher_shelf(world, around, site, pickup).is_some()
            && self.send_for_wood(world, around, pickup)
    }

    /// Only start a cut for a ledge where even the wetter half would
    /// have cleared the flat piece. Favor the driest, then the cheaper lift.
    fn higher_shelf(
        &self,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        home: Block,
        trip: Trip,
    ) -> Option<Trip> {
        let base = trip.site?;
        if base.key[0] == home.key[0] {
            return None;
        }
        let (load, height) = match trip.plan {
            Plan::FirstPickup => {
                let cut = around
                    .grove
                    .iter()
                    .find_map(|tree| tree.offcut(world, trip.wood, trip.cut()))?;
                (cut.mass.mass, cut.width.min(cut.length))
            }
            Plan::FlyBase { .. } => {
                let piece = offcut(around.grove, trip.wood)?;
                (
                    world.body_mass(trip.wood)?,
                    2. * piece.half.x.min(piece.half.y),
                )
            }
            _ => return None,
        };
        let sites = self.shelter.step_sites(self.layout, around);
        if self.has_proven_roof(world, around, &sites, home) {
            return None;
        }
        // Rain can interrupt the job on the lower shelf. If both
        // halves flooded above the flat step there, the drier half
        // upstairs alone can justify finishing the lift.
        let flooded = matches!(trip.plan, Plan::FlyBase { .. })
            && self
                .shelter
                .depths(base)
                .is_some_and(|[l, r]| l.min(r) >= height);
        sites
            .into_iter()
            .filter_map(|site| {
                let [left, right] = self.shelter.backup_depths(home, site)?;
                let peak = left.max(right);
                let needed = if flooded { left.min(right) } else { peak };
                if site.key[0] != base.key[0]
                    || site.feet.y <= base.feet.y
                    || site.headroom >= base.headroom
                    || needed >= height
                    || !self.accessible_cover(world, &site, around)
                {
                    return None;
                }
                let side = if left < right { -1. } else { 1. };
                let (next, cost) = trip.move_to(self, world, site, side, load)?;
                Some((next, peak, cost))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.2.total_cmp(&b.2)))
            .map(|(trip, ..)| trip)
    }
}
