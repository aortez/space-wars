//! One wood section per physical segment. Shells and contact episodes
//! spend its remaining work in order, before we release any hinges.
use super::*;
use engine_material::{Region, Section};
use engine_rapier::{
    grass::damage::{Site, TISSUE},
    world::{
        loading::{
            ContactSource, RegionId,
            charges::{ContactSurface, ContactSurfaces, Depth},
        },
        weapon::{Reachable, Recipient, Recipients, WeaponEvent, body_circles},
    },
};

// Grass owns the high bit. The two pines have independent tissue IDs.
// Hard recipients use their (never recycled) low body IDs.
const CROWN: u64 = 1 << 62;

#[derive(Clone, Default)]
pub(super) struct Combat {
    circles: Vec<Reachable>,
    payments: Vec<(JointId, f32, bool)>,
    pub(super) weapon_work: f64,
    pub(super) contact_work: f64,
    pub(super) crown_work: f64,
    pub(super) push_energy: f64,
    #[cfg(test)]
    pub(super) pushes: Vec<(u64, PhysicsId)>,
    pub(super) lost: usize,
}

impl Branch {
    pub(super) fn bind(&mut self, world: &mut PhysicsWorld) {
        if !world.admits_speculative_arrivals() {
            return;
        }
        let collider = physics::collider(self.body);
        let source = self
            .source
            .filter(|s| world.loading_region_is_live(s.region))
            .unwrap_or_else(|| {
                let id = RegionId {
                    entity: self.body.entity,
                    part: self.body.role.value(),
                };
                ContactSource {
                    region: world
                        .create_loading_region(id, self.body)
                        .expect("one region per segment"),
                    patch: 0,
                }
            });
        if world.loading_binding(collider) != Some(source) {
            world
                .bind_loading_collider(collider, source)
                .expect("owned wood");
        }
        self.source = Some(source);
    }
}

impl Grove {
    fn branch(&self, key: u64) -> Option<&Branch> {
        if key < FIRST_PLATE {
            return None;
        }
        self.trees
            .iter()
            .flat_map(|p| p.wood.values())
            .find(|b| b.body.entity.value() == key)
    }

    pub(crate) fn wood(&self, entity: PhysicsId) -> bool {
        self.branch(entity.value()).is_some()
    }

    fn surface_branch(&self, source: ContactSource) -> Option<&Branch> {
        self.branch(source.region.id.entity.value())
            .filter(|b| b.source == Some(source))
    }

    fn charge(&mut self, key: u64, work: f32) {
        if work <= 0. {
            return;
        }
        let b = self
            .trees
            .iter_mut()
            .flat_map(|p| p.wood.values_mut())
            .find(|b| b.body.entity.value() == key)
            .expect("priced wood");
        if b.material.failed() {
            return;
        }
        b.material.absorb(work).expect("priced work");
        self.combat
            .payments
            .push((b.hinge(), work, b.material.failed()));
    }

    // Draw every circle from the solved, pre-burst poses, including those
    // of dead and broken wood. Only the solid shapes can stop a shell.
    pub(in crate::grass) fn prepare_shot(&mut self, world: &PhysicsWorld) {
        let circles = &mut self.combat.circles;
        circles.clear();
        for (slot, pine) in self.trees.iter_mut().enumerate() {
            let crown = &mut pine.crown;
            crown.begin(&pine.plants);
            for b in pine.wood.values() {
                let entity = b.body.entity;
                let recipient = Recipient::Body {
                    key: entity.value(),
                    entity,
                };
                circles.extend(body_circles(world, b.body, recipient, b.shape.width));
                for t in &b.foliage {
                    if t.health == 0 || crown.material().region(t.id).is_none() {
                        continue;
                    }
                    let center = b.tip(world, t);
                    crown.place(
                        world,
                        t.id,
                        Some(b.body),
                        Site {
                            foot: center,
                            center,
                            radius: needle_radius(t),
                            contact_radius: 0.,
                            exposed: true,
                        },
                    );
                }
            }
            circles.extend(crown.circles().map(|mut circle| {
                let Recipient::Tissue(key) = circle.recipient else {
                    unreachable!()
                };
                circle.recipient =
                    Recipient::Tissue(CROWN | ((key - TISSUE) * SITES as u64 + slot as u64));
                circle
            }));
        }
    }

    // The callbacks see a snapshot of each solver section updated on every
    // payment. Replay those exact payments into the joint before it next
    // carries a load. Neither splitting nor shedding runs the weapon again.
    pub(crate) fn settle(&mut self, world: &mut PhysicsWorld, events: &[WeaponEvent]) {
        // Weapons has already applied the pushes. Only record their cost.
        #[cfg(test)]
        self.combat.pushes.clear();
        for event in events {
            if let WeaponEvent::Pushed {
                recipient: Recipient::Body { entity, .. },
                energy,
                source: _source,
            } = event
                && self.wood(*entity)
            {
                self.combat.push_energy += f64::from(*energy);
                #[cfg(test)]
                self.combat.pushes.push((*_source, *entity));
            }
        }
        let mut changed = false;
        for (joint, work, failed) in self.combat.payments.drain(..) {
            if world.contains_joint(joint) {
                world
                    .absorb_connection_work(joint, work)
                    .expect("live hinge");
            }
            if !failed {
                continue;
            }
            for pine in &mut self.trees {
                if let Some((&id, b)) = pine.wood.iter().find(|(_, b)| b.hinge() == joint) {
                    changed = true;
                    if b.alive {
                        pine.plants.damage_many(&[id], 100).expect("living wood");
                    }
                    pine.separate(world, joint);
                }
            }
        }
        for pine in &mut self.trees {
            let lost = pine.crown.apply_failures(&mut pine.plants);
            if !lost.is_empty() {
                changed = true;
                self.combat.lost += lost.len();
                pine.plants.remove_many(&lost).expect("shed crown tissue");
            }
        }
        if changed {
            self.sync(world);
        }
    }
}

impl ContactSurfaces for Grove {
    fn surface(&self, source: ContactSource) -> Option<ContactSurface> {
        let b = self.surface_branch(source)?;
        Some(ContactSurface {
            region: b.material,
            thickness: b.shape.width,
            depth: Depth::Patch(Some(b.shape.width.min(b.shape.length))),
            radius: None,
        })
    }
    fn absorb(&mut self, source: ContactSource, work: f32) {
        if self.surface_branch(source).is_some() {
            self.combat.contact_work += f64::from(work);
            self.charge(source.region.id.entity.value(), work);
        }
    }
}

fn crown_key(key: u64) -> (usize, u64) {
    let index = key - CROWN;
    (
        (index % SITES as u64) as usize,
        TISSUE | (index / SITES as u64),
    )
}

impl Recipients for Trial {
    fn near(&self, center: Vec2, radius: f32) -> Vec<Reachable> {
        let Some(bed) = &self.damage else {
            return Vec::new();
        };
        let mut circles = bed.near(center, radius);
        if let Some(grove) = &self.grove {
            circles.extend(
                grove
                    .combat
                    .circles
                    .iter()
                    .filter(|c| c.center.distance_to(center) <= radius + c.radius)
                    .copied(),
            );
        }
        circles
    }
    fn tissue_visible(&mut self, world: &PhysicsWorld, from: Vec2, to: Vec2) -> bool {
        self.damage
            .as_mut()
            .is_some_and(|bed| bed.visible(world, from, to))
    }
    fn body(&self, body: BodyId) -> Option<u64> {
        let key = body.entity.value();
        (self.grove.as_ref()?.branch(key)?.body == body).then_some(key)
    }
    fn region(&self, key: u64) -> Option<(Region, Section)> {
        if key >= TISSUE {
            return self.damage.as_ref()?.region(key);
        }
        let grove = self.grove.as_ref()?;
        if key >= CROWN {
            let (slot, tissue) = crown_key(key);
            return grove.trees.get(slot)?.crown.region(tissue);
        }
        let b = grove.branch(key)?;
        Some((b.material, Section::new(b.shape.width, b.shape.width)))
    }
    fn absorb(&mut self, key: u64, work: f32) {
        if key >= TISSUE {
            if let Some(bed) = &mut self.damage {
                bed.absorb(key, work);
            }
            return;
        }
        let Some(grove) = &mut self.grove else { return };
        if key >= CROWN {
            let (slot, tissue) = crown_key(key);
            grove.combat.crown_work += f64::from(work);
            grove.trees[slot].crown.absorb(tissue, work);
        } else {
            grove.combat.weapon_work += f64::from(work);
            grove.charge(key, work);
        }
    }
}
