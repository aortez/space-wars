//! A finite load of loose fill under the cliff. Only initial placement and
//! observations live here. The normal rigid contacts and settling pass move it.
use super::*;
use engine_terrain::Cell;
use std::ops::Range;

mod survey;
pub use survey::{Excavated, Summit};

const FILL: MaterialId = MaterialId(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bank {
    Empty,
    Shallow,
    Deep,
}

impl Bank {
    // Half-metre coordinates shared with the slope and cutter.
    pub(crate) const WALL: i32 = -16;
    pub(crate) const RAMP: i32 = 7;

    pub(crate) fn pour(self, state: &mut SpacewarsState) -> Flow {
        let rows = match self {
            Self::Empty => 0,
            Self::Shallow => 7,
            Self::Deep => 9,
        };
        let p = &state.planets[0];
        let terrain = &mut state.terrain;
        let pool = terrain.loose.as_mut().unwrap();
        let start = terrain.next_fragment;
        // Stagger the left edge along the ramp. A 2 mm clearance between
        // neighbours avoids overlap at insertion. Every cell starts at rest
        // in the planet frame, before the first cutter pulse.
        for j in 0..rows {
            for i in (Self::RAMP - j).max(0)..17 - j * 13 / 10 {
                let at = Vec2::new(
                    Self::WALL as f32 * 0.5 + i as f32 * 0.502 + 0.055,
                    siege::ROAD + 0.27 + j as f32 * 0.502,
                );
                let position = p.position + GrainRotation::Wide.rotate(at, p.wrapper_angle);
                let id = terrain.next_fragment;
                pool.launch_cell(
                    &mut state.physics.world,
                    PhysicsId::new(id),
                    Cell {
                        material: FILL,
                        durability: 100,
                    },
                    0.5,
                    BodyMotion {
                        position,
                        angle: p.wrapper_angle,
                        angular_velocity: p.wrapper_omega,
                        linear_velocity: planet_surface_velocity(p, position),
                    },
                )
                .expect("bank fits in the loose material budget");
                terrain.next_fragment += 1;
                state.physics.terrain_fragments.insert(id);
            }
        }
        state.physics.material_queries_dirty |= terrain.next_fragment != start;
        let mut report = Flow {
            original: start..terrain.next_fragment,
            ..Default::default()
        };
        report.locate(state);
        report
    }
}

/// A surviving loose clod of fill in planet coordinates.
#[derive(Clone, Copy, Debug)]
pub struct Clod {
    pub id: u64,
    pub at: Vec2,
    pub angle: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Flow {
    original: Range<u64>,
    revision: Option<u64>,
    pub loose: Vec<Clod>,
    /// Current fill cells in the planet, excluding loose and airborne material.
    pub packed: Vec<Vec2>,
    /// Fine packet centres and cell count attached to moving rocks.
    pub fines: Vec<Vec2>,
    pub on_rocks: usize,
    pub summit: Option<Summit>,
    summit_id: Option<u64>,
    /// Ground added after the last successful cannon excavation.
    pub reformed: Vec<Vec2>,
    /// Source cells in the latest blast that had filled since the previous one.
    pub reopened: usize,
    last_cut: Option<u64>,
    /// First positive normal impulses on original bank clods.
    pub strike: Option<u64>,
    pub touch: Option<u64>,
    /// First tick a loose fill centre reaches the gauge.
    pub arrival: Option<u64>,
    pub beyond: usize,
    pub peak: usize,
    /// Number of centres above a chassis-width strip, independent of contact.
    pub above: usize,
    pub obstructed: Option<u64>,
    pub blocked_ticks: u64,
}

impl Flow {
    pub const GAUGE: f32 = 1.5;

    pub fn initial(&self) -> usize {
        (self.original.end - self.original.start) as usize
    }

    pub(crate) fn contacts(&mut self, state: &SpacewarsState, tank: tanks::TankId) {
        if self.original.is_empty() || (self.strike.is_some() && self.touch.is_some()) {
            return;
        }
        let tick = state.tick - siege::WARMUP;
        for c in state.physics.world.contact_events() {
            if c.impulse.dot(c.normal) <= 0. {
                continue;
            }
            let a = c.collider_a.entity.value();
            let b = c.collider_b.entity.value();
            let other = if self.original.contains(&a) {
                b
            } else if self.original.contains(&b) {
                a
            } else {
                continue;
            };
            if other == tank.entity() {
                self.touch.get_or_insert(tick);
            } else if state.terrain.fragments.contains_key(&other) {
                self.strike.get_or_insert(tick);
            }
        }
    }

    fn locate(&mut self, state: &SpacewarsState) {
        let p = &state.planets[0];
        self.loose.clear();
        for grain in state.terrain.loose.as_ref().unwrap().iter() {
            if grain.cell().material == FILL {
                let m = state
                    .physics
                    .world
                    .motion(grain.body())
                    .expect("loose clod");
                self.loose.push(Clod {
                    id: grain.id().value(),
                    at: GrainRotation::Wide.rotate(m.position - p.position, -p.wrapper_angle),
                    angle: m.angle - p.wrapper_angle,
                });
            }
        }
        let field = &state.terrain.planets[&0].field;
        if self.revision != Some(field.revision()) {
            self.packed.clear();
            for (i, c) in field.cells().iter().enumerate() {
                if c.material == FILL {
                    let w = field.width() as usize;
                    self.packed
                        .push(field.cell_center(CellCoord::new((i % w) as i32, (i / w) as i32)));
                }
            }
            self.revision = Some(field.revision());
        }
    }

    pub(crate) fn measure(&mut self, state: &SpacewarsState, tank: tanks::TankId) {
        let tick = state.tick - siege::WARMUP;
        self.survey(state, tick);
        self.beyond = self.loose.iter().filter(|c| c.at.x >= Self::GAUGE).count();
        if self.beyond > 0 {
            self.arrival.get_or_insert(tick);
        }
        self.peak = self.peak.max(self.beyond);
        self.above = state.tank_snapshot(tank).map_or(0, |t| {
            let p = &state.planets[0];
            let at = GrainRotation::Wide
                .rotate(t.assembly.chassis.position - p.position, -p.wrapper_angle);
            self.loose
                .iter()
                .filter(|c| (c.at.x - at.x).abs() < 1.7 && c.at.y > at.y + 0.5)
                .count()
        });
        if state
            .terrain
            .rockfall
            .as_ref()
            .is_some_and(|r| r.clod && r.buried > 0.)
        {
            self.obstructed.get_or_insert(tick);
            self.blocked_ticks += 1;
        }
    }
}
