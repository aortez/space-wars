//! Grass receives damage from the duel's own round traces and solver loads.
//! There are no plant colliders. All work goes through the shared tissue law.
use super::*;
use engine_rapier::{
    grass::damage::{Damage, Site},
    world::weapon::WeaponEvent,
};

#[derive(Clone, Copy, Default, Serialize)]
pub(super) struct Hits {
    projectile: u64,
    blast: u64,
}

impl Trial {
    pub(super) fn enable_damage(&mut self) {
        let damage = Damage::new(&self.plants, host::SHELL_QUERY);
        self.damage = Some(if self.grove.is_some() {
            damage.with_contact_budget(evergreen::CONTACT_BUDGET)
        } else {
            damage
        });
    }

    pub fn weapon_losses(&self) -> (u64, u64) {
        (self.hits.projectile, self.hits.blast)
    }
    pub(crate) fn broken(&self, id: u64) -> bool {
        self.damage
            .as_ref()
            .and_then(|d| d.material().region(id))
            .is_some_and(|r| r.failed())
    }

    pub fn armed(&self) -> bool {
        self.damage.is_some()
    }

    pub fn damage_stats(&self) -> Option<engine_rapier::grass::damage::GrassDamage> {
        self.damage.as_ref().map(|d| d.stats)
    }

    // Prepare after the solve, before contact pricing and weapon settlement.
    // Use the same pose as the renderer, including on a rolling piece of soil.
    pub(super) fn prepare_damage(&mut self, land: Land<'_>) {
        let Some(damage) = self.damage.as_mut() else {
            return;
        };
        damage.begin(&self.plants);
        for t in self
            .plants
            .observe()
            .tissues
            .iter()
            .filter(|t| t.health > 0)
        {
            let pose = self.carriers.poses[&t.id];
            let support = t.support.or_else(|| {
                self.carriers
                    .clips
                    .iter()
                    .find(|c| c.members.contains(&t.id))
                    .and_then(|c| c.rest.map(|r| r.support))
            });
            let body = support.map(transfer::body);
            let site = match t.role {
                Role::Moss => {
                    self.carriers.mats[&t.id].damage_site(pose, CELL_SIZE, t.support.is_some())
                }
                Role::Shoot => {
                    let foot = pose.position - pose.up * (CELL_SIZE * 0.5);
                    let radius = (CELL_SIZE * 0.5 * f32::from(t.size)).min(0.45);
                    Site {
                        foot,
                        center: foot + pose.up * radius,
                        radius,
                        contact_radius: radius,
                        exposed: true,
                    }
                }
                Role::Root | Role::Runner if t.support.is_none() => Site {
                    foot: pose.position,
                    center: pose.position,
                    radius: 0.1,
                    contact_radius: 0.1,
                    exposed: true,
                },
                Role::Root | Role::Runner => {
                    // Only the crown at a free soil face is exposed to fire.
                    // A wheel bears on the shoots above it. Soil shields the
                    // buried part, even if that soil is about to be ejected.
                    let s = t.support.unwrap();
                    let point = if let Some(field) = land.field(s.body) {
                        let base = CellCoord::new(t.cell[0], t.cell[1]);
                        let center = field.terrain.cell_center(base);
                        if field
                            .geometry
                            .source_cell(field.terrain, center + Vec2::Y * CELL_SIZE)
                            .is_some()
                        {
                            continue;
                        }
                        let top = center + Vec2::Y * (CELL_SIZE * 0.5);
                        let face = field
                            .geometry
                            .project_source_surface(field.terrain, base, top, Vec2::Y)
                            .map_or(top, |p| p.0);
                        world_point(&field, face)
                    } else {
                        pose.position + pose.up * (CELL_SIZE * 0.5)
                    };
                    Site {
                        foot: point,
                        center: point + pose.up * 0.1,
                        radius: 0.1,
                        contact_radius: 0.,
                        exposed: true,
                    }
                }
                _ => continue,
            };
            damage.place(land.world, t.id, body, site);
        }
    }
}

impl Duel {
    pub(crate) fn arm_grass(&mut self) {
        let Some(g) = self.grass.as_mut() else { return };
        if g.armed() || g.cut_started() {
            return;
        }
        g.enable_damage();
        self.firing = true;
        // Both tanks are under manual control in the range. Make their
        // first shots available after any length of time watching growth.
        for tank in &mut self.tanks {
            tank.next_shot = self.tick;
            // Fixed range sights. The actual shot still depends on the hill,
            // the moving muzzle, and any subsequent change of aim or power.
            tank.elevation = if g.grove.is_some() { 26_f32 } else { 22_f32 }.to_radians();
            tank.speed = 36.;
        }
    }

    pub(crate) fn finish_grass_damage(&mut self, world: &mut PhysicsWorld, events: &[WeaponEvent]) {
        let Some(g) = self.grass.as_mut() else { return };
        if let Some(grove) = &mut g.grove {
            grove.settle(world, events);
        }
        let Some(damage) = &mut g.damage else { return };
        let _span = engine_rapier::profile::span("grass_damage");
        for event in events {
            let WeaponEvent::Delivered {
                recipient: engine_rapier::world::weapon::Recipient::Tissue(key),
                part,
                outcome,
                ..
            } = event
            else {
                continue;
            };
            if !self
                .host_keys
                .decode(*key)
                .is_some_and(|k| k >= engine_rapier::grass::damage::TISSUE)
            {
                continue;
            }
            damage.record(event);
            if outcome.failed[0] {
                match part {
                    engine_material::Part::Kinetic => g.hits.projectile += 1,
                    engine_material::Part::Payload => g.hits.blast += 1,
                    engine_material::Part::Beam => {}
                }
            }
        }
        let failed = damage.apply_failures(&mut g.plants);
        if !failed.is_empty() {
            if let Some(roots) = &mut g.recovery {
                for clip in &g.carriers.clips {
                    if clip.members.iter().any(|id| failed.contains(id)) {
                        roots.interrupt(clip);
                    }
                }
            }
            // Removing the only living root can release a group even when
            // the accompanying crater is refused for lack of grain capacity.
            g.reconcile(Land {
                world,
                fields: &self.terrain,
                loose: &self.loose,
            });
        }
    }
}
