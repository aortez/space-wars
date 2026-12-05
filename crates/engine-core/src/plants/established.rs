//! Organisms grown elsewhere, admitted whole. A host that cannot wait for a
//! seed to grow, such as the Clock's room, takes in an organism that another
//! host grew, as it was there: each tissue with its size, its paid
//! development and lifetime investment, its health and counters and its
//! share of the stores, joined as it grew. Admission checks it as growth
//! would. Every tissue must fit where it lands, the organism must fit within
//! the runtime's limits, and its stores within its capacity. It pays for
//! nothing: its material comes with it, and its stores are the finite
//! reserves it brings, which the runtime reports apart from intake and paid
//! growth.
use super::*;
use serde::{Deserialize, Serialize};

/// An organism as another host grew it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Established {
    pub policy: u64,
    /// The runtime's tick when it was taken. For an organism seeded at that
    /// runtime's first tick, it is its age in ticks.
    pub age: u64,
    /// Its tissues in the order they grew, the first its seed, each at its
    /// cell relative to the seed's.
    pub tissues: Vec<EstablishedTissue>,
    /// Each tissue but the seed by its place in `tissues`, with the place
    /// of the tissue it grew from, which comes before it.
    pub connections: Vec<[u16; 2]>,
}

/// A tissue of an established organism, as `Tissue` holds it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EstablishedTissue {
    pub role: Role,
    pub cell: [i32; 2],
    pub size: u16,
    pub development: Resources,
    pub invested: Resources,
    pub health: u16,
    pub shortage_ticks: u32,
    pub shade_ticks: u32,
    pub bare_ticks: u32,
    pub stores: Resources,
    pub allocation: u16,
}

/// What an admission brought: the new organism, its tissues' IDs in the
/// established order, its reserves, and its tissues' summed sizes in the
/// role-ordered layout of the `Config` tables.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Admitted {
    pub organism: OrganismId,
    pub tissues: Vec<TissueId>,
    pub reserves: Resources,
    pub sizes: [u64; 6],
}

impl Established {
    /// The organism as `o` holds it, if it has tissue of one policy joined
    /// as one plant grows: every tissue but the first grown from one that
    /// grew before it.
    pub fn of(o: &Observation, organism: OrganismId) -> Option<Self> {
        let own: Vec<&Tissue> = o
            .tissues
            .iter()
            .filter(|t| t.organism == organism)
            .collect();
        let seed = own.first()?;
        if own.iter().any(|t| t.policy != seed.policy) {
            return None;
        }
        let place: BTreeMap<TissueId, u16> = own
            .iter()
            .enumerate()
            .map(|(i, t)| Some((t.id, u16::try_from(i).ok()?)))
            .collect::<Option<_>>()?;
        let mut connections: Vec<[u16; 2]> = o
            .connections
            .iter()
            .filter_map(|(a, b)| {
                let (a, b) = (*place.get(a)?, *place.get(b)?);
                Some([a.max(b), a.min(b)])
            })
            .collect();
        connections.sort_unstable();
        let established = Self {
            policy: seed.policy,
            age: o.tick,
            tissues: own
                .iter()
                .map(|t| EstablishedTissue {
                    role: t.role,
                    cell: [t.cell[0] - seed.cell[0], t.cell[1] - seed.cell[1]],
                    size: t.size,
                    development: t.development,
                    invested: t.invested,
                    health: t.health,
                    shortage_ticks: t.shortage_ticks,
                    shade_ticks: t.shade_ticks,
                    bare_ticks: t.bare_ticks,
                    stores: t.stores,
                    allocation: t.allocation,
                })
                .collect(),
            connections,
        };
        established.joined().then_some(established)
    }

    /// Whether every tissue but the seed grew from exactly one tissue that
    /// grew before it, which joins them all to the seed.
    fn joined(&self) -> bool {
        let mut grown = vec![false; self.tissues.len()];
        for &[child, parent] in &self.connections {
            let (child, parent) = (usize::from(child), usize::from(parent));
            if child >= grown.len() || parent >= child || grown[child] {
                return false;
            }
            grown[child] = true;
        }
        grown.iter().skip(1).all(|g| *g)
    }
}

impl Plants {
    /// Admits `established` whole as a new organism, its seed at `origin`
    /// and every tissue on `support`. Each tissue must be valid where it
    /// lands, as `seed` requires of a new organism's, and hold no more than
    /// its capacity and no more development than its next size takes. Admits
    /// nothing if any fails, and never touches tissue already here. The
    /// organism has no lineage here, and its IDs are new.
    pub fn admit(
        &mut self,
        established: &Established,
        origin: [i32; 2],
        support: Option<Support>,
        env: &impl Environment,
    ) -> Result<Admitted, Rejection> {
        let count = established.tissues.len();
        if count == 0
            || count > 1024
            || established.tissues[0].cell != [0, 0]
            || !established.joined()
        {
            return Err(Rejection::Invalid);
        }
        if self.organism_count() >= self.config.max_organisms {
            return Err(Rejection::OrganismLimit);
        }
        if self.tissues.len() + count > self.config.max_tissues {
            return Err(Rejection::TissueLimit);
        }
        let mut cells = BTreeSet::new();
        for t in &established.tissues {
            let cell = [
                origin[0].checked_add(t.cell[0]).ok_or(Rejection::Invalid)?,
                origin[1].checked_add(t.cell[1]).ok_or(Rejection::Invalid)?,
            ];
            if t.health > 100 {
                return Err(Rejection::Invalid);
            }
            let capacity = if t.health == 0 {
                [0; 3]
            } else {
                scaled(self.config.capacity_per_size[t.role.index()], t.size)
            };
            let target = self.config.development_target(t.role, t.size);
            if (0..3)
                .any(|i| t.stores[i] > capacity[i] || t.development[i] > target.map_or(0, |d| d[i]))
            {
                return Err(Rejection::Invalid);
            }
            self.validate_site(t.role, t.size, cell, support, env)?;
            if !cells.insert(cell) {
                return Err(Rejection::Space);
            }
        }
        let organism = self.next_organism;
        let first = self.next_tissue;
        let ids: Vec<TissueId> = (0..count as u64)
            .map(|i| first.checked_add(i))
            .collect::<Option<_>>()
            .ok_or(Rejection::Invalid)?;
        self.next_tissue = first.checked_add(count as u64).ok_or(Rejection::Invalid)?;
        self.next_organism = organism.checked_add(1).ok_or(Rejection::Invalid)?;
        let mut admitted = Admitted {
            organism,
            tissues: ids.clone(),
            reserves: [0; 3],
            sizes: [0; 6],
        };
        for (t, &id) in established.tissues.iter().zip(&ids) {
            add(&mut admitted.reserves, t.stores);
            admitted.sizes[t.role.index()] += u64::from(t.size);
            self.tissues.insert(
                id,
                Tissue {
                    id,
                    organism,
                    policy: established.policy,
                    role: t.role,
                    cell: [origin[0] + t.cell[0], origin[1] + t.cell[1]],
                    size: t.size,
                    development: t.development,
                    invested: t.invested,
                    support,
                    health: t.health,
                    shortage_ticks: t.shortage_ticks,
                    shade_ticks: t.shade_ticks,
                    bare_ticks: t.bare_ticks,
                    stores: t.stores,
                    allocation: t.allocation,
                },
            );
        }
        for &[child, parent] in &established.connections {
            self.edges
                .insert(edge(ids[usize::from(parent)], ids[usize::from(child)]));
        }
        self.normalize();
        Ok(admitted)
    }
}
