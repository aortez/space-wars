//! One small shoal in the deepest suitable pool on each wet planet.
//! Fish swim in the completed polar grid and never write to the water solver.
use crate::{PLANET_LAYER, atmosphere::Storm, surface_sortie::SurfaceSortieState};
use engine_common::{RenderFrame, RenderPoint, RenderPolygon, RenderPrimitive, RenderRect};
use engine_core::{
    Vec2,
    fish::{
        Behavior, Instinct, Neighbors, Species, SwimPose, Visitors, native_polygons, watch_school,
    },
};
use engine_water::planetary::PolarPlanet;
use std::f64::consts::{PI, TAU};

const COUNT: usize = 6;
const SPACING: f32 = 1.2;
// Model length 9.7 units. The longest fish is 80 cm from nose to tail.
// Allow for the swept tail and up to 25 degrees of pitch on a curved bed.
const SCALE: f32 = 0.082;
const HALF_SPAN: f64 = 0.52;
const RADIAL_MARGIN: f64 = 0.44;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Fish {
    angle: f64,
    radius: f64,
    // Positive x goes counterclockwise, positive y goes away from the bed.
    velocity: Vec2,
    pose: SwimPose,
    instinct: Instinct,
    visitors: Visitors,
    phase: f32,
}

#[derive(Clone, Debug)]
pub(super) struct School {
    pub(super) water_index: usize,
    pub(super) planet: usize,
    fish: [Option<Fish>; COUNT],
    heading: f32,
    turn_in: f32,
    turned_at: f32,
    elapsed: f32,
}

/// Read-only world positions for inspecting a school from a moving camera.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LakeFish {
    pub planet: usize,
    pub position: Vec2,
    pub depth: f32,
    pub clearance: f32,
    pub behavior: Behavior,
}

impl SurfaceSortieState {
    /// Seed once at match creation. An emptied lake stays empty on refilling.
    pub fn enable_lake_wildlife(&mut self) {
        let Some(water) = &mut self.world.planetary_water else {
            return;
        };
        water.schools.get_or_insert_with(|| {
            water
                .slots
                .iter()
                .filter_map(|slot| {
                    School::new(
                        &water.world.planets()[slot.water_index],
                        slot.planet_index,
                        slot.water_index,
                    )
                })
                .collect()
        });
    }

    pub fn wildlife_enabled(&self) -> bool {
        self.world
            .planetary_water
            .as_ref()
            .is_some_and(|w| w.schools.is_some())
    }

    pub(crate) fn watch_lake_fish(&self, center: Vec2, angle: f32) -> Option<Vec2> {
        let water = self.world.planetary_water.as_ref()?;
        let offsets = water.schools.as_ref()?.iter().flat_map(|school| {
            let lake = &water.world.planets()[school.water_index];
            let (_, swimmer) = lake.pose().world_to_local_polar(center);
            school.fish.iter().flatten().filter_map(move |f| {
                let offset = lake.pose().world_point(f.radius, f.angle) - center;
                (offset.length() <= Visitors::RANGE * SPACING && connected(lake, swimmer, f.angle))
                    .then_some(offset)
            })
        });
        watch_school(offsets, angle)
    }

    pub fn lake_fish(&self) -> impl Iterator<Item = LakeFish> + '_ {
        self.world.planetary_water.iter().flat_map(|water| {
            water.schools.iter().flatten().flat_map(|school| {
                let lake = &water.world.planets()[school.water_index];
                school.fish.iter().flatten().map(move |f| {
                    let col = lake.angle_to_column(f.angle);
                    LakeFish {
                        planet: school.planet,
                        behavior: f.instinct.behavior(),
                        position: lake.pose().world_point(f.radius, f.angle),
                        depth: (lake.surface_radius_at(col) - f.radius) as f32,
                        clearance: (f.radius - lake.bed_radii()[col]) as f32,
                    }
                })
            })
        })
    }
}

#[derive(Clone, Copy)]
struct Lane {
    bottom: f64,
    top: f64,
}

impl Lane {
    fn room(self) -> f64 {
        self.top - self.bottom
    }
}

// Intersect the water columns under the entire fish, even across angle zero.
// Displaced hull volume, airborne drops and damp soil cannot host a fish.
fn lane(lake: &PolarPlanet, angle: f64) -> Option<Lane> {
    let center = lake.angle_to_column(angle);
    let span = HALF_SPAN / lake.bed_radii()[center].max(1.);
    let mut bottom = 0_f64;
    let mut top = f64::INFINITY;
    let mut col = lake.angle_to_column(angle - span);
    let end = lake.angle_to_column(angle + span);
    loop {
        if lake.volumes()[col] <= 0. {
            return None;
        }
        bottom = bottom.max(lake.bed_radii()[col]);
        top = top.min(lake.surface_radius_at(col));
        if col == end {
            break;
        }
        col = (col + 1) % lake.columns();
    }
    let lane = Lane {
        bottom: bottom + RADIAL_MARGIN,
        top: top - RADIAL_MARGIN,
    };
    (lane.room() > 0.).then_some(lane)
}

// Walk the shorter arc, including the seam at angle zero. Nearby fish in
// a different pool cannot attract the school or hear a splash over land.
fn connected(lake: &PolarPlanet, a: f64, b: f64) -> bool {
    let mut col = lake.angle_to_column(a);
    let end = lake.angle_to_column(b);
    let stride = if (b - a).rem_euclid(TAU) < PI {
        1
    } else {
        lake.columns() - 1
    };
    loop {
        if lake.volumes()[col] <= 0. {
            return false;
        }
        if col == end {
            return true;
        }
        col = (col + stride) % lake.columns();
    }
}

impl Fish {
    fn offset(&self, angle: f64, radius: f64) -> Vec2 {
        let arc = ((angle - self.angle + PI).rem_euclid(TAU) - PI) * self.radius;
        Vec2::new(arc as f32, (radius - self.radius) as f32)
    }
}

impl School {
    /// Queue only local stimuli, before water and all bodies advance together.
    pub(super) fn swimmer(&mut self, lake: &PolarPlanet, center: Vec2, radius: f32, speed: f32) {
        let (r, angle) = lake.pose().world_to_local_polar(center);
        for fish in self.fish.iter_mut().flatten() {
            let to = fish.offset(angle, r);
            if to.length() <= radius + Visitors::RANGE * SPACING
                && connected(lake, fish.angle, angle)
            {
                fish.visitors.swimmer(to, radius, speed, SPACING);
            }
        }
    }

    pub(super) fn splash(&mut self, lake: &PolarPlanet, angle: f64, half_arc: f64) {
        let surface = lake.surface_radius_at(lake.angle_to_column(angle));
        let radius = (half_arc * surface) as f32;
        for fish in self.fish.iter_mut().flatten() {
            let to = fish.offset(angle, surface);
            if to.length() <= radius + Visitors::RANGE * SPACING
                && connected(lake, fish.angle, angle)
            {
                fish.visitors.splash(to, radius, SPACING);
            }
        }
    }

    fn new(lake: &PolarPlanet, planet: usize, water_index: usize) -> Option<Self> {
        // Prefer a broad stretch of deep water to an isolated deep column.
        let r = lake.reference_radius();
        let mut best = 1.5;
        let mut center = None;
        for i in 0..lake.columns() {
            if lake.depth_at(i) < best + 2. * RADIAL_MARGIN {
                continue;
            }
            let angle = lake.column_angle(i);
            let room = (-6..=6)
                .map(|j| lane(lake, angle + 0.5 * f64::from(j) / r).map_or(0., Lane::room))
                .fold(f64::INFINITY, f64::min);
            if room > best {
                best = room;
                center = Some(angle);
            }
        }
        let center = center?;
        let fish = std::array::from_fn(|i| {
            let angle = center + (i as f64 - 2.5) / r;
            let habitat = lane(lake, angle)?;
            let phase = i as f32 * 2.4 + center as f32;
            Some(Fish {
                angle,
                radius: habitat.top - habitat.room() * (0.29 + 0.06 * f64::from(libm::sinf(phase))),
                velocity: Vec2::new(-1., 0.),
                pose: SwimPose::new(phase),
                instinct: Instinct::default(),
                visitors: Visitors::default(),
                phase,
            })
        });
        Some(Self {
            planet,
            water_index,
            fish,
            heading: -1.,
            turn_in: 5. + center as f32 * 0.4,
            turned_at: -1.,
            elapsed: 0.,
        })
    }

    pub(super) fn advance(&mut self, lake: &PolarPlanet, storm: Option<Storm>, dt: f32) {
        self.elapsed += dt;
        self.turn_in -= dt;
        let old = self.fish;
        // Turn together before the first fish reaches the bank.
        let bank = old.iter().flatten().any(|f| {
            let ahead = f.angle + f64::from(self.heading) * 2.2 / f.radius;
            lane(lake, ahead).is_none_or(|l| l.room() < 0.8)
        });
        if self.turn_in <= 0. || (bank && self.turn_in < 5.) {
            self.heading = -self.heading;
            self.turned_at = self.elapsed;
            self.turn_in = 6.5 + libm::sinf(self.elapsed * 1.7);
        }
        for (i, slot) in self.fish.iter_mut().enumerate() {
            let Some(fish) = slot else { continue };
            let Some(here) = lane(lake, fish.angle) else {
                // Count a stranded fish once. Never snap to a disconnected sea.
                *slot = None;
                continue;
            };
            let col = lake.angle_to_column(fish.angle);
            let current = lake.column_tangential_velocity(col) as f32;
            let gust = storm.map_or(0., |front| front.gust_at(fish.angle as f32).abs());
            let dive = (gust / 4.).max(current.abs() / 1.5).min(1.);
            // Each fish follows the group turn with a short, individual lag.
            let delay = 0.24 * (1. + libm::sinf(fish.phase));
            let heading = if self.elapsed - self.turned_at < delay {
                -self.heading
            } else {
                self.heading
            };
            let phase = self.elapsed * (1.25 + 0.35 * delay) + fish.phase;
            let depth = 0.29 + 0.52 * dive + 0.06 * libm::sinf(phase);
            let target = here.top - here.room() * f64::from(depth);
            let cruise = Vec2::new(
                heading * (1.15 + 0.22 * libm::sinf(phase * 0.61)),
                ((target - fish.radius) as f32 * 1.9).clamp(-1.8, 1.8),
            );
            let mut group = Neighbors::default();
            for (j, other) in old.iter().enumerate() {
                let Some(other) = other else { continue };
                let offset = fish.offset(other.angle, other.radius) / SPACING;
                if i != j
                    && offset.length_squared() <= 36.
                    && connected(lake, fish.angle, other.angle)
                {
                    group.see(offset, other.velocity, true);
                }
            }
            let mut wanted = fish
                .instinct
                .steer(cruise, group, std::mem::take(&mut fish.visitors));
            // Shallow water overrides the group direction. Prefer the deeper
            // side of the local pool before a falling surface cuts off escape.
            let look =
                |dir: f64| lane(lake, fish.angle + dir * 1.6 / fish.radius).map_or(0., Lane::room);
            let left = look(1.);
            let right = look(-1.);
            if (here.room() < 1.5 || left.min(right) < 0.6) && (left - right).abs() > 0.05 {
                wanted.x = ((left - right) as f32 * 2.).clamp(-2., 2.);
            }
            // The polar flow is depth averaged. Surface chop matters less below.
            wanted.x += current.clamp(-3., 3.) * (0.85 - 0.6 * depth);
            fish.velocity += (wanted - fish.velocity) * (dt * 5.).min(1.);
            let angle =
                (fish.angle + f64::from(fish.velocity.x * dt) / fish.radius).rem_euclid(TAU);
            let mut room = here;
            if let Some(next) = lane(lake, angle) {
                if (next.bottom..=next.top).contains(&fish.radius) {
                    fish.angle = angle;
                    room = next;
                } else {
                    // Swim up a shelf or down under a falling surface before
                    // crossing the column boundary. Never jump the step.
                    fish.velocity.x = 0.;
                    fish.velocity.y = if fish.radius < next.bottom { 1.5 } else { -1.5 };
                }
            } else {
                fish.velocity.x = 0.;
            }
            let radius = fish.radius + f64::from(fish.velocity.y * dt);
            fish.radius = radius.clamp(room.bottom, room.top);
            if fish.radius != radius {
                fish.velocity.y = 0.;
            }
            fish.pose
                .advance(Vec2::new(-fish.velocity.x, fish.velocity.y), 0.85);
        }
    }

    pub(super) fn draw(
        &self,
        lake: &PolarPlanet,
        view: Option<RenderRect>,
        frame: &mut RenderFrame,
    ) {
        let pose = lake.pose();
        for fish in self.fish.iter().flatten() {
            let center = pose.world_point(fish.radius, fish.angle);
            let margin = HALF_SPAN as f32;
            if view.is_some_and(|v| {
                center.x + margin < v.min.x
                    || center.x - margin > v.max.x
                    || center.y + margin < v.min.y
                    || center.y - margin > v.max.y
            }) {
                continue;
            }
            let up = pose.radial_dir(fish.angle);
            let right = Vec2::new(up.y, -up.x);
            let scale = SCALE * (0.92 + 0.08 * libm::cosf(fish.phase));
            native_polygons(Species::Tetra, fish.pose.fin(), |outline, color| {
                let points = outline
                    .iter()
                    .map(|&(x, y)| {
                        let offset = fish.pose.offset(x, y, scale);
                        let p = center + right * offset.x + up * offset.y;
                        RenderPoint::new(p.x, p.y)
                    })
                    .collect();
                frame.push_primitive(
                    PLANET_LAYER - 1,
                    RenderPrimitive::Polygon(RenderPolygon::filled(points, color)),
                );
            });
        }
    }
}

#[cfg(test)]
mod tests;
