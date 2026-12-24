//! Bounded inelastic mixing of opposing automatic outfalls. Swept AABB sorting
//! and oriented-footprint tests join local slices, not whole distant streams. Rain,
//! splashes and already mixed jets are deliberately outside this first model.
use crate::{
    MAX_PARCELS, Parcel, SolidBox, WaterConfig,
    spill::{Section, Sheet, Spill, SpillRibbon, SpillSource},
};
use engine_core::Vec2;

mod geometry;
#[cfg(test)]
mod tests;

#[derive(Clone, Default)]
pub(crate) struct Stats {
    pub pairs: u64,
    pub volume: f64,
    pub checks: u64,
}

#[derive(Clone, Copy)]
struct Candidate {
    index: usize,
    outlet: usize,
    direction: Vec2,
    half_length: f32,
    half_width: f32,
    min: Vec2,
    max: Vec2,
}

#[derive(Clone, Copy)]
struct Contact {
    other: usize,
    time: f64,
    separation: f32,
    head_on: bool,
    retained: bool,
}

impl Contact {
    fn offer(self, best: &mut Option<Self>) {
        // For simultaneous contacts prefer the closest pair. Exact ties
        // keep the deterministic sweep order.
        if best.is_none_or(|old| (self.time, self.separation) < (old.time, old.separation)) {
            *best = Some(self);
        }
    }
}

/// The lowest swept bound can belong to a trailing slice. Find the first
/// contact of each slice before consuming either stream's leading edge.
/// Keep one choice per candidate even if every swept bound overlaps.
fn select_pairs(
    candidates: &[Candidate],
    partners: &mut Vec<Option<Contact>>,
    mut contact: impl FnMut(usize, usize) -> Option<Contact>,
) {
    partners.clear();
    partners.resize(candidates.len(), None);
    let neighbors = |i: usize| {
        (i + 1..candidates.len()).take_while(move |&j| candidates[j].min.y <= candidates[i].max.y)
    };
    for i in 0..candidates.len() {
        for j in neighbors(i) {
            if let Some(hit) = contact(i, j) {
                hit.offer(&mut partners[i]);
                Contact { other: i, ..hit }.offer(&mut partners[j]);
            }
        }
    }

    // For a head-on collision, both fronts fall together. Reserve their
    // mutual first contact before a thicker trailing slice can take one.
    // Oblique runoff still mixes from the bottom up. Reordering those
    // contacts changes how much water and momentum feed each splash.
    let mut remaining = false;
    for i in 0..partners.len() {
        if let Some(hit) = partners[i]
            && (!hit.head_on || partners[hit.other].is_none_or(|back| back.other != i))
        {
            partners[i] = None;
            remaining = true;
        }
    }
    if !remaining {
        return;
    }

    for i in 0..candidates.len() {
        if partners[i].is_some() {
            continue;
        }
        for j in neighbors(i) {
            if partners[j].is_none()
                && let Some(hit) = contact(i, j)
            {
                partners[i] = Some(hit);
                partners[j] = Some(Contact { other: i, ..hit });
                break;
            }
        }
    }
}

#[derive(Clone)]
struct Group {
    sheet: Option<Sheet>,
    deep: bool,
    outlets: [usize; 2],
    contact_min: Vec2,
    contact_max: Vec2,
    volume: f64,
    position: [f64; 2],
    momentum: [f64; 2],
    horizontal_energy: f64,
    durations: [f64; 2],
    upstream_first: [u64; 2],
    upstream_last: [u64; 2],
    upstream_count: [u64; 2],
    bounds: Option<[f64; 2]>,
}

impl Group {
    fn center(&self) -> Vec2 {
        Vec2::new(
            (self.position[0] / self.volume) as f32,
            (self.position[1] / self.volume) as f32,
        )
    }

    fn add(&mut self, parcel: Parcel, outlet: usize, emission_tick: u64, splash: bool) {
        self.volume += parcel.volume;
        self.position[0] += parcel.position.x as f64 * parcel.volume;
        self.position[1] += parcel.position.y as f64 * parcel.volume;
        self.momentum[0] += parcel.velocity.x as f64 * parcel.volume;
        self.momentum[1] += parcel.velocity.y as f64 * parcel.volume;
        if splash {
            self.horizontal_energy += f64::from(parcel.velocity.x).powi(2) * parcel.volume;
        }
        let side = usize::from(outlet == self.outlets[1]);
        self.durations[side] += parcel.duration;
        self.upstream_first[side] = self.upstream_first[side].min(emission_tick);
        self.upstream_last[side] = self.upstream_last[side].max(emission_tick);
        self.upstream_count[side] += 1;
    }

    fn contiguous(&self) -> bool {
        (0..2).all(|side| {
            self.upstream_last[side]
                .wrapping_sub(self.upstream_first[side])
                .wrapping_add(1)
                == self.upstream_count[side]
        })
    }
}

#[derive(Clone)]
pub(crate) struct Scratch {
    candidates: Vec<Candidate>,
    partners: Vec<Option<Contact>>,
    groups: Vec<Group>,
    ribbons: Vec<Option<SpillRibbon>>,
}

#[derive(Clone, Copy)]
pub(crate) enum Phase {
    InFlight,
    /// These slices already carry their half-frame birth advance, but have not
    /// been collected by another pool. Test the path from their emission too.
    Newborn {
        first: usize,
    },
}

impl Phase {
    fn start(self, mut p: Parcel, config: WaterConfig, dt: f64) -> Parcel {
        if matches!(self, Self::Newborn { .. }) {
            let half = dt as f32 * 0.5;
            p.position -= p.velocity * half
                + Vec2::new(0.0, (config.gravity * f64::from(half).powi(2) * 0.5) as f32);
            p.velocity.y += config.gravity as f32 * half;
        }
        p
    }
}

impl Scratch {
    pub fn new(capacity: usize) -> Self {
        Self {
            candidates: Vec::with_capacity(capacity),
            partners: Vec::with_capacity(capacity),
            groups: Vec::with_capacity(capacity / 2),
            ribbons: Vec::with_capacity(capacity),
        }
    }
}

fn normal(dir: Vec2) -> Vec2 {
    Vec2::new(-dir.y, dir.x)
}

fn footprint(index: usize, outlet: usize, p: Parcel, config: WaterConfig, dt: f64) -> Candidate {
    let velocity = p.velocity + Vec2::new(0.0, (-config.gravity * dt * 0.5) as f32);
    let speed = velocity.length().max(1e-6);
    let direction = velocity / speed;
    let half_length = (speed * p.duration as f32 * 0.5).max(0.001);
    let half_width = p.volume as f32 / (4.0 * half_length);
    let across = normal(direction);
    let extent = Vec2::new(
        direction.x.abs() * half_length + across.x.abs() * half_width,
        direction.y.abs() * half_length + across.y.abs() * half_width,
    );
    let end = p.position + velocity * dt as f32;
    Candidate {
        index,
        outlet,
        direction,
        half_length,
        half_width,
        min: Vec2::new(p.position.x.min(end.x), p.position.y.min(end.y)) - extent,
        max: Vec2::new(p.position.x.max(end.x), p.position.y.max(end.y)) + extent,
    }
}

fn swept_contact(a: Candidate, b: Candidate, pa: Parcel, pb: Parcel, dt: f64) -> Option<f64> {
    // Freeze orientations at mid-step; shared gravity cancels from relative
    // translation. Intersect the time intervals on all four separating axes.
    let separation = pb.position - pa.position;
    let relative = pb.velocity - pa.velocity;
    let mut enter = 0.0_f64;
    let mut exit = dt;
    for axis in [
        a.direction,
        normal(a.direction),
        b.direction,
        normal(b.direction),
    ] {
        let radius = a.half_length * a.direction.dot(axis).abs()
            + a.half_width * normal(a.direction).dot(axis).abs()
            + b.half_length * b.direction.dot(axis).abs()
            + b.half_width * normal(b.direction).dot(axis).abs();
        let distance = separation.dot(axis) as f64;
        let velocity = relative.dot(axis) as f64;
        if velocity.abs() < 1e-9 {
            if distance.abs() > radius as f64 {
                return None;
            }
        } else {
            let t0 = (-radius as f64 - distance) / velocity;
            let t1 = (radius as f64 - distance) / velocity;
            enter = enter.max(t0.min(t1));
            exit = exit.min(t0.max(t1));
            if enter > exit {
                return None;
            }
        }
    }
    Some(enter)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn step(
    parcels: &mut Vec<Parcel>,
    spills: &mut Vec<Option<Spill>>,
    scratch: &mut Scratch,
    stats: &mut Stats,
    splash: &mut crate::splash::State,
    solids: &[SolidBox],
    config: WaterConfig,
    dt: f64,
    tick: u64,
    phase: Phase,
) {
    scratch.candidates.clear();
    scratch.groups.clear();
    scratch.ribbons.clear();
    scratch.ribbons.resize(parcels.len(), None);
    let mut directions = 0_u8;
    let (first, sweep_dt) = match phase {
        Phase::InFlight => (0, dt),
        Phase::Newborn { first } => (first, dt * 0.5),
    };
    for (index, (&p, s)) in parcels.iter().zip(spills.iter()).enumerate().skip(first) {
        let Some(outlet) = s.and_then(|s| s.source.outlet_id()) else {
            continue;
        };
        if p.velocity.x.abs() <= 1e-5 {
            continue;
        }
        directions |= if p.velocity.x > 0.0 { 1 } else { 2 };
        let start = phase.start(p, config, dt);
        let mut candidate = footprint(index, outlet, start, config, sweep_dt);
        if let Some(spill) = s.filter(|s| s.tail.material_offset.is_some())
            && let Some(ribbon) = spill.ribbon(&p)
        {
            let ribbon = ribbon.translated(start.position - p.position);
            let travel = start.velocity * sweep_dt as f32
                + Vec2::new(0.0, (-0.5 * config.gravity * sweep_dt * sweep_dt) as f32);
            (candidate.min, candidate.max) = geometry::bounds(&ribbon, travel);
            scratch.ribbons[index] = Some(ribbon);
        }
        scratch.candidates.push(candidate);
    }
    if directions != 3 {
        return;
    }
    // Sorting indices/swept bounds avoids testing every airborne pair. Worst
    // dense overlap is still capped by MAX_PARCELS; each input is consumed once.
    scratch.candidates.sort_unstable_by(|a, b| {
        a.min
            .y
            .total_cmp(&b.min.y)
            .then(a.outlet.cmp(&b.outlet))
            .then(a.index.cmp(&b.index))
    });
    let candidates = &scratch.candidates;
    select_pairs(candidates, &mut scratch.partners, |i, j| {
        let a = candidates[i];
        let b = candidates[j];
        if a.outlet == b.outlet || a.min.x > b.max.x || b.min.x > a.max.x {
            return None;
        }
        let pa = parcels[a.index];
        let pb = parcels[b.index];
        let start_a = phase.start(pa, config, dt);
        let start_b = phase.start(pb, config, dt);
        let relative = start_b.velocity - start_a.velocity;
        if pa.velocity.x * pb.velocity.x >= 0.0 || pa.horizontal_bounds != pb.horizontal_bounds {
            return None;
        }
        let ribbons = scratch.ribbons[a.index]
            .as_ref()
            .zip(scratch.ribbons[b.index].as_ref());
        // Material faces advect at their instantaneous outlet speeds. Their
        // centers may still approach after the mean parcel centers cross.
        let dx = if ribbons.is_some() {
            let middle = |c: Candidate, p: Parcel| {
                (c.min.x + c.max.x - p.velocity.x * sweep_dt as f32) * 0.5
            };
            middle(b, start_b) - middle(a, start_a)
        } else {
            start_b.position.x - start_a.position.x
        };
        if dx * relative.x > 0.0 {
            return None;
        }
        stats.checks += 1;
        let time = match ribbons {
            Some((ra, rb)) => geometry::contact(ra, rb, relative, sweep_dt)?,
            None => swept_contact(a, b, start_a, start_b, sweep_dt)?,
        };
        // A later wall sweep cannot recover each source's side of a wall.
        if solids.iter().any(|solid| {
            solid.blocks_segment(pa.position, pb.position)
                || solid.blocks_segment(start_a.position, start_b.position)
        }) {
            return None;
        }
        Some(Contact {
            other: j,
            time,
            separation: dx.abs(),
            head_on: relative.y.abs() < 1e-9,
            retained: ribbons.is_some(),
        })
    });

    let mut consumed = [false; MAX_PARCELS];
    for (i, &a) in candidates.iter().enumerate() {
        if let Some(hit) = scratch.partners[i]
            && hit.other > i
        {
            let b = candidates[hit.other];
            let pa = parcels[a.index];
            let pb = parcels[b.index];
            let shape_time = hit.retained.then_some(match phase {
                Phase::InFlight => hit.time,
                Phase::Newborn { .. } => hit.time - sweep_dt,
            });
            consumed[a.index] = true;
            consumed[b.index] = true;
            let outlets = [a.outlet.min(b.outlet), a.outlet.max(b.outlet)];
            let contact_min = Vec2::new(a.min.x.max(b.min.x), a.min.y.max(b.min.y));
            let contact_max = Vec2::new(a.max.x.min(b.max.x), a.max.y.min(b.max.y));
            let pair_center = Vec2::new(
                ((pa.position.x as f64 * pa.volume + pb.position.x as f64 * pb.volume)
                    / (pa.volume + pb.volume)) as f32,
                ((pa.position.y as f64 * pa.volume + pb.position.y as f64 * pb.volume)
                    / (pa.volume + pb.volume)) as f32,
            );
            // Only a shared local contact patch may aggregate several slices.
            // Two remote intersections of the same outlets stay separate.
            let group = if let Some(i) = scratch.groups.iter().position(|g| {
                g.outlets == outlets
                    && g.bounds == pa.horizontal_bounds
                    && contact_min.x <= g.contact_max.x
                    && contact_max.x >= g.contact_min.x
                    && contact_min.y <= g.contact_max.y
                    && contact_max.y >= g.contact_min.y
                    // Several individually clear pairs must not aggregate
                    // around a corner into a center inside the same solid.
                    && !solids
                        .iter()
                        .any(|solid| solid.blocks_segment(g.center(), pair_center))
            }) {
                &mut scratch.groups[i]
            } else {
                scratch.groups.push(Group {
                    sheet: config.retain_spill_shapes.then(Sheet::new),
                    deep: false,
                    outlets,
                    contact_min,
                    contact_max,
                    volume: 0.0,
                    position: [0.0; 2],
                    momentum: [0.0; 2],
                    horizontal_energy: 0.0,
                    durations: [0.0; 2],
                    upstream_first: [u64::MAX; 2],
                    upstream_last: [0; 2],
                    upstream_count: [0; 2],
                    bounds: pa.horizontal_bounds,
                });
                scratch.groups.last_mut().unwrap()
            };
            // Intersect rather than expand: a chain of near neighbors cannot
            // turn a local patch into a distant whole-stream merge.
            group.contact_min = Vec2::new(
                group.contact_min.x.max(contact_min.x),
                group.contact_min.y.max(contact_min.y),
            );
            group.contact_max = Vec2::new(
                group.contact_max.x.min(contact_max.x),
                group.contact_max.y.min(contact_max.y),
            );
            group.deep |= a.half_width > 2.0 * (pa.volume as f32).sqrt()
                && b.half_width > 2.0 * (pb.volume as f32).sqrt();
            let pair_velocity = (pa.velocity * pa.volume as f32 + pb.velocity * pb.volume as f32)
                / (pa.volume + pb.volume) as f32;
            for (p, index) in [(pa, a.index), (pb, b.index)] {
                group.sheet = group.sheet.and_then(|mut sheet| {
                    let mut ribbon = spills[index]?.ribbon(&p)?;
                    if let Some(time) = shape_time {
                        // Resolve the material at contact, not at the start of
                        // the sweep. Relative motion before impact closes the
                        // gap; subtracting the mean keeps the parcel's COM.
                        ribbon = ribbon.translated((p.velocity - pair_velocity) * time as f32);
                    }
                    sheet.append(ribbon, p.volume)?;
                    Some(sheet)
                });
            }
            group.add(
                pa,
                a.outlet,
                spills[a.index].unwrap().tick,
                config.splash.is_some(),
            );
            group.add(
                pb,
                b.outlet,
                spills[b.index].unwrap().tick,
                config.splash.is_some(),
            );
            stats.pairs += 1;
            stats.volume += pa.volume + pb.volume;
        }
    }
    if scratch.groups.is_empty() {
        return;
    }
    let mut write = 0;
    for read in 0..parcels.len() {
        if !consumed[read] {
            parcels[write] = parcels[read];
            spills[write] = spills[read];
            write += 1;
        }
    }
    parcels.truncate(write);
    spills.truncate(write);
    let mut linked = [false; MAX_PARCELS];
    for (group_index, group) in scratch.groups.iter().enumerate() {
        // Several consecutive slices from one outlet represent several time
        // intervals, while simultaneous slices from two outlets do not.
        let duration = group.durations[0].max(group.durations[1]);
        let velocity = Vec2::new(
            (group.momentum[0] / group.volume) as f32,
            (group.momentum[1] / group.volume) as f32,
        );
        let position = group.center();
        let mut parcel = Parcel {
            position,
            velocity,
            volume: group.volume,
            duration,
            horizontal_bounds: group.bounds,
        };
        // Reserve all remaining mixed outputs before considering optional spray.
        let free = (config.max_parcels - config.reserved_release_parcels)
            .saturating_sub(parcels.len() + scratch.groups.len() - group_index);
        let split = config.splash.is_some()
            && splash.split(
                &mut parcel,
                crate::splash::Impact {
                    position,
                    normal: Vec2::ZERO,
                    speed: (group.horizontal_energy / group.volume - f64::from(velocity.x).powi(2))
                        .max(0.0)
                        .sqrt(),
                },
                free,
                config,
            );
        if split {
            parcels.push(parcel);
            spills.push(None);
            continue;
        }
        // Inelastic center-of-mass replacement preserves volume and momentum,
        // dissipating relative motion. In-flight water advances afterward;
        // newborn water already carries its half-frame advance. A predicted
        // contact may be resolved up to one sweep interval early.
        let source = SpillSource::Junction {
            outlets: group.outlets,
        };
        let mut tail = Section {
            position: position - velocity * (duration * 0.5) as f32,
            velocity,
            flow: group.volume / duration,
            material_offset: None,
        };
        let previous = spills
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                s.filter(|s| {
                    !linked[i]
                        && s.source == source
                        && group.contiguous()
                        && s.upstream_end.is_some_and(|end| {
                            (0..2)
                                .all(|side| end[side].wrapping_add(1) == group.upstream_first[side])
                        })
                })
                .map(|s| (i, s))
            })
            .filter(|(_, s)| {
                (s.tail.position - tail.position).length()
                    <= velocity.length() * duration as f32 * 4.0
            })
            .min_by(|(_, a), (_, b)| {
                (a.tail.position - tail.position)
                    .length_squared()
                    .total_cmp(&(b.tail.position - tail.position).length_squared())
            });
        let head = if let Some((i, previous)) = previous {
            linked[i] = true;
            // Unlike a fixed lip, the sampled collision center can jump from
            // one slice pair to the next. Space consecutive material faces by
            // throughput, not that sampling jitter. Both end widths still come
            // from flow/speed; the ribbon solver preserves this slice's area.
            let direction =
                (velocity.normalized() + previous.tail.velocity.normalized()).normalized();
            let half_width = |s: Section| s.flow / (2.0 * s.velocity.length().max(1e-6) as f64);
            let spacing = (group.volume / (half_width(tail) + half_width(previous.tail))) as f32;
            let across = normal(direction);
            let offset = (tail.position - previous.tail.position)
                .dot(across)
                .clamp(-spacing, spacing);
            tail.position = previous.tail.position - direction * spacing + across * offset;
            previous.tail
        } else {
            Section {
                position: position + velocity * (duration * 0.5) as f32,
                ..tail
            }
        };
        parcels.push(parcel);
        let mut spill = Spill {
            sheet: None,
            source,
            tick,
            upstream_end: group.contiguous().then_some(group.upstream_last),
            tail,
            head,
            breakup_age: 0.0,
        };
        if group.deep {
            spill.sheet = group.sheet.map(|s| s.anchored(position));
        }
        spills.push(Some(spill));
    }
}
