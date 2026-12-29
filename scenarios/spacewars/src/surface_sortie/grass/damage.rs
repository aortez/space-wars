//! Map the surface sortie's vehicles and turf to the common material model.
use super::*;
pub use engine_rapier::grass::damage::{Damage, GrassDamage};
use engine_rapier::{
    grass::damage::{Site as DamageSite, Traffic},
    world::loading::ContactSource,
};

pub(crate) struct Vehicles;

impl Traffic for Vehicles {
    fn vehicle_radius(&self, source: ContactSource) -> Option<f32> {
        match physics::classify_entity(source.region.id.entity) {
            Some(MechanicalEntity::Tank(_)) => Some(engine_rapier::tank::contact_radius(
                engine_rapier::world::BodyRole::new(source.region.id.part),
                physics::tank_spec().wheel_radius,
            )),
            Some(MechanicalEntity::Ship(_)) => Some(1.0),
            _ => None,
        }
    }

    fn ground(&self, source: ContactSource) -> bool {
        matches!(
            physics::classify_entity(source.region.id.entity),
            Some(MechanicalEntity::Body(BodyId::Planet(_)) | MechanicalEntity::TerrainFragment(_))
        )
    }
}

impl Bed {
    pub(in crate::surface_sortie) fn prepare_damage(&mut self, world: &mut SpacewarsState) {
        self.refresh_poses(world);
        let observation = self.plants.observe();
        let damage = world.grass_damage.get_or_insert_with(|| {
            Box::new(Damage::new(&self.plants, physics::tank_material_groups()))
        });
        damage.begin(&self.plants);
        let physics = &world.physics.world;
        for t in observation.tissues {
            let loose = self.recovery.is_some() && t.support.is_none();
            if t.health == 0
                || !(matches!(t.role, Role::Shoot | Role::Moss)
                    || loose && matches!(t.role, Role::Root | Role::Runner))
            {
                continue;
            }
            let contact = loose
                .then(|| {
                    self.clips
                        .iter()
                        .find(|c| c.members.contains(&t.id))
                        .and_then(|c| c.rest)
                })
                .flatten();
            let body = t
                .support
                .or(contact.map(|r| r.support))
                .map(|s| physics::primary_body(PhysicsId::new(s.body)));
            let pose = self.poses[&t.id];
            let (foot, radius, exposed) = if t.role == Role::Moss {
                let a = self.moss.as_ref().unwrap().anchors[&t.id];
                let covered = a.buried && body.is_some();
                // The same thin soft section as a blade, with a disk half
                // the height of the 0.34 m cushion. A covering cell is hard
                // terrain. Only a solved press on its face can load the mat.
                let reach = if covered { a.reach() } else { -a.reach() };
                (pose.position + pose.up * reach, 0.17, !covered)
            } else if matches!(t.role, Role::Root | Role::Runner) {
                (pose.position, 0.10, true)
            } else {
                (
                    pose.position - pose.up * 0.5,
                    (0.5 * shoot_height(&t)).min(0.45),
                    true,
                )
            };
            let position = foot + pose.up * radius;
            damage.place(
                physics,
                t.id,
                body,
                DamageSite {
                    foot,
                    center: position,
                    radius,
                    exposed,
                    contact_radius: if t.role == Role::Moss { 0.5 } else { radius },
                },
            );
        }
    }

    pub(in crate::surface_sortie) fn apply_failures(&mut self, world: &mut SpacewarsState) {
        let damage = world.grass_damage.as_mut().unwrap();
        for id in damage.apply_failures(&mut self.plants) {
            if let Some(ground) = &mut self.recovery {
                ground.policy.interrupt(id);
            }
        }
    }
}

pub(super) fn shoot_height(t: &Tissue) -> f32 {
    (0.34 + 0.18 * f32::from(t.size)) * (0.25 + 0.75 * (f32::from(t.health) * 0.01))
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_rapier::{
        grass::damage::{Patch, TISSUE, VISIBILITY_BUDGET, distribute_support},
        world::weapon::Recipient,
    };
    use std::cell::Cell;

    fn grown() -> SurfaceSortieState {
        let mut game = SurfaceSortieScenario::init_grass_fixture(1, None).unwrap();
        for _ in 0..1800 {
            SurfaceSortieScenario::step(&mut game, &[], Duration::from_nanos(16_666_667));
        }
        game
    }

    #[test]
    fn a_safe_press_costs_nothing_and_two_contact_points_share_one_overload() {
        let mut game = grown();
        let damage = game.world.grass_damage.as_mut().unwrap();
        let blade = damage.footprints()[0].clone();
        let patch = |width, force| Patch {
            actor: physics::ship_entity(0),
            ground: blade.body.unwrap(),
            point: blade.foot,
            normal: (blade.center - blade.foot).normalized(),
            width,
            force,
        };
        let before = damage.material().clone();
        for _ in 0..600 {
            damage.press([patch(0.2, 0.2)], 1. / 60.);
        }
        assert_eq!(damage.stats.crush_work, 0.);
        assert_eq!(damage.material(), &before);
        let mut split = damage.clone();
        let mut substeps = damage.clone();
        damage.press([patch(0.2, 0.5)], 1. / 60.);
        let mut contacts = [patch(0.2, 0.25), patch(0.2, 0.25)];
        distribute_support(&mut contacts, 0.5, 0.2);
        split.press(contacts, 1. / 60.);
        for _ in 0..2 {
            substeps.press([patch(0.2, 0.5)], 1. / 120.);
        }
        assert_eq!(split.stats.presses, damage.stats.presses);
        let work = damage.stats.crush_work;
        assert!(work > 0. && work < 0.03);
        assert!((split.stats.crush_work - work).abs() < 1e-6);
        assert!((substeps.stats.crush_work - work).abs() < 1e-6);
        assert!(!damage.material().region(blade.id).unwrap().failed());
    }

    #[test]
    fn covered_moss_transmits_pressure_and_loses_its_stores_only_once() {
        let mut game = SurfaceSortieScenario::init_moss_fixture(7, None).unwrap();
        super::super::tests::mixed::cover(&mut game, 2);
        let bed = game.grass.as_mut().unwrap();
        bed.prepare_damage(&mut game.world);
        let damage = game.world.grass_damage.as_mut().unwrap();
        let mat = damage
            .footprints()
            .iter()
            .find(|f| f.id == 2)
            .unwrap()
            .clone();
        assert!(
            !damage
                .circles()
                .any(|c| c.recipient == Recipient::Tissue(TISSUE | 2))
        );
        let patch = |force| Patch {
            actor: physics::ship_entity(0),
            ground: mat.body.unwrap(),
            point: mat.foot,
            normal: (mat.center - mat.foot).normalized(),
            width: 0.2,
            force,
        };
        let before = damage.material().clone();
        for _ in 0..60 {
            damage.press([patch(0.2)], 1. / 60.);
        }
        assert_eq!(damage.material(), &before);
        damage.press([patch(0.5)], 1. / 60.);
        assert!(damage.stats.crush_work > 0. && damage.stats.crush_work < 0.03);
        let partial = damage.material().clone();
        bed.prepare_damage(&mut game.world);
        let damage = game.world.grass_damage.as_mut().unwrap();
        assert_eq!(damage.material(), &partial);
        for _ in 0..2 {
            damage.press([patch(20.)], 1. / 60.);
        }
        assert!(damage.material().region(2).unwrap().failed());
        bed.apply_failures(&mut game.world);
        bed.apply_failures(&mut game.world);
        let stats = game.world.grass_damage.as_ref().unwrap().stats;
        assert_eq!(stats.failures, 1);
        assert_eq!(stats.loss, [12; 3]);
        assert!((stats.crush_work - 0.03).abs() < 1e-6);
    }

    #[test]
    fn a_landed_clipping_takes_a_vehicle_press_before_its_root_is_paid() {
        let mut game = super::super::tests::recovery::falling();
        super::super::tests::advance(&mut game, 110);
        assert!(game.grass_observation().unwrap().rooting[0].settled_ms > 0);
        let bed = game.grass.as_mut().unwrap();
        bed.prepare_damage(&mut game.world);
        let damage = game.world.grass_damage.as_mut().unwrap();
        let b = damage.footprints().iter().find(|b| b.id == 1).unwrap();
        let patch = Patch {
            actor: physics::ship_entity(0),
            ground: b.body.unwrap(),
            point: b.foot,
            normal: (b.center - b.foot).normalized(),
            force: 20.,
            width: 0.2,
        };
        damage.press([patch], 1. / 60.);
        assert!(damage.material().region(1).unwrap().failed());
        bed.apply_failures(&mut game.world);
        assert!(game.grass_observation().unwrap().rooting.is_empty());
        super::super::tests::advance(&mut game, 90);
        let o = game.grass_observation().unwrap();
        assert!(o.damage.crush_work > 0.);
        assert_eq!(o.recovered, 0);
    }

    #[test]
    fn exhausted_search_skips_the_whole_press_and_excludes_unverified_tissue() {
        let mut game = grown();
        let physics = &game.world.physics.world;
        let damage = game.world.grass_damage.as_mut().unwrap();
        let before = damage.material().clone();
        assert!(
            damage
                .contacts(physics, &[], &Cell::new(1), 1. / 60., &Vehicles)
                .is_none()
        );
        damage.stats.visibility_visits = VISIBILITY_BUDGET - 1;
        let from = damage.footprints()[0].position;
        assert!(!damage.visible(physics, from, from + Vec2::X));
        assert_eq!(damage.stats.visibility_visits, VISIBILITY_BUDGET);
        assert_eq!(damage.stats.rejected_rays, 1);
        assert_eq!(damage.material(), &before);
    }
}
