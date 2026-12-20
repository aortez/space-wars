//! Scorched-specific observation of the shared fine-grain simulation.
use super::*;
pub use engine_rapier::terrain::fines::DustReport;
pub(super) use engine_rapier::terrain::fines::{DIVISIONS, Dust, PER_CELL};

#[cfg(test)]
mod tests;

pub(crate) fn observe(dust: &Dust, world: &PhysicsWorld) -> serde_json::Value {
    let packets: Vec<_> = dust
        .packets
        .iter()
        .map(|p| {
            let m = world.motion(p.grain.body()).unwrap();
            (
                p.grain.id().value(),
                p.grain.cell(),
                p.quiet,
                p.landed,
                p.on_starting_strip,
                m.position.x,
                m.position.y,
                m.angle,
                m.linear_velocity.x,
                m.linear_velocity.y,
                m.angular_velocity,
            )
        })
        .collect();
    serde_json::json!({"report":dust.report(),"cursor":dust.cursor(),"packets":packets,"deposits":dust.deposits})
}
