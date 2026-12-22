//! Resolve a short pulse in the free frame of the block. The game's contact
//! solve already supplied its rigid translation and spin.
use super::*;
#[cfg(test)]
mod tests;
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
    impulse: Motion,
    peak: f32,
}

struct Joint {
    a: usize,
    b: usize,
    key: Edge,
    broken: bool,
    k: [f32; 3],
    face: Face,
}

impl Joint {
    fn modes(&self, a: Motion, b: Motion, h: f32) -> [f32; 3] {
        let d = b.v - a.v;
        // The block can turn in the world. In the block's own frame
        // Mesh::trace only joins a cell to its right or upper neighbour.
        let (normal, tangent) = if self.key.2 { (d.y, -d.x) } else { (d.x, d.y) };
        [normal, tangent - h * (a.spin + b.spin), b.spin - a.spin]
    }

    fn force(&self, axial: f32, shear: f32) -> Vec2 {
        if self.key.2 {
            Vec2::new(-shear, axial)
        } else {
            Vec2::new(axial, shear)
        }
    }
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
    let mut links = mesh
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
    for step in 1..=STEPS {
        for n in &mut nodes {
            n.u.v += n.rate.v * dt;
            n.u.spin += n.rate.spin * dt;
            n.impulse = Motion::default();
        }
        // Only the measured face is supported. Project out closing motion at
        // the contact, including the moment about its cell centre. Let it lift.
        let n = &mut nodes[entry];
        let penetration = n.u.v.dot(normal) + arm * n.u.spin;
        if penetration > 0. {
            let correction = local_mass * penetration;
            n.u.v -= normal * (correction / mass);
            n.u.spin -= arm * correction / inertia;
            let approach = local_mass * (n.rate.v.dot(normal) + arm * n.rate.spin).max(0.);
            n.rate.v -= normal * (approach / mass);
            n.rate.spin -= arm * approach / inertia;
        }
        for l in &mut links {
            let (a, b) = (l.a, l.b);
            let u = l.modes(nodes[a].u, nodes[b].u, h);
            let [x, y, t] = u;
            let [kx, ky, kt] = l.k;
            let energy = 0.5 * (kx * x.max(0.).powi(2) + ky * y * y + kt * t * t);
            let squeeze = 0.5 * kx * x.min(0.).powi(2);
            let sample = if l.broken || squeeze > energy {
                -squeeze
            } else {
                energy
            };
            for i in [a, b] {
                // Keep the first signed load on a tie. Selecting the value
                // before the store avoids two unpredictable branches per joint.
                let peak = nodes[i].peak;
                nodes[i].peak = if sample.abs() > peak.abs() {
                    sample
                } else {
                    peak
                };
            }
            if !l.broken && energy >= l.face.price && burst.fracture + l.face.price <= burst.work {
                burst.fracture += l.face.price;
                burst.breaks.push(Split {
                    face: Face { energy, ..l.face },
                    ms: step as f32 * dt * 1000.,
                });
                open.insert(l.key);
                l.broken = true;
            }
            let rate = l.modes(nodes[a].rate, nodes[b].rate, h);
            // Open faces cannot pull or resist shear. Closing faces can still push.
            let [axial, shear, bend] = if l.broken {
                if x >= 0. {
                    continue;
                }
                [(kx * (x + damping * rate[0]) * dt).min(0.), 0., 0.]
            } else {
                std::array::from_fn(|i| l.k[i] * (u[i] + damping * rate[i]) * dt)
            };
            let f = l.force(axial, shear);
            nodes[a].impulse.v += f;
            nodes[b].impulse.v -= f;
            nodes[a].impulse.spin += h * shear + bend;
            nodes[b].impulse.spin += h * shear - bend;
        }
        if step.is_multiple_of(STEPS / 24) {
            burst.frames.push(
                nodes
                    .iter_mut()
                    .zip(&mesh.cells)
                    .filter_map(|(n, &c)| {
                        let load = std::mem::take(&mut n.peak);
                        (load.abs() > 0.0001).then(|| (field.cell_center(c), load))
                    })
                    .collect(),
            );
        }
        for n in &mut nodes {
            n.rate.v += n.impulse.v / mass;
            n.rate.spin += n.impulse.spin / inertia;
        }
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

    pub(crate) fn strike(&mut self, state: &mut SpacewarsState, hit: Landing) {
        let id = hit.body;
        let Some((field, geometry)) = source(&state.terrain, id.entity) else {
            self.stale += 1;
            return;
        };
        if field.revision() != hit.revision {
            self.stale += 1;
            return;
        }
        let at = hit.rock;
        let Some(cell) = geometry
            .contact_cell(field, at.position, at.normal)
            .or_else(|| corner_contact(field, geometry, at.position))
        else {
            self.stale += 1;
            return;
        };
        let world = &state.physics.world;
        let pose = world.motion(id).unwrap();
        let center = world.center_of_mass(id).unwrap();
        let p = state.planets[0];
        let angle = pose.angle - p.wrapper_angle;
        let origin = GrainRotation::Wide.rotate(pose.position - p.position, -p.wrapper_angle);
        let mut burst = Burst {
            tick: (state.tick + 1).saturating_sub(siege::WARMUP),
            origin,
            angle,
            entry: origin + GrainRotation::Wide.rotate(at.position, angle),
            mass: hit.mass,
            speed: hit.approach,
            work: hit.loss * 0.5,
            ..Default::default()
        };
        let mut open = self.open.get(&id).cloned().unwrap_or_default();
        let mut mesh = Mesh::trace(field, -1, &BTreeSet::new());
        let nodes = propagate(&mut mesh, field, cell, at, &mut burst, &mut open);
        let mut groups = mesh.loose(None);
        groups.sort_by_key(|g| std::cmp::Reverse(g.len()));
        if groups.len() > 1 {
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
            let first = state.terrain.next_fragment;
            let Ok(plan) = PreparedRelease::partition(field, groups[1..].iter().cloned()) else {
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
}
