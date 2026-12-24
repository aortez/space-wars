//! Read the connections still carrying the largest surveyed roof.
use super::*;

/// Strongest upward clod contact on an attached panel in this step.
/// The engine keeps the strongest occurrence per convex pair. This is
/// a collision impulse in kN s, not a sum of forces over the entire tick.
#[derive(Clone, Copy, Debug)]
pub struct Brace {
    pub local: Vec2,
    pub impulse: f32,
}

pub struct Roof<'a> {
    pub report: &'a ShelfReport,
    /// Current mass with a chain of unbroken joints to at least one bank.
    pub attached: f32,
    pub brace: Option<Brace>,
}

impl Siege {
    pub fn roof(&self) -> Option<Roof<'_>> {
        let state = &self.world;
        let rig = state
            .terrain
            .fracture
            .as_ref()?
            .shelves
            .iter()
            .max_by(|a, b| {
                a.report
                    .discovered_tonnes
                    .total_cmp(&b.report.discovered_tonnes)
            })?;
        let physics = &state.physics.world;
        let attached = state
            .terrain_fragments()
            .filter(|f| rig.attached(f.id))
            .filter_map(|f| physics.body_mass(f.assembly.body()))
            .sum::<f32>();
        let mut brace = None;
        if attached > 0.
            && let Some(pool) = state.loose_terrain()
        {
            let up = rig.report.up.rotate_radians(state.planets[0].wrapper_angle);
            let mut strongest = 0.;
            for e in physics.contact_events() {
                let Some(point) = e.point else { continue };
                let impulse = e.impulse.dot(up);
                let (above, below) = if impulse > 0. {
                    (e.collider_b, e.collider_a)
                } else {
                    (e.collider_a, e.collider_b)
                };
                if impulse.abs() > strongest
                    && rig.attached(above.entity)
                    && pool.iter().any(|g| g.id() == below.entity)
                {
                    strongest = impulse.abs();
                    brace = Some(Brace {
                        local: self.local(point),
                        impulse: strongest,
                    });
                }
            }
        }
        Some(Roof {
            report: &rig.report,
            attached,
            brace,
        })
    }
}
