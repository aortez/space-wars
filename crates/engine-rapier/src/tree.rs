//! A tree's senses on a terrain support, for `engine_core::plants::tree`:
//! light at the empty cells the tree asked to probe, from the support's light
//! publication, the supply a root would take at a dirt cell, from the
//! support's root uptake, and the host's measure of the tree's body while the
//! host holds its wood as bodies. Placement and physiology use
//! `GrassEnvironment`, so the tree lives by the rules grass does.
mod structure;
pub use structure::*;
mod loose;
pub use loose::LooseWood;

use crate::{
    plant_light::PlantLight,
    root_uptake::RootUptake,
    world::{BodyId, JointId, PhysicsWorld},
};
use engine_core::{
    Vec2,
    plants::{
        OrganismId, TissueId,
        tree::{Balance, Hold, MAX_LOAD, Mechanics, Senses},
    },
};

pub struct TreeSenses<'a, 'b, 'w> {
    /// This tick's publication, made with the tree's probes.
    pub light: &'a PlantLight<'b, 'w>,
    pub roots: &'a RootUptake<'w>,
    /// The host's measure of its trees' bodies: empty while it holds none.
    pub bodies: &'a Mechanics,
}
impl Senses for TreeSenses<'_, '_, '_> {
    fn light(&self, cell: [i32; 2]) -> Option<u16> {
        let exposure = self.light.probe(cell, self.light.tick()).ok()?;
        Some(exposure.intensity.clamp(0.0, 1000.0).floor() as u16)
    }
    fn soil(&self, cell: [i32; 2]) -> Option<[u16; 2]> {
        self.roots.soil(cell)
    }
    fn balance(&self, organism: OrganismId) -> Option<Balance> {
        self.bodies.balance.get(&organism).copied()
    }
    fn hold(&self, tissue: TissueId) -> Option<Hold> {
        self.bodies.holds.get(&tissue).copied()
    }
}

/// Gravity weaker than this, in world units per second squared, tells no
/// down, and a tree under it has no lean.
pub const MIN_GRAVITY: f32 = 1.0e-3;

/// A tree's body, as its host built it in the world: the body its roots are,
/// anchored in the dirt, and a body for each tissue of its wood, hinged where
/// it grew from.
#[derive(Clone, Copy, Debug)]
pub struct TreeBody<'a> {
    pub organism: OrganismId,
    /// The roots' body, and the trunk's foot and the tree's up in that
    /// body's own frame.
    pub roots: BodyId,
    pub foot: Vec2,
    pub up: Vec2,
    /// The world's length of one cell.
    pub cell: f32,
    /// Each wood tissue's body, and its hinge to the wood it grew from, or
    /// for the trunk's foot to the roots.
    pub wood: &'a [(TissueId, BodyId, JointId)],
    /// Each root anchored in the dirt, with its anchor.
    pub anchors: &'a [(TissueId, JointId)],
    /// Bodies fastened on the wood, such as snow, whose weight the roots hold
    /// up with it.
    pub carried: &'a [BodyId],
    /// The tree's roots that have let go of the dirt for good.
    pub lost: u16,
}

/// Measure `tree` as the last completed step left it: its balance, which this
/// adds to `into` by its organism and returns, and each live hinge's and
/// anchor's hold, which it adds by tissue. Local gravity is the world's on the
/// roots' body. A tree whose roots' body is missing is not measured.
pub fn measure(world: &PhysicsWorld, tree: &TreeBody, into: &mut Mechanics) -> Option<Balance> {
    let roots = world.motion(tree.roots)?;
    let thousandths = |v: f32| (v * 1000.0).round();
    let hold = |joint: JointId| {
        let state = world.connection(joint)?;
        state.failure.is_none().then(|| Hold {
            load: thousandths(state.load.utilization).clamp(0.0, f32::from(MAX_LOAD)) as u16,
            integrity: thousandths(state.connection.integrity()).clamp(0.0, 1000.0) as u16,
        })
    };
    let mut balance = Balance {
        lost: tree.lost,
        ..Balance::default()
    };
    for &(tissue, _, hinge) in tree.wood {
        if let Some(h) = hold(hinge) {
            balance.hinge_load = balance.hinge_load.max(h.load);
            into.holds.insert(tissue, h);
        }
    }
    for &(tissue, anchor) in tree.anchors {
        if let Some(h) = hold(anchor) {
            balance.anchors = balance.anchors.saturating_add(1);
            balance.anchor_load = balance.anchor_load.max(h.load);
            balance.capacity = balance.capacity.saturating_add(u32::from(h.integrity));
            balance.failing = balance.failing.saturating_add(u16::from(h.load > 1000));
            into.holds.insert(tissue, h);
        }
    }
    // The weight the roots hold up: the wood, with what grows on it, and
    // what is fastened on it, each body's mass as gravity draws it.
    let (mut mass, mut moment) = (0.0, Vec2::ZERO);
    for body in tree
        .wood
        .iter()
        .map(|w| w.1)
        .chain(tree.carried.iter().copied())
    {
        if let (Some(m), Some(center), Some(scale)) = (
            world.body_mass(body),
            world.center_of_mass(body),
            world.gravity_scale(body),
        ) {
            mass += m * scale;
            moment += center * (m * scale);
        }
    }
    balance.mass = thousandths(mass).clamp(0.0, u32::MAX as f32) as u32;
    let gravity = world.gravity() * world.gravity_scale(tree.roots).unwrap_or(1.0);
    if gravity.length() >= MIN_GRAVITY {
        // Local up, against gravity, and across it, the way the tree's side
        // points while it stands straight: a quarter turn clockwise of up.
        let up = (-gravity).normalized();
        let across = Vec2::new(up.y, -up.x);
        let tree_up = tree.up.normalized().rotate_radians(roots.angle);
        let clockwise = -libm::atan2f(up.x * tree_up.y - up.y * tree_up.x, up.dot(tree_up));
        balance.lean = Some(thousandths(clockwise) as i16);
        if mass > 0.0 {
            let foot = roots.position + tree.foot.rotate_radians(roots.angle);
            let offset = (moment / mass - foot) / tree.cell;
            let read = |v: f32| thousandths(v).clamp(i32::MIN as f32, i32::MAX as f32) as i32;
            balance.center = Some([read(offset.dot(up)), read(offset.dot(across))]);
        }
    }
    into.balance.insert(tree.organism, balance);
    Some(balance)
}

#[cfg(test)]
mod tree_balance_contract;
#[cfg(test)]
mod tree_growth_contract;
