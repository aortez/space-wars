//! Material impacts in Orbital Siege. Shots and landings have separate budgets.
//! Queued contacts stay in the local coordinates of the struck body.
use super::*;
use engine_material::Part;
use engine_rapier::{
    terrain::{
        GrainRotation, PreparedRelease, TerrainBodyMut,
        cutter::Laser,
        fines::{Dust, PER_CELL},
        pulse,
    },
    world::{
        PhysicsWorld,
        weapon::{Exclusion, Recipient, ShotContact, WeaponEvent},
    },
};
pub(crate) mod bank;
pub(crate) mod cleave;
pub(crate) mod collision;
pub(crate) mod creep;
mod cutter;
pub(crate) mod flexure;
pub(crate) mod landing;
pub(crate) mod rockfall;
pub(crate) mod shear;
pub(crate) mod shelf;
pub(crate) mod soil;
pub use cutter::TunnelCutter;
pub(crate) use cutter::fire;

const MAX_PIECES: usize = 64;

#[derive(Clone, Debug, Default)]
pub struct Impact {
    /// Energy in kJ allocated to the struck body, then spent breaking
    /// bonds and launching material in that body's reference frame.
    pub work: f32,
    pub fracture: f32,
    pub kinetic: f32,
    pub cracked: usize,
    pub coarse: usize,
    pub pulverized: usize,
    pub shaken: usize,
    /// Part of kinetic (kJ) transferred into rigid translation and rotation.
    pub carried: f32,
    /// Launch count and fastest launch (m/s) of the original crest grains.
    pub marked_lifts: usize,
    pub max_launch: f32,
    pub detached_tonnes: f32,
    pub refused: bool,
    /// Packed soil removed from a planet by this impact.
    pub excavated: Option<Box<bank::Excavated>>,
}

#[derive(Clone, Debug)]
pub(crate) struct Strike {
    source: u64,
    body: PhysicsId,
    local: ContactPoint,
    work: f32,
}

#[derive(Clone, Debug)]
pub(crate) struct Trial {
    pub dust: Dust,
    pub wave: Option<pulse::Wave>,
    pub pending: Vec<Strike>,
    pub last: Impact,
    pub guns: [Laser; 2],
    pub tunnel: Option<TunnelCutter>,
    pub supports: Vec<shear::Support>,
    pub slab: Option<Box<cleave::Slab>>,
    pub fault: Option<Box<flexure::fault::Fault>>,
    pub shelves: Vec<shelf::Shelf>,
    pub survey: Option<shelf::Survey>,
    pub landings: Option<Box<landing::Landings>>,
    pub flexure: Option<Box<flexure::Flexure>>,
    pub creep: Option<Box<creep::Creep>>,
    pub collisions: Option<Box<collision::Collisions>>,
}

impl Trial {
    pub fn audit(&self, world: &PhysicsWorld, ground: &Terrain) -> Result<(), TerrainError> {
        for gun in &self.guns {
            gun.audit()?;
        }
        if let Some(cutter) = &self.tunnel {
            cutter.gun.audit()?;
        }
        for shelf in &self.shelves {
            shelf.audit(world)?;
        }
        if let Some(s) = &self.slab {
            s.audit(world)?;
        }
        for s in &self.supports {
            s.audit(world)?;
        }
        self.dust.audit(world, ground)
    }
}

pub(crate) fn enable(state: &mut SpacewarsState, cutter: bool) {
    let mut dust = Dust::on_planet(state.terrain.planets[&0].assembly.body());
    dust.rotation = GrainRotation::Wide;
    // Fines must pass both halves of the Spacewars solid collision filter.
    dust.groups = physics::terrain_spec().collision_groups;
    let mut guns = [Laser::new(); 2];
    guns[1].enabled = cutter;
    state.terrain.fracture = Some(Box::new(Trial {
        dust,
        wave: None,
        guns,
        tunnel: None,
        supports: Vec::new(),
        slab: None,
        fault: None,
        shelves: Vec::new(),
        survey: None,
        landings: None,
        creep: None,
        flexure: None,
        collisions: None,
        pending: vec![],
        last: Impact::default(),
    }));
}

pub(crate) fn coat(state: &mut SpacewarsState, crest: Vec2) {
    let mut trial = state.terrain.fracture.take().unwrap();
    let p = &state.terrain.planets[&0];
    trial.dust.coat_surface(
        &mut state.physics.world,
        &mut state.terrain.next_fragment,
        p.assembly.body(),
        &p.field,
        crest,
    );
    register(state, &trial.dust.packets);
    state.terrain.fracture = Some(trial);
}

pub(crate) fn contact(terrain: Option<&TerrainState>, id: PhysicsId) -> ShotContact {
    let Some(t) = terrain else {
        return ShotContact::Stop;
    };
    if t.fracture.as_ref().is_some_and(|f| f.dust.contains(id)) {
        ShotContact::Pass
    } else if let Some(field) = t.field(id) {
        ShotContact::Surface {
            radius: field.cell_size() * 0.5,
            thickness: pulse::DEPTH,
        }
    } else {
        ShotContact::Stop
    }
}

// Only work delivered to this particular surface is available. Energy going
// to armor, other blast recipients or the shell itself never reaches the rock.
pub(crate) fn strikes(
    terrain: &TerrainState,
    world: &PhysicsWorld,
    events: &[WeaponEvent],
) -> Vec<Strike> {
    let mut out = Vec::new();
    for event in events {
        let WeaponEvent::Stopped {
            source,
            body,
            point,
            target_motion,
            normal,
            ..
        } = *event
        else {
            continue;
        };
        if terrain.field(body.entity).is_none() {
            continue;
        }
        // A swept contact on an orbiting field can move outside the
        // surface within this same tick. Use the pose sampled by the shot.
        let Some(motion) = target_motion.or_else(|| world.motion(body)) else {
            continue;
        };
        let work = events
            .iter()
            .filter_map(|e| match *e {
                WeaponEvent::Excluded {
                    source: s,
                    part: Part::Kinetic | Part::Payload,
                    recipient: Recipient::Unmodeled(b),
                    reason: Exclusion::Unmodeled,
                    energy,
                } if s == source && b == body => Some(energy),
                _ => None,
            })
            .sum();
        out.push(Strike {
            source,
            body: body.entity,
            work,
            local: ContactPoint {
                position: GrainRotation::Wide.rotate(point - motion.position, -motion.angle),
                normal: GrainRotation::Wide.rotate(normal, -motion.angle),
            },
        });
    }
    out
}

pub(crate) fn queue(terrain: &mut TerrainState, strikes: Vec<Strike>) {
    let trial = terrain.fracture.as_mut().unwrap();
    for strike in strikes {
        terrain.cannon_struck.push(strike.source);
        if trial.pending.len() < MAX_CANNON_HITS {
            terrain.cannon_hits += 1;
            trial.pending.push(strike);
        } else {
            terrain.budget_skips += 1;
        }
    }
}

fn source(terrain: &TerrainState, id: PhysicsId) -> Option<(&Terrain, &TerrainGeometry)> {
    if let Some(f) = terrain.fragments.get(&id.value()) {
        return Some((&f.terrain, &f.geometry));
    }
    let f = terrain.planets.get(&physics::planet_index(id)?)?;
    Some((&f.field, &f.geometry))
}

fn can_allocate(state: &SpacewarsState, slots: usize) -> bool {
    let start = state.terrain.next_fragment;
    start.checked_add(slots as u64).is_some_and(|end| {
        (start..end).all(|i| !state.physics.world.contains_entity(PhysicsId::new(i)))
    })
}

/// Admission precedes any field change. Packets, clods and disconnected
/// solids draw from one monotonically increasing range of physics IDs.
fn release(
    state: &mut SpacewarsState,
    id: PhysicsId,
    plan: PreparedRelease,
    packets: usize,
) -> Option<(usize, f32)> {
    #[cfg(feature = "ccd-diagnostics")]
    let trace_filter = crate::step_diagnostics::Scope::new("release.filter");
    let plan = match (&state.terrain.rockfall, physics::planet_index(id)) {
        (Some(roof), Some(0)) => roof.separate(plan, &state.terrain.planets[&0].field).ok()?,
        _ => plan,
    };
    #[cfg(feature = "ccd-diagnostics")]
    drop(trace_filter);
    commit_release(state, id, plan, packets)
}

fn admit(state: &mut SpacewarsState, pieces: usize, clods: usize, packets: usize) -> bool {
    let room = can_allocate(state, pieces + clods + packets);
    let t = &mut state.terrain;
    let capacity = t.loose.as_ref().unwrap().release_capacity(clods);
    if !capacity.fits() || t.fragments.len() + pieces > MAX_PIECES || !room {
        if !capacity.fits() {
            t.last_capacity_rejection = Some(capacity);
        }
        t.rejected_releases += 1;
        return false;
    }
    true
}

fn commit_release(
    state: &mut SpacewarsState,
    id: PhysicsId,
    plan: PreparedRelease,
    packets: usize,
) -> Option<(usize, f32)> {
    #[cfg(feature = "ccd-diagnostics")]
    let _trace_publish = crate::step_diagnostics::Scope::new("release.publish");
    let count = plan.fragment_count();
    if !admit(state, count, plan.grain_count(), packets) {
        return None;
    }
    let t = &mut state.terrain;
    let pool = t.loose.as_mut().unwrap();
    let previous = pool.len();
    let body = if let Some(f) = t.fragments.get_mut(&id.value()) {
        f.into()
    } else {
        let p = t.planets.get_mut(&physics::planet_index(id)?)?;
        TerrainBodyMut {
            terrain: &mut p.field,
            geometry: &mut p.geometry,
            assembly: &mut p.assembly,
        }
    };
    let result = if t.rockfall.is_some() {
        pool.commit_abrasion(&mut state.physics.world, body, plan, &mut t.next_fragment)
    } else {
        pool.commit(&mut state.physics.world, body, plan, &mut t.next_fragment)
    }
    .expect("admitted fracture");
    let mass = result
        .fragments
        .iter()
        .filter_map(|f| state.physics.world.body_mass(f.assembly.body()))
        .sum();
    loose::register_release(state, id, previous, result);
    Some((count, mass))
}

pub(super) fn commit(state: &mut SpacewarsState) {
    let Some(mut trial) = state.terrain.fracture.take() else {
        return;
    };
    for strike in std::mem::take(&mut trial.pending) {
        if let Some(wave) = &mut trial.wave {
            wave.frames.clear();
            wave.failures.clear();
        }
        let mut report = Impact {
            work: strike.work,
            ..Default::default()
        };
        if strike.work.is_finite() && strike.work > 0. {
            displace(
                state,
                &mut trial.dust,
                trial.wave.as_mut(),
                strike,
                None,
                &mut report,
            );
        }
        trial.last = report;
    }
    if let Some(landings) = &mut trial.landings {
        landings.commit(state, &mut trial.dust);
    }
    if let Some(collisions) = &mut trial.collisions {
        collisions.commit(state, &mut trial.dust);
    }
    if let Some(creep) = &mut trial.creep {
        creep.commit(state, &mut trial.dust);
    }
    if let Some(flexure) = &mut trial.flexure {
        flexure.commit(state, &mut trial.dust);
    }
    if let Some(tunnel) = &mut trial.tunnel {
        tunnel.advance(state, &mut trial.dust);
    }
    state.terrain.fracture = Some(trial);
}

// At a sharp corner the swept normal can skim the adjacent face. Only
// for a paid stop on this field, try the neighbouring directions within
// 2.5 cm (a tenth of the round radius), well inside the usual 8 cm inset.
fn corner_contact(field: &Terrain, geometry: &TerrainGeometry, point: Vec2) -> Option<CellCoord> {
    let a = (Vec2::X + Vec2::Y) * std::f32::consts::FRAC_1_SQRT_2;
    let b = Vec2::new(a.x, -a.y);
    [Vec2::X, -Vec2::X, Vec2::Y, -Vec2::Y, a, -a, b, -b]
        .into_iter()
        .find_map(|axis| geometry.source_cell(field, point + axis * 0.025))
}

pub(super) struct PreparedDisplace {
    id: PhysicsId,
    hit: Strike,
    pose: engine_rapier::world::BodyMotion,
    lifts: Vec<engine_rapier::terrain::fines::Lift>,
    cut: Option<Cut>,
}

pub(super) fn prepare_displace_wave<'a>(
    state: &'a SpacewarsState,
    dust: &Dust,
    hit: Strike,
    work: f32,
) -> Option<(
    PhysicsId,
    &'a Terrain,
    CellCoord,
    engine_rapier::world::BodyMotion,
    Vec<engine_rapier::terrain::fines::Lift>,
    Option<usize>,
    Strike,
    f32,
)> {
    let id = hit.body;
    let (field, geometry) = source(&state.terrain, id)?;
    let is_planet = id == physics::planet_entity(0);
    let entry = geometry
        .contact_cell(field, hit.local.position, hit.local.normal)
        .or_else(|| {
            is_planet.then_some(())?;
            corner_contact(field, geometry, hit.local.position)
        })?;
    let world = &state.physics.world;
    let body = physics::primary_body(id);
    let pose = world.motion(body).unwrap();
    let lifts = dust.supported_by(world, id, field, geometry);
    Some((id, field, entry, pose, lifts, dust.room(), hit, work))
}

pub(super) fn run_displace_wave(
    id: PhysicsId,
    field: &Terrain,
    entry: CellCoord,
    pose: engine_rapier::world::BodyMotion,
    mut lifts: Vec<engine_rapier::terrain::fines::Lift>,
    room: Option<usize>,
    hit: Strike,
    work: f32,
    wave: Option<&mut pulse::Wave>,
) -> PreparedDisplace {
    #[cfg(feature = "ccd-diagnostics")]
    let trace_pressure = crate::step_diagnostics::Scope::new("release.pressure");
    let result = if let Some(wave) = wave {
        wave.solve(field, entry, hit.local.normal, work, room, &mut lifts)
    } else {
        pulse::solve(field, entry, hit.local.normal, work, room, &mut lifts)
    };
    #[cfg(feature = "ccd-diagnostics")]
    drop(trace_pressure);
    let cut = Cut::prepare(id, field, result);
    PreparedDisplace {
        id,
        hit,
        pose,
        lifts,
        cut,
    }
}

pub(super) fn commit_displace(
    state: &mut SpacewarsState,
    dust: &mut Dust,
    wave: Option<&mut pulse::Wave>,
    prepared: PreparedDisplace,
    landing: Option<engine_rapier::terrain::Landing>,
    r: &mut Impact,
) {
    let PreparedDisplace {
        id,
        hit,
        pose,
        lifts,
        cut,
    } = prepared;
    let planet_wave = wave.filter(|_| id == physics::planet_entity(0));
    if let Some(cut) = cut {
        let Some((field, _)) = source(&state.terrain, id) else {
            return;
        };
        let first_piece = state.terrain.next_fragment;
        let fill = bank::Excavated::sample(id, field, &cut.result);
        // Sample the original sites before terrain changes. Publish only
        // admitted cuts on the planet, before the incoming body can split.
        let crater = (id == physics::planet_entity(0)
            && state
                .terrain
                .rockfall
                .as_ref()
                .and_then(|f| f.runout.as_ref())
                .is_some_and(|r| r.reaction.is_some())
            && !cut.result.kicks.is_empty())
        .then(|| siege::Crater {
            tick: (state.tick + 1).saturating_sub(siege::WARMUP),
            point: hit.local.position,
            work: r.work,
            incoming: landing.map_or(0., |l| l.mass),
            detached: 0.,
            parent: None,
            generation: 0,
            cells: cut
                .result
                .kicks
                .iter()
                .map(|k| field.cell_center(k.cell))
                .collect(),
        });
        cut.apply(state, dust, r);
        if r.refused {
            return;
        }
        if let Some(mut crater) = crater
            && let Some(chain) = state
                .terrain
                .rockfall
                .as_mut()
                .and_then(|f| f.runout.as_mut())
                .and_then(|r| r.reaction.as_mut())
        {
            crater.detached = r.detached_tonnes;
            chain.record(
                crater,
                landing.map(|l| l.body.entity.value()),
                state
                    .terrain
                    .fragments
                    .range(first_piece..)
                    .map(|(&id, _)| id),
            );
        }
        r.excavated = fill.and_then(|fill| fill.finish(state, first_piece));
        if r.detached_tonnes > 0.
            && id == physics::planet_entity(0)
            && let Some(wave) = planet_wave
        {
            let reserved = lifts
                .iter()
                .map(engine_rapier::terrain::fines::Lift::energy)
                .sum::<f32>();
            let left = (r.work - r.fracture - r.kinetic - reserved).max(0.);
            r.carried = wave.carry(
                &mut state.physics.world,
                pose,
                &state.terrain.planets[&0].field,
                state.terrain.fragments.range(first_piece..).map(|(_, p)| p),
                left,
            );
            r.kinetic += r.carried;
        }
    }
    for lift in lifts {
        if lift.apply(&mut state.physics.world, pose.angle) {
            r.shaken += 1;
            if lift.from_crest {
                r.marked_lifts += 1;
                r.max_launch = r.max_launch.max(lift.speed);
            }
            r.kinetic += lift.energy();
        }
    }
}

fn displace(
    state: &mut SpacewarsState,
    dust: &mut Dust,
    mut wave: Option<&mut pulse::Wave>,
    hit: Strike,
    landing: Option<engine_rapier::terrain::Landing>,
    r: &mut Impact,
) {
    #[cfg(feature = "ccd-diagnostics")]
    let _trace_displace = crate::step_diagnostics::Scope::new("release.displace");
    let id = hit.body;
    let Some((field, geometry)) = source(&state.terrain, id) else {
        return;
    };
    let is_planet_wave = wave.is_some() && id == physics::planet_entity(0);
    let entry = geometry
        .contact_cell(field, hit.local.position, hit.local.normal)
        .or_else(|| {
            is_planet_wave.then_some(())?;
            corner_contact(field, geometry, hit.local.position)
        });
    let Some(entry) = entry else { return };
    let world = &state.physics.world;
    let body = physics::primary_body(id);
    let pose = world.motion(body).unwrap();
    let lifts = dust.supported_by(world, id, field, geometry);
    let prepared = run_displace_wave(
        id,
        field,
        entry,
        pose,
        lifts,
        dust.room(),
        hit,
        r.work,
        if is_planet_wave {
            wave.as_deref_mut()
        } else {
            None
        },
    );
    commit_displace(state, dust, wave, prepared, landing, r);
}

// Keep the full release plan unpublished until every participating
// field has been checked. Ejecta inherits each body's solved motion.
struct Cut {
    id: PhysicsId,
    result: pulse::Response,
    plan: PreparedRelease,
    ejecta: pulse::Ejecta,
}
impl Cut {
    fn prepare(id: PhysicsId, field: &Terrain, result: pulse::Response) -> Option<Self> {
        if result.edits.is_empty() {
            return None;
        }
        #[cfg(feature = "ccd-diagnostics")]
        let _trace_prepare = crate::step_diagnostics::Scope::new("release.prepare");
        let (plan, ejecta) = result.prepare(field);
        Some(Self {
            id,
            result,
            plan,
            ejecta,
        })
    }
    fn apply(self, state: &mut SpacewarsState, dust: &mut Dust, r: &mut Impact) {
        let Self {
            id,
            result,
            plan,
            ejecta,
        } = self;
        let body = physics::primary_body(id);
        let pose = state.physics.world.motion(body).unwrap();
        let center = state.physics.world.center_of_mass(body).unwrap();
        let fine = ejecta.fine_count();
        let before = state.terrain.loose.as_ref().unwrap().len();
        let Some((_, mass)) = release(state, id, plan, fine * PER_CELL) else {
            r.refused = true;
            return;
        };
        r.detached_tonnes = mass;
        r.fracture = result.fracture;
        r.cracked = result.edits.len() - result.kicks.len();
        r.pulverized = fine;
        r.coarse = result.kicks.len() - fine;
        dust.totals.kept_coarse += result.limited as u64;
        let first = dust.packets.len();
        #[cfg(feature = "ccd-diagnostics")]
        let _trace_eject = crate::step_diagnostics::Scope::new("release.eject");
        r.kinetic = ejecta.launch(
            &mut state.physics.world,
            dust,
            &mut state.terrain.next_fragment,
            pose,
            center,
            state.terrain.loose.as_ref().unwrap().iter().skip(before),
        );
        register(state, &dust.packets[first..]);
    }
}

fn register(state: &mut SpacewarsState, packets: &[engine_rapier::terrain::fines::Packet]) {
    state
        .physics
        .terrain_fragments
        .extend(packets.iter().map(|p| p.grain.id().value()));
    state.physics.material_queries_dirty |= !packets.is_empty();
}

// A later cut may reopen a packed cell or free it as part of a fragment.
fn refresh_deposits(dust: &mut Dust, field: &Terrain) {
    dust.deposits.retain(|&(x, y)| {
        field
            .cell(CellCoord::new(x, y))
            .is_some_and(|c| c.material != MaterialId::VOID)
    });
}

pub(super) fn settle(state: &mut SpacewarsState) {
    let t = &mut state.terrain;
    let Some(trial) = &mut t.fracture else { return };
    let dust = &mut trial.dust;
    let p = t.planets.get_mut(&0).unwrap();
    refresh_deposits(dust, &p.field);
    let ground = TerrainBodyMut {
        terrain: &mut p.field,
        geometry: &mut p.geometry,
        assembly: &mut p.assembly,
    };
    if dust
        .settle_on(&mut state.physics.world, ground, state.tick)
        .is_some()
    {
        p.hash = p.field.hash();
        p.supported = p.footing.iter().all(|at| {
            p.field
                .cell(*at)
                .is_some_and(|c| c.material != MaterialId::VOID)
        });
        state.physics.material_queries_dirty = true;
        state
            .physics
            .terrain_fragments
            .retain(|id| state.physics.world.contains_entity(PhysicsId::new(*id)));
    }
    shelf::refresh(state);
}

pub(crate) fn draw(state: &SpacewarsState, frame: &mut RenderFrame) {
    let Some(trial) = &state.terrain.fracture else {
        return;
    };
    for shelf in &trial.shelves {
        shelf.draw(state.planets[0], frame);
    }
    for p in &trial.dust.packets {
        let motion = state.physics.world.motion(p.grain.body()).unwrap();
        let color = if p.on_starting_strip {
            RenderColor::rgb(90. / 255., 1., 0.9)
        } else if p.resting() {
            RenderColor::rgb(0.83, 0.63, 0.38)
        } else {
            RenderColor::rgb(1., 0.87, 0.56)
        };
        frame.push_primitive(
            PLANET_LAYER + 2,
            RenderPrimitive::Circle(RenderCircle {
                center: render_point(motion.position),
                radius: p.grain.radius(),
                fill: Some(Fill::new(color)),
                stroke: None,
            }),
        );
    }
    for (gun, color) in trial.guns.iter().zip([
        RenderColor::rgb(0.39, 1., 0.88),
        RenderColor::rgb(1., 0.44, 0.30),
    ]) {
        let Some(beam) = gun.active_beam(state.tick) else {
            continue;
        };
        frame.push_primitive(
            LASER_LAYER,
            RenderPrimitive::Line(engine_common::RenderLine::new(
                render_point(beam.from),
                render_point(beam.to),
                Stroke::new(color, 1.6),
            )),
        );
    }
}

#[cfg(test)]
mod tests;
