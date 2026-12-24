//! Slow compression on detached rock. Measure supported, nearly stationary
//! contacts after physics and pay for wear at the next material boundary.
use super::*;
use engine_rapier::world::BodyId;
use std::cell::Cell;

// Prototype long-term bearing strength in kPa and wear rate in damage
// points / (kPa s). Cap the rate so a single shock cannot punch through.
const YIELD: f32 = 100.;
const RATE: f32 = 0.6;
const MAX_EXCESS: f32 = 200.;
const SETTLE: f32 = 0.1;
const MAX_SPEED: f32 = 0.5;

#[derive(Debug, Clone, Copy)]
pub struct Bearing {
    pub id: PhysicsId,
    pub cell: CellCoord,
    /// Cell centre and block angle in the planet frame before the edit.
    pub local: Vec2,
    pub angle: f32,
    pub mass: f32,
    /// Normal forces along the local vertical in kN.
    pub upper: f32,
    pub lower: f32,
    pub load: f32,
    pub limit: f32,
    pub seconds: f32,
    pub remaining: u8,
    pub damage: u8,
    revision: u64,
    fraction: f32,
}

impl Bearing {
    fn advance(&mut self, dt: f32, area: f32) {
        let active = (self.seconds + dt - SETTLE).clamp(0., dt);
        self.seconds += dt;
        // A cracked cell loses up to half of its bearing strength.
        self.limit =
            area * YIELD * (0.5 + 0.5 * f32::from(self.remaining) / f32::from(pulse::HARDNESS));
        let excess = ((self.load - self.limit) / area).clamp(0., MAX_EXCESS);
        self.fraction += active * RATE * excess;
        self.damage = (self.fraction as u8).min(self.remaining);
        self.fraction -= f32::from(self.damage);
    }
}

#[derive(Clone, Debug, Default)]
pub struct Creep {
    pending: Vec<Bearing>,
    /// One loaded patch per block, strongest first. A failed cell appears
    /// here with zero remaining durability for just the tick it opened.
    pub latest: Vec<Bearing>,
    pub opened: u32,
    pub damage: u32,
    pub stale: u32,
    pub refused: u32,
    /// Solves that exhausted the shared contact traversal budget.
    pub limited: u32,
}

impl Creep {
    pub(crate) fn sample<'a>(
        &mut self,
        world: &PhysicsWorld,
        planet: BodyId,
        fragments: impl Iterator<Item = &'a TerrainFragment>,
        dt: f32,
    ) {
        self.pending.clear();
        if !dt.is_finite() || dt <= 0. {
            return;
        }
        let Some(p) = world.motion(planet) else {
            return;
        };
        // One patch per detached block (at most MAX_PIECES). Avoid a
        // per-tick cutoff that discards a steady load when a sibling bounces.
        let budget = Cell::new(4096);
        let mut patches = BTreeMap::new();
        for f in fragments {
            let body = f.assembly.body();
            let Some(m) = world.motion(body) else {
                continue;
            };
            let Some(center) = world.center_of_mass(body) else {
                continue;
            };
            let Some(v) = world.velocity_at_point(planet, center) else {
                continue;
            };
            if (m.linear_velocity - v).length() > MAX_SPEED {
                continue;
            }
            let up = (center - p.position).normalized();
            let (mut upper, mut lower) = (0., 0.);
            patches.clear();
            // The final solve only. Dividing by the full step is conservative
            // when CCD subdivides it. Discard an incomplete traversal.
            for id in f
                .geometry
                .chunks()
                .iter()
                .flat_map(|ch| f.assembly.chunk_collider_ids(ch))
            {
                for c in world.surface_contacts_bounded(id, &budget) {
                    let k = -c.normal.dot(up);
                    if k.abs() < 0.5
                        || c.normal_impulse <= 0.
                        || k * (c.position - center).dot(up) <= 0.
                    {
                        continue;
                    }
                    let Some(ours) = world.velocity_at_point(body, c.position) else {
                        continue;
                    };
                    if (ours - c.velocity).length() > MAX_SPEED
                        || world
                            .velocity_at_point(planet, c.position)
                            .is_none_or(|ground| (ours - ground).length() > MAX_SPEED)
                    {
                        continue;
                    }
                    let load = k.abs() * c.normal_impulse / dt;
                    if k < 0. {
                        lower += load;
                        continue;
                    }
                    upper += load;
                    let point = GrainRotation::Wide.rotate(c.position - m.position, -m.angle);
                    let normal = GrainRotation::Wide.rotate(-c.normal, -m.angle);
                    if let Some(cell) = f
                        .geometry
                        .contact_cell(&f.terrain, point, normal)
                        .or_else(|| corner_contact(&f.terrain, &f.geometry, point))
                    {
                        *patches.entry((cell.x, cell.y)).or_insert(0_f32) += load;
                    }
                }
            }
            if budget.get() == 0 {
                self.limited += 1;
                break;
            }
            if lower <= 0. {
                continue;
            }
            let Some((&(x, y), &force)) = patches.iter().max_by(|a, b| a.1.total_cmp(b.1)) else {
                continue;
            };
            let cell = CellCoord::new(x, y);
            let angle = m.angle - p.angle;
            let local = GrainRotation::Wide.rotate(m.position - p.position, -p.angle)
                + GrainRotation::Wide.rotate(f.terrain.cell_center(cell), angle);
            let revision = f.terrain.revision();
            let previous = self.latest.iter().find(|b| {
                b.id == f.id && b.cell == cell && b.remaining > 0 && b.revision == revision
            });
            let mut b = Bearing {
                id: f.id,
                revision,
                cell,
                upper,
                lower,
                // Apportion the available support across all upper contacts.
                load: force * (lower / upper).min(1.),
                mass: world.body_mass(body).unwrap(),
                remaining: f.terrain.cell(cell).unwrap().durability,
                local,
                angle,
                seconds: previous.map_or(0., |b| b.seconds),
                fraction: previous.map_or(0., |b| b.fraction),
                limit: 0.,
                damage: 0,
            };
            b.advance(dt, f.terrain.cell_size() * pulse::DEPTH);
            self.pending.push(b);
        }
        self.pending.sort_by(|a, b| b.load.total_cmp(&a.load));
    }

    pub(super) fn commit(&mut self, state: &mut SpacewarsState, dust: &mut Dust) {
        self.latest.clear();
        for mut b in self.pending.drain(..) {
            // Shots, landings and pinches go first. Never transfer a dwell
            // or fractional score to replacement material at the same index.
            if state
                .terrain
                .field(b.id)
                .is_none_or(|f| f.revision() != b.revision)
            {
                self.stale += 1;
                continue;
            }
            if b.damage > 0 {
                if cutter::abrade(
                    state,
                    dust,
                    b.id,
                    b.cell,
                    b.damage,
                    cutter::Launch::Grains([Vec2::ZERO; PER_CELL]),
                )
                .is_none()
                {
                    self.refused += 1;
                    continue;
                }
                b.remaining -= b.damage;
                self.damage += u32::from(b.damage);
                if b.remaining == 0 {
                    self.opened += 1;
                } else {
                    b.revision = state.terrain.field(b.id).unwrap().revision();
                }
            }
            self.latest.push(b);
        }
    }
}
