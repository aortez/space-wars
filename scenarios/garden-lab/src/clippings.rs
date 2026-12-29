//! Five cuts of the same grass. The fixture launches each loose component
//! straight up and lets it settle on the flat bed. Nothing here plants it.
use super::*;
use engine_core::plants::{
    Established, Observation, TissueId,
    grass::{
        rooting::{Phase, Points, Recovery},
        transfer::{Cleanup, Destination},
    },
};
use engine_rapier::{SURFACE_GRAVITY, grass::rooting::point};

mod display;

pub const CONTROLS: &[(&str, Command)] = &[
    ("Pause / resume", Command::Pause),
    ("Single step", Command::Step),
    ("Step 0.2 seconds", Command::ShortStep),
    ("Lift clippings again", Command::Lift),
    ("Move soil on / off", Command::MoveSoil),
    ("Inspect next tissue", Command::Select),
    ("Show / hide roots", Command::Inspect),
    ("Sweep loose pieces away", Command::Sweep),
    ("Cut shoots", Command::Cut),
    ("Crush selected tissue", Command::Crush),
    ("Change light", Command::Light),
    ("Nutrients on / off", Command::Nutrients),
    ("Water on / off", Command::Water),
    ("Shade on / off", Command::Shade),
    ("Faster", Command::Faster),
    ("Slower", Command::Slower),
    ("Lower tissue limit", Command::FewerTissues),
    ("Raise tissue limit", Command::MoreTissues),
    ("Reset clippings", Command::ClippingTrial),
    ("Back to fresh grass bed", Command::Reset),
];

const COLUMNS: [i32; 5] = [2, 7, 12, 17, 22];
const FLIGHT: Duration = Duration::from_millis(500);
const STEP_NS: u64 = 1_000_000_000 / 80;
const SWEEP_SPEED: f32 = 9.;
const SECOND: u64 = 1_000_000_000;

#[derive(Default)]
pub struct Trial {
    pub recovery: Recovery,
    pub age_at_cut: u64,
    pub physical: Duration,
    pub moving: bool,
    pub established: [u32; 5],
    pub samples: usize,
    /// Shares which left between ledger boundaries.
    pub swept: plants::Resources,
    // End of the vertical flight. A landed loose point rides only the
    // current soil surface, as in the ordinary clipping representation.
    loose: BTreeMap<TissueId, Duration>,
    sweep: BTreeMap<TissueId, Duration>,
    cleanup: Cleanup,
    pending: u64,
    motion_time: Duration,
}

impl Trial {
    pub(super) fn retire(&mut self, ids: &[TissueId]) {
        for &id in ids {
            self.recovery.interrupt(id);
            self.loose.remove(&id);
            self.sweep.remove(&id);
        }
    }

    fn launch(&mut self, id: TissueId) {
        self.recovery.interrupt(id);
        self.loose.insert(id, self.physical + FLIGHT);
    }

    // For this fixture the takeoff and landing points coincide. The bed
    // moves between flights. At 18 m/s² the launch speed is 4.5 m/s.
    fn rise(&self, id: TissueId) -> f32 {
        let Some(&end) = self.loose.get(&id) else {
            return 0.;
        };
        let left = end.saturating_sub(self.physical).as_secs_f32();
        0.5 * SURFACE_GRAVITY * left * (FLIGHT.as_secs_f32() - left)
    }

    fn slide(&self, id: TissueId) -> f32 {
        self.sweep.get(&id).map_or(0., |&start| {
            (self.physical - start).as_secs_f32() * SWEEP_SPEED
        })
    }

    fn position(&self, roots: &RootUptake<'_>, t: &Tissue) -> Vec2 {
        let local = roots
            .terrain
            .cell_center(CellCoord::new(t.cell[0], t.cell[1]))
            + Vec2::X * self.slide(t.id);
        roots
            .world
            .body_point_to_world(roots.assembly.body(), local)
            .unwrap()
            + Vec2::Y * self.rise(t.id)
    }

    fn points(&self, roots: &RootUptake<'_>, o: &Observation) -> Points {
        let body = roots.assembly.body();
        o.tissues
            .iter()
            .filter(|t| {
                t.health > 0
                    && self
                        .loose
                        .get(&t.id)
                        .is_some_and(|&end| self.physical >= end)
            })
            .filter_map(|t| {
                let position = self.position(roots, t);
                let mut velocity = roots.world.velocity_at_point(body, position)?;
                if self.sweep.contains_key(&t.id) {
                    velocity +=
                        Vec2::X.rotate_radians(roots.world.motion(body)?.angle) * SWEEP_SPEED;
                }
                Some((
                    t.id,
                    point(roots, position, velocity, -Vec2::Y * SURFACE_GRAVITY)?,
                ))
            })
            .collect()
    }

    fn move_bed(&mut self, world: &mut PhysicsWorld, body: BodyId, dt: Duration) {
        if self.moving && self.loose.values().all(|end| *end <= self.physical) {
            self.motion_time += dt;
        }
        let angle = self.motion_time.as_secs_f32() * 1.75;
        let position = Vec2::new(0.65 * libm::sinf(angle), 0.18 * libm::sinf(2. * angle));
        assert!(world.set_next_kinematic_pose(body, position, 0.075 * libm::sinf(angle)));
        world.step(dt.as_secs_f32());
    }

    pub(super) fn plan(grass: &Grass, o: &Observation, env: &impl Environment) -> Plan {
        let mut plan = Plan::default();
        for (i, x) in COLUMNS.iter().enumerate() {
            let patch = Grass {
                origin: [*x, 3],
                ..grass.clone()
            };
            let next = patch.plan_for(i as u64 + 1, o, env);
            plan.decisions.extend(next.decisions);
            if let Some(intent) = next.intents.into_iter().next() {
                if matches!(intent, plants::Intent::Grow { .. })
                    && o.tissues.len() + plan.intents.len() >= grass.traits.max_tissues
                {
                    continue;
                }
                plan.intents.push(intent);
            }
        }
        plan
    }
}

impl GardenLabState {
    pub(super) fn clipping_trial(seed: u64) -> Self {
        // Grow to a three-tissue patch under the normal sun and upkeep.
        // Import it five times, including the exact finite shares and age.
        let mut source = Self::bed(seed, false);
        source.grass.traits.max_tissues = 3;
        for _ in 0..24 {
            source.tick();
        }
        let patch = Established::of(&source.plants.observe(), 1).unwrap();
        let mut s = Self::bed(seed, true);
        let mut trial = Trial {
            age_at_cut: patch.age,
            ..Default::default()
        };
        s.grass.traits.radius = 1;
        s.shade_x = 2;
        s.paused = true;
        let roots = uptake(
            &s.world,
            &s.assembly,
            &s.terrain,
            &s.geometry,
            s.availability,
        );
        let env = GrassEnvironment {
            roots: &roots,
            physiology: &roots,
        };
        for (i, x) in COLUMNS.into_iter().enumerate() {
            let origin = [x - i32::from(i == 1), 3];
            s.plants
                .admit(&patch, origin, Some(s.grass.support), &env)
                .unwrap();
        }
        // Root and shoot together, runner alone, shoot alone, killed root
        // and a control which keeps its dirt. Only the cut pieces lose stores.
        let transfer = s
            .plants
            .transfer_ground_plants(|t| match (t.organism, t.role) {
                (1, Role::Root | Role::Shoot)
                | (2, Role::Runner)
                | (3, Role::Shoot)
                | (4, Role::Root) => Destination::Free,
                (5, _) => Destination::Attached(s.grass.support, t.cell),
                _ => Destination::Crushed,
            });
        for id in transfer.released.into_iter().flatten() {
            trial.launch(id);
        }
        for t in s.plants.observe().tissues {
            if t.organism == 4 {
                s.plants.damage(t.id, 100).unwrap();
            }
        }
        s.clippings = Some(trial);
        s
    }

    pub(super) fn clipping_control(&mut self, c: Command) {
        let Some(trial) = &mut self.clippings else {
            return;
        };
        match c {
            Command::Lift => {
                self.plants.transfer_ground_plants(|t| {
                    if t.organism <= 4 {
                        Destination::Free
                    } else {
                        Destination::Attached(t.support.unwrap(), t.cell)
                    }
                });
                for t in self.plants.observe().tissues {
                    if t.organism <= 4 && t.support.is_none() {
                        trial.launch(t.id);
                    }
                }
            }
            Command::Crush => {
                let o = self.plants.observe();
                if let Some(t) = o.tissues.get(self.selected % o.tissues.len().max(1)) {
                    self.plants.damage(t.id, 100).unwrap();
                    trial.recovery.interrupt(t.id);
                    Self::release_unrooted(&mut self.plants, trial);
                }
            }
            Command::Sweep => {
                for &id in trial.loose.keys() {
                    trial.sweep.entry(id).or_insert(trial.physical);
                    trial.recovery.interrupt(id);
                }
            }
            Command::MoveSoil => trial.moving = !trial.moving,
            _ => {}
        }
    }

    fn release_unrooted(plants: &mut Plants, trial: &mut Trial) {
        let transfer =
            plants.transfer_ground_plants(|t| Destination::Attached(t.support.unwrap(), t.cell));
        for id in transfer.released.into_iter().flatten() {
            trial.loose.insert(id, trial.physical);
        }
    }

    pub(super) fn advance_clippings(&mut self, ns: u64) {
        self.clippings.as_mut().unwrap().pending += ns;
        loop {
            let trial = self.clippings.as_mut().unwrap();
            // Finish a physical step at the speed at which it started.
            // A speed change can put a plant boundary inside the step.
            // STEP_NS is divisible by every selectable speed, so the
            // split is exact even at 16x.
            let boundary = (SECOND - self.pending_ns) / self.speed;
            let dt = if trial.pending >= STEP_NS {
                STEP_NS
            } else {
                boundary
            };
            if trial.pending < dt {
                break;
            }
            if self.plants.observe().tick >= MAX_TICKS {
                trial.pending = 0;
                break;
            }
            trial.pending -= dt;
            self.clipping_interval(Duration::from_nanos(dt.min(boundary)));
            if dt > boundary && self.plants.observe().tick < MAX_TICKS {
                self.clipping_interval(Duration::from_nanos(dt - boundary));
            }
        }
    }

    fn clipping_interval(&mut self, physical: Duration) {
        let biology = physical * self.speed as u32;
        let trial = self.clippings.as_mut().unwrap();
        let mut o = self.plants.observe();
        if !trial.sweep.is_empty() {
            let gone: Vec<_> = o
                .tissues
                .iter()
                .filter(|t| {
                    t.cell[0] as f32 + 0.5 + trial.slide(t.id) >= self.terrain.width() as f32
                })
                .map(|t| t.id)
                .collect();
            if !gone.is_empty() {
                for t in o.tissues.iter().filter(|t| gone.contains(&t.id)) {
                    for (lost, store) in trial.swept.iter_mut().zip(t.stores) {
                        *lost += store;
                    }
                }
                self.plants.remove_many(&gone).unwrap();
                trial.retire(&gone);
                o = self.plants.observe();
            }
        }
        let body = self.assembly.body();
        if trial.moving || trial.motion_time != Duration::ZERO {
            trial.move_bed(&mut self.world, body, physical);
        }
        let roots = uptake(
            &self.world,
            &self.assembly,
            &self.terrain,
            &self.geometry,
            self.availability,
        );
        let points = trial.points(&roots, &o);
        trial.samples += points.len();
        trial
            .recovery
            .advance(
                &self.plants,
                &self.grass.traits,
                &GrassEnvironment {
                    roots: &roots,
                    physiology: &roots,
                },
                &points,
                physical,
                biology,
            )
            .unwrap();
        trial.physical += physical;
        self.pending_ns += biology.as_nanos() as u64;
        if self.pending_ns < SECOND {
            return;
        }
        self.pending_ns = 0;

        let mut source = full_sun(Vec2::Y);
        source.strength = f32::from(self.intensity);
        let light = PlantLight::publish_with_probes(
            &mut self.publisher,
            o.tick,
            o.tick,
            source,
            &roots,
            &o.tissues,
            BED_LIGHT,
            WorldOccluders {
                tick: o.tick,
                geometry_generation: o.tick,
                footprints: &[],
                transparent: &[],
            },
            &[],
            &|_| 0.,
            &|t| {
                trial
                    .loose
                    .contains_key(&t.id)
                    .then(|| trial.position(&roots, t))
            },
        )
        .unwrap();
        self.work = light.work;
        let env = GrassEnvironment {
            roots: &roots,
            physiology: light.environment(o.tick).unwrap(),
        };
        self.exposure = o
            .tissues
            .iter()
            .map(|t| (t.id, trial.recovery.exposure(t, env.exposure(t))))
            .collect();
        self.plan = Trial::plan(&self.grass, &o, &env);
        let attached = trial
            .recovery
            .tick(
                &mut self.plants,
                &self.grass.traits,
                &self.plan.intents,
                &env,
                &points,
            )
            .unwrap();
        for group in attached {
            let parent = o.tissues.iter().find(|t| t.id == group[0]).unwrap();
            trial.established[parent.organism as usize - 1] += 1;
            trial.retire(&group);
        }
        let expired = trial.cleanup.advance(&mut self.plants);
        trial.retire(&expired);
        Self::release_unrooted(&mut self.plants, trial);
    }
}

#[cfg(test)]
mod tests;
