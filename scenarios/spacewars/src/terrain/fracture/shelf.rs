//! A cantilever carved out of the rotating planet's material. The first
//! hinge joins the cliff, the others join adjacent sections. A pier can
//! carry the far end by contact alone.
use super::*;
use engine_material::Beam;
use engine_rapier::{
    terrain::bending::{RockJoint, Stone},
    world::{BodyId, JointId, JointRole},
};

// Coordinates on the half-metre grid, relative to the planet centre.
const LEFT: i32 = -12;
const FLOOR: i32 = 83;
const COLUMNS: i32 = 4;
const ROWS: i32 = 4;
const CELL: f32 = 0.5;
const HEIGHT: f32 = CELL * ROWS as f32;
const PITCH: f32 = CELL * COLUMNS as f32;
const BASE: f32 = CELL * (FLOOR as f32 - 0.5);
pub(crate) const TOP: f32 = BASE + HEIGHT;
const MID: f32 = BASE + HEIGHT * 0.5;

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
        let ground = &state.terrain.planets[&0];
        let planet = ground.assembly.body();
        let field = &ground.field;
        let pose = state.physics.world.motion(planet).unwrap();
        let origin = field.local_to_cell(Vec2::ZERO).unwrap();
        let groups = (0..self.sections()).map(|i| {
            let x = LEFT + i * COLUMNS;
            (FLOOR..FLOOR + ROWS)
                .flat_map(|y| {
                    (x..x + COLUMNS)
                        .filter(move |&x| self.deck(x, y))
                        .map(move |x| CellCoord::new(x + origin.x, y + origin.y))
                })
                .collect()
        });
        let plan = PreparedRelease::partition(field, groups).expect("intact ledge");
        assert_eq!(plan.fragment_count(), self.sections() as usize);
        let first = state.terrain.next_fragment;
        release(state, planet.entity, plan, 0).expect("fresh ledge fits");
        let mut links = Vec::new();
        let mut left = planet;
        let mut report = Report::default();
        let axis = GrainRotation::Wide.rotate(Vec2::X, pose.angle);
        let beam = Beam::new(pulse::DEPTH, HEIGHT, PITCH);
        for i in 0..self.sections() {
            let right = state.terrain.fragments[&(first + i as u64)].assembly.body();
            let at = Vec2::new((LEFT as f32 - 0.5) * CELL + PITCH * i as f32, MID);
            let root = pose.position + GrainRotation::Wide.rotate(at, pose.angle);
            let joint = RockJoint::insert(
                &mut state.physics.world,
                joint_id(right),
                [left, right],
                root,
                axis,
                Stone::SANDSTONE,
                beam,
            )
            .expect("fresh, adjoining rock sections");
            links.push(joint);
            report.joints.push(Reading {
                root,
                angle: pose.angle,
                integrity: 1.,
                face: 1.,
                ..Default::default()
            });
            left = right;
        }
        let cliff = CellCoord::new(origin.x + LEFT - 1, origin.y + FLOOR);
        state.terrain.fracture.as_mut().unwrap().shelf = Some(Shelf {
            links,
            report,
            cliff,
        });
    }
}

fn joint_id(right: BodyId) -> JointId {
    JointId::new(right.entity, JointRole::new(1))
}

/// A broken joint retains its final measurement. Positions are in world
/// coordinates, angles in radians and work in kJ.
#[derive(Clone, Debug, Default)]
pub struct Reading {
    pub root: Vec2,
    pub angle: f32,
    pub turn: f32,
    /// Fraction of the original face height still shared by the two bodies.
    pub face: f32,
    /// Fraction of the original spring stiffness.
    pub integrity: f32,
    /// Stored elastic energy divided by the work to separate the section.
    pub load: f32,
    pub work_kj: f32,
    pub broken: Option<u64>,
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    /// Metres below the unloaded tip in planet coordinates. Frozen on failure.
    pub sag: f32,
    pub max_sag: f32,
    pub first_crack: Option<u64>,
    pub first_break: Option<u64>,
    pub joints: Vec<Reading>,
    /// Mass of the panels that lost their connection at the first break.
    pub released_tonnes: f32,
}

#[derive(Clone, Debug)]
pub(crate) struct Shelf {
    links: Vec<RockJoint>,
    pub report: Report,
    cliff: CellCoord,
}

impl Shelf {
    fn sections(&self) -> impl Iterator<Item = (BodyId, &Reading)> {
        self.links
            .iter()
            .zip(&self.report.joints)
            .map(|(joint, j)| (joint.ends()[1], j))
    }

    pub(crate) fn attached(&self, id: PhysicsId) -> bool {
        self.sections()
            .take_while(|(_, j)| j.broken.is_none())
            .any(|(body, _)| body.entity == id)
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
        let local = |x| planet.position + Vec2::new(x, TOP).rotate_radians(planet.wrapper_angle);
        let x = (LEFT as f32 - 0.5) * CELL;
        for i in 0..COLUMNS * self.links.len() as i32 {
            let a = x + i as f32 * CELL;
            line(
                local(a),
                local(a + 0.55 * CELL),
                RenderColor::rgb(0.7, 0.85, 0.95),
            );
        }
        for j in &self.report.joints {
            if j.broken.is_none() {
                let arm = Vec2::new(0., HEIGHT * 0.5).rotate_radians(j.angle);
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
        for (body, j) in self.sections() {
            if world.contains_joint(joint_id(body)) != j.broken.is_none()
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
fn face_height(t: &TerrainState, [left, right]: [BodyId; 2], at: CellCoord) -> f32 {
    let durability = |id, x, y| {
        t.field(id)
            .and_then(|f| f.cell(CellCoord::new(x, y)))
            .map_or(0, |c| c.durability)
    };
    (0..ROWS)
        .map(|y| {
            let a = durability(left.entity, at.x, at.y + y);
            let b = durability(right.entity, 0, y);
            f32::from(a.min(b)) / f32::from(pulse::HARDNESS)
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
    let t = &mut state.terrain;
    let Some(mut rig) = t.fracture.as_mut().and_then(|trial| trial.shelf.take()) else {
        return;
    };
    let world = &mut state.physics.world;
    let r = &mut rig.report;
    let attached = r.first_break.is_none();
    if dt > 0.
        && attached
        && let Some(last) = world.motion(rig.links.last().unwrap().ends()[1])
    {
        let planet = world.motion(t.planets[&0].assembly.body()).unwrap();
        let tip = last.position + GrainRotation::Wide.rotate(Vec2::X * (PITCH * 0.5), last.angle);
        r.sag = MID
            - GrainRotation::Wide
                .rotate(tip - planet.position, -planet.angle)
                .y;
        if tick > 0 {
            r.max_sag = r.max_sag.max(r.sag);
        }
    }
    for (i, (joint, j)) in rig.links.iter_mut().zip(&mut r.joints).enumerate() {
        if j.broken.is_some() {
            continue;
        }
        let at = if i == 0 {
            rig.cliff
        } else {
            CellCoord::new(COLUMNS - 1, 0)
        };
        let face = face_height(t, joint.ends(), at);
        if dt == 0. && face / HEIGHT == j.face {
            continue;
        }
        j.face = face / HEIGHT;
        if let Some(bend) = joint.advance(world, dt, |_| face) {
            j.root = bend.sample.root;
            j.angle = bend.sample.angle;
            j.turn = bend.sample.turn;
            j.load = bend.load;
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
    if attached && r.first_break.is_some() {
        rig.report.released_tonnes = rig
            .sections()
            .skip_while(|(_, j)| j.broken.is_none())
            .filter_map(|(body, _)| world.body_mass(body))
            .sum();
    }
    t.fracture.as_mut().unwrap().shelf = Some(rig);
}
