//! The match's one drag pass. Registrations last one step. Only reusable
//! collider geometry survives the next reconciliation of the same body.

use crate::{SpacewarsState, integrity::HealthMap, physics, surface_sortie::SurfacePilot};
use engine_rapier::world::{
    BodyId, BodyKind, PhysicsId,
    drag::{DragGeometry, DragModel, DragTimings},
};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

/// Last advancing step. Time is included in the world's workload time.
/// Speeds and impulses refer only to bodies sampling nonzero air density.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DragDiagnostics {
    pub candidates: usize,
    pub in_air: usize,
    pub affected: usize,
    pub rejected: usize,
    pub peak_density: f32,
    pub peak_relative_speed: f32,
    /// Sum of impulse magnitudes in tonne meters per second.
    pub total_impulse: f64,
    pub elapsed: Duration,
    pub stages: Option<DragTimings>,
}

#[derive(Debug, Default)]
struct Participant {
    geometry: DragGeometry,
    seen: bool,
}

#[derive(Debug, Default)]
pub(crate) struct DragCache(BTreeMap<BodyId, Participant>);

// A replay needs only the profiles and solver state. In particular, a
// forecast clone needn't copy the detailed silhouettes of every dirt clump.
impl Clone for DragCache {
    fn clone(&self) -> Self {
        Self::default()
    }
}

pub(crate) fn apply_drag(
    state: &mut SpacewarsState,
    pilots: &[SurfacePilot],
    dt: f32,
) -> DragDiagnostics {
    let mut stats = DragDiagnostics::default();
    if state.atmospheres.is_empty() {
        return stats;
    }
    let start = Instant::now();
    stats.stages = super::profiling::enabled().then(DragTimings::default);
    let Ok(field) = state.atmosphere_field(dt) else {
        stats.rejected = 1;
        stats.elapsed = start.elapsed();
        return stats;
    };
    let cache = &mut state.drag_cache.0;
    if field.layers().is_empty() {
        cache.clear();
        stats.elapsed = start.elapsed();
        return stats;
    }
    let physics = &mut state.physics;
    let world = &mut physics.world;
    let mut apply = |id: BodyId, thickness: f32| {
        if world.body_kind(id) != Some(BodyKind::Dynamic) {
            return;
        }
        let participant = cache.entry(id).or_default();
        if std::mem::replace(&mut participant.seen, true) {
            // A second registration is a lifecycle error, never another kick.
            stats.rejected += 1;
            return;
        }
        stats.candidates += 1;
        let model = DragModel {
            thickness,
            ..Default::default()
        };
        let Ok(report) = world.apply_air_drag_profiled(
            id,
            &mut participant.geometry,
            model,
            dt,
            |point| field.sample(point).ok().map(|sample| sample.air),
            stats.stages.as_mut(),
        ) else {
            stats.rejected += 1;
            return;
        };
        if report.air.density > 0.0 {
            stats.in_air += 1;
            stats.peak_density = stats.peak_density.max(report.air.density);
            stats.peak_relative_speed = stats.peak_relative_speed.max(report.relative_speed);
            if report.impulse != engine_core::Vec2::ZERO {
                stats.affected += 1;
                let x = f64::from(report.impulse.x);
                let y = f64::from(report.impulse.y);
                stats.total_impulse += (x * x + y * y).sqrt();
            }
        }
    };

    // Some labs retain a second ship slot without a physical craft. A
    // vehicle stays exposed when its occupant steps out or boards a tank.
    for (index, ship) in state.ships.iter().enumerate() {
        let id = physics::primary_body(physics::ship_entity(index));
        if !ship.dead {
            apply(id, ship.health_map().section.thickness);
        }
    }
    for body in pilots.iter().filter_map(SurfacePilot::body) {
        apply(body.body(), HealthMap::pilot().section.thickness);
    }
    for body in physics.tanks.bodies() {
        apply(body, HealthMap::tank_armor().section.thickness);
    }
    for base in physics.bases.live.values() {
        apply(base.id.body(), HealthMap::base_frame().section.thickness);
    }
    for item in state.debris.iter().filter(|d| !d.dead && d.physics_id != 0) {
        let id = physics::primary_body(PhysicsId::new(item.physics_id));
        apply(id, item.health_map().section.thickness);
    }

    // Detached terrain is a unit-depth section. A packed grain or fragment
    // has one silhouette irrespective of how many cells or chunks it holds.
    let depth = DragModel::default().thickness;
    for fragment in state.terrain.fragments.values() {
        apply(fragment.assembly.body(), depth);
    }
    if let Some(pool) = &state.terrain.loose {
        for grain in pool.iter() {
            apply(grain.body(), depth);
        }
    }
    for wood in state.terrain.wood.values() {
        apply(wood.body, depth);
    }
    for body in state.terrain.evergreens.all_branch_bodies() {
        apply(body, depth);
    }

    cache.retain(|_, participant| std::mem::take(&mut participant.seen));
    stats.elapsed = start.elapsed();
    stats
}
