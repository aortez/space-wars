//! A one-cell bearing between a bank and a live rock body. The weight
//! reaches the bank through a solver joint, even before the first cut.
use super::*;
use engine_material::Beam;
use engine_rapier::{
    terrain::fines::{CELL_SIZE as CELL, DIVISIONS},
    world::{Flexure, JointId, JointRole},
};
use siege::Hill;

// Prototype properties of the bond, not new global properties of rock.
// A 5 mm compliant seam bends through the remaining area of a 0.5 m
// face. Nominal shear strength 120 MPa, filtered over 120 ms. One full
// capacity of sustained excess wears 20 points of durability per second.
const TOE: Vec2 = Vec2::new(-4., 20.);
const JOINT_LENGTH: f32 = 0.005;
const CAPACITY: f32 = 120_000. * pulse::DEPTH * CELL;
const WEAR: f32 = 20.;
const FILTER: f32 = 0.12;
// Same separation and six subdivision planes as a laser cut. The new
// grains inherit the parent motion without a launch kick.
const SEPARATE: f32 = engine_material::ROCK.toughness * CELL * CELL * pulse::DEPTH;
const SUBDIVIDE: f32 = SEPARATE * (2 * (DIVISIONS - 1)) as f32;

#[derive(Clone, Copy, Debug, Default)]
pub struct ShearReport {
    /// Initial mass. Coordinates are in metres in the planet frame.
    pub tonnes: f32,
    pub root: Vec2,
    pub toe: Vec2,
    /// Drop of the bottom right corner, frozen on release.
    pub sag: f32,
    pub max_sag: f32,
    pub turn: f32,
    /// Last impulse rate, filtered demand and remaining capacity in kN.
    pub force: f32,
    pub shear: f32,
    pub limit: f32,
    /// Loss of elastic energy from load damage only. The weapon has a
    /// separate ledger and its edits cannot pay for a spall.
    pub work_kj: f32,
    pub fracture_kj: f32,
    pub strength: u8,
    pub first_damage: Option<u64>,
    pub spalled: Option<u64>,
    pub dropped: Option<u64>,
    pub worn: u32,
    pub refused: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct Support {
    joint: Flexure,
    link: CellCoord,
    face: CellCoord,
    chip: CellCoord,
    toe: Vec2,

    fraction: f32,
    pub report: ShearReport,
}

pub(crate) fn install(state: &mut SpacewarsState, hill: Hill) {
    let ground = &state.terrain.planets[&0];
    let planet = ground.assembly.body();
    let field = &ground.field;
    let center = field.local_to_cell(Vec2::ZERO).unwrap();
    let link = CellCoord::new(center.x - 13, center.y + 40);
    let root = field.cell_center(link) + Vec2::X * (CELL * 0.5);
    let mut cap = Vec::new();
    for y in 0..field.height() as i32 {
        for x in 0..field.width() as i32 {
            if hill.cap(x - center.x, y - center.y) {
                cap.push(CellCoord::new(x, y));
            }
        }
    }
    let plan = PreparedRelease::partition(field, [cap]).unwrap();
    assert_eq!(plan.fragment_count(), 1);
    let first = state.terrain.next_fragment;
    let (_, tonnes) = commit_release(state, planet.entity, plan, 0).unwrap();
    let piece = &state.terrain.fragments[&first];
    let rock = piece.assembly.body();
    let world = &mut state.physics.world;
    let p = world.motion(planet).unwrap();
    let b = world.motion(rock).unwrap();
    let axis = Vec2::X.rotate_radians(p.angle);
    let at = p.position + root.rotate_radians(p.angle);
    let local = |v: Vec2| (v - b.position).rotate_radians(-b.angle);
    let face = piece
        .terrain
        .local_to_cell(local(at + axis * (CELL * 0.5)))
        .unwrap();
    let joint = Flexure::insert(
        world,
        JointId::new(rock.entity, JointRole::new(1)),
        [planet, rock],
        at,
        axis,
        engine_material::ROCK,
        Beam::new(pulse::DEPTH, CELL, JOINT_LENGTH),
    )
    .unwrap();
    let support = Support {
        joint,
        link,
        face,
        chip: CellCoord::new(link.x - 1, link.y - 1),
        toe: local(p.position + TOE.rotate_radians(p.angle)),

        fraction: 0.,
        report: ShearReport {
            tonnes,
            root,
            toe: TOE,
            limit: CAPACITY,
            strength: pulse::HARDNESS,
            ..Default::default()
        },
    };
    state.terrain.fracture.as_mut().unwrap().shear = Some(Box::new(support));
}

impl Support {
    pub(crate) fn attached(&self, id: PhysicsId) -> bool {
        self.report.dropped.is_none() && self.joint.ends()[1].entity == id
    }

    pub(super) fn audit(&self, world: &PhysicsWorld) -> Result<(), TerrainError> {
        if self.joint.sample(world).is_some() != self.report.dropped.is_none()
            || !self.report.shear.is_finite()
            || !self.report.sag.is_finite()
            || !self.report.work_kj.is_finite()
            || !(0.0..=self.report.work_kj + 0.001).contains(&self.report.fracture_kj)
        {
            return Err(TerrainError("invalid slab bearing"));
        }
        Ok(())
    }

    // A shot can take either end out of its parent. The weaker face
    // limits the connection. Refilled terrain cannot weld it back.
    fn weakest(&self, terrain: &TerrainState) -> (PhysicsId, CellCoord, u8) {
        let [p, b] = self.joint.ends();
        [(p.entity, self.link), (b.entity, self.face)]
            .map(|(id, cell)| {
                let hp = terrain
                    .field(id)
                    .and_then(|f| f.cell(cell))
                    .map_or(0, |c| c.durability);
                (id, cell, hp)
            })
            .into_iter()
            .min_by_key(|p| p.2)
            .unwrap()
    }

    fn sync(&mut self, state: &mut SpacewarsState, tick: u64) -> f32 {
        let left = self.weakest(&state.terrain).2.min(self.report.strength);
        if self.report.strength == left {
            return 0.;
        }
        let fraction = f32::from(left) / f32::from(pulse::HARDNESS);
        let work = self
            .joint
            .soften(&mut state.physics.world, fraction)
            .unwrap_or(0.);
        self.report.limit = fraction * CAPACITY;
        self.report.strength = left;
        if left == 0 {
            self.report.dropped = Some(tick);
        }
        work
    }

    fn step(&mut self, state: &mut SpacewarsState, dust: &mut Dust, tick: u64, dt: f32) {
        self.sync(state, tick);
        if dt == 0. || self.report.strength == 0 {
            return;
        }
        let world = &state.physics.world;
        let sample = self.joint.sample(world).unwrap();
        let [p, b] = self.joint.ends().map(|id| world.motion(id).unwrap());
        // Keep the short gauge arm out of the large world translation
        // and use the same rotation as the shelf and grain measurements.
        let tip = b.position - p.position + GrainRotation::Wide.rotate(self.toe, b.angle);
        let (body, cell, hp) = self.weakest(&state.terrain);
        let r = &mut self.report;
        r.toe = GrainRotation::Wide.rotate(tip, -p.angle);
        r.sag = TOE.y - r.toe.y;
        r.max_sag = r.max_sag.max(r.sag);
        r.turn = sample.turn;
        // Rapier writes the impulse of the last solver iteration, just
        // as in PhysicsWorld::charge_connections. CCD can subdivide it.
        r.force = sample.impulse.y.abs() * world.solver_iterations() as f32 / dt;
        r.shear += (r.force - r.shear) * dt / (dt + FILTER);
        let excess = ((r.shear - r.limit) / CAPACITY).clamp(0., 1.);
        self.fraction += excess * WEAR * dt;
        let damage = (self.fraction as u8).min(r.strength);
        if damage == 0 || excess == 0. {
            return;
        }
        // Price the edit before committing. A capacity refusal spends
        // neither the spring energy nor the last point of strength.
        let cost = SEPARATE * f32::from(damage) / f32::from(pulse::HARDNESS)
            + if damage == hp { SUBDIVIDE } else { 0. };
        let available = 0.5 * sample.stiffness * sample.turn.powi(2) * f32::from(damage)
            / f32::from(r.strength);
        if hp != r.strength || available + r.work_kj < cost + r.fracture_kj {
            self.fraction = self.fraction.min(1.);
            return;
        }
        if !abrade(state, dust, body, cell, damage) {
            self.fraction = 0.;
            r.refused += 1;
            return;
        }
        self.fraction -= f32::from(damage);
        r.first_damage.get_or_insert(tick);
        r.worn += u32::from(damage);
        let work = self.sync(state, tick);
        let r = &mut self.report;
        r.work_kj += work;
        r.fracture_kj += cost;
        let ground = self.joint.ends()[0].entity;
        // The exposed bank corner immediately below the bearing can
        // spall once, using only unspent energy from the yielding seam.
        if r.spalled.is_none()
            && r.work_kj - r.fracture_kj >= SEPARATE + SUBDIVIDE
            && let Some(chip) = state.terrain.field(ground).and_then(|f| f.cell(self.chip))
            && chip.durability > 0
        {
            if abrade(state, dust, ground, self.chip, chip.durability) {
                r.spalled = Some(tick);
                r.fracture_kj +=
                    SUBDIVIDE + SEPARATE * f32::from(chip.durability) / f32::from(pulse::HARDNESS);
            } else {
                r.refused += 1;
            }
        }
    }
}

fn abrade(
    state: &mut SpacewarsState,
    dust: &mut Dust,
    body: PhysicsId,
    c: CellCoord,
    damage: u8,
) -> bool {
    cutter::abrade(
        state,
        dust,
        body,
        c,
        damage,
        cutter::Launch::Grains([Vec2::ZERO; PER_CELL]),
    )
    .is_some()
}

pub(super) fn update(state: &mut SpacewarsState, tick: u64, dt: f32) {
    if state
        .terrain
        .fracture
        .as_ref()
        .is_none_or(|t| t.shear.is_none())
    {
        return;
    }
    let mut trial = state.terrain.fracture.take().unwrap();
    let s = trial.shear.as_mut().unwrap();
    if s.report.dropped.is_none() {
        s.step(state, &mut trial.dust, tick, dt);
    }
    state.terrain.fracture = Some(trial);
}
