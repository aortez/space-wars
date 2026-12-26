//! Sunlight and corona heat from the same Spacewars sun.
use super::*;
use engine_core::lighting::{EmissionPoint, LightId, LightRay, Receiver};
use engine_rapier::world::{OpaqueFootprint, light_collider_id};

/// Finite, surface-to-surface direct light. The shared visibility service
/// trims only the two named surfaces, so adjacent terrain still blocks.
pub(super) fn sunlight_ray(sun: SunState, disk: OpaqueFootprint) -> Option<(LightRay, Vec2)> {
    receiver_ray(sun, disk.center, disk.radius, Some(disk.id))
}

/// Thin moss receives light at a point and casts no shadow of its own.
pub(super) fn receiver_ray(
    sun: SunState,
    center: Vec2,
    radius: f32,
    surface: Option<LightId>,
) -> Option<(LightRay, Vec2)> {
    let offset = sun.position - center;
    let distance = offset.length();
    if !distance.is_finite() || distance <= radius + sun.radius {
        return None;
    }
    let direction = offset / distance;
    Some((
        LightRay {
            receiver: Receiver {
                position: center + direction * radius,
                surface,
            },
            endpoint: EmissionPoint {
                position: sun.position - direction * sun.radius,
                surface: Some(light_collider_id(physics::sun_collider())),
            },
        },
        direction,
    ))
}

pub(super) const CORONA_WIDTH: f32 = 24.0;
const MAX_DAMAGE_FRACTION_PER_SECOND: f32 = 0.20;

/// Read-only geometry for flight planning; it grants no surface permissions.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct SolarHazard {
    pub position: Vec2,
    pub radius: f32,
    pub heat_radius: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct SolarExposure {
    /// Linear falloff across the corona at the exposed actor.
    pub intensity: f32,
    pub damage_percent_per_second: f32,
}

pub(super) fn intensity_at(sun: SunState, position: Vec2) -> f32 {
    (1.0 - (position.distance_to(sun.position) - sun.radius) / CORONA_WIDTH).clamp(0.0, 1.0)
}

fn exposure(sun: SunState, ship: &ShipState) -> SolarExposure {
    let intensity = if !ship.dead && ship.form == ShipForm::Ship {
        intensity_at(sun, ship.position + physics::ship_pivot(ship.form))
    } else {
        0.0
    };
    SolarExposure {
        intensity,
        damage_percent_per_second: intensity * MAX_DAMAGE_FRACTION_PER_SECOND * 100.0,
    }
}

impl SurfaceSortieState {
    pub fn solar_hazard(&self) -> Option<SolarHazard> {
        let sun = self.world.sun?;
        Some(SolarHazard {
            position: sun.position,
            radius: sun.radius,
            heat_radius: sun.radius
                + if self.combat_enabled() {
                    CORONA_WIDTH
                } else {
                    0.0
                },
        })
    }

    pub fn solar_exposure(&self, player: usize) -> Option<SolarExposure> {
        let pilot = self.pilots.get(player)?;
        pilot.combat.as_ref()?;
        let sun = self.world.sun?;
        let ship = &self.world.ships[pilot.vehicle.0];
        let (position, scale) = match pilot.occupancy {
            // The parked ship is still heated independently. Its heat isn't
            // the tank crew's, and the tank has no solar wear rule.
            Occupancy::Tank(id) => (self.tank_chassis(id)?.position, 0.0),
            Occupancy::OnFoot(_) if pilot.vitals.is_some() => (
                self.spaceling_snapshot(player)?.motion.position,
                match_rules::ON_FOOT_EXPOSURE,
            ),
            Occupancy::Ship if pilot.vitals.is_some() && ship.form == ShipForm::EscapePod => {
                (ship.position + POD_PIVOT, match_rules::POD_EXPOSURE)
            }
            _ => return Some(exposure(sun, ship)),
        };
        let intensity = intensity_at(sun, position);
        Some(SolarExposure {
            intensity,
            damage_percent_per_second: intensity * MAX_DAMAGE_FRACTION_PER_SECOND * 100.0 * scale,
        })
    }
}

pub(crate) fn apply_damage(world: &mut SpacewarsState, pilots: &mut [SurfacePilot], dt: f32) {
    let Some(sun) = world.sun else { return };
    for pilot in pilots {
        if pilot.combat.is_none() {
            continue;
        }
        let ship = &mut world.ships[pilot.vehicle.0];
        let heat = exposure(sun, ship);
        let damage = ship.life_max * heat.damage_percent_per_second * 0.01 * dt;
        if damage > 0.0 {
            // Heat changes health only. The normal shared death path produces
            // wreckage and a pod, or preserves an already external spaceling.
            ship.translate_life_with_impulse(-damage, Vec2::ZERO);
            if pilot.tracks_ship_damage() {
                pilot.damage.last_solar_damage_tick = Some(world.tick + 1);
            }
        }
    }
}
