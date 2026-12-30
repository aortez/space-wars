//! Small local firing-position estimates, using current collision surfaces.
//! These are terrain probes, not simulated shots or predicted enemy attacks.
use super::*;

#[derive(Clone, Serialize)]
pub(super) struct RelocationSite {
    pub x: f32,
    pub range: f32,
    pub pitch_degrees: Option<f32>,
    pub roughness: Option<f32>,
    pub score: Option<f32>,
    pub rejection: Option<&'static str>,
}

impl Duel {
    pub(super) fn relocation_sites(
        &self,
        physics: &PhysicsWorld,
        player: usize,
        elevation: f32,
    ) -> Vec<RelocationSite> {
        let geometry = Geometry::read(self, physics, player);
        let toward = (geometry.target.x - geometry.shooter.x).signum();
        let mut sites = Vec::new();
        for direction in [toward, -toward] {
            let ground = self.check_drive_direction(physics, player, direction);
            for distance in [2.5, 2.0] {
                let x = geometry.shooter.x + direction * distance;
                let mut site = RelocationSite {
                    x,
                    range: (geometry.target.x - x).abs(),
                    pitch_degrees: None,
                    roughness: None,
                    score: None,
                    rejection: None,
                };
                site.rejection = if !self.has_track_support(physics, player) {
                    Some("no support")
                } else if x.abs() > self.placement.drive_limit()
                    || !self.config.cpu_range.tolerates(site.range)
                {
                    Some("firing range")
                } else if ground.reason.is_some() {
                    ground.reason
                } else {
                    self.assess_relocation_site(
                        physics, player, &ground, distance, elevation, &mut site,
                    )
                };
                sites.push(site);
            }
        }
        sites
    }

    fn assess_relocation_site(
        &self,
        physics: &PhysicsWorld,
        player: usize,
        ground: &driving_lab::GroundCheck,
        distance: f32,
        elevation: f32,
        site: &mut RelocationSite,
    ) -> Option<&'static str> {
        // A three-unit footprint stays entirely inside the existing four-unit
        // route check. This covers both wheel supports and the rigid hull.
        let begin = ((distance - 1.5) * 2.0) as usize;
        let points: Vec<_> = ground.probes[begin..=begin + 6]
            .iter()
            .map(|p| p.unwrap().point.unwrap())
            .collect();
        let first = points[0];
        let last = points[6];
        let grade = (last[1] - first[1]) / (last[0] - first[0]);
        let pitch = libm::atanf(grade);
        let roughness = points
            .iter()
            .map(|p| (p[1] - (first[1] + grade * (p[0] - first[0]))).abs())
            .fold(0.0_f32, f32::max);
        site.pitch_degrees = Some(pitch.to_degrees());
        site.roughness = Some(roughness);
        if pitch.abs() > 18.0_f32.to_radians() || roughness > 0.35 {
            return Some("uneven firing footing");
        }
        for point in &points {
            let hit = self.cast_ray(
                physics,
                Vec2::new(point[0], point[1] + 0.1),
                -Vec2::Y,
                RayCastOptions {
                    max_distance: 0.2,
                    exclude_entity: Some(self.tanks[player].body.entity),
                    ..Default::default()
                },
            );
            let fixed_terrain = hit.is_some_and(|hit| {
                if self.terrain.is_empty() {
                    physics
                        .collider_body(hit.collider)
                        .and_then(|body| physics.body_kind(body))
                        == Some(BodyKind::Fixed)
                } else {
                    self.terrain.iter().any(|fragment| {
                        fragment.id == hit.collider.entity
                            && physics.body_kind(fragment.assembly.body()) == Some(BodyKind::Fixed)
                    })
                }
            });
            if !fixed_terrain {
                return Some("loose firing footing");
            }
        }
        let clearance = engine_rapier::tank::SETTLED_CHASSIS_HEIGHT
            + self.config.wheel_tuning.radius
            - WheelTuning::default().radius;
        let y = first[1] + grade * (site.x - first[0]);
        let facing = (Geometry::read(self, physics, player).target.x - site.x).signum();
        let direction = cannon::direction(elevation, facing, Vec2::Y);
        let origin = Vec2::new(site.x, y + clearance * libm::cosf(pitch));
        let pivot = Barrel::new(origin, pitch, direction).pivot;
        let barrel = direction * cannon::BARREL_LENGTH;
        if self
            .cast_ray(
                physics,
                pivot,
                barrel,
                RayCastOptions {
                    max_distance: barrel.length(),
                    exclude_entity: Some(self.tanks[player].body.entity),
                    ..Default::default()
                },
            )
            .is_some()
        {
            return Some("blocked firing barrel");
        }
        let range_penalty = self.config.cpu_range.excess(site.range);
        // Prefer a level, smooth patch within the firing range; all else
        // equal, get farther from the position that was just hit.
        site.score = Some(
            range_penalty * 0.5
                + pitch.to_degrees().abs() / 10.0
                + roughness * 4.0
                + (2.5 - distance) * 0.15,
        );
        None
    }
}

impl ScorchedState {
    pub(super) fn relocation_sites(&self, player: usize, elevation: f32) -> Vec<RelocationSite> {
        self.duel.relocation_sites(&self.physics, player, elevation)
    }
}
