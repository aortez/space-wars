//! Opt-in recovery of a loose grass component. Hosts sample a constant-contact
//! interval at a time, split at impacts, material edits and plant boundaries.
//! Only the plant boundary spends anything or changes a support.
use super::*;
use crate::Vec2;
use std::time::Duration;

pub const SETTLE: Duration = Duration::from_millis(500);
/// Fractions of a tissue pitch, and pitches per physical second.
pub const MAX_DRIFT: f32 = 0.10;
pub const MAX_SPEED: f32 = 0.20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Site {
    pub support: Support,
    pub cell: [i32; 2],
    pub up: [i32; 2],
}

impl Site {
    pub fn below(self) -> Option<[i32; 2]> {
        let [x, y] = self.cell;
        let [i, j] = self.up;
        Some([x.checked_sub(i)?, y.checked_sub(j)?])
    }
}

/// Current support-local location of one loose point, including the actual
/// point velocity relative to that surface. Only solid dirt carries supply.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub site: Site,
    pub offset: Vec2,
    pub relative_speed: f32,
    pub soil: Option<[u16; 2]>,
}
pub type Points = BTreeMap<TissueId, Point>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    NoDirt,
    Sliding,
    Settling,
    Growing,
    Refused(Rejection),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Attempt {
    pub site: Site,
    pub settled: Duration,
    pub growth: Duration,
    pub phase: Phase,
    start: Vec2,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Recovery {
    // One sample per admitted candidate, no per-frame or retired history.
    attempts: BTreeMap<TissueId, Attempt>,
    // Thousandths of availability times biological nanoseconds. Integrate
    // before rounding, including across release, loss and deposit.
    supply: BTreeMap<TissueId, [u64; 2]>,
    elapsed: Duration,
}

fn eligible(t: &Tissue) -> bool {
    t.health > 0
        && t.policy == POLICY
        && t.support.is_none()
        && matches!(t.role, Role::Runner | Role::Root)
}

fn candidate(
    plants: &Plants,
    traits: &Traits,
    t: &Tissue,
    point: Point,
    points: &Points,
    env: &impl Environment,
) -> Result<[i32; 2], Phase> {
    let site = point.site;
    if point.soil.is_none() || !matches!(site.up, [0, 1] | [0, -1] | [1, 0] | [-1, 0]) {
        return Err(Phase::NoDirt);
    }
    if !(0.0..=MAX_SPEED).contains(&point.relative_speed)
        || !(-0.5..=0.5).contains(&point.offset.x)
        || !(-0.5..=0.5).contains(&point.offset.y)
    {
        return Err(Phase::Sliding);
    }
    let cell = site.below().ok_or(Phase::NoDirt)?;
    // A previously paid root can itself be the next parent after
    // uprooting. Never propose its occupied cell from the tissue above it.
    if points
        .values()
        .any(|p| p.site.support == site.support && p.site.cell == cell)
    {
        return Err(Phase::Refused(Rejection::Space));
    }
    for (at, role, size) in [
        (site.cell, t.role, t.size),
        (cell, Role::Root, traits.root_size),
    ] {
        plants
            .validate_site(role, size, at, Some(site.support), env)
            .map_err(Phase::Refused)?;
    }
    Ok(cell)
}

impl Recovery {
    pub fn attempt(&self, id: TissueId) -> Option<&Attempt> {
        self.attempts.get(&id)
    }

    /// Only the host's material transfer may certify this correspondence.
    /// An unreported change of site always starts a fresh window.
    pub fn remap(&mut self, id: TissueId, old: Site, new: Site) {
        if let Some(a) = self.attempts.get_mut(&id).filter(|a| a.site == old) {
            a.site = new;
        }
    }

    /// Call at an instantaneous loss, even if a point returns before the
    /// next physical step. Already earned contact supply stays with the root.
    pub fn interrupt(&mut self, id: TissueId) {
        self.attempts.remove(&id);
    }

    /// Integrate one interval, at most the remainder of one biological
    /// second. Paused frames and queries do not enter either clock.
    pub fn advance(
        &mut self,
        plants: &Plants,
        traits: &Traits,
        env: &impl Environment,
        points: &Points,
        physical: Duration,
        biology: Duration,
    ) -> Result<(), Rejection> {
        self.advance_on(plants, traits, |_| env, points, physical, biology)?;
        if !physical.is_zero() && !biology.is_zero() {
            for t in plants.tissues.values().filter(|t| {
                t.health > 0 && t.policy == POLICY && t.role == Role::Root && t.support.is_some()
            }) {
                let e = env.exposure(t);
                if e.dirt_contact {
                    self.earn(t.id, [e.nutrients, e.water], biology);
                }
            }
        }
        Ok(())
    }

    /// On release, account once for the part of this second that a
    /// previously attached root spent on the original support. Hosts using
    /// advance() have already integrated that interval.
    pub fn release(&mut self, before: &Tissue, rates: [u16; 2]) {
        if before.role == Role::Root
            && before.health > 0
            && before.policy == POLICY
            && before.support.is_some()
            && !self.elapsed.is_zero()
            && !self.supply.contains_key(&before.id)
        {
            self.earn(before.id, rates, self.elapsed);
        }
    }

    fn earn(&mut self, id: TissueId, rates: [u16; 2], biology: Duration) {
        let earned = self.supply.entry(id).or_default();
        for i in 0..2 {
            earned[i] += u64::from(rates[i].min(1000)) * biology.as_nanos() as u64;
        }
    }

    /// For hosts with many supports and their own attached-root accounting.
    /// Sample only the loose points, in each point's own material frame.
    pub fn advance_on<E: Environment>(
        &mut self,
        plants: &Plants,
        traits: &Traits,
        habitat: impl Fn(Site) -> E,
        points: &Points,
        physical: Duration,
        biology: Duration,
    ) -> Result<(), Rejection> {
        if physical.is_zero() || biology.is_zero() {
            return Ok(());
        }
        if biology > Duration::from_secs(1) - self.elapsed {
            return Err(Rejection::Stale);
        }
        if points.len() > plants.config.max_tissues
            || points
                .values()
                .any(|p| p.soil.is_some_and(|r| r.into_iter().any(|v| v > 1000)))
        {
            return Err(Rejection::Invalid);
        }
        self.elapsed += biology;
        self.attempts.retain(|id, _| {
            plants.tissues.get(id).is_some_and(eligible) && points.contains_key(id)
        });
        self.supply.retain(|id, _| plants.tissues.contains_key(id));
        for (&id, &p) in points {
            let Some(t) = plants.tissues.get(&id).filter(|t| eligible(t)) else {
                continue;
            };
            let env = habitat(p.site);
            if t.role == Role::Root
                && let Some(rates) = p.soil
                && env.support_valid(Some(p.site.support), p.site.cell)
                && env.space_available_on(Some(p.site.support), p.site.cell, t.role, t.size)
            {
                self.earn(t.id, rates, biology);
            }
            let fresh = Attempt {
                site: p.site,
                start: p.offset,
                settled: Duration::ZERO,
                growth: Duration::ZERO,
                phase: Phase::Settling,
            };
            let a = self.attempts.entry(t.id).or_insert(fresh);
            if let Err(phase) = candidate(plants, traits, t, p, points, &env) {
                *a = Attempt { phase, ..fresh };
                continue;
            }
            if a.site != p.site || (a.start - p.offset).length_squared() > MAX_DRIFT * MAX_DRIFT {
                *a = fresh;
            }
            let settling = (SETTLE - a.settled).min(physical);
            a.settled += settling;
            if a.settled == SETTLE {
                // The fraction before the threshold belongs only to settling.
                let ns =
                    biology.as_nanos() * (physical - settling).as_nanos() / physical.as_nanos();
                let quantum = Duration::from_secs(u64::from(traits.growth_interval_ticks));
                a.growth = (a.growth + Duration::from_nanos(ns as u64)).min(quantum);
                if a.growth < quantum || !matches!(a.phase, Phase::Refused(_)) {
                    a.phase = Phase::Growing;
                }
            } else {
                a.phase = Phase::Settling;
            }
        }
        Ok(())
    }

    pub fn exposure(&self, t: &Tissue, mut e: Exposure) -> Exposure {
        if t.policy == POLICY && t.role == Role::Root {
            let supply = self.supply.get(&t.id);
            e.dirt_contact = supply.is_some();
            [e.nutrients, e.water] = supply
                .copied()
                .unwrap_or_default()
                .map(|v| (v / 1_000_000_000) as u16);
        }
        e
    }

    /// Run one bed with a single tissue limit, including all loose pieces.
    /// Run normal physiology and ordinary attached growth first. Re-read
    /// living components after deaths and cuts, then spend remaining intent
    /// slots in stable component order. The host consumes the returned
    /// member lists once to retire their loose motion.
    pub fn tick(
        &mut self,
        plants: &mut Plants,
        traits: &Traits,
        intents: &[Intent],
        env: &impl Environment,
        points: &Points,
    ) -> Result<Vec<Vec<TissueId>>, Rejection> {
        if self.elapsed != Duration::from_secs(1) || traits.growth_interval_ticks == 0 {
            return Err(Rejection::Stale);
        }
        plants.tick(
            plants.tick,
            false,
            1,
            intents,
            &Integrated(self, env, false),
        )?;
        Ok(self.finish(plants, traits, env, points, None))
    }

    /// Reserve one of a mixed habitat's growth turns for a ready clipping.
    /// Rotate priority so a poor component cannot starve its neighbors.
    pub fn ready(&self, traits: &Traits, turn: u64) -> Option<(TissueId, Site)> {
        let ready = self.attempts.iter().filter(|(_, a)| a.ready(traits));
        let count = ready.clone().count();
        if count == 0 {
            return None;
        }
        ready
            .into_iter()
            .nth((turn % count as u64) as usize)
            .map(|(&id, a)| (id, a.site))
    }

    /// Normal physiology uses the host's attached supply, and the integrated
    /// contact interval for loose roots. Only the selected parent may spend
    /// this turn, and only if still alive after upkeep. The traits limit
    /// covers its destination support. The runtime caps the whole world.
    pub fn tick_on(
        &mut self,
        plants: &mut Plants,
        traits: &Traits,
        intents: &[Intent],
        env: &impl Environment,
        points: &Points,
        chosen: Option<TissueId>,
    ) -> Result<Vec<Vec<TissueId>>, Rejection> {
        if self.elapsed != Duration::from_secs(1) || traits.growth_interval_ticks == 0 {
            return Err(Rejection::Stale);
        }
        plants.tick(plants.tick, false, 1, intents, &Integrated(self, env, true))?;
        if chosen.is_none() {
            self.reset_interval(plants);
            return Ok(Vec::new());
        }
        Ok(self.finish(plants, traits, env, points, chosen))
    }

    fn reset_interval(&mut self, plants: &Plants) {
        self.elapsed = Duration::ZERO;
        self.supply.clear();
        self.attempts
            .retain(|id, _| plants.tissues.get(id).is_some_and(eligible));
    }

    fn finish(
        &mut self,
        plants: &mut Plants,
        traits: &Traits,
        env: &impl Environment,
        points: &Points,
        chosen: Option<TissueId>,
    ) -> Vec<Vec<TissueId>> {
        let mut attached = Vec::new();
        for group in plants.components() {
            let Some(&parent) = group.iter().find(|&&id| {
                chosen.is_none_or(|selected| selected == id)
                    && eligible(&plants.tissues[&id])
                    && self.attempts.get(&id).is_some_and(|a| a.ready(traits))
            }) else {
                continue;
            };
            let a = self.attempts.get_mut(&parent).unwrap();
            let result = if plants.ledger.results.len() >= plants.config.max_intents {
                Err(Phase::Refused(Rejection::WorkLimit))
            } else {
                // In a single bed every loose piece already takes a slot.
                // Recount after each purchase, including ordinary growth.
                let result = if chosen.is_none() && plants.tissues.len() >= traits.max_tissues {
                    Err(Phase::Refused(Rejection::TissueLimit))
                } else {
                    establish(plants, traits, env, points, &group, parent, a)
                };
                plants
                    .ledger
                    .results
                    .push(result.map_err(|phase| match phase {
                        Phase::Refused(reason) => reason,
                        _ => Rejection::Support,
                    }));
                result
            };
            match result {
                Ok(()) => attached.push(group),
                Err(phase) => {
                    a.phase = phase;
                    if !matches!(
                        phase,
                        Phase::Refused(
                            Rejection::TissueLimit | Rejection::Unaffordable | Rejection::WorkLimit
                        )
                    ) {
                        a.settled = Duration::ZERO;
                        a.growth = Duration::ZERO;
                    }
                }
            }
        }
        self.reset_interval(plants);
        attached
    }
}

impl Attempt {
    fn ready(&self, traits: &Traits) -> bool {
        self.settled == SETTLE
            && self.growth >= Duration::from_secs(u64::from(traits.growth_interval_ticks))
    }
}

struct Integrated<'a, E>(&'a Recovery, &'a E, bool);
impl<E: Environment> Environment for Integrated<'_, E> {
    fn exposure(&self, t: &Tissue) -> Exposure {
        let e = self.1.exposure(t);
        if self.2 && t.support.is_some() {
            e
        } else {
            self.0.exposure(t, e)
        }
    }
    fn space_available(&self, cell: [i32; 2], role: Role, size: u16) -> bool {
        self.1.space_available(cell, role, size)
    }
    fn space_available_on(
        &self,
        support: Option<Support>,
        cell: [i32; 2],
        role: Role,
        size: u16,
    ) -> bool {
        self.1.space_available_on(support, cell, role, size)
    }
    fn support_valid(&self, support: Option<Support>, cell: [i32; 2]) -> bool {
        self.1.support_valid(support, cell)
    }
}

fn establish(
    plants: &mut Plants,
    traits: &Traits,
    env: &impl Environment,
    points: &Points,
    group: &[TissueId],
    parent: TissueId,
    a: &Attempt,
) -> Result<(), Phase> {
    let p = &plants.tissues[&parent];
    let point = *points.get(&parent).ok_or(Phase::NoDirt)?;
    if point.site != a.site || (point.offset - a.start).length_squared() > MAX_DRIFT * MAX_DRIFT {
        return Err(Phase::Sliding);
    }
    let cell = candidate(plants, traits, p, point, points, env)?;
    let support = Some(a.site.support);
    let mut occupied = BTreeSet::from([cell]);
    for id in group {
        let t = &plants.tissues[id];
        let site = points.get(id).ok_or(Phase::NoDirt)?.site;
        if t.support.is_some() || t.policy != POLICY || site.support != a.site.support {
            return Err(Phase::Refused(Rejection::Support));
        }
        if !occupied.insert(site.cell) {
            return Err(Phase::Refused(Rejection::Space));
        }
        plants
            .validate_site(t.role, t.size, site.cell, support, env)
            .map_err(Phase::Refused)?;
    }
    if plants
        .tissues
        .values()
        .filter(|t| t.policy == POLICY && t.support == support)
        .count()
        + group.len()
        >= traits.max_tissues
    {
        return Err(Phase::Refused(Rejection::TissueLimit));
    }
    let intent = Intent::Grow {
        parent,
        role: Role::Root,
        size: traits.root_size,
        cell,
        support,
    };
    plants
        .grow(&intent, Some((a.site.support, a.site.cell)), env)
        .map_err(Phase::Refused)?;
    for id in group {
        let tissue = plants.tissues.get_mut(id).unwrap();
        tissue.support = support;
        tissue.cell = points[id].site.cell;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
