//! Resolve a short pulse in the free frame of the block. The game's contact
//! solve already supplied its rigid translation and spin.
use super::*;
#[cfg(test)]
mod tests;
mod wave;
use engine_rapier::{
    terrain::Landing,
    world::{BodyId, BodyMotion},
};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug)]
pub struct Split {
    /// Face in the falling block's coordinates, before partition.
    pub face: Face,
    pub ms: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Burst {
    pub tick: u64,
    /// Origin, angle and contact point in planet coordinates at impact.
    pub origin: Vec2,
    pub angle: f32,
    pub entry: Vec2,
    pub mass: f32,
    pub speed: f32,
    pub work: f32,
    pub fracture: f32,
    pub kinetic: f32,
    pub breaks: Vec<Split>,
    /// Peak signed loading by cell over each interval. A negative value
    /// indicates compression. These are display samples, never a budget.
    pub frames: Vec<Vec<(Vec2, f32)>>,
    /// Mass of each resulting rigid piece, largest first.
    pub pieces: Vec<f32>,
}

#[derive(Clone, Debug, Default)]
pub struct Shatter {
    pub strongest: Option<Arc<Burst>>,
    pub latest: Option<Arc<Burst>>,
    pub count: usize,
    pub splits: usize,
    pub breaks: usize,
    pub work: f32,
    pub fracture: f32,
    pub kinetic: f32,
    pub refused: usize,
    pub stale: usize,
    open: BTreeMap<BodyId, BTreeSet<Edge>>,
}

fn perp(p: Vec2) -> Vec2 {
    Vec2::new(-p.y, p.x)
}

#[derive(Clone, Copy, Default)]
struct Motion {
    v: Vec2,
    spin: f32,
}

#[derive(Clone, Copy, Default)]
struct Node {
    u: Motion,
    rate: Motion,
}

struct Joint {
    a: usize,
    b: usize,
    key: Edge,
    broken: bool,
    k: [f32; 3],
    face: Face,
}

// Follow one game tick at less than 1/8 cell per wave step to resolve
// the rotational modes. The relative dashpots dissipate strain, without
// damping the rigid motion of a newly separated piece.
fn propagate(
    mesh: &mut Mesh,
    field: &Terrain,
    cell: CellCoord,
    contact: ContactPoint,
    burst: &mut Burst,
    open: &mut BTreeSet<Edge>,
) -> Vec<Node> {
    let w = field.cell_size();
    let h = 0.5 * w;
    let mass = w * w;
    let inertia = mass * w * w / 6.;
    let section = Beam::new(pulse::DEPTH, w, w);
    let stiffness = Link::stiffness(section);
    let transit = w / (ROCK.stiffness / ROCK.density).sqrt();
    const STEPS: usize = 384;
    let dt = siege::STEP.as_secs_f32() / STEPS as f32;
    debug_assert!(dt <= transit / 8.);
    let damping = -(1. - ROCK.damping).ln() * transit / std::f32::consts::TAU;
    let mut nodes = vec![Node::default(); mesh.cells.len()];
    // In the contact frame the moving mass runs into its supporting surface.
    // Only the incident share of the kinetic energy drives deformation.
    let normal = contact.normal.normalized();
    let origin = contact.position;
    let entry = mesh.cells.iter().position(|&c| c == cell).unwrap();
    let arm = perp(origin - field.cell_center(cell)).dot(normal);
    let local_mass = 1. / (1. / mass + arm * arm / inertia);
    let total = mass * nodes.len() as f32;
    let center = mesh
        .cells
        .iter()
        .fold(Vec2::ZERO, |p, &c| p + field.cell_center(c))
        / nodes.len() as f32;
    let moment = mesh
        .cells
        .iter()
        .map(|&c| inertia + mass * (field.cell_center(c) - center).length_squared())
        .sum::<f32>();
    let lever = perp(origin - center).dot(normal);
    let effective = 1. / (1. / total + lever * lever / moment);
    let speed = (2. * burst.work / effective).sqrt().min(burst.speed);
    let impulse = effective * speed;

    for (i, &c) in mesh.cells.iter().enumerate() {
        let pos = field.cell_center(c);
        let spin = impulse * lever / moment;
        nodes[i].rate = Motion {
            v: normal * (impulse / total) + perp(pos - center) * spin,
            spin,
        };
    }
    let links = mesh
        .links
        .iter()
        .map(|&(l, key)| {
            let End::Node(b) = l.b else { unreachable!() };
            debug_assert_eq!(l.axis, if key.2 { Vec2::Y } else { Vec2::X });
            let (ks, price) = properties(field, key, section, stiffness);
            let at = field.cell_center(mesh.cells[l.a]) + l.axis * h;
            Joint {
                key,
                broken: open.contains(&key),
                a: l.a,
                b,
                k: ks.map(|v| v as f32),
                face: Face {
                    at,
                    normal: l.axis,
                    price,
                    energy: 0.,
                },
            }
        })
        .collect::<Vec<_>>();
    let mut wave = wave::Wave::new(&mesh.cells, &nodes, &links);
    let integration = wave::Step {
        h,
        damping,
        dt,
        mass,
        inertia,
    };
    let contact_proj = wave::ContactProjection {
        entry,
        normal,
        arm,
        local_mass,
        mass,
        inertia,
    };
    const INTERVAL: usize = STEPS / 24;
    wave.drift(dt);
    for frame_idx in 0..24 {
        let first_step = frame_idx * INTERVAL + 1;
        wave.run_steps(
            &links,
            integration,
            contact_proj,
            first_step,
            INTERVAL,
            STEPS,
            burst,
            open,
        );
        burst.frames.push(
            mesh.cells
                .iter()
                .enumerate()
                .filter_map(|(i, &c)| {
                    let load = wave.take_peak(i);
                    (load.abs() > 0.0001).then(|| (field.cell_center(c), load))
                })
                .collect(),
        );
    }
    for (i, n) in nodes.iter_mut().enumerate() {
        *n = wave.get(i);
    }
    mesh.links.retain(|(_, key)| !open.contains(key));
    nodes
}

// Fit the final cell velocities to one translation and one rotation per
// component. Strip the rigid modes of the entire set. The collision already
// changed the parent velocity, so internal stress can only separate pieces.
struct Piece {
    id: BodyId,
    mass: f32,
    moment: f32,
    arm: Vec2,
    kick: Motion,
}

fn scatter(world: &mut PhysicsWorld, pieces: &mut [Piece], original: BodyMotion, left: f32) -> f32 {
    let mut mass = 0.;
    let mut drift = Vec2::ZERO;
    let mut spin = 0.;
    let mut inertia = 0.;
    for p in pieces.iter() {
        mass += p.mass;
        drift += p.kick.v * p.mass;
        spin += p.moment * p.kick.spin + p.mass * perp(p.arm).dot(p.kick.v);
        inertia += p.moment + p.mass * p.arm.length_squared();
    }
    drift /= mass;
    spin /= inertia;
    let mut energy = 0.;
    for p in pieces.iter_mut() {
        p.kick.v -= drift + perp(p.arm) * spin;
        p.kick.spin -= spin;
        energy += 0.5 * (p.mass * p.kick.v.length_squared() + p.moment * p.kick.spin.powi(2));
    }
    let scale = if energy > left {
        (left / energy).sqrt()
    } else {
        1.
    };
    for p in pieces {
        let inherited = original.linear_velocity + perp(p.arm) * original.angular_velocity;
        assert!(world.set_velocity(
            p.id,
            inherited + p.kick.v * scale,
            original.angular_velocity + p.kick.spin * scale,
            true
        ));
    }
    energy * scale * scale
}

pub(crate) struct PreparedStrike {
    id: BodyId,
    pose: BodyMotion,
    center: Vec2,
    burst: Burst,
    open: BTreeSet<Edge>,
    split: Option<PreparedSplit>,
}

struct PreparedSplit {
    groups: Vec<Vec<CellCoord>>,
    kicks: Vec<Motion>,
    plan: Result<PreparedRelease, ()>,
}

impl Shatter {
    // Cropped terrain starts at the lower left of its old bounding box.
    // Retain a split only if both cells went into the same new body.
    pub(super) fn inherit(&mut self, id: BodyId, group: &[CellCoord], open: &BTreeSet<Edge>) {
        if open.is_empty() || group.len() < 2 {
            return;
        }
        let x0 = group.iter().map(|c| c.x).min().unwrap();
        let y0 = group.iter().map(|c| c.y).min().unwrap();
        let cells = group.iter().map(|c| (c.x, c.y)).collect::<BTreeSet<_>>();
        for &edge in open {
            let (x, y, up) = edge;
            let (a, b) = ends(edge);
            if cells.contains(&(a.x, a.y)) && cells.contains(&(b.x, b.y)) {
                self.open
                    .entry(id)
                    .or_default()
                    .insert((x - x0, y - y0, up));
            }
        }
    }

    pub(crate) fn prepare_strike_input<'a>(
        &self,
        state: &'a SpacewarsState,
        hit: Landing,
    ) -> Option<(
        BodyId,
        &'a Terrain,
        CellCoord,
        BodyMotion,
        Vec2,
        Burst,
        BTreeSet<Edge>,
    )> {
        let id = hit.body;
        let (field, geometry) = source(&state.terrain, id.entity)?;
        if field.revision() != hit.revision {
            return None;
        }
        let at = hit.rock;
        let cell = geometry
            .contact_cell(field, at.position, at.normal)
            .or_else(|| corner_contact(field, geometry, at.position))?;
        let world = &state.physics.world;
        let pose = world.motion(id).unwrap();
        let center = world.center_of_mass(id).unwrap();
        let p = state.planets[0];
        let angle = pose.angle - p.wrapper_angle;
        let origin = GrainRotation::Wide.rotate(pose.position - p.position, -p.wrapper_angle);
        let burst = Burst {
            tick: (state.tick + 1).saturating_sub(siege::WARMUP),
            origin,
            angle,
            entry: origin + GrainRotation::Wide.rotate(at.position, angle),
            mass: hit.mass,
            speed: hit.approach,
            work: hit.loss * 0.5,
            ..Default::default()
        };
        let open = self.open.get(&id).cloned().unwrap_or_default();
        Some((id, field, cell, pose, center, burst, open))
    }

    /// Pure read-only wave propagation and fragment partition for a landing slab.
    /// Runs safely in parallel with the planet's independent ground pressure pulse.
    pub(crate) fn run_strike_compute(
        id: BodyId,
        field: &Terrain,
        cell: CellCoord,
        at: ContactPoint,
        pose: BodyMotion,
        center: Vec2,
        mut burst: Burst,
        mut open: BTreeSet<Edge>,
    ) -> PreparedStrike {
        #[cfg(feature = "ccd-diagnostics")]
        let _trace_strike = crate::step_diagnostics::Scope::new("slab.strike");
        let mut mesh = Mesh::trace(field, -1, &BTreeSet::new());
        #[cfg(feature = "ccd-diagnostics")]
        let trace_propagate = crate::step_diagnostics::Scope::new("slab.propagate");
        let nodes = propagate(&mut mesh, field, cell, at, &mut burst, &mut open);
        #[cfg(feature = "ccd-diagnostics")]
        drop(trace_propagate);
        let mut groups = mesh.loose(None);
        groups.sort_by_key(|g| std::cmp::Reverse(g.len()));
        let split = if groups.len() > 1 {
            let mass = field.cell_size().powi(2);
            let moment = mass * field.cell_size().powi(2) / 6.;
            let velocities = mesh
                .cells
                .iter()
                .zip(&nodes)
                .map(|(&c, n)| ((c.x, c.y), n.rate))
                .collect::<BTreeMap<_, _>>();
            let mut kicks = Vec::new();
            for g in &groups {
                let pos =
                    g.iter().fold(Vec2::ZERO, |s, &c| s + field.cell_center(c)) / g.len() as f32;
                let mut v = Vec2::ZERO;
                let mut angular = 0.;
                let mut inertia = 0.;
                for &c in g {
                    let arm = field.cell_center(c) - pos;
                    let rate = velocities[&(c.x, c.y)];
                    v += rate.v;
                    angular += moment * rate.spin + mass * perp(arm).dot(rate.v);
                    inertia += moment + mass * arm.length_squared();
                }
                kicks.push(Motion {
                    v: GrainRotation::Wide.rotate(v / g.len() as f32, pose.angle),
                    spin: angular / inertia,
                });
            }
            let plan =
                PreparedRelease::partition(field, groups[1..].iter().cloned()).map_err(|_| ());
            Some(PreparedSplit {
                groups,
                kicks,
                plan,
            })
        } else {
            None
        };
        PreparedStrike {
            id,
            pose,
            center,
            burst,
            open,
            split,
        }
    }

    pub(crate) fn commit_strike(
        &mut self,
        state: &mut SpacewarsState,
        hit: Landing,
        prepared: Option<PreparedStrike>,
    ) {
        let Some(PreparedStrike {
            id,
            pose,
            center,
            mut burst,
            mut open,
            split,
        }) = prepared
        else {
            self.stale += 1;
            return;
        };
        if let Some(PreparedSplit {
            groups,
            kicks,
            plan,
        }) = split
        {
            let first = state.terrain.next_fragment;
            let Ok(plan) = plan else {
                self.refused += 1;
                return;
            };
            if plan.fragment_count() != groups.len() - 1
                || commit_release(state, id.entity, plan, 0).is_none()
            {
                self.refused += 1;
                return;
            }
            let world = &mut state.physics.world;
            let mut pieces = Vec::new();
            for (i, kick) in kicks.into_iter().enumerate() {
                let body = if i == 0 {
                    id
                } else {
                    physics::primary_body(PhysicsId::new(first + i as u64 - 1))
                };
                let mass = world.body_mass(body).unwrap();
                burst.pieces.push(mass);
                let moment = world.dynamic_body_inertia(body).unwrap();
                let arm = world.center_of_mass(body).unwrap() - center;
                pieces.push(Piece {
                    id: body,
                    mass,
                    moment,
                    arm,
                    kick,
                });
            }
            burst.kinetic = scatter(
                world,
                &mut pieces,
                pose,
                (burst.work - burst.fracture).max(0.),
            );
            for (group, piece) in groups[1..].iter().zip(&pieces[1..]) {
                self.inherit(piece.id, group, &open);
            }
            self.splits += 1;
        } else {
            burst.pieces.push(hit.mass);
        }
        let kept = &state.terrain.fragments[&id.entity.value()].terrain;
        open.retain(|&e| {
            let (a, b) = ends(e);
            solid(kept, a) && solid(kept, b)
        });
        self.open
            .retain(|key, _| state.physics.world.contains_body(*key));
        if !open.is_empty() {
            self.open.insert(id, open);
        } else {
            self.open.remove(&id);
        }
        self.count += 1;
        self.breaks += burst.breaks.len();
        self.work += burst.work;
        self.fracture += burst.fracture;
        self.kinetic += burst.kinetic;
        let peak = self.strongest.as_ref().is_none_or(|b| burst.work > b.work);
        self.latest = Some(Arc::new(burst));
        if peak {
            self.strongest = self.latest.clone();
        }
    }

    pub(crate) fn strike(&mut self, state: &mut SpacewarsState, hit: Landing) {
        let prepared = self.prepare_strike_input(state, hit).map(
            |(id, field, cell, pose, center, burst, open)| {
                Self::run_strike_compute(id, field, cell, hit.rock, pose, center, burst, open)
            },
        );
        self.commit_strike(state, hit, prepared);
    }
}
