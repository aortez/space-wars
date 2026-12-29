//! Follow the actual dirt under each tissue through committed edits. The
//! sample for a blade is the cell at its foot, never the air above it.
use super::*;
use engine_core::plants::grass::transfer::Destination;
use engine_rapier::{
    grass::{
        clipping::{Clipping, Pose},
        transfer::{Sample, Transfers, body_support},
    },
    terrain::{DepositCommit, ReleaseCommit},
};
use engine_terrain::Terrain;
use std::collections::BTreeSet;

#[derive(Clone, Copy)]
pub(super) struct Attachment {
    pub support: Support,
    local: Vec2,
    up: Vec2,
    pub offset: [i32; 2],
}

#[derive(Clone, Default)]
pub(super) struct Carriers {
    pub moves: Transfers,
    pub attached: BTreeMap<u64, Attachment>,
    pub mats: BTreeMap<u64, engine_rapier::moss::Anchor>,
    pub poses: BTreeMap<u64, Pose>,
    pub clips: Vec<Clipping>,
    pub ground: Option<(Support, u64)>,
    pub severed: usize,
    pub crushed: usize,
    pub lost: plants::Resources,
    pub released: usize,
    pub deposited: usize,
}

#[derive(Clone, Copy)]
pub(crate) struct Land<'a> {
    pub world: &'a PhysicsWorld,
    pub fields: &'a [TerrainFragment],
    pub loose: &'a LooseTerrain,
}

pub(super) fn body(s: Support) -> BodyId {
    BodyId::new(PhysicsId::new(s.body), BodyRole::PRIMARY)
}

pub(super) fn vector([x, y]: [i32; 2]) -> Vec2 {
    Vec2::new(x as f32, y as f32)
}

impl<'a> Land<'a> {
    pub fn new(duel: &'a Duel, world: &'a PhysicsWorld) -> Self {
        Self {
            world,
            fields: &duel.terrain,
            loose: &duel.loose,
        }
    }

    pub fn field(self, id: u64) -> Option<RootUptake<'a>> {
        let f = self.fields.iter().find(|f| f.id.value() == id)?;
        if !self.world.contains_body(f.assembly.body()) {
            return None;
        }
        Some(RootUptake {
            world: self.world,
            assembly: &f.assembly,
            terrain: &f.terrain,
            geometry: &f.geometry,
            dirt: f.terrain.material(DIRT)?.id,
            rates: [1000; 2],
            availability: [1000; 2],
            tick_ms: 1000,
        })
    }

    pub fn grain(self, id: u64) -> Option<Support> {
        self.grain_of(id, DIRT)
    }

    pub fn grain_of(self, id: u64, material: MaterialId) -> Option<Support> {
        let grain = self.loose.iter().find(|g| g.id().value() == id)?;
        if grain.cell().material != material {
            return None;
        }
        body_support(self.world, grain.body())
    }

    fn destination(self, sample: &Sample, offset: [i32; 2], mat: bool) -> Destination {
        let id = sample.body.value();
        if sample.loose {
            return self
                .grain_of(id, sample.material)
                .map_or(Destination::Free, |s| Destination::Attached(s, offset));
        }
        let Some(r) = self.field(id) else {
            return Destination::Free;
        };
        let Some(base) = r.terrain.local_to_cell(sample.local) else {
            return Destination::Free;
        };
        let source = [base.x, base.y];
        if mat {
            if moss::material(&r, source) != Some(sample.material) {
                return Destination::Free;
            }
        } else if r.soil(source).is_none() {
            return Destination::Free;
        }
        let at = CellCoord::new(base.x + offset[0], base.y + offset[1]);
        if !mat
            && offset != [0, 0]
            && r.geometry
                .source_cell(r.terrain, r.terrain.cell_center(at))
                .is_some()
        {
            return Destination::Crushed;
        }
        Destination::Attached(r.assembly.plant_support(), [at.x, at.y])
    }
}

fn offset(t: &Tissue, o: &plants::Observation) -> [i32; 2] {
    if t.role != Role::Shoot {
        return [0, 0];
    }
    // A living shoot has a single connection to its runner or root. Keep the
    // birth axis even if the fragment rolls over or the parent later dies.
    o.connections
        .iter()
        .find_map(|&(a, b)| {
            let id = if a == t.id {
                b
            } else if b == t.id {
                a
            } else {
                return None;
            };
            let parent = o.tissues.iter().find(|p| p.id == id)?;
            Some([t.cell[0] - parent.cell[0], t.cell[1] - parent.cell[1]])
        })
        .unwrap_or([0, 1])
}

impl Trial {
    // Rebuild only at an edit or biology boundary. One material sample and
    // one position per attached tissue, regardless of how often it splits.
    pub(super) fn bind(&mut self, land: Land<'_>) {
        let o = self.observe();
        if self.flowering {
            // A paid seed carries its own lineage even after its parent dies.
            self.patches
                .retain(|(id, _)| o.tissues.iter().any(|t| t.organism == *id));
        }
        let c = &mut self.carriers;
        c.ground = land
            .field(GROUND.value())
            .map(|r| (r.assembly.plant_support(), r.terrain.revision()));
        let old = std::mem::take(&mut c.attached);
        c.mats.retain(|id, _| o.tissues.iter().any(|t| t.id == *id));
        c.moves.0.clear();
        c.poses
            .retain(|id, _| o.tissues.iter().any(|t| t.id == *id));
        for clip in &mut c.clips {
            // Rest describes the first member's contact. If that tissue
            // expires first, keep the survivor at its own point in space.
            if !c.poses.contains_key(&clip.members[0]) {
                clip.clear_rest();
            }
            clip.members.retain(|id| c.poses.contains_key(id));
        }
        c.clips.retain(|clip| !clip.members.is_empty());
        if let Some(roots) = &mut self.recovery {
            roots
                .offsets
                .retain(|id, _| o.tissues.iter().any(|t| t.id == *id && t.support.is_some()));
            roots.points.retain(|id, _| c.poses.contains_key(id));
            roots.trace.0.retain(|s| c.poses.contains_key(&s.tissue));
        }
        for t in &o.tissues {
            let Some(s) = t.support else { continue };
            let field = land.field(s.body);
            // Pick a face once on admission. Rechecking all neighbors on
            // every edit would let a buried mat climb onto its own cover.
            let contact = if t.role == Role::Moss {
                let face = c.mats.entry(t.id).or_insert_with(|| {
                    let hill = moss::Hill {
                        support: s,
                        ..self.moss.as_ref().unwrap().hill
                    };
                    hill.contact(field.as_ref().unwrap(), t.cell)
                        .expect("admitted natural surface")
                });
                face.loose = field.is_none();
                face.buried = field.as_ref().is_some_and(|r| {
                    let at = r.terrain.cell_center(CellCoord::new(t.cell[0], t.cell[1]));
                    r.geometry.source_cell(r.terrain, at).is_some()
                });
                Some(*face)
            } else {
                None
            };
            let axis = contact
                .map(|a| a.up)
                .or_else(|| old.get(&t.id).map(|a| a.offset))
                .unwrap_or_else(|| offset(t, &o));
            let base = CellCoord::new(t.cell[0] - axis[0], t.cell[1] - axis[1]);
            let origin = field
                .as_ref()
                .map_or(Vec2::ZERO, |r| r.terrain.cell_center(base));
            let mut up = vector(axis);
            let mut local = origin + up * CELL_SIZE;
            if let Some(face) = contact {
                if let Some(r) = &field
                    && !face.buried
                {
                    (local, up) = moss::pose(r, t.cell, face);
                } else {
                    up = up.normalized();
                }
            } else if t.role == Role::Shoot
                && let Some(r) = &field
            {
                let top = origin + up * (CELL_SIZE * 0.5);
                if let Some((surface, _)) =
                    r.geometry.project_source_surface(r.terrain, base, top, up)
                {
                    local = surface + up * (CELL_SIZE * 0.5);
                }
            }
            let (local, up) = self
                .recovery
                .as_ref()
                .and_then(|r| r.offsets.get(&t.id))
                .map_or(
                    (local, if axis == [0, 0] { Vec2::Y } else { up }),
                    |&(delta, up)| (origin + vector(axis) * CELL_SIZE + delta, up),
                );
            c.attached.insert(
                t.id,
                Attachment {
                    support: s,
                    local,
                    up,
                    offset: axis,
                },
            );
            c.moves.0.push(Sample {
                tissue: t.id,
                tip: false,
                body: PhysicsId::new(s.body),
                material: contact.map_or(DIRT, |c| c.material),
                local: origin,
                loose: field.is_none(),
            });
        }
        self.refresh_poses(land.world);
    }

    pub(super) fn refresh_poses(&mut self, world: &PhysicsWorld) {
        for (&id, a) in &self.carriers.attached {
            let b = body(a.support);
            let Some(m) = world.motion(b) else { continue };
            let position = m.position + a.local.rotate_radians(m.angle);
            self.carriers.poses.insert(
                id,
                Pose {
                    position,
                    up: a.up.rotate_radians(m.angle),
                    velocity: world.velocity_at_point(b, position).unwrap(),
                    spin: m.angular_velocity,
                },
            );
        }
    }

    pub(crate) fn release(
        &mut self,
        world: &mut PhysicsWorld,
        source: PhysicsId,
        change: &ReleaseCommit,
        loose: &LooseTerrain,
    ) {
        // Only the enlarged inspection view draws the last crater.
        if source == GROUND
            && !self.flowering
            && self.armed()
            && let Some(bed) = &mut self.moss
        {
            bed.displaced
                .extend(change.parent_offsets.iter().skip(change.fragments.len()));
        }
        let grains = || loose.iter().skip(loose.len() - change.new_grains);
        if let Some(grove) = &mut self.grove {
            grove.handoff(world, false, |trace| {
                trace.release(source, change, grains())
            });
        }
        self.carriers.moves.release(source, change, grains());
        if let Some(roots) = &mut self.recovery {
            roots.trace.release(source, change, grains());
        }
    }

    pub(crate) fn deposit(
        &mut self,
        world: &mut PhysicsWorld,
        change: &DepositCommit,
        field: &Terrain,
    ) {
        if let Some(grove) = &mut self.grove {
            grove.handoff(world, true, |trace| trace.deposit(change, field));
        }
        self.carriers.moves.deposit(change, field);
        if let Some(roots) = &mut self.recovery {
            roots.trace.deposit(change, field);
        }
    }

    pub(crate) fn reconcile(&mut self, land: Land<'_>) {
        let _span = engine_rapier::profile::span("grass_transfer");
        let c = &mut self.carriers;
        if let Some(roots) = &mut self.recovery {
            roots.reconcile(land, &mut c.clips);
        }
        let before = self.plants.observe();
        let mut arrivals = BTreeSet::new();
        let result = self.plants.transfer_ground_plants(|t| {
            let Some(a) = c.attached.get(&t.id) else {
                return Destination::Free;
            };
            let Some(sample) = c.moves.0.iter().find(|m| m.tissue == t.id) else {
                return Destination::Free;
            };
            let mut offset = a.offset;
            if let Some(face) = c.mats.get_mut(&t.id) {
                if face.loose
                    && !sample.loose
                    && let Some(r) = land.field(sample.body.value())
                    && let Some(m) = land.world.motion(r.assembly.body())
                {
                    face.pack(c.poses[&t.id].up.rotate_radians(-m.angle));
                }
                offset = face.up;
            }
            let dest = land.destination(sample, offset, t.role == Role::Moss);
            if let Destination::Attached(to, cell) = dest {
                // A different lifetime with the same numeric ID cannot
                // inherit an attachment without a committed material move.
                if to.body == a.support.body && to != a.support {
                    return Destination::Free;
                }
                if to != a.support {
                    if before
                        .tissues
                        .iter()
                        .any(|other| other.support == Some(to) && other.cell == cell)
                        || !arrivals.insert((to.body, cell))
                    {
                        return Destination::Free;
                    }
                    if to.body == GROUND.value() {
                        c.deposited += 1;
                    }
                }
            }
            dest
        });
        c.severed += result.severed;
        c.crushed += result.crushed.len();
        for (total, lost) in c.lost.iter_mut().zip(result.lost) {
            *total += lost;
        }
        for group in result.released {
            // The last post-step point velocity includes the carrier's spin.
            // New clippings start integrating on the next world step.
            c.released += group.len();
            if let Some(roots) = &mut self.recovery {
                for t in before.tissues.iter().filter(|t| group.contains(&t.id)) {
                    roots.policy.release(t, [1000; 2]);
                }
            }
            c.clips.push(Clipping::new(group, None));
        }
        self.last = None;
        self.bind(land);
    }

    pub fn pose(&self, id: u64) -> Option<Pose> {
        self.carriers.poses.get(&id).copied()
    }

    pub fn landed(&self, id: u64) -> bool {
        self.carriers
            .clips
            .iter()
            .any(|c| c.members.contains(&id) && c.landed())
    }
}

impl Duel {
    pub(crate) fn move_grass(&mut self, world: &PhysicsWorld) {
        let Some(g) = &mut self.grass else { return };
        let _span = engine_rapier::profile::span("grass_motion");
        let land = Land {
            world,
            fields: &self.terrain,
            loose: &self.loose,
        };
        g.refresh_poses(world);
        for clip in &mut g.carriers.clips {
            clip.advance(
                world,
                |id| land.field(id),
                &mut g.carriers.poses,
                DT,
                0.,
                g.recovery.is_some(),
                |_| world.gravity(),
            );
        }
        g.prepare_damage(land);
        if !self.shells.is_empty()
            && g.armed()
            && let Some(grove) = &mut g.grove
        {
            grove.prepare_shot(world);
        }
    }
}
