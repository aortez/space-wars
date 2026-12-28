//! A single observation of the completed world per physiology tick. Contact
//! supply and the grass policy see the same tissues that cast these shadows.
use super::*;
use engine_core::lighting::{FULL_SUN, LightingError, Visibility};
use engine_rapier::{plant_light, world::MAX_LIGHT_COLLIDERS};

// Reserved for lightweight tissue on this fixture across all supports. Physical
// colliders retain their own entity, role and part identities.
pub(super) const GRASS_NAMESPACE: u64 = 0x4752_4153_5300_0001;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SunStatus {
    Sampled,
    Missing,
    Invalid,
    Capacity,
    InvalidGeometry,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Sunlight {
    /// Physics step of the observation, before this second's growth.
    pub step: u64,
    pub status: SunStatus,
    pub sun: Option<Vec2>,
    pub samples: Vec<ShootLight>,
    /// Light at the prospective blade, sampled without a casting disk.
    pub seed_light: u16,
    pub collider_records: u64,
    pub footprint_tests: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ShootLight {
    pub tissue: u64,
    pub origin: Vec2,
    pub direction: Vec2,
    pub endpoint: Vec2,
    pub intensity: u16,
    /// The shared optical identity. Physical hits identify the entity and
    /// packed role/part. A tissue hit identifies the namespace and tissue.
    pub blocker: Option<[u64; 2]>,
}

impl Sunlight {
    pub(super) fn intensity(&self, id: u64) -> u16 {
        self.samples
            .iter()
            .find(|s| s.tissue == id)
            .map_or(0, |s| s.intensity)
    }

    pub(super) fn measure(
        world: &SpacewarsState,
        poses: &BTreeMap<u64, Pose>,
        tissues: &[Tissue],
        capacity: usize,
        probe: Option<Vec2>,
    ) -> Self {
        let mut light = Self {
            step: world.tick,
            status: SunStatus::Missing,
            sun: None,
            samples: Vec::new(),
            seed_light: 0,
            collider_records: 0,
            footprint_tests: 0,
        };
        let Some(sun) = world.sun else {
            return light;
        };
        if !sun.radius.is_finite()
            || sun.radius <= 0.0
            || !sun.position.x.is_finite()
            || !sun.position.y.is_finite()
        {
            light.status = SunStatus::Invalid;
            return light;
        }
        light.sun = Some(sun.position);
        light.status = match light.sample(sun, world, poses, tissues, capacity, probe) {
            Ok(()) => SunStatus::Sampled,
            Err(LightingError::Capacity) => SunStatus::Capacity,
            Err(_) => SunStatus::InvalidGeometry,
        };
        light
    }

    fn sample(
        &mut self,
        sun: SunState,
        world: &SpacewarsState,
        poses: &BTreeMap<u64, Pose>,
        tissues: &[Tissue],
        capacity: usize,
        probe: Option<Vec2>,
    ) -> Result<(), LightingError> {
        if tissues.len() > capacity
            || capacity > PATCH_LIMIT * MAX_TISSUES
            || world.physics.world.collider_count() > MAX_LIGHT_COLLIDERS
            || world.physics.world.body_count() > MAX_LIGHT_COLLIDERS
        {
            return Err(LightingError::Capacity);
        }
        let disks: Vec<_> = tissues
            .iter()
            .filter_map(|t| {
                plant_light::footprint_at(poses[&t.id].position, 1.0, t, GRASS_NAMESPACE)
            })
            .collect();
        let geometry = world.physics.world.query_snapshot();
        let visibility = if capacity > MAX_TISSUES {
            geometry.terrain_lighting_visibility(&disks)?
        } else {
            geometry.lighting_visibility(&disks, &[])?
        };
        let mut samples = Vec::new();
        for receiver in tissues
            .iter()
            .filter(|t| matches!(t.role, Role::Shoot | Role::Moss) && t.health > 0)
        {
            let (ray, direction) = if receiver.role == Role::Moss {
                solar::receiver_ray(sun, poses[&receiver.id].position, 0., None)
            } else {
                disks
                    .iter()
                    .find(|d| d.id.1 == receiver.id)
                    .and_then(|disk| solar::sunlight_ray(sun, *disk))
            }
            .ok_or(LightingError::InvalidInput)?;
            let blocker = visibility.blocker(ray);
            samples.push(ShootLight {
                tissue: receiver.id,
                origin: ray.receiver.position,
                direction,
                endpoint: ray.endpoint.position,
                intensity: if blocker.is_none() {
                    FULL_SUN as u16
                } else {
                    0
                },
                blocker: blocker.map(|id| [id.0, id.1]),
            });
        }
        if let Some(point) = probe
            && let Some((ray, _)) = solar::receiver_ray(sun, point, 0., None)
            && visibility.blocker(ray).is_none()
        {
            self.seed_light = FULL_SUN as u16;
        }
        let work = visibility.counters();
        self.collider_records = work.collider_records;
        self.footprint_tests = work.footprint_tests;
        self.samples = samples;
        Ok(())
    }
}
