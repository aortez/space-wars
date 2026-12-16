//! Multi-gravity ballistic droplets and compact droplet geometry reuse (#444/#1044).

use engine_core::Vec2;

use super::{
    PlanetaryWaterConfig, PlanetaryWaterLedger, PlanetaryWaterWorld, PolarPlanet,
    nearest_planet_gravity, polar::radial_gravity,
};

const DROPLET_EPSILON: f64 = 1e-12;

/// A compact ballistic liquid droplet moving in world space under multi-body
/// gravity until captured by any planet's polar surface.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlanetaryDroplet {
    pub position: Vec2,
    pub velocity: Vec2,
    /// Unit-depth liquid volume (m²).
    pub volume: f64,
    /// Elapsed flight time in seconds.
    pub age: f64,
    /// Planet index that launched this droplet, if any.
    pub source_planet: Option<usize>,
    /// Remaining launch grace time (s) during which outward motion avoids
    /// immediate recapture by `source_planet`.
    pub launch_grace: f64,
}

pub(super) fn push_bounded(
    droplets: &mut Vec<PlanetaryDroplet>,
    capacity: usize,
    incoming: PlanetaryDroplet,
    ledger: &mut PlanetaryWaterLedger,
) {
    if incoming.volume <= DROPLET_EPSILON || capacity == 0 {
        return;
    }
    if droplets.len() < capacity {
        droplets.push(incoming);
        return;
    }
    // Capacity full: conservatively merge into the nearest existing droplet so
    // total liquid volume is never lost.
    let mut best_idx = 0usize;
    let mut best_dist_sq = f32::INFINITY;
    for (idx, existing) in droplets.iter().enumerate() {
        let d = (existing.position - incoming.position).length_squared();
        if d < best_dist_sq {
            best_dist_sq = d;
            best_idx = idx;
        }
    }
    let target = &mut droplets[best_idx];
    let total = target.volume + incoming.volume;
    let w_old = (target.volume / total) as f32;
    let w_new = (incoming.volume / total) as f32;
    target.position = target.position * w_old + incoming.position * w_new;
    target.velocity = target.velocity * w_old + incoming.velocity * w_new;
    target.volume = total;
    target.launch_grace = target.launch_grace.min(incoming.launch_grace);
    ledger.capacity_merged += 1;
}

fn builtin_gravity_at(planets: &[PolarPlanet], position: Vec2) -> Vec2 {
    let mut ax = 0.0_f64;
    let mut ay = 0.0_f64;
    for planet in planets {
        let dx = f64::from(planet.pose().center.x) - f64::from(position.x);
        let dy = f64::from(planet.pose().center.y) - f64::from(position.y);
        let r = dx.hypot(dy);
        if r <= 1e-6 {
            continue;
        }
        let g = radial_gravity(planet.reference_radius(), planet.surface_gravity(), r);
        ax += g * (dx / r);
        ay += g * (dy / r);
    }
    Vec2::new(ax as f32, ay as f32)
}

pub(super) fn step_droplets_builtin(
    planets: &mut [PolarPlanet],
    droplets: &mut Vec<PlanetaryDroplet>,
    spawn_scratch: &mut Vec<PlanetaryDroplet>,
    config: PlanetaryWaterConfig,
    dt: f64,
    ledger: &mut PlanetaryWaterLedger,
) {
    spawn_scratch.clear();
    let mut i = 0;
    while i < droplets.len() {
        let mut d = droplets[i];
        let p0 = d.position;
        let a0 = builtin_gravity_at(planets, p0);
        let v_half = d.velocity + a0 * (0.5 * dt) as f32;
        let p1 = p0 + v_half * dt as f32;
        let a1 = builtin_gravity_at(planets, p1);
        let v1 = v_half + a1 * (0.5 * dt) as f32;
        d.position = p1;
        d.velocity = v1;
        d.age += dt;
        d.launch_grace = (d.launch_grace - dt).max(0.0);

        if try_capture_droplet(
            planets,
            d,
            p0,
            config,
            droplets.len(),
            spawn_scratch,
            ledger,
        ) {
            droplets.swap_remove(i);
        } else {
            droplets[i] = d;
            i += 1;
        }
    }
    for spawned in spawn_scratch.drain(..) {
        push_bounded(droplets, config.max_droplets, spawned, ledger);
    }
}

pub(super) fn step_droplets_with_gravity<F>(
    planets: &mut [PolarPlanet],
    droplets: &mut Vec<PlanetaryDroplet>,
    spawn_scratch: &mut Vec<PlanetaryDroplet>,
    config: PlanetaryWaterConfig,
    dt: f64,
    gravity_at: &mut F,
    ledger: &mut PlanetaryWaterLedger,
) where
    F: FnMut(Vec2) -> Vec2,
{
    spawn_scratch.clear();
    let mut i = 0;
    while i < droplets.len() {
        let mut d = droplets[i];
        let p0 = d.position;
        let a0 = sanitize_vec2(gravity_at(p0));
        let v_half = d.velocity + a0 * (0.5 * dt) as f32;
        let p1 = p0 + v_half * dt as f32;
        let a1 = sanitize_vec2(gravity_at(p1));
        let v1 = v_half + a1 * (0.5 * dt) as f32;
        d.position = p1;
        d.velocity = v1;
        d.age += dt;
        d.launch_grace = (d.launch_grace - dt).max(0.0);

        if try_capture_droplet(
            planets,
            d,
            p0,
            config,
            droplets.len(),
            spawn_scratch,
            ledger,
        ) {
            droplets.swap_remove(i);
        } else {
            droplets[i] = d;
            i += 1;
        }
    }
    for spawned in spawn_scratch.drain(..) {
        push_bounded(droplets, config.max_droplets, spawned, ledger);
    }
}

#[inline]
fn sanitize_vec2(v: Vec2) -> Vec2 {
    if v.x.is_finite() && v.y.is_finite() {
        v
    } else {
        Vec2::ZERO
    }
}

fn try_capture_droplet(
    planets: &mut [PolarPlanet],
    droplet: PlanetaryDroplet,
    prev_pos: Vec2,
    config: PlanetaryWaterConfig,
    current_droplets: usize,
    spawn_scratch: &mut Vec<PlanetaryDroplet>,
    ledger: &mut PlanetaryWaterLedger,
) -> bool {
    let mid_pos = (prev_pos + droplet.position) * 0.5;
    for (planet_idx, planet) in planets.iter_mut().enumerate() {
        // Test midpoint first (prevents fast-droplet tunneling) then endpoint.
        let hit = [mid_pos, droplet.position].into_iter().find_map(|sample| {
            let (r, local_angle) = planet.pose.world_to_local_polar(sample);
            let col = planet.angle_to_column(local_angle);
            let bed = planet.bed_radius[col];
            if bed <= 0.0 {
                return None;
            }
            let surf = planet.surface_radius_at(col);
            let capture_r = surf.max(bed);
            if r > capture_r {
                return None;
            }
            let surf_vel = planet.pose.surface_velocity(capture_r, local_angle);
            let rel_vel = droplet.velocity - surf_vel;
            let r_dir = planet.pose.radial_dir(local_angle);
            let radial_speed = f64::from(rel_vel.dot(r_dir));
            if droplet.source_planet == Some(planet_idx)
                && droplet.launch_grace > 0.0
                && radial_speed > 0.0
            {
                return None;
            }
            Some((col, local_angle, capture_r, rel_vel, radial_speed))
        });

        let Some((col, local_angle, capture_r, rel_vel, radial_speed)) = hit else {
            continue;
        };

        let n = planet.columns();
        let old_vol = planet.volume[col];
        let mut deposited = droplet.volume;

        // Bounded, volume-conserving secondary splash on fast impacts into wet water.
        let inward_speed = -radial_speed;
        let free_slots = config
            .max_droplets
            .saturating_sub(current_droplets + spawn_scratch.len());
        if inward_speed > config.splash_speed_threshold
            && old_vol > DROPLET_EPSILON
            && config.splash_fraction > 0.0
            && free_slots >= 2
        {
            let splash_total = (droplet.volume * config.splash_fraction).min(deposited * 0.5);
            if splash_total > DROPLET_EPSILON {
                deposited -= splash_total;
                let half_vol = 0.5 * splash_total;
                let r_dir = planet.pose.radial_dir(local_angle);
                let t_dir = planet.pose.tangent_dir(local_angle);
                let surf_vel = planet.pose.surface_velocity(capture_r, local_angle);
                let rebound = (inward_speed * 0.35).min(18.0);
                let spread = (inward_speed * 0.25).min(12.0);
                for sign in [-1.0_f64, 1.0_f64] {
                    let launch_angle = local_angle + sign * planet.dtheta() * 0.25;
                    let launch_r = capture_r + 0.25;
                    let vel = surf_vel + r_dir * rebound as f32 + t_dir * (sign * spread) as f32;
                    spawn_scratch.push(PlanetaryDroplet {
                        position: planet.pose.world_point(launch_r, launch_angle),
                        velocity: vel,
                        volume: half_vol,
                        age: 0.0,
                        source_planet: Some(planet_idx),
                        launch_grace: 0.08,
                    });
                }
            }
        }

        planet.volume[col] += deposited;

        // Transfer tangential momentum and radial splash ripple into adjacent faces.
        let t_dir = planet.pose.tangent_dir(local_angle);
        let tang_speed = f64::from(rel_vel.dot(t_dir));
        let mix = (deposited / (old_vol + deposited).max(DROPLET_EPSILON)).clamp(0.0, 1.0);
        let right_face = (col + 1) % n;
        let ripple = (inward_speed.max(0.0) * 0.15 * mix).min(8.0);
        planet.velocity[col] += (tang_speed * mix - ripple).clamp(-15.0, 15.0);
        planet.velocity[right_face] += (tang_speed * mix + ripple).clamp(-15.0, 15.0);

        ledger.droplets_landed += 1;
        if droplet
            .source_planet
            .is_some_and(|source| source != planet_idx)
        {
            ledger.inter_body_transfers += 1;
        }
        return true;
    }
    false
}

pub(super) fn write_shapes(world: &PlanetaryWaterWorld, out: &mut Vec<crate::DropletShape>) {
    out.clear();
    out.reserve(world.droplets.len());
    for droplet in &world.droplets {
        let (gravity, frame_vel) = nearest_planet_gravity(&world.planets, droplet.position);
        let parcel = crate::Parcel {
            position: droplet.position,
            velocity: droplet.velocity - frame_vel,
            volume: droplet.volume,
            duration: 0.0,
            horizontal_bounds: None,
        };
        out.push(crate::DropletShape::from_parcel(
            parcel,
            gravity,
            world.config.max_drop_aspect,
        ));
    }
}
