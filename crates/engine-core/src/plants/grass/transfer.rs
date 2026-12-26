//! Reconcile a whole material edit at once. A cut cannot require a free
//! organism or tissue slot, including when every site is occupied.
use super::*;

pub const DEAD_RETENTION_SECONDS: u32 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Destination {
    Attached(Support, [i32; 2]),
    Free,
    Crushed,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Transfer {
    pub released: Vec<Vec<TissueId>>,
    pub crushed: Vec<TissueId>,
    pub severed: usize,
    pub lost: Resources,
}

fn ground_plant(policy: u64) -> bool {
    matches!(policy, POLICY | moss::POLICY)
}

impl Plants {
    /// Resolve each attached grass or moss tissue exactly once, before changing any
    /// edges. An existing clipping is never considered for establishment.
    /// Stores already have their capacity-weighted shares. Keep those exact
    /// shares across simultaneous cuts until the next normal physiology tick.
    pub fn transfer_ground_plants(
        &mut self,
        mut route: impl FnMut(&Tissue) -> Destination,
    ) -> Transfer {
        let mut result = Transfer::default();
        let mut free = BTreeSet::new();
        for t in self
            .tissues
            .values_mut()
            .filter(|t| ground_plant(t.policy) && t.support.is_some())
        {
            match route(t) {
                Destination::Attached(support, cell) => {
                    t.support = Some(support);
                    t.cell = cell;
                }
                Destination::Free => {
                    t.support = None;
                    free.insert(t.id);
                }
                Destination::Crushed => {
                    add(&mut result.lost, t.stores);
                    result.crushed.push(t.id);
                }
            }
        }
        for id in &result.crushed {
            self.tissues.remove(id);
        }
        if !result.crushed.is_empty() {
            add(&mut self.ledger.loss, result.lost);
            self.prune();
        }
        let original = self.edges.len();
        self.edges.retain(|&(a, b)| {
            let (Some(x), Some(y)) = (self.tissues.get(&a), self.tissues.get(&b)) else {
                return false;
            };
            !ground_plant(x.policy) || x.support == y.support
        });
        // A runner on a detached bank may still have dirt, but its only
        // living root may have left with a different piece.
        for group in self.components() {
            let first = &self.tissues[&group[0]];
            if !ground_plant(first.policy) || (first.support.is_none() && !free.contains(&first.id))
            {
                continue;
            }
            if first.support.is_none()
                || (first.policy == POLICY
                    && !group.iter().any(|id| self.tissues[id].role == Role::Root))
            {
                for id in &group {
                    self.tissues.get_mut(id).unwrap().support = None;
                    free.remove(id);
                }
                result.released.push(group);
            }
        }
        // Dead tissue can remain visible during its cleanup interval.
        result.released.extend(free.into_iter().map(|id| vec![id]));
        self.edges.retain(|&(a, b)| {
            !ground_plant(self.tissues[&a].policy)
                || self.tissues[&a].support == self.tissues[&b].support
        });
        result.severed = original - self.edges.len();
        result
    }
}

#[derive(Clone, Debug, Default)]
pub struct Cleanup(BTreeMap<TissueId, u32>);

impl Cleanup {
    /// Call once per completed one-second plant tick. A dead tissue has
    /// already lost its stores in the runtime, so retirement costs nothing.
    pub fn advance(&mut self, plants: &mut Plants) -> Vec<TissueId> {
        self.0.retain(|id, _| plants.tissues.contains_key(id));
        let mut expired = Vec::new();
        for t in plants
            .tissues
            .values()
            .filter(|t| ground_plant(t.policy) && t.health == 0)
        {
            let age = self.0.entry(t.id).and_modify(|v| *v += 1).or_default();
            if *age >= DEAD_RETENTION_SECONDS {
                expired.push(t.id);
            }
        }
        if !expired.is_empty() {
            plants
                .remove_many(&expired)
                .expect("only tracked dead ground plants");
            for id in &expired {
                self.0.remove(id);
            }
        }
        expired
    }
}
