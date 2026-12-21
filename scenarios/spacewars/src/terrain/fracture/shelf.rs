//! A chain carved out of the rotating planet. Its first joint joins the
//! cliff. A second bank can hold the other end, or a pier can carry a
//! cantilever by contact alone.
use super::*;
mod discovery;
mod sections;
mod shoulder;
pub(crate) use discovery::{Survey, bridges};
use engine_material::Beam;
use engine_rapier::{
    terrain::bending::{RockJoint, Stone},
    world::{BodyId, JointId, JointRole},
};
use sections::Span;

// Coordinates on the half-metre grid, relative to the planet centre.
const LEFT: i32 = -12;
const FLOOR: i32 = 83;
const COLUMNS: i32 = 4;
const ROWS: i32 = 4;
const CELL: f32 = 0.5;
const HEIGHT: f32 = CELL * ROWS as f32;

const BASE: f32 = CELL * (FLOOR as f32 - 0.5);
pub(crate) const TOP: f32 = BASE + HEIGHT;

#[derive(Clone, Copy)]
pub(crate) enum Layout {
    Ledge,
    Pier { columns: i32 },
}

impl Layout {
    fn sections(self) -> i32 {
        match self {
            Self::Ledge => 4,
            Self::Pier { .. } => 7,
        }
    }

    fn deck(self, x: i32, y: i32) -> bool {
        let end = LEFT + COLUMNS * self.sections();
        // The outer bottom corner is chamfered.
        (LEFT..end).contains(&x)
            && (FLOOR..FLOOR + ROWS).contains(&y)
            && (x != end - 1 || y != FLOOR)
    }

    pub(crate) fn rock(self, x: i32, y: i32) -> bool {
        let pier = matches!(self,Self::Pier{columns} if (11..11+columns).contains(&x) && (69..FLOOR).contains(&y));
        pier || (LEFT - 9..LEFT).contains(&x) && (69..FLOOR + ROWS).contains(&y) || self.deck(x, y)
    }

    /// Partition once before suspension settling. Every panel goes through
    /// the ordinary material registry and inherits the planet's motion.
    pub(crate) fn install(self, state: &mut SpacewarsState) {
        let field = &state.terrain.planets[&0].field;
        let origin = field.local_to_cell(Vec2::ZERO).unwrap();
        let columns = (LEFT..LEFT + COLUMNS * self.sections())
            .map(|x| {
                (FLOOR..FLOOR + ROWS)
                    .filter(|&y| self.deck(x, y))
                    .map(|y| CellCoord::new(origin.x + x, origin.y + y))
                    .collect()
            })
            .collect();
        let span = Span {
            columns,
            step: CellCoord::new(1, 0),
            up: Vec2::Y,
            bridge: false,
        };
        assert!(span.install(state, 0));
    }
}

fn joint_id(right: BodyId, far: bool) -> JointId {
    JointId::new(right.entity, JointRole::new(if far { 2 } else { 1 }))
}

/// A broken joint retains its final measurement. Positions are in world
/// coordinates, angles in radians and work in kJ.
#[derive(Clone, Debug, Default)]
pub struct Reading {
    pub root: Vec2,
    /// Original height of the shared face in metres.
    pub height: f32,
    pub angle: f32,
    pub turn: f32,
    /// Fraction of the original face height still shared by the two bodies.
    pub face: f32,
    /// Fraction of the original spring stiffness.
    pub integrity: f32,
    /// Stored elastic energy divided by the work to separate the section.
    pub load: f32,
    pub work_kj: f32,
    /// Last solver substep impulse on the root, in kN·s in its own frame.
    pub impulse: Vec2,
    pub broken: Option<u64>,
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    /// First discovery tick. Zero for the prepared load comparisons.
    pub formed: u64,
    /// Cumulative mass of the material brought into this chain, in tonnes.
    pub discovered_tonnes: f32,
    pub extensions: usize,
    /// Original root and orientation in the planet frame.
    pub base: Vec2,
    pub axis: Vec2,
    pub up: Vec2,
    pub length: f32,
    /// A second bearing adds one joint beyond the last section.
    pub bridge: bool,
    /// Inward deflection of the tip or bridge midpoint in metres, frozen
    /// when the first section loses both paths to the planet.
    pub sag: f32,
    pub max_sag: f32,
    pub first_crack: Option<u64>,
    pub first_break: Option<u64>,
    pub joints: Vec<Reading>,
    pub first_release: Option<u64>,
    /// Mass disconnected at first release. For bridges this accumulates
    /// subsequent releases as each section loses its last support.
    pub released_tonnes: f32,
}

#[derive(Clone, Debug)]
pub(crate) struct Shelf {
    links: Vec<RockJoint>,
    pub report: Report,
    faces: Vec<Face>,
    gauge: Gauge,
}

#[derive(Clone, Debug)]
struct Gauge {
    body: BodyId,
    rest: Vec2,
    local: Vec2,
}

#[derive(Clone, Debug)]
struct Face {
    pairs: Vec<[CellCoord; 2]>,
}

impl Report {
    /// Last substep impulses from the banks in kN·s. Positive x points
    /// inward at each bank and positive y points up. Broken joints transmit
    /// no force even though their final readings remain available.
    pub fn bank_impulses(&self) -> [Vec2; 2] {
        let reaction = |joint: Option<&Reading>, up: f32| {
            joint
                .filter(|j| j.broken.is_none())
                .map_or(Vec2::ZERO, |j| Vec2::new(-j.impulse.x, up * j.impulse.y))
        };
        // An overhang traced from a right wall has a reversed local y axis.
        let up = self.axis.x * self.up.y - self.axis.y * self.up.x;
        [
            reaction(self.joints.first(), -up),
            if self.bridge {
                reaction(self.joints.last(), up)
            } else {
                Vec2::ZERO
            },
        ]
    }

    // A panel is free exactly when a break lies between it and each bank.
    // On a cantilever the missing far joint is already an open end.
    fn free_sections(&self) -> std::ops::Range<usize> {
        let broken = |j: &Reading| j.broken.is_some();
        let Some(first) = self.joints.iter().position(broken) else {
            return 0..0;
        };
        let end = if self.bridge {
            self.joints.iter().rposition(broken).unwrap()
        } else {
            self.joints.len()
        };
        first..end
    }
}

impl Shelf {
    pub(crate) fn attached(&self, id: PhysicsId) -> bool {
        let n = self.links.len() - usize::from(self.report.bridge);
        self.links[..n]
            .iter()
            .position(|j| j.ends()[1].entity == id)
            .is_some_and(|i| !self.report.free_sections().contains(&i))
    }

    pub(super) fn draw(&self, planet: PlanetState, frame: &mut RenderFrame) {
        let mut line = |a: Vec2, b: Vec2, c: RenderColor| {
            frame.push_primitive(
                6,
                RenderPrimitive::Line(engine_common::RenderLine::new(
                    render_point(a),
                    render_point(b),
                    Stroke::new(c, 1.35),
                )),
            )
        };
        let report = &self.report;
        if !report.bridge {
            let start = report.base + report.up * (report.joints[0].height * 0.5);
            let local = |x| {
                planet.position + (start + report.axis * x).rotate_radians(planet.wrapper_angle)
            };
            for i in 0..(report.length / CELL) as i32 {
                let a = i as f32 * CELL;
                line(
                    local(a),
                    local(a + 0.55 * CELL),
                    RenderColor::rgb(0.7, 0.85, 0.95),
                );
            }
        }
        for j in &self.report.joints {
            if j.broken.is_none() {
                let arm = Vec2::new(0., j.height * 0.5).rotate_radians(j.angle);
                let c = if j.load > 1. {
                    RenderColor::rgb(1., 0.35, 0.2)
                } else if j.integrity < 1. {
                    RenderColor::rgb(1., 0.73, 0.31)
                } else {
                    RenderColor::rgb(0.3, 0.87, 0.82)
                };
                line(j.root - arm, j.root + arm, c);
            }
        }
    }

    pub(super) fn audit(&self, world: &PhysicsWorld) -> Result<(), TerrainError> {
        if !self.report.sag.is_finite()
            || !self.report.max_sag.is_finite()
            || !self.report.released_tonnes.is_finite()
        {
            return Err(TerrainError("invalid shelf measurement"));
        }
        for (i, (link, j)) in self.links.iter().zip(&self.report.joints).enumerate() {
            let far = self.report.bridge && i + 1 == self.links.len();
            if world.contains_joint(joint_id(link.ends()[1], far)) != j.broken.is_none()
                || !j.impulse.x.is_finite()
                || !j.impulse.y.is_finite()
                || !(0.0..=1.).contains(&j.integrity)
                || !(0.0..=1.).contains(&j.face)
                || !j.load.is_finite()
                || !j.work_kj.is_finite()
                || j.work_kj < 0.
            {
                return Err(TerrainError("inconsistent terrain joint"));
            }
        }
        Ok(())
    }
}

// A split keeps the original grid on its largest island. Never count a
// removed row, or a row now on a different free body, in either face.
fn face_height(t: &TerrainState, [left, right]: [BodyId; 2], face: &Face) -> f32 {
    let durability = |id, c| {
        t.field(id)
            .and_then(|f| f.cell(c))
            .map_or(0, |c| c.durability)
    };
    face.pairs
        .iter()
        .map(|&[a, b]| {
            f32::from(durability(left.entity, a).min(durability(right.entity, b)))
                / f32::from(pulse::HARDNESS)
        })
        .sum::<f32>()
        * CELL
}

pub(crate) fn advance(state: &mut SpacewarsState, tick: u64) {
    update(state, tick, siege::STEP.as_secs_f32());
}

// Contact edits commit before the solve. A missing face must transmit no
// force even for that step. Only the post-solve pass advances crack time.
pub(super) fn refresh(state: &mut SpacewarsState) {
    let tick = (state.tick + 1).saturating_sub(siege::WARMUP);
    update(state, tick, 0.);
}

fn update(state: &mut SpacewarsState, tick: u64, dt: f32) {
    super::shear::update(state, tick, dt);
    super::cleave::update(state, tick, dt);
    discovery::discover(state, tick);
    let t = &mut state.terrain;
    let Some(trial) = t.fracture.as_mut() else {
        return;
    };
    let mut shelves = std::mem::take(&mut trial.shelves);
    for rig in &mut shelves {
        update_one(t, &mut state.physics.world, rig, tick, dt);
    }
    t.fracture.as_mut().unwrap().shelves = shelves;
}

fn update_one(t: &TerrainState, world: &mut PhysicsWorld, rig: &mut Shelf, tick: u64, dt: f32) {
    let r = &mut rig.report;
    let free = r.free_sections();
    if dt > 0.
        && r.first_release.is_none()
        && let Some(last) = world.motion(rig.gauge.body)
    {
        let planet = world.motion(t.planets[&0].assembly.body()).unwrap();
        let tip = last.position + GrainRotation::Wide.rotate(rig.gauge.local, last.angle);
        let local = GrainRotation::Wide.rotate(tip - planet.position, -planet.angle);
        r.sag = (rig.gauge.rest - local).dot(r.up);
        if tick > 0 {
            r.max_sag = r.max_sag.max(r.sag);
        }
    }
    for (i, (joint, j)) in rig.links.iter_mut().zip(&mut r.joints).enumerate() {
        if j.broken.is_some() {
            continue;
        }
        let face = face_height(t, joint.ends(), &rig.faces[i]);
        if dt == 0. && face / j.height == j.face {
            continue;
        }
        j.face = face / j.height;
        if let Some(bend) = joint.advance(world, dt, |_| face) {
            j.root = bend.sample.root;
            j.angle = bend.sample.angle;
            j.turn = bend.sample.turn;
            j.load = bend.load;
            if dt > 0. {
                j.impulse = bend.sample.impulse;
            }
            j.integrity = bend.integrity;
            j.work_kj += bend.work_kj;
            if bend.propagated {
                r.first_crack.get_or_insert(tick);
            }
        } else {
            // Destroying a whole panel also retires both incident joints.
            j.integrity = 0.;
        }
        if j.integrity == 0. {
            j.broken = Some(tick);
            r.first_break.get_or_insert(tick);
        }
    }
    if r.bridge || r.first_release.is_none() {
        for i in r.free_sections().filter(|i| !free.contains(i)) {
            if let Some(mass) = world.body_mass(rig.links[i].ends()[1]) {
                r.first_release.get_or_insert(tick);
                r.released_tonnes += mass;
            }
        }
    }
}
