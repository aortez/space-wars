//! The trees' bodies as their brains sense them. While the wood is physical,
//! each living tree is measured before each decision by
//! `engine_rapier::tree::measure`: its root plate with the anchors of its
//! roots, its wood with each hinge, and snow fastened on its wood. Its roots
//! that pulled out or were laid bare count as lost. At rest nothing is
//! measured, and the brains see no balance.
use super::*;
use engine_rapier::tree::{TreeBody, measure};

impl TreeBed {
    /// Each living tree's balance, and each hinge's and anchor's hold, as the
    /// last step left them: what the trees' brains see at the decision `o`
    /// begins.
    pub fn mechanics(&self, o: &plants::Observation) -> tree::Mechanics {
        let mut mechanics = tree::Mechanics::default();
        if !self.wood.physical {
            return mechanics;
        }
        let owner: BTreeMap<u64, u64> = o.tissues.iter().map(|t| (t.id, t.organism)).collect();
        let trees = self.grove.owners(o);
        for (&organism, plate) in &self.wood.plates {
            let Some(tree) = trees.get(&organism) else {
                continue;
            };
            let own = |id: &u64| owner.get(id) == Some(&organism);
            let wood: Vec<_> = self
                .wood
                .living
                .iter()
                .filter(|(id, _)| own(id))
                .map(|(&id, segment)| (id, segment.body(), segment.hinge()))
                .collect();
            let anchors: Vec<_> = plate
                .anchors
                .iter()
                .map(|(&id, hold)| (id, hold.joint))
                .collect();
            let carried: Vec<BodyId> = self
                .wood
                .snow
                .iter()
                .filter(|snow| snow.fastened && own(&snow.on))
                .map(|snow| snow.body())
                .collect();
            let lost = self.wood.pulled.iter().filter(|id| own(id)).count();
            measure(
                &self.world,
                &TreeBody {
                    organism,
                    roots: plate.body(),
                    // The plate lies at the seed's cell, where the trunk's
                    // foot is hinged, as the tree stood when it was built.
                    foot: Vec2::ZERO,
                    up: Vec2::new(tree.up[0] as f32, tree.up[1] as f32),
                    cell: self.terrain.cell_size(),
                    wood: &wood,
                    anchors: &anchors,
                    carried: &carried,
                    lost: lost.min(usize::from(u16::MAX)) as u16,
                },
                &mut mechanics,
            );
        }
        mechanics
    }
}

/// A tree's balance as its brain saw it: its lean, and where its weight lies
/// from its foot, toward the right or left of local up. Where gravity tells
/// no down, there is neither.
pub(super) fn summary(b: &tree::Balance) -> String {
    let (Some(lean), Some([up, across])) = (b.lean, b.center) else {
        return "no down to lean from".into();
    };
    let lean = side((f32::from(lean) / 1000.0).to_degrees(), 1, "°");
    let across = side(across as f32 / 1000.0, 2, "");
    format!(
        "lean {lean}, weight {across} and {:.2} up",
        up as f32 / 1000.0
    )
}

/// A reading across local up, to `digits` places in `unit`, then right or
/// left unless it rounds to none.
fn side(v: f32, digits: usize, unit: &str) -> String {
    let shown = format!("{:.digits$}{unit}", v.abs());
    if !shown.bytes().any(|b| (b'1'..=b'9').contains(&b)) {
        return shown;
    }
    format!("{shown} {}", if v > 0.0 { "right" } else { "left" })
}
