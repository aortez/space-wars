//! Multi-gravity ballistic droplets and compact droplet geometry reuse (#444/#1044).

use std::f64::consts::{PI, TAU};

use engine_core::Vec2;

use super::{
    MAX_PLANETARY_DROPLETS, PlanetPose, PlanetaryWaterConfig, PlanetaryWaterLedger,
    PlanetaryWaterWorld, PolarPlanet, nearest_planet_gravity, polar::radial_gravity,
    wrap_angle_delta,
};

pub(super) const DROPLET_EPSILON: f64 = 1e-12;
const GRID_BUCKETS: usize = 4096;
const MERGE_CELL_SIZE: f32 = 12.0;
const MAX_MERGE_DISTANCE: f32 = 12.0;
const MAX_MERGE_DISTANCE_SQ: f32 = MAX_MERGE_DISTANCE * MAX_MERGE_DISTANCE;
const NO_INDEX: u32 = u32::MAX;
const MAX_IMPACT_FACE_SPEED: f64 = 30.0;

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
    /// A raindrop before its first impact or merge. Splashes have no rain trail.
    pub from_cloud: bool,
    /// Remaining launch grace time (s) during which outward motion avoids
    /// immediate recapture by `source_planet`.
    pub launch_grace: f64,
}

/// Deterministic, zero-allocation spatial hash for bounded-cost nearby droplet
/// merging and fair per-planet compaction when capacity is saturated.
#[derive(Debug, Clone)]
pub(super) struct DropletSpatialGrid {
    heads: Vec<u32>,
    next: Vec<u32>,
    touched: Vec<usize>,
    source_counts: Vec<usize>,
    none_count: usize,
    dirty: bool,
}

impl DropletSpatialGrid {
    pub(super) fn new(planet_count: usize) -> Self {
        Self {
            heads: vec![NO_INDEX; GRID_BUCKETS],
            next: vec![NO_INDEX; MAX_PLANETARY_DROPLETS],
            touched: Vec::with_capacity(256),
            source_counts: vec![0; planet_count],
            none_count: 0,
            dirty: true,
        }
    }

    #[inline]
    pub(super) fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    #[inline]
    fn source_key(source_planet: Option<usize>) -> u16 {
        source_planet.map_or(u16::MAX, |idx| idx as u16)
    }

    #[inline]
    fn cell_coords(position: Vec2) -> (i32, i32) {
        (
            (position.x / MERGE_CELL_SIZE).floor() as i32,
            (position.y / MERGE_CELL_SIZE).floor() as i32,
        )
    }

    #[inline]
    fn bucket_index(cx: i32, cy: i32, source_key: u16) -> usize {
        let mut h = (cx as u32 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        h ^= (cy as u32 as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        h ^= (source_key as u64).wrapping_mul(0x94D0_49BB_1331_11EB);
        h ^= h >> 32;
        (h as usize) & (GRID_BUCKETS - 1)
    }

    fn ensure_built(&mut self, droplets: &[PlanetaryDroplet], planet_count: usize) {
        if !self.dirty {
            return;
        }
        for &bucket in &self.touched {
            self.heads[bucket] = NO_INDEX;
        }
        self.touched.clear();
        if self.next.len() < droplets.len() {
            self.next.resize(droplets.len(), NO_INDEX);
        }
        self.source_counts.resize(planet_count, 0);
        self.source_counts.fill(0);
        self.none_count = 0;

        for (idx, d) in droplets.iter().enumerate() {
            self.insert_entry(idx, d.position, d.source_planet);
        }
        self.dirty = false;
    }

    fn insert_entry(&mut self, idx: usize, position: Vec2, source_planet: Option<usize>) {
        if idx >= self.next.len() {
            self.next.resize(idx + 1, NO_INDEX);
        }
        let (cx, cy) = Self::cell_coords(position);
        let bucket = Self::bucket_index(cx, cy, Self::source_key(source_planet));
        if self.heads[bucket] == NO_INDEX {
            self.touched.push(bucket);
        }
        self.next[idx] = self.heads[bucket];
        self.heads[bucket] = idx as u32;
        match source_planet {
            Some(p) if p < self.source_counts.len() => self.source_counts[p] += 1,
            _ => self.none_count += 1,
        }
    }

    fn source_count(&self, source: Option<usize>) -> usize {
        match source {
            Some(p) => self.source_counts.get(p).copied().unwrap_or(0),
            None => self.none_count,
        }
    }

    fn find_nearby_compatible(
        &self,
        droplets: &[PlanetaryDroplet],
        position: Vec2,
        source_planet: Option<usize>,
        exclude: Option<usize>,
    ) -> Option<(usize, f32)> {
        let (cx, cy) = Self::cell_coords(position);
        let key = Self::source_key(source_planet);
        let mut best: Option<(usize, f32)> = None;

        for dy in -1..=1 {
            for dx in -1..=1 {
                let bucket = Self::bucket_index(cx + dx, cy + dy, key);
                let mut cur = self.heads[bucket];
                while cur != NO_INDEX {
                    let idx = cur as usize;
                    cur = self.next[idx];
                    if exclude == Some(idx) {
                        continue;
                    }
                    let existing = droplets[idx];
                    if existing.source_planet != source_planet {
                        continue;
                    }
                    let dist_sq = (existing.position - position).length_squared();
                    if dist_sq <= MAX_MERGE_DISTANCE_SQ {
                        let replace = match best {
                            None => true,
                            Some((best_idx, best_d)) => {
                                dist_sq < best_d || (dist_sq == best_d && idx < best_idx)
                            }
                        };
                        if replace {
                            best = Some((idx, dist_sq));
                        }
                    }
                }
            }
        }
        best
    }

    /// Finds a nearby compatible pair `(a, b)` with `a < b` belonging to a
    /// source holding strictly more droplets than `incoming_source` (or the
    /// largest source when `allow_same_source` is true) so compaction frees one
    /// slot fairly without cross-planet teleportation.
    fn find_compactable_pair(
        &self,
        droplets: &[PlanetaryDroplet],
        incoming_source: Option<usize>,
        allow_equal_or_smaller: bool,
    ) -> Option<(usize, usize)> {
        let incoming_count = self.source_count(incoming_source);
        // Rank candidate sources from highest count downward (deterministic tie-break).
        let mut candidates: Vec<(usize, Option<usize>)> = self
            .source_counts
            .iter()
            .enumerate()
            .filter_map(|(p, &count)| (count >= 2).then_some((count, Some(p))))
            .collect();
        if self.none_count >= 2 {
            candidates.push((self.none_count, None));
        }
        candidates.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

        for (count, source) in candidates {
            if !allow_equal_or_smaller && count <= incoming_count {
                break;
            }
            let mut best_pair: Option<(usize, usize, f32)> = None;
            let mut scanned = 0usize;
            for (idx, d) in droplets.iter().enumerate() {
                if d.source_planet != source {
                    continue;
                }
                scanned += 1;
                if let Some((other, dist_sq)) =
                    self.find_nearby_compatible(droplets, d.position, source, Some(idx))
                {
                    let (a, b) = if idx < other {
                        (idx, other)
                    } else {
                        (other, idx)
                    };
                    let replace = match best_pair {
                        None => true,
                        Some((ba, bb, bd)) => dist_sq < bd || (dist_sq == bd && (a, b) < (ba, bb)),
                    };
                    if replace {
                        best_pair = Some((a, b, dist_sq));
                        if dist_sq <= 1.0 {
                            break;
                        }
                    }
                }
                if best_pair.is_some() && scanned >= 48 {
                    break;
                }
            }
            if let Some((a, b, _)) = best_pair {
                return Some((a, b));
            }
        }
        None
    }
}

fn merge_into(target: &mut PlanetaryDroplet, incoming: PlanetaryDroplet) {
    let total = target.volume + incoming.volume;
    let w_old = (target.volume / total) as f32;
    let w_new = (incoming.volume / total) as f32;
    target.position = target.position * w_old + incoming.position * w_new;
    target.velocity = target.velocity * w_old + incoming.velocity * w_new;
    target.volume = total;
    target.from_cloud = false;
    target.launch_grace = target.launch_grace.min(incoming.launch_grace);
    if target.source_planet != incoming.source_planet {
        target.source_planet = None;
    }
}

/// Attempts to insert `incoming` either into a free slot, by merging into a
/// nearby same-source droplet, or by fairly compacting a nearby pair from an
/// over-quota source. Returns `false` (leaving `droplets` untouched) if no
/// physically local merge or compaction is available, allowing planet-backed
/// emitters to retain excess water locally instead of teleporting across space.
pub(super) fn push_local_or_fair(
    droplets: &mut Vec<PlanetaryDroplet>,
    grid: &mut DropletSpatialGrid,
    capacity: usize,
    planet_count: usize,
    incoming: PlanetaryDroplet,
    ledger: &mut PlanetaryWaterLedger,
) -> bool {
    if incoming.volume <= 0.0 || capacity == 0 {
        return false;
    }
    if droplets.len() < capacity {
        let idx = droplets.len();
        droplets.push(incoming);
        if !grid.dirty {
            grid.insert_entry(idx, incoming.position, incoming.source_planet);
        }
        return true;
    }

    grid.ensure_built(droplets, planet_count);

    // 1. Prefer merging into an already-nearby droplet from the same source.
    if let Some((idx, _)) =
        grid.find_nearby_compatible(droplets, incoming.position, incoming.source_planet, None)
    {
        merge_into(&mut droplets[idx], incoming);
        ledger.capacity_merged += 1;
        return true;
    }

    // 2. Otherwise free one slot fairly by compacting a nearby pair belonging
    //    to a source that holds more droplets (or any compactable nearby pair).
    if let Some((a, b)) = grid
        .find_compactable_pair(droplets, incoming.source_planet, false)
        .or_else(|| grid.find_compactable_pair(droplets, incoming.source_planet, true))
    {
        let merged_b = droplets[b];
        merge_into(&mut droplets[a], merged_b);
        droplets.swap_remove(b);
        droplets.push(incoming);
        grid.mark_dirty();
        ledger.capacity_merged += 1;
        return true;
    }

    false
}

/// Inserts a mandatory droplet (crust breach with no solid bed left, or direct
/// `spawn_droplet`). Uses local/fair insertion first; only if every existing
/// droplet is widely scattered at tiny capacity does it compact the closest
/// same-source pair (or merge with cleared attribution) so volume is strictly
/// conserved without ever fabricating inter-body transfers.
pub(super) fn push_mandatory(
    droplets: &mut Vec<PlanetaryDroplet>,
    grid: &mut DropletSpatialGrid,
    capacity: usize,
    planet_count: usize,
    incoming: PlanetaryDroplet,
    ledger: &mut PlanetaryWaterLedger,
) -> bool {
    if push_local_or_fair(droplets, grid, capacity, planet_count, incoming, ledger) {
        return true;
    }
    if incoming.volume <= 0.0 || capacity == 0 || droplets.is_empty() {
        return false;
    }

    // Fallback 1: compact the closest pair sharing the same source_planet.
    let mut same_source_pair: Option<(usize, usize, f32)> = None;
    for a in 0..droplets.len() {
        for b in (a + 1)..droplets.len() {
            if droplets[a].source_planet != droplets[b].source_planet {
                continue;
            }
            let d = (droplets[a].position - droplets[b].position).length_squared();
            if same_source_pair.is_none_or(|(_, _, best)| d < best) {
                same_source_pair = Some((a, b, d));
            }
        }
    }
    if let Some((a, b, _)) = same_source_pair {
        let merged_b = droplets[b];
        merge_into(&mut droplets[a], merged_b);
        droplets.swap_remove(b);
        droplets.push(incoming);
        grid.mark_dirty();
        ledger.capacity_merged += 1;
        return true;
    }

    // Fallback 2: merge into closest existing droplet and clear source_planet
    // if sources differ (prevents spurious inter-body transfer attribution).
    let mut best_idx = 0usize;
    let mut best_dist_sq = f32::INFINITY;
    for (idx, existing) in droplets.iter().enumerate() {
        let d = (existing.position - incoming.position).length_squared();
        if d < best_dist_sq {
            best_dist_sq = d;
            best_idx = idx;
        }
    }
    merge_into(&mut droplets[best_idx], incoming);
    grid.mark_dirty();
    ledger.capacity_merged += 1;
    true
}

fn builtin_gravity_at(planets: &[PolarPlanet], poses: &[PlanetPose], position: Vec2) -> Vec2 {
    let mut ax = 0.0_f64;
    let mut ay = 0.0_f64;
    for (planet, pose) in planets.iter().zip(poses.iter()) {
        let dx = f64::from(pose.center.x) - f64::from(position.x);
        let dy = f64::from(pose.center.y) - f64::from(position.y);
        let r = libm::hypot(dx, dy);
        if r <= 1e-6 {
            continue;
        }
        let g = radial_gravity(planet.reference_radius(), planet.surface_gravity(), r);
        ax += g * (dx / r);
        ay += g * (dy / r);
    }
    Vec2::new(ax as f32, ay as f32)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn step_droplets_builtin(
    planets: &mut [PolarPlanet],
    poses_start: &[PlanetPose],
    poses_end: &[PlanetPose],
    max_capture_radii: &[f64],
    droplets: &mut Vec<PlanetaryDroplet>,
    grid: &mut DropletSpatialGrid,
    spawn_scratch: &mut Vec<PlanetaryDroplet>,
    config: PlanetaryWaterConfig,
    dt: f64,
    ledger: &mut PlanetaryWaterLedger,
) {
    spawn_scratch.clear();
    let planet_count = planets.len();
    let mut i = 0;
    while i < droplets.len() {
        let mut d = droplets[i];
        let p0 = d.position;
        let v0 = d.velocity;
        let grace0 = d.launch_grace;
        let a0 = builtin_gravity_at(planets, poses_start, p0);
        let v_half = v0 + a0 * (0.5 * dt) as f32;
        let p1 = p0 + v_half * dt as f32;
        let a1 = builtin_gravity_at(planets, poses_end, p1);
        let v1 = v_half + a1 * (0.5 * dt) as f32;
        d.position = p1;
        d.velocity = v1;
        d.age += dt;
        d.launch_grace = (grace0 - dt).max(0.0);

        if let Some(hit) = find_earliest_capture(
            planets,
            poses_start,
            poses_end,
            max_capture_radii,
            p0,
            p1,
            v0,
            v1,
            d.source_planet,
            grace0,
            dt,
        ) {
            apply_capture(
                planets,
                poses_end,
                hit,
                d,
                config,
                droplets.len(),
                spawn_scratch,
                ledger,
            );
            droplets.swap_remove(i);
            grid.mark_dirty();
        } else {
            droplets[i] = d;
            i += 1;
        }
    }
    grid.mark_dirty();
    for spawned in spawn_scratch.drain(..) {
        let _ = push_mandatory(
            droplets,
            grid,
            config.max_droplets,
            planet_count,
            spawned,
            ledger,
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn step_droplets_with_gravity<F>(
    planets: &mut [PolarPlanet],
    poses_start: &[PlanetPose],
    poses_end: &[PlanetPose],
    max_capture_radii: &[f64],
    droplets: &mut Vec<PlanetaryDroplet>,
    grid: &mut DropletSpatialGrid,
    spawn_scratch: &mut Vec<PlanetaryDroplet>,
    config: PlanetaryWaterConfig,
    dt: f64,
    gravity_at: &mut F,
    ledger: &mut PlanetaryWaterLedger,
) where
    F: FnMut(Vec2) -> Vec2,
{
    spawn_scratch.clear();
    let planet_count = planets.len();
    let mut i = 0;
    while i < droplets.len() {
        let mut d = droplets[i];
        let p0 = d.position;
        let v0 = d.velocity;
        let grace0 = d.launch_grace;
        let a0 = sanitize_vec2(gravity_at(p0));
        let v_half = v0 + a0 * (0.5 * dt) as f32;
        let p1 = p0 + v_half * dt as f32;
        let a1 = sanitize_vec2(gravity_at(p1));
        let v1 = v_half + a1 * (0.5 * dt) as f32;
        d.position = p1;
        d.velocity = v1;
        d.age += dt;
        d.launch_grace = (grace0 - dt).max(0.0);

        if let Some(hit) = find_earliest_capture(
            planets,
            poses_start,
            poses_end,
            max_capture_radii,
            p0,
            p1,
            v0,
            v1,
            d.source_planet,
            grace0,
            dt,
        ) {
            apply_capture(
                planets,
                poses_end,
                hit,
                d,
                config,
                droplets.len(),
                spawn_scratch,
                ledger,
            );
            droplets.swap_remove(i);
            grid.mark_dirty();
        } else {
            droplets[i] = d;
            i += 1;
        }
    }
    grid.mark_dirty();
    for spawned in spawn_scratch.drain(..) {
        let _ = push_mandatory(
            droplets,
            grid,
            config.max_droplets,
            planet_count,
            spawned,
            ledger,
        );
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

#[derive(Debug, Clone, Copy)]
struct CaptureHit {
    planet_idx: usize,
    col: usize,
    t_hit: f64,
    local_angle: f64,
    capture_r: f64,
    radial_speed: f64,
    tang_speed: f64,
}

#[allow(clippy::too_many_arguments)]
fn find_earliest_capture(
    planets: &[PolarPlanet],
    poses_start: &[PlanetPose],
    poses_end: &[PlanetPose],
    max_capture_radii: &[f64],
    p0: Vec2,
    p1: Vec2,
    v0: Vec2,
    v1: Vec2,
    source_planet: Option<usize>,
    grace0: f64,
    dt: f64,
) -> Option<CaptureHit> {
    let mut best: Option<CaptureHit> = None;
    for planet_idx in 0..planets.len() {
        let best_t = best.map_or(1.0 + 1e-12, |hit| hit.t_hit);
        if let Some(candidate) = find_earliest_capture_on_planet(
            planet_idx,
            &planets[planet_idx],
            poses_start[planet_idx],
            poses_end[planet_idx],
            max_capture_radii[planet_idx],
            p0,
            p1,
            v0,
            v1,
            source_planet,
            grace0,
            dt,
            best_t,
        ) && best.is_none_or(|cur| candidate.t_hit < cur.t_hit)
        {
            best = Some(candidate);
        }
    }
    best
}

#[allow(clippy::too_many_arguments)]
fn find_earliest_capture_on_planet(
    planet_idx: usize,
    planet: &PolarPlanet,
    pose0: PlanetPose,
    pose1: PlanetPose,
    max_capture_r: f64,
    p0: Vec2,
    p1: Vec2,
    v0: Vec2,
    v1: Vec2,
    source_planet: Option<usize>,
    grace0: f64,
    dt: f64,
    t_limit: f64,
) -> Option<CaptureHit> {
    if max_capture_r <= 0.0 {
        return None;
    }

    // Relative world offset `q(t) = q0 + dq * t` is exact and linear over the
    // substep in f64 coordinates.
    let q0x = f64::from(p0.x) - f64::from(pose0.center.x);
    let q0y = f64::from(p0.y) - f64::from(pose0.center.y);
    let dqx = (f64::from(p1.x) - f64::from(p0.x))
        - (f64::from(pose1.center.x) - f64::from(pose0.center.x));
    let dqy = (f64::from(p1.y) - f64::from(p0.y))
        - (f64::from(pose1.center.y) - f64::from(pose0.center.y));

    let a = dqx * dqx + dqy * dqy;
    let b = 2.0 * (q0x * dqx + q0y * dqy);
    let c = q0x * q0x + q0y * q0y;

    let t_end_cap = t_limit.min(1.0);
    let t_closest = if a > 1e-18 {
        (-b / (2.0 * a)).clamp(0.0, t_end_cap)
    } else {
        0.0
    };
    let r_min_sq = (a * t_closest * t_closest + b * t_closest + c).max(0.0);
    if r_min_sq > (max_capture_r + 1e-6) * (max_capture_r + 1e-6) {
        return None;
    }

    let n = planet.columns();
    let dtheta = planet.dtheta();
    let dalpha = wrap_angle_delta(pose1.angle, pose0.angle);

    let local_angle_at = |t: f64| -> f64 {
        let qx = q0x + dqx * t;
        let qy = q0y + dqy * t;
        let world_angle = libm::atan2(qy, qx);
        (world_angle - (pose0.angle + dalpha * t)).rem_euclid(TAU)
    };

    // Split `[0, t_end_cap]` at `t_closest` so the world-angle sweep is
    // monotonic on each piece, preventing angle-wrap skips near the origin.
    let mut pieces = [(0.0, 0.0); 2];
    let piece_count = if t_closest > 1e-9 && t_closest < t_end_cap - 1e-9 {
        pieces[0] = (0.0, t_closest);
        pieces[1] = (t_closest, t_end_cap);
        2
    } else {
        pieces[0] = (0.0, t_end_cap);
        1
    };

    for &(seg_start, seg_end) in &pieces[..piece_count] {
        let seg_dt_frac = seg_end - seg_start;
        if seg_dt_frac <= 0.0 {
            continue;
        }
        let qax = q0x + dqx * seg_start;
        let qay = q0y + dqy * seg_start;
        let qbx = q0x + dqx * seg_end;
        let qby = q0y + dqy * seg_end;
        let world_sweep = if (qax * qax + qay * qay) < 1e-12 || (qbx * qbx + qby * qby) < 1e-12 {
            PI
        } else {
            wrap_angle_delta(libm::atan2(qby, qbx), libm::atan2(qay, qax)).abs()
        };
        let total_sweep = world_sweep + (dalpha * seg_dt_frac).abs();
        let sub_n = ((total_sweep / (0.5 * dtheta)).ceil() as usize).clamp(1, 256);

        for s in 0..sub_n {
            let ta = seg_start + seg_dt_frac * (s as f64 / sub_n as f64);
            let tb = seg_start + seg_dt_frac * ((s + 1) as f64 / sub_n as f64);
            if ta >= t_limit {
                return None;
            }
            let theta_a = local_angle_at(ta);
            let theta_b = local_angle_at(tb);
            let delta = wrap_angle_delta(theta_b, theta_a);

            if let Some(hit) = scan_angular_interval(
                planet_idx,
                planet,
                pose0,
                pose1,
                a,
                b,
                c,
                v0,
                v1,
                source_planet,
                grace0,
                dt,
                ta,
                tb,
                theta_a,
                delta,
                n,
                dtheta,
                &local_angle_at,
            ) {
                return Some(hit);
            }
        }
    }

    None
}

#[allow(clippy::too_many_arguments)]
fn scan_angular_interval<F>(
    planet_idx: usize,
    planet: &PolarPlanet,
    pose0: PlanetPose,
    pose1: PlanetPose,
    a: f64,
    b: f64,
    c: f64,
    v0: Vec2,
    v1: Vec2,
    source_planet: Option<usize>,
    grace0: f64,
    dt: f64,
    ta: f64,
    tb: f64,
    theta_a: f64,
    delta_theta: f64,
    n: usize,
    dtheta: f64,
    local_angle_at: &F,
) -> Option<CaptureHit>
where
    F: Fn(f64) -> f64,
{
    let mut cur_t = ta;
    let mut cur_theta = theta_a;
    let mut rem = delta_theta;
    let dir = if delta_theta >= 0.0 { 1.0 } else { -1.0 };

    for _ in 0..=n {
        let wrapped = cur_theta.rem_euclid(TAU);
        let col = if rem < -1e-15 && (wrapped / dtheta - (wrapped / dtheta).round()).abs() < 1e-12 {
            let boundary = ((wrapped / dtheta).round() as usize) % n;
            (boundary + n - 1) % n
        } else {
            planet.angle_to_column(wrapped)
        };

        let (t_hi, step_angle, finished) = if rem.abs() <= 1e-15 {
            (tb, 0.0, true)
        } else if rem > 0.0 {
            let next_boundary = (col + 1) as f64 * dtheta;
            let mut dist = next_boundary - wrapped;
            if dist <= 1e-14 {
                dist = dtheta;
            }
            if rem <= dist + 1e-14 {
                (tb, rem, true)
            } else {
                let frac = dist / rem;
                (cur_t + (tb - cur_t) * frac, dist, false)
            }
        } else {
            let prev_boundary = col as f64 * dtheta;
            let mut dist = wrapped - prev_boundary;
            if dist <= 1e-14 {
                dist = dtheta;
            }
            let abs_rem = -rem;
            if abs_rem <= dist + 1e-14 {
                (tb, abs_rem, true)
            } else {
                let frac = dist / abs_rem;
                (cur_t + (tb - cur_t) * frac, dist, false)
            }
        };

        if let Some(hit) = test_sector_interval(
            planet_idx,
            planet,
            pose0,
            pose1,
            col,
            a,
            b,
            c,
            cur_t,
            t_hi,
            v0,
            v1,
            source_planet,
            grace0,
            dt,
            local_angle_at,
        ) {
            return Some(hit);
        }

        if finished {
            break;
        }
        cur_t = t_hi;
        cur_theta = (cur_theta + dir * step_angle).rem_euclid(TAU);
        rem -= dir * step_angle;
    }

    None
}

#[allow(clippy::too_many_arguments)]
fn test_sector_interval<F>(
    planet_idx: usize,
    planet: &PolarPlanet,
    pose0: PlanetPose,
    pose1: PlanetPose,
    col: usize,
    a: f64,
    b: f64,
    c: f64,
    t_lo: f64,
    t_hi: f64,
    v0: Vec2,
    v1: Vec2,
    source_planet: Option<usize>,
    grace0: f64,
    dt: f64,
    local_angle_at: &F,
) -> Option<CaptureHit>
where
    F: Fn(f64) -> f64,
{
    let bed = planet.bed_radius[col];
    if bed <= 0.0 {
        return None;
    }
    let capture_r = planet.surface_radius_at(col).max(bed);
    let cap_sq = capture_r * capture_r;

    // Find the exact sub-interval `[enter, exit] ⊆ [t_lo, t_hi]` where
    // `r²(t) = a t² + b t + c <= cap_sq`.
    let r_lo_sq = a * t_lo * t_lo + b * t_lo + c;
    let r_hi_sq = a * t_hi * t_hi + b * t_hi + c;
    let (enter, exit) = if a > 1e-18 {
        let disc = b * b - 4.0 * a * (c - cap_sq);
        if disc < 0.0 {
            return None;
        }
        let sqrt_disc = disc.sqrt();
        let r1 = (-b - sqrt_disc) / (2.0 * a);
        let r2 = (-b + sqrt_disc) / (2.0 * a);
        let enter = r1.max(t_lo);
        let exit = r2.min(t_hi);
        if enter > exit + 1e-12 {
            return None;
        }
        (enter.clamp(t_lo, t_hi), exit.clamp(t_lo, t_hi))
    } else if b.abs() > 1e-18 {
        let root = (cap_sq - c) / b;
        if b < 0.0 {
            let enter = root.max(t_lo);
            if enter > t_hi {
                return None;
            }
            (enter, t_hi)
        } else {
            let exit = root.min(t_hi);
            if exit < t_lo {
                return None;
            }
            (t_lo, exit)
        }
    } else if r_lo_sq <= cap_sq || r_hi_sq <= cap_sq {
        (t_lo, t_hi)
    } else {
        return None;
    };

    // Test candidate capture times in chronological order: entry into the
    // sector/cap, plus grace expiry and exit if outward launch grace skipped
    // initial entry.
    let mut candidates = [enter, exit, exit];
    let mut count = 1usize;
    if source_planet == Some(planet_idx) && grace0 > 0.0 && dt > 0.0 {
        let t_grace = grace0 / dt;
        if t_grace > enter && t_grace <= exit {
            candidates[count] = t_grace;
            count += 1;
        }
        if exit > enter {
            candidates[count] = exit;
            count += 1;
        }
    }

    for &t_hit in &candidates[..count] {
        let pose_hit = pose0.lerp(pose1, t_hit);
        let local_angle = local_angle_at(t_hit);
        let r_hit = (a * t_hit * t_hit + b * t_hit + c).max(0.0).sqrt();
        let vel_hit = v0 + (v1 - v0) * t_hit as f32;
        let surf_vel = pose_hit.surface_velocity(r_hit.max(bed), local_angle);
        let rel_vel = vel_hit - surf_vel;
        let r_dir = pose_hit.radial_dir(local_angle);
        let t_dir = pose_hit.tangent_dir(local_angle);
        let radial_speed = f64::from(rel_vel.dot(r_dir));
        let tang_speed = f64::from(rel_vel.dot(t_dir));
        let grace_at_hit = (grace0 - t_hit * dt).max(0.0);
        if source_planet == Some(planet_idx) && grace_at_hit > 0.0 && radial_speed > 0.0 {
            continue;
        }
        return Some(CaptureHit {
            planet_idx,
            col,
            t_hit,
            local_angle,
            capture_r,
            radial_speed,
            tang_speed,
        });
    }

    None
}

#[allow(clippy::too_many_arguments)]
fn apply_capture(
    planets: &mut [PolarPlanet],
    poses_end: &[PlanetPose],
    hit: CaptureHit,
    droplet: PlanetaryDroplet,
    config: PlanetaryWaterConfig,
    current_droplets: usize,
    spawn_scratch: &mut Vec<PlanetaryDroplet>,
    ledger: &mut PlanetaryWaterLedger,
) {
    let planet = &mut planets[hit.planet_idx];
    let pose_end = poses_end[hit.planet_idx];
    let n = planet.columns();
    let col = hit.col;
    let old_vol = planet.volume[col];
    let mut deposited = droplet.volume;

    // Bounded, volume-conserving secondary splash on fast impacts into wet
    // water. Count the parent's slot that is being released immediately.
    let inward_speed = -hit.radial_speed;
    let occupied_after_parent = current_droplets.saturating_sub(1) + spawn_scratch.len();
    let free_slots = config.max_droplets.saturating_sub(occupied_after_parent);
    if inward_speed > config.splash_speed_threshold
        && old_vol > DROPLET_EPSILON
        && config.splash_fraction > 0.0
        && free_slots >= 2
    {
        let splash_total = (droplet.volume * config.splash_fraction).min(deposited * 0.5);
        let half_vol = 0.5 * splash_total;
        // Preserve sub-threshold secondary volume in `deposited` rather than
        // losing it to DROPLET_EPSILON filtering.
        if half_vol > DROPLET_EPSILON {
            deposited -= splash_total;
            let r_dir = pose_end.radial_dir(hit.local_angle);
            let t_dir = pose_end.tangent_dir(hit.local_angle);
            let surf_vel = pose_end.surface_velocity(hit.capture_r, hit.local_angle);
            let rebound = (inward_speed * 0.35).min(18.0);
            let spread = (inward_speed * 0.25).min(12.0);
            for sign in [-1.0_f64, 1.0_f64] {
                let launch_angle = hit.local_angle + sign * planet.dtheta() * 0.25;
                let launch_r = hit.capture_r + 0.25;
                let vel = surf_vel + r_dir * rebound as f32 + t_dir * (sign * spread) as f32;
                spawn_scratch.push(PlanetaryDroplet {
                    position: pose_end.world_point(launch_r, launch_angle),
                    velocity: vel,
                    volume: half_vol,
                    age: 0.0,
                    source_planet: Some(hit.planet_idx),
                    from_cloud: false,
                    launch_grace: 0.08,
                });
            }
        }
    }

    planet.volume[col] += deposited;

    // Conserve tangential momentum by mass-weighted mixing with existing flow,
    // then add the symmetric outward radial splash ripple bounded to safe speed.
    let tang_speed = hit.tang_speed;
    let mix = (deposited / (old_vol + deposited).max(DROPLET_EPSILON)).clamp(0.0, 1.0);
    let right_face = (col + 1) % n;
    let left_col = (col + n - 1) % n;
    let ripple = (inward_speed.max(0.0) * 0.15 * mix).min(8.0);
    if planet.bed_radius[left_col] > 0.0 {
        let mixed = planet.velocity[col] + (tang_speed - planet.velocity[col]) * mix;
        planet.velocity[col] =
            (mixed - ripple).clamp(-MAX_IMPACT_FACE_SPEED, MAX_IMPACT_FACE_SPEED);
    }
    if planet.bed_radius[right_face] > 0.0 {
        let mixed = planet.velocity[right_face] + (tang_speed - planet.velocity[right_face]) * mix;
        planet.velocity[right_face] =
            (mixed + ripple).clamp(-MAX_IMPACT_FACE_SPEED, MAX_IMPACT_FACE_SPEED);
    }

    ledger.droplets_landed += 1;
    if droplet
        .source_planet
        .is_some_and(|source| source != hit.planet_idx)
    {
        ledger.inter_body_transfers += 1;
    }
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
