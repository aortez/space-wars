use super::*;
use navigation::{Navigation, Obstacle};

pub(crate) const MAX_FISH: usize = 12;
pub(crate) use engine_core::fish::Species;
use engine_core::fish::{Behavior, Instinct, Neighbors, SwimPose, Visitors, watch_school};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Journey {
    Waiting,
    Entering,
    Swimming,
    Leaving,
    Exited,
    Failed,
}

pub(crate) struct Fish {
    pub species: Species,
    pub position: Vec2,
    pub velocity: Vec2,
    pub pose: SwimPose,
    pub(super) journey: Journey,
    pub instinct: Instinct,
    feeding: u32,
}

impl Fish {
    pub fn visible(&self) -> bool {
        matches!(
            self.journey,
            Journey::Entering | Journey::Swimming | Journey::Leaving
        )
    }
}

pub(super) struct School {
    pub fish: [Fish; MAX_FISH],
    pub nav: Navigation,
    rng: StdRng,
    goals: [usize; 7],
    fields: [Vec<u16>; 7],
    pub admitted: u32,
    pub exited: u32,
    pub failed: u32,
    pub scatters: u64,
    pub regroups: u64,
    pub corrections: u64,
    pub revisions: u64,
    last_admission: u64,
    pub swimmer: Option<(Vec2, f32)>,
    previous: [Option<Vec2>; 2],
}

impl School {
    pub fn new(layout: Layout, seed: u64, radius: f32) -> Self {
        Self {
            fish: std::array::from_fn(|i| Fish {
                species: if i < 6 {
                    Species::Tetra
                } else if i < 10 {
                    Species::Danio
                } else {
                    Species::Cory
                },
                position: Vec2::ZERO,
                velocity: Vec2::ZERO,
                pose: SwimPose::new(i as f32 * 1.7),
                journey: Journey::Waiting,
                instinct: Instinct::default(),
                feeding: 0,
            }),
            nav: Navigation::new(layout, radius),
            rng: StdRng::seed_from_u64(seed),
            goals: [0; 7],
            fields: std::array::from_fn(|_| vec![u16::MAX; navigation::CELLS]),
            admitted: 0,
            exited: 0,
            failed: 0,
            scatters: 0,
            regroups: 0,
            corrections: 0,
            revisions: 0,
            last_admission: 0,
            swimmer: None,
            previous: [None; 2],
        }
    }

    pub fn set_obstacles(&mut self, obstacles: Vec<Obstacle>, water: &WaterWorld, port: Vec2) {
        if self.nav.obstacles == obstacles {
            return;
        }
        self.nav.obstacles = obstacles;
        self.revisions += 1;
        self.refresh(water, port, true);
        // A changed glyph can occupy a fish or seal its pocket. Resolve to the
        // nearest reachable clearance point, retaining identity and counting it.
        for fish in &mut self.fish {
            if fish.journey == Journey::Swimming
                && (!self.nav.fits(fish.position, water)
                    || self.nav.exit[self.nav.index(fish.position)] == u16::MAX)
                && let Some(i) = self.nav.nearest_connected(fish.position)
            {
                fish.position = self.nav.position(i);
                fish.velocity = Vec2::ZERO;
                self.corrections += 1;
            }
        }
    }

    fn refresh(&mut self, water: &WaterWorld, port: Vec2, new_goals: bool) {
        self.nav.rebuild(water, port);
        for group in 0..7 {
            if new_goals || self.nav.exit[self.goals[group]] == u16::MAX {
                self.goals[group] = self.nav.target(&mut self.rng, group >= 5);
            }
            self.fields[group] = self.nav.field(self.goals[group]);
        }
    }

    pub fn watch(&self, center: Vec2, angle: f32, layout: Layout) -> Option<Vec2> {
        let range = Visitors::RANGE * fish_radius(layout) * 2.8;
        watch_school(
            self.fish.iter().filter_map(|f| {
                (f.journey == Journey::Swimming
                    && (f.position - center).length() <= range
                    && self.nav.unobstructed(center, f.position, 0.))
                .then_some(f.position - center)
            }),
            angle,
        )
    }

    pub fn step(
        &mut self,
        water: &WaterWorld,
        layout: Layout,
        port: Vec2,
        tick: u64,
        hull: Option<(Vec2, f64)>,
    ) {
        if tick.is_multiple_of(30) {
            self.refresh(water, port, false);
        }
        let radius = fish_radius(layout);
        let gathering = tick >= FILL_TICKS + SWIM_TICKS - 8 * 60;
        let departing = tick >= FILL_TICKS + SWIM_TICKS;
        let spacing = radius * 2.8;
        let positions = self
            .fish
            .each_ref()
            .map(|f| (f.position, f.velocity, f.journey));
        // One sample per tick, whether the aquarium owns the water alone
        // or shares the arena with the duck and a stranded pilot.
        let mut visitors = [None; 2];
        for (index, visitor) in [hull.map(|(p, r)| (p, r as f32)), self.swimmer]
            .into_iter()
            .enumerate()
        {
            let wet = visitor.filter(|(p, r)| {
                water.sample(*p).is_some() || water.sample(*p - Vec2::Y * *r).is_some()
            });
            if let Some((p, r)) = wet {
                let speed = self.previous[index].map_or(0., |last| (p - last).length() / DT);
                visitors[index] = Some((p, r, speed, self.previous[index].is_none()));
            }
            self.previous[index] = wet.map(|(p, _)| p);
        }
        for i in 0..MAX_FISH {
            let group = if i < 6 { 0 } else { i - 5 };
            let fish = &mut self.fish[i];
            if fish.journey == Journey::Waiting {
                // The inlet is connected to offscreen water. Admit only once
                // its whole mouth and the first in-tank waypoint are wet.
                if tick < FILL_TICKS + SWIM_TICKS
                    && tick >= 4 * 60 + i as u64 * 5
                    && tick >= self.last_admission + 2
                    && self.nav.fits(port, water)
                    && self.nav.exit[self.nav.index(port)] != u16::MAX
                {
                    fish.journey = Journey::Entering;
                    fish.position = Vec2::new(layout.bounds_min.x - radius * 1.5, port.y);
                    fish.velocity = Vec2::new(layout.pitch * 6.0, 0.0);
                    self.admitted += 1;
                    self.last_admission = tick;
                } else {
                    continue;
                }
            }
            if !fish.visible() {
                continue;
            }
            if fish.journey == Journey::Entering {
                fish.position.x = (fish.position.x + layout.pitch * 6.0 * DT).min(port.x);
                if fish.position.x >= port.x {
                    fish.journey = Journey::Swimming;
                }
            } else if fish.journey == Journey::Leaving {
                fish.velocity = Vec2::new(-layout.pitch * 8.0, 0.0);
                fish.position.x += fish.velocity.x * DT;
                fish.position.y = port.y;
                if fish.position.x + radius < layout.bounds_min.x {
                    fish.journey = Journey::Exited;
                    self.exited += 1;
                }
            } else {
                if !gathering
                    && (fish.position - self.nav.position(self.goals[group])).length()
                        < layout.pitch * 0.7
                {
                    if fish.species == Species::Cory && fish.feeding == 0 {
                        fish.feeding = 120;
                    } else if fish.feeding <= 1 {
                        self.goals[group] = self.nav.target(&mut self.rng, group >= 5);
                        self.fields[group] = self.nav.field(self.goals[group]);
                    }
                }
                let field = if gathering {
                    &self.nav.exit
                } else {
                    &self.fields[group]
                };
                let staging = gathering
                    && !departing
                    && fish.position.y > layout.face_origin.y + layout.pitch * 9.0 + radius * 1.1;
                let target = if staging {
                    // Separate arrival positions in the unobstructed upper
                    // lane keep early arrivals visible while the slower fish
                    // gather. They converge on the actual passage only at exit.
                    port + Vec2::new(
                        radius * 2.6 * i as f32,
                        radius * 0.3 * libm::sinf(i as f32 * 2.1),
                    )
                } else if gathering && (fish.position - port).length() < layout.pitch * 1.5 {
                    port
                } else {
                    self.nav.waypoint(fish.position, field, water)
                };
                let mut speed = layout.pitch
                    * match fish.species {
                        Species::Tetra => 2.5,
                        Species::Danio => 4.0,
                        Species::Cory => 1.4,
                    };
                if gathering {
                    speed = layout.pitch * 8.0;
                    if staging {
                        speed = speed.min((target - fish.position).length() * 4.0);
                    }
                } else if fish.feeding > 0 {
                    fish.feeding -= 1;
                    speed *= 0.1;
                } else if fish.species == Species::Danio && (tick + i as u64 * 37) % 180 < 40 {
                    speed *= 1.6;
                }
                // The port and staging lane take priority during departure.
                let mut wanted = (target - fish.position).normalized() * speed;
                if !gathering {
                    let mut group = Neighbors::default();
                    for (j, &(other, velocity, journey)) in positions.iter().enumerate() {
                        let offset = (other - fish.position) / spacing;
                        if i == j || journey != Journey::Swimming || offset.length_squared() > 36. {
                            continue;
                        }
                        let mate = i < 6 && j < 6;
                        if (mate || offset.length_squared() < 1.)
                            && self.nav.unobstructed(fish.position, other, 0.)
                        {
                            group.see(offset, velocity, mate);
                        }
                    }
                    let mut seen = Visitors::default();
                    for &(center, r, velocity, entry) in visitors.iter().flatten() {
                        let to = center - fish.position;
                        if to.length() > r + Visitors::RANGE * spacing
                            || !self.nav.unobstructed(fish.position, center, 0.)
                        {
                            continue;
                        }
                        if entry {
                            seen.splash(to, r, spacing);
                        }
                        seen.swimmer(to, r, velocity, spacing);
                    }
                    let before = fish.instinct.behavior();
                    wanted = fish.instinct.steer(wanted, group, seen);
                    let after = fish.instinct.behavior();
                    if before != Behavior::Fleeing && after == Behavior::Fleeing {
                        self.scatters += 1;
                    }
                    if before == Behavior::Regrouping && after == Behavior::Cruising {
                        self.regroups += 1;
                    }
                }
                let current = water
                    .sample(fish.position)
                    .map_or(Vec2::ZERO, |s| s.velocity);
                wanted += current.normalized() * current.length().min(layout.pitch) * 0.25;
                fish.velocity += (wanted - fish.velocity) * if gathering { 0.28 } else { 0.12 };
                // Bounded swept movement prevents fast danios from tunnelling
                // through a digit. Sliding along a face preserves momentum.
                for _ in 0..4 {
                    let delta = fish.velocity * (DT / 4.0);
                    let next = fish.position + delta;
                    if self.nav.fits_route(next, water) {
                        fish.position = next;
                    } else if self
                        .nav
                        .fits_route(fish.position + Vec2::new(delta.x, 0.0), water)
                    {
                        fish.position.x += delta.x;
                        fish.velocity.y *= 0.6;
                    } else if self
                        .nav
                        .fits_route(fish.position + Vec2::new(0.0, delta.y), water)
                    {
                        fish.position.y += delta.y;
                        fish.velocity.x *= 0.6;
                    } else {
                        fish.velocity *= 0.5;
                    }
                }
                if departing && (fish.position - port).length() < radius * 0.6 {
                    fish.journey = Journey::Leaving;
                }
            }
            fish.pose.advance(fish.velocity, layout.pitch);
        }
    }

    pub fn finish_departure(&mut self) {
        for fish in &mut self.fish {
            if fish.journey != Journey::Exited && fish.journey != Journey::Failed {
                fish.journey = Journey::Failed;
                self.failed += 1;
            }
        }
    }
}

#[cfg(test)]
mod posture_tests {
    use super::*;
    use engine_core::fish::MAX_PITCH;

    #[test]
    fn ascent_descent_hover_and_reversal_keep_the_body_upright() {
        let layout = Layout::new(800.0 / 480.0);
        let mut school = School::new(layout, 177, fish_radius(layout));
        let fish = &mut school.fish[0];
        for velocity in [Vec2::new(0.0, 100.0), Vec2::new(0.0, -100.0)] {
            fish.velocity = velocity;
            for _ in 0..180 {
                fish.pose.advance(fish.velocity, layout.pitch);
            }
            assert!(fish.pose.pitch.abs() <= MAX_PITCH);
            assert!(fish.pose.pitch.abs() > MAX_PITCH * 0.9);
            assert_eq!(fish.pose.pitch.signum(), velocity.y.signum());
            assert_eq!(fish.pose.facing, 1.0, "vertical travel retains facing");
        }
        fish.velocity = Vec2::new(-100.0, 0.0);
        let mut edge_on = false;
        for _ in 0..60 {
            let previous = fish.pose.facing;
            fish.pose.advance(fish.velocity, layout.pitch);
            assert!((fish.pose.facing - previous).abs() <= 6.0 * DT + 1e-6);
            assert!(fish.pose.pitch.abs() <= MAX_PITCH);
            edge_on |= fish.pose.facing.abs() < 0.2;
        }
        assert!(edge_on);
        assert_eq!(fish.pose.facing, -1.0);
        for tick in 0..180 {
            fish.velocity = Vec2::new(if tick % 2 == 0 { 0.1 } else { -0.1 }, 0.0);
            fish.pose.advance(fish.velocity, layout.pitch);
            assert_eq!(
                fish.pose.facing, -1.0,
                "hover jitter must not reverse facing"
            );
        }
        assert!(fish.pose.pitch.abs() < 0.001);
    }
}
