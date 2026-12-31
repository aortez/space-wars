use super::*;
use engine_rapier::world::loading::charges::ContactSurfaces;
use engine_rapier::world::weapon::Recipients;

/// The ball sweep a shell at `position` makes across its next tick of flight,
/// matching Rapier's symplectic Euler step, and the velocity and movement that
/// tick covers if it meets nothing. The sweep passes through the shooter while
/// the shell clears it, for its first `cannon::CLEARANCE_TICKS` ticks.
pub(crate) fn shell_step(
    physics: &PhysicsWorld,
    placement: &host::Placement,
    shooter: PhysicsId,
    position: Vec2,
    velocity: Vec2,
    age: u32,
) -> (Vec2, Vec2, Option<BallCastHit>) {
    shell_step_through(
        physics,
        placement,
        (age < cannon::CLEARANCE_TICKS).then_some(shooter),
        position,
        velocity,
    )
}

/// The ball sweep of `shell_step`, passing through `through` instead of the
/// shooter. Flying rounds carry their weight across the step, so Rapier applies
/// full gravity before integrating and advances them in a straight line by
/// `next_velocity * DT`, matching this sweep regardless of solver or CCD
/// substeps.
pub(crate) fn shell_step_through(
    physics: &PhysicsWorld,
    placement: &host::Placement,
    through: Option<PhysicsId>,
    position: Vec2,
    velocity: Vec2,
) -> (Vec2, Vec2, Option<BallCastHit>) {
    let next_velocity = Vec2::new(velocity.x, velocity.y - GRAVITY * DT);
    let movement = next_velocity * DT;
    let hit = physics.cast_ball(
        placement.point_to_world(position),
        cannon::ROUND_RADIUS * placement.scale,
        movement,
        BallCastOptions {
            max_distance: movement.length() * placement.scale,
            include_sensors: false,
            collision_groups: host::SHELL_QUERY,
            exclude_entity: through,
        },
    );
    (next_velocity, movement, hit)
}

/// The actual hard hit, shared with the trajectory preview.
pub(crate) fn struck(duel: &Duel, owner: usize, collider: ColliderId) -> &'static str {
    let tanks = duel.tanks.map(|t| t.body.entity);
    if collider.entity == tanks[1 - owner] {
        "opponent"
    } else if collider.entity == tanks[owner] {
        "self"
    } else if duel
        .grass
        .as_ref()
        .and_then(|g| g.grove.as_ref())
        .is_some_and(|g| g.wood(collider.entity))
    {
        "wood"
    } else {
        "terrain"
    }
}

/// Why a shell that met nothing in its last tick stops flying, if it does.
pub(crate) fn flight_end(
    placement: &host::Placement,
    position: Vec2,
    age: u32,
) -> Option<&'static str> {
    if age >= SHELL_LIFETIME_TICKS {
        Some("expired")
    } else if !placement.bounds.contains(position) {
        Some("out of bounds")
    } else {
        None
    }
}

pub(super) fn insert_round(
    physics: &mut PhysicsWorld,
    body: BodyId,
    position: Vec2,
    velocity: Vec2,
    scale: f32,
) {
    let entity = body.entity;
    let mut collider = ColliderSpec::ball(
        ColliderId::new(entity, ColliderRole::PRIMARY, 0),
        cannon::ROUND_RADIUS * scale,
    );
    collider.density =
        cannon::ROUND_MASS / (std::f32::consts::PI * cannon::ROUND_RADIUS * cannon::ROUND_RADIUS);
    collider.friction = 0.0;
    collider.restitution = 0.0;
    collider.collision_groups = host::SHELL_BODY;
    collider.solver_groups = host::ROUND_SOLVER;
    assert!(physics.insert_body(
        body,
        BodySpec {
            kind: BodyKind::Dynamic,
            position,
            linear_velocity: velocity,
            can_sleep: false,
            ccd_enabled: true,
            // Predict contacts ahead of a full tick's travel so rounds stop
            // cleanly on surfaces without first sinking into them.
            soft_ccd_prediction: 2.0 * scale,
            ..Default::default()
        },
        &[collider],
    ));
}

impl Duel {
    pub(crate) fn insert(
        physics: &mut PhysicsWorld,
        mut config: ScorchedConfig,
        seed: u64,
        placement: host::Placement,
        landscape: Option<Landscape>,
    ) -> Self {
        config.wheel_tuning = config.wheel_tuning.bounded();
        config.max_grains = config.max_grains.clamp(1, 512);
        config.bombardment_seconds = config.bombardment_seconds.min(600);
        if config.course.is_some() {
            config.roof = false;
            config.hillside = false;
            config.undercut = false;
            config.drop_height = None;
            config.bombardment_seconds = 0;
        }
        if config.roof {
            config.hillside = false;
        }
        if config.hillside || config.roof {
            config.undercut = false;
            config.drop_height = None;
            config.bombardment_seconds = 0;
        }
        if config.drop_height.is_some() {
            config.undercut = false;
        }
        if config.undercut || config.drop_height.is_some() {
            config.demo = false;
            config.bombardment_seconds = 0;
        }
        let (mut terrain, mut initial_cells) = if placement.no_terrain && landscape.is_none() {
            (Vec::new(), 0u64)
        } else {
            let field = if let Some(scene) = landscape {
                scene.terrain()
            } else if let Some(course) = config.course {
                course.terrain()
            } else if config.roof {
                roof::terrain()
            } else if config.hillside {
                hillside::terrain(seed)
            } else if config.drop_height.is_some() {
                drop_test::floor()
            } else if config.undercut {
                bank::terrain()
            } else {
                Terrain::generate(
                    placement.terrain_width,
                    FIELD_HEIGHT,
                    CELL_SIZE * placement.scale,
                    vec![Material {
                        id: DIRT,
                        hardness: 100,
                    }],
                    |c| {
                        let x =
                            (c.x as f32 + 0.5 - placement.terrain_width as f32 * 0.5) * CELL_SIZE;
                        let y = (c.y as f32 + 0.5 - FIELD_HEIGHT as f32 * 0.5) * CELL_SIZE;
                        if y <= placement.hill(x, seed) {
                            DIRT
                        } else {
                            MaterialId::VOID
                        }
                    },
                )
                .expect("bounded hill field")
            };
            let initial_cells = field
                .cells()
                .iter()
                .filter(|c| c.material != MaterialId::VOID)
                .count() as u64;
            let geometry = TerrainGeometry::with_surface(&field, TerrainSurface::Interpolated);
            let assembly = TerrainAssembly::insert(
                physics,
                placement.ground(),
                BodySpec {
                    kind: if landscape.and_then(Landscape::arena).is_some() {
                        BodyKind::KinematicPosition
                    } else {
                        BodyKind::Fixed
                    },
                    position: placement.origin,
                    ..Default::default()
                },
                &field,
                &geometry,
                TerrainSpec {
                    surface: TerrainSurface::Interpolated,
                    collision_groups: placement.terrain_collision_groups,
                    ..Default::default()
                },
            )
            .expect("valid ground");
            let ground = TerrainFragment {
                id: placement.ground(),
                hash: field.hash(),
                terrain: field,
                geometry,
                assembly,
                edited_chunks: Vec::new(),
            };
            (vec![ground], initial_cells)
        };
        let mut running_gear = Vec::with_capacity(2);
        let tanks = std::array::from_fn(|index| {
            let x = if config.course.is_some() {
                if index == 0 { course::START_X } else { 38.0 }
            } else if config.roof {
                if index == 0 { 0.0 } else { 5.0 }
            } else if index == 0 {
                if config.hillside {
                    -1.0
                } else {
                    placement.spawn_x[index]
                }
            } else {
                placement.spawn_x[index]
            };
            let position = Vec2::new(
                x,
                if let Some(course) = config.course {
                    course.floor(x) + 2.0
                } else if config.roof {
                    if index == 0 { 16.0 } else { -8.2 }
                } else if config.drop_height.is_some() {
                    -8.0
                } else if config.undercut || config.hillside {
                    if index == 0 {
                        9.0
                    } else if config.hillside {
                        -8.2
                    } else {
                        -8.0
                    }
                } else if let Some(ys) = placement.spawn_y {
                    ys[index]
                } else {
                    placement.hill(x, seed) + 2.0
                },
            );
            let position = landscape.map_or(position, |scene| scene.spawn(index));
            let (body, gear) = Self::insert_tank(physics, config, &placement, index, position);
            running_gear.push(gear);
            Tank {
                body,
                elevation: 50.0_f32.to_radians(),
                speed: 32.0,
                facing: if index == 0 { 1.0 } else { -1.0 },
                health: engine_rapier::tank::FULL_HEALTH,
                armor: armor::armor(),
                frame: Default::default(),
                reloaded_at: 0,
                next_shot: if config.course.is_some() {
                    u64::MAX
                } else if config.two_player
                    || landscape.is_some()
                    || config.hillside
                    || config.roof
                    || index == config.first_to_fire
                {
                    0
                } else {
                    300
                },
                shots: 0,
            }
        });
        if let Some(height) = config.drop_height {
            let clump = drop_test::clump(physics, height);
            initial_cells += clump
                .terrain
                .cells()
                .iter()
                .filter(|c| c.material != MaterialId::VOID)
                .count() as u64;
            terrain.push(clump);
        }
        let driving = std::array::from_fn(|i| {
            driving::TankDrive::new(
                placement.point_from_world(physics.motion(tanks[i].body).unwrap().position),
            )
        });
        Self {
            tick: 0,
            grass: None,
            response: landscape.map(|scene| Box::new(response::Trial::new(scene))),
            config,
            impacts: 0,
            rejected_blasts: 0,
            last_capacity_rejection: None,
            shots: 0,
            last_physics: PhysicsStepMetrics::default(),
            seed,
            placement: placement.clone(),
            firing: true,
            retired: [None, None],
            impact_events: Vec::with_capacity(MAX_SHELLS),
            contacts: Default::default(),
            contact_events: Vec::new(),
            terrain,
            loose: LooseTerrain::new(LooseTerrainConfig {
                max_grains: config.max_grains - placement.reserved_grains,
                shape: config.shape,
                slumping: config.slumping.then(Default::default),
                cohesion: config.cohesion.config().map(|mut cohesion| {
                    cohesion.strength *= placement.scale.powi(2);
                    cohesion
                }),
                impact_fracture: config
                    .breakup
                    .then(|| config.cohesion.impact_config())
                    .flatten()
                    .map(|mut impact| {
                        impact.yield_speed *= placement.scale;
                        impact
                    }),
                ..Default::default()
            })
            .expect("bounded loose material"),
            next_id: placement.ids.start + 100,
            initial_cells,
            tanks,
            shells: Vec::new(),
            weapons: Weapons::new(),
            prepared_shots: None,
            host_keys: armor::HostKeys::default(),
            bots: Default::default(),
            shot_observations: Vec::new(),
            selected: if config.hillside || config.roof { 1 } else { 0 },
            previous: Controls::default(),
            driving,
            course_goal: config.course.map(|course| {
                driving_lab::TravelGoal::new(course.finish_x(), engine_rapier::tank::DRIVE_SPEED)
            }),
            course_decision: None,
            running_gear: running_gear.try_into().expect("two tanks"),
            manual_drive_armed: false,
            select_used: false,
            pointer_drive: 0.0,
            nudge_drive: 0.0,
            nudge_until: 0,
            flashes: Vec::new(),
            status: "Drive into position, aim and fire. Demo controls both tanks.",
            seat_labels: [None, None],
            external_seats: [None, None],
            terrain_art: std::cell::RefCell::new(render::TerrainArtCache::default()),
        }
    }
    pub(crate) fn is_cpu_controlled(&self, player: usize) -> bool {
        self.external_seats[player].is_none() && self.bot_seat(player)
    }
    /// Who owns the seat, independent of which pilot supplied the previous input.
    pub fn bot_seat(&self, player: usize) -> bool {
        self.grass_experiment().is_none()
            && (self.config.demo || (!self.config.two_player && player != self.selected))
    }
    /// Inserts the sprung tank assembly numbered `index`, upright and at rest
    /// with its hull at `position` in the duel's units.
    pub(crate) fn insert_tank(
        physics: &mut PhysicsWorld,
        config: ScorchedConfig,
        placement: &host::Placement,
        index: usize,
        position: Vec2,
    ) -> (BodyId, engine_rapier::rover::RoverAssembly) {
        let id = PhysicsId::new(placement.ids.start + 10 + index as u64);
        let assembly = suspension::insert_scaled(
            physics,
            id,
            placement.point_to_world(position),
            config.wheel_tuning,
            placement.scale,
        );
        (assembly.bodies()[0], assembly)
    }
    pub fn loose_cells(&self) -> usize {
        self.loose.len()
            + self.response.as_ref().map_or(0, |t| t.dust.cells())
            + self.sediment_cells()
    }
    /// Detached terrain assemblies, excluding the original field and loose grains.
    pub fn fragment_count(&self) -> usize {
        self.terrain.len().saturating_sub(1)
    }
    /// The tanks' new impacts in the step just taken, as contact charges
    /// priced them.
    pub fn contacts(&self) -> &[host::Contact] {
        &self.contact_events
    }
    /// Round impacts during the most recent physics step.
    pub fn impact_events(&self) -> &[host::Impact] {
        &self.impact_events
    }
    pub fn reload_ticks(&self, player: usize) -> u64 {
        self.tanks[player].next_shot.saturating_sub(self.tick)
    }
    pub fn contact_diagnostics(&self) -> host::ContactDiagnostics {
        self.contacts.diagnostics
    }
    pub fn contact_times(&self) -> host::ContactTimes {
        self.contacts.times
    }
    pub fn deposited_cells(&self) -> u64 {
        self.loose.deposited_cells()
            + self.sediment_report().map_or(0, |s| s.packed_cells)
            + self
                .response
                .as_ref()
                .map_or(0, |t| t.dust.totals.packed_cells)
    }
    pub fn settling_diagnostics(&self) -> engine_rapier::terrain::SettlingDiagnostics {
        self.loose.settling_diagnostics()
    }
    pub fn settling_work(&self) -> engine_rapier::terrain::SettlingWork {
        self.loose.settling_work()
    }
    pub fn winner(&self) -> Option<usize> {
        match (self.tanks[0].health > 0.0, self.tanks[1].health > 0.0) {
            (true, false) => Some(0),
            (false, true) => Some(1),
            _ => None,
        }
    }
    pub fn fighting(&self) -> bool {
        self.tanks.iter().all(|t| t.health > 0.0)
    }
    /// Leave the surviving tank available to explore a trial after a collapse.
    pub(super) fn playable(&self, player: usize) -> bool {
        self.fighting() || (self.response.is_some() && self.tanks[player].health > 0.)
    }
    pub(crate) fn barrel(&self, physics: &PhysicsWorld, player: usize) -> Barrel {
        let tank = self.tanks[player];
        let motion = self.motion(physics, tank.body).unwrap();
        Barrel::new(
            motion.position,
            motion.angle,
            self.direction(motion.position, player),
        )
    }
    pub(crate) fn fire(&mut self, physics: &mut PhysicsWorld, player: usize) {
        if self.config.undercut
            || self.config.course.is_some()
            || self.config.drop_height.is_some()
            || self.config.bombardment_seconds > 0
            || !self.firing
            || !self.playable(player)
            || cannon::may_fire(
                self.tick,
                self.tanks[player].next_shot,
                self.shells_of(player),
                self.shells.len(),
            )
            .is_err()
        {
            return;
        }
        if self.lasers().is_some_and(|lasers| lasers[player].enabled) {
            self.fire_laser(physics, player);
            return;
        }
        if self.water_guns().is_some_and(|guns| guns[player].water) {
            self.fire_water(physics, player);
            return;
        }
        if self.dirt_guns().is_some_and(|guns| guns[player].dirt) {
            self.fire_dirt(physics, player);
            return;
        }
        self.launch(physics, player, true);
        self.tanks[player].reloaded_at = self.tick + cannon::RELOAD_TICKS;
        self.tanks[player].next_shot = self.tanks[player].reloaded_at;
    }
    /// How many of `player`'s shells are in flight.
    pub(crate) fn shells_of(&self, player: usize) -> usize {
        self.shells
            .iter()
            .filter(|shell| shell.owner == player)
            .count()
    }
    /// Inserts a physical cannon round body into `physics`, launches it in
    /// `self.weapons`, and tracks it in `self.shells`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn spawn_shell(
        &mut self,
        physics: &mut PhysicsWorld,
        owner: usize,
        position: Vec2,
        velocity: Vec2,
        age: u32,
        flight: Option<bot::Flight>,
        id: u64,
        owner_entity: Option<u64>,
    ) {
        let slot = (0..MAX_SHELLS)
            .find(|&slot| {
                let entity = PhysicsId::new(self.placement.ids.start + 20 + slot as u64);
                !self.shells.iter().any(|shell| shell.body.entity == entity)
            })
            .expect("shell count within MAX_SHELLS");
        let entity = PhysicsId::new(self.placement.ids.start + 20 + slot as u64);
        let body = BodyId::new(entity, BodyRole::PRIMARY);
        let scale = self.placement.scale;
        insert_round(
            physics,
            body,
            self.placement.point_to_world(position),
            velocity * scale,
            scale,
        );
        if age < cannon::CLEARANCE_TICKS && self.retired[owner].is_none() {
            physics.pass_through(entity, self.tanks[owner].body.entity);
        }
        let remaining_ticks = SHELL_LIFETIME_TICKS.saturating_sub(age).max(1);
        self.weapons
            .launch(
                physics,
                armor::shot_spec(id, owner_entity, body, scale, remaining_ticks, true),
            )
            .expect("valid cannon round launch");
        let cpu_shot = flight.is_some() && self.is_cpu_controlled(owner);
        self.shells.push(Shell {
            owner,
            position,
            velocity,
            age,
            flight,
            source: id,
            body,
            cpu_shot,
        });
    }

    /// Lets each flying round pass through its firing tank for its first
    /// `cannon::CLEARANCE_TICKS` ticks and clears that filter once it clears
    /// or its tank retires.
    fn clear_rounds(&self, physics: &mut PhysicsWorld) {
        for shell in &self.shells {
            let tank = self.tanks[shell.owner].body.entity;
            let clearing =
                shell.age < cannon::CLEARANCE_TICKS && self.retired[shell.owner].is_none();
            let passing = physics.passes_through(shell.body.entity);
            if clearing && passing != Some(tank) {
                physics.pass_through(shell.body.entity, tank);
            } else if !clearing && passing.is_some() {
                physics.end_pass_through(shell.body.entity);
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn retire_shell(&mut self, physics: &mut PhysicsWorld, id: u64) {
        if let Some(index) = self.shells.iter().position(|shell| shell.source == id) {
            self.shells.remove(index);
            let _ = self.weapons.retire(physics, id);
            let _ = self.weapons.take_events();
        }
    }

    /// Sweeps a scaled physical cannon round along `barrel` from `pivot` to
    /// `muzzle`, ignoring `shooter`'s own bodies and using the shell query
    /// mask. Shared by firing and plotting so both see off-axis obstacles and
    /// initially obstructed pivots identically.
    pub(crate) fn barrel_sweep(
        &self,
        physics: &PhysicsWorld,
        shooter: PhysicsId,
        barrel: Barrel,
    ) -> Option<BallCastHit> {
        let along = barrel.muzzle - barrel.pivot;
        let length = along.length();
        if length <= 1e-6 {
            return None;
        }
        let mut groups = host::SHELL_QUERY;
        if self.response.is_some() {
            groups.filter &= !response::FINES;
        }
        physics.cast_ball(
            self.placement.point_to_world(barrel.pivot),
            cannon::ROUND_RADIUS * self.placement.scale,
            along,
            BallCastOptions {
                max_distance: length * self.placement.scale,
                include_sensors: false,
                collision_groups: groups,
                exclude_entity: Some(shooter),
            },
        )
    }

    /// Launches a shell from `player`'s barrel as it points, at its speed,
    /// and answers its id. A shell the duel fires records its flight for the
    /// CPUs to learn from and dodge; a host's does not.
    pub(crate) fn launch(
        &mut self,
        physics: &mut PhysicsWorld,
        player: usize,
        recorded: bool,
    ) -> u64 {
        let tank = self.tanks[player];
        let carriage = self.carriage(physics, tank.body).unwrap();
        let barrel = self.barrel(physics, player);
        let along = barrel.muzzle - barrel.pivot;
        let sweep = self.barrel_sweep(physics, tank.body.entity, barrel);
        let blocked = sweep.is_some();
        let position = match sweep {
            Some(hit) => {
                let travel = if hit.status == engine_rapier::world::BallCastStatus::Penetrating {
                    0.0
                } else {
                    (hit.distance / self.placement.scale).clamp(0.0, along.length())
                };
                barrel.pivot + along.normalized() * travel
            }
            None => barrel.muzzle,
        };
        let velocity = cannon::launch_velocity(
            self.direction(self.motion(physics, tank.body).unwrap().position, player),
            tank.speed,
            barrel.pivot,
            carriage,
        );
        let flight =
            recorded.then(|| self.record_launch(physics, player, position, velocity, blocked));
        let owner = Some(tank.body.entity.value());
        let id = self.shots + 1;
        self.spawn_shell(physics, player, position, velocity, 0, flight, id, owner);
        self.tanks[player].shots += 1;
        self.shots += 1;
        id
    }
    pub(crate) fn aim_bot(&mut self, physics: &mut PhysicsWorld, player: usize) {
        let _span = engine_rapier::profile::span("bot_aim");
        if self.calibrated_cpu(player) {
            self.aim_calibrated(physics, player);
            return;
        }
        let origin = self
            .motion(physics, self.tanks[player].body)
            .unwrap()
            .position
            + Vec2::Y;
        let target = self
            .motion(physics, self.tanks[1 - player].body)
            .unwrap()
            .position;
        // A repeatable aiming sweep, not privileged perfect targeting. Ground
        // deformation and intervening loose material can intercept any shot.
        let phase = (self.tanks[player].shots % 5 + self.seed % 5 + player as u64) % 5;
        let angle = (46.0 + phase as f32 * 3.0).to_radians();
        let facing = if target.x >= origin.x { 1.0 } else { -1.0 };
        let direction = cannon::direction(angle, facing, Vec2::Y);
        let target = Vec2::new(
            origin.x + facing * (target.x - origin.x).abs().max(1.0),
            target.y,
        );
        let max_power = self.placement.max_power();
        let speed =
            bot::firing_power(origin, direction, Vec2::ZERO, target, max_power).unwrap_or(40.0);
        self.tanks[player].facing = facing;
        self.tanks[player].elevation = angle;
        self.tanks[player].speed =
            (speed * (0.93 + phase as f32 * 0.025)).clamp(cannon::MIN_POWER, max_power);
    }
    pub(crate) fn adjust_aim(&mut self, player: usize, delta: f32) {
        let moon = self.arena().is_some();
        let tank = &mut self.tanks[player];
        if moon {
            // Pan across local zenith without reversing the motor.
            tank.elevation -= tank.facing * delta;
            if tank.elevation > std::f32::consts::FRAC_PI_2 {
                tank.elevation = std::f32::consts::PI - tank.elevation;
                tank.facing = -tank.facing;
            }
        } else {
            tank.elevation += delta;
        }
    }
    pub(crate) fn clamp_aim(&mut self) {
        self.clamp_aim_for(self.selected);
    }
    pub(crate) fn clamp_aim_for(&mut self, player: usize) {
        let max_power = self.placement.max_power();
        let ceiling = if self.arena().is_some() {
            std::f32::consts::FRAC_PI_2
        } else {
            cannon::MAX_ELEVATION
        };
        let tank = &mut self.tanks[player];
        tank.elevation = tank.elevation.clamp(cannon::MIN_ELEVATION, ceiling);
        tank.speed = tank.speed.clamp(cannon::MIN_POWER, max_power);
    }
    pub(crate) fn prepare_controls(
        &mut self,
        physics: &mut PhysicsWorld,
        drive: f32,
    ) -> Vec<engine_rapier::world::SurfaceDrive> {
        self.prepare_controls_pair(physics, [drive, 0.0])
    }
    pub(crate) fn prepare_controls_pair(
        &mut self,
        physics: &mut PhysicsWorld,
        drives: [f32; 2],
    ) -> Vec<engine_rapier::world::SurfaceDrive> {
        let goal_axis = if self.config.course.is_some()
            && self.config.course_goal_driving
            && self.is_cpu_controlled(0)
            && self.config.demo
            && self.config.cpu_driving
        {
            let mut goal = self.course_goal.take().expect("course has a goal");
            let decision = goal.decide_in(self, physics, 0);
            let axis = decision.axis;
            self.driving[0].diagnostics.mode = decision.mode;
            self.course_decision = Some(decision);
            self.course_goal = Some(goal);
            Some((0, driving_lab::DriveOverride::Goal(axis)))
        } else {
            None
        };
        self.prepare_with_drive_override(
            physics,
            drives,
            goal_axis,
            driving::CURRENT_GROUND_CHECKS,
            driving::CURRENT_SUPPORT_CHECKS,
        )
    }

    // The diagnostic fork changes only one drive axis. Physics, controller
    // history, shot scheduling and the other tank continue from the same clone.
    pub(crate) fn prepare_with_drive_override(
        &mut self,
        physics: &mut PhysicsWorld,
        drives_in: [f32; 2],
        override_axis: Option<(usize, driving_lab::DriveOverride)>,
        ground_checks: [driving::GroundCheckFn; 2],
        support_checks: [driving_lab::SupportCheck; 2],
    ) -> Vec<engine_rapier::world::SurfaceDrive> {
        self.orbit_step(physics);
        self.step_water(physics);
        self.impact_events.clear();
        self.contact_events.clear();
        let drives = self.prepare_driving(
            physics,
            drives_in,
            override_axis,
            ground_checks,
            support_checks,
        );
        if self.config.roof {
            self.advance_roof(physics);
        } else if self.config.hillside {
            self.advance_hillside(physics);
        } else if self.config.drop_height.is_some() {
            if self.tick == 120 {
                physics.set_body_kind(drop_test::BODY, BodyKind::Dynamic, true);
            }
        } else if self.config.undercut {
            if self.tick == 120 {
                self.cut_bank_support(physics);
            }
        } else if self.config.bombardment_seconds > 0 {
            // Health-independent rain exercises the real swept-shell impact
            // path. Later shots encounter the already deformed terrain.
            if self.tick < u64::from(self.config.bombardment_seconds) * u64::from(FIXED_HZ)
                && self.tick.is_multiple_of(120)
                && self.shells.len() < MAX_SHELLS
            {
                let phase = (self.shots % 9 + self.seed % 9) % 9;
                let velocity = Vec2::new(0.0, -8.0);
                let id = self.shots + 1;
                self.spawn_shell(
                    physics,
                    (self.shots % 2) as usize,
                    Vec2::new(-24.0 + phase as f32 * 6.0, 24.0),
                    velocity,
                    10,
                    None,
                    id,
                    None,
                );
                self.shots += 1;
            }
        } else if self.response.is_none()
            && self.config.course.is_none()
            && self.firing
            && self.fighting()
        {
            for (player, support_check) in support_checks.into_iter().enumerate() {
                if let Some(sc) = self.external_seats[player] {
                    if self.playable(player) {
                        self.adjust_aim(
                            player,
                            sc.aim.clamp(-1.0, 1.0) * DT * 40.0_f32.to_radians(),
                        );
                        self.tanks[player].speed += sc.power.clamp(-1.0, 1.0) * DT * 12.0;
                        self.clamp_aim_for(player);
                        if sc.fire {
                            self.fire(physics, player);
                        }
                    }
                    continue;
                }
                self.advance_plot(physics, player);
                if self.is_cpu_controlled(player)
                    && self.tick >= self.tanks[player].next_shot
                    && self.bot_allows_fire(player)
                    && (!self.config.cpu_driving
                        || self.ready_to_shoot(physics, player, support_check))
                {
                    self.aim_bot(physics, player);
                    self.fire(physics, player);
                    self.tanks[player].next_shot = self.tick + 300;
                }
            }
        } else if !self.firing {
            // While a host holds fire, each tank's next shot waits with it.
            for tank in &mut self.tanks {
                tank.next_shot = tank.next_shot.saturating_add(1);
            }
        }
        self.clear_rounds(physics);
        // Carry each round's weight as a single pre-step impulse so its flight
        // follows exact symplectic Euler independent of solver iterations,
        // island merging, or CCD substeps.
        for shell in &self.shells {
            physics.carry_weight(shell.body);
        }
        self.prepared_shots = Some(self.weapons.prepare(physics, DT));
        self.loose.capture_impact_motion(
            physics,
            self.terrain.iter().map(|f| (f.assembly.body(), &f.terrain)),
            DT,
        );
        let started = std::time::Instant::now();
        self.bind_contacts(physics);
        self.contacts.times.bind = started.elapsed();
        drives
    }
    pub(crate) fn finish_step(
        &mut self,
        physics: &mut PhysicsWorld,
        recipients: &mut impl Recipients,
        surfaces: &mut impl ContactSurfaces,
    ) {
        let started = std::time::Instant::now();
        self.span_contact(physics);
        let ground_impact = self.charge_contacts(physics, surfaces);
        self.contacts.times.price = started.elapsed();
        self.loose.sample_impact_contacts(physics);
        let prepared = self.prepared_shots.take();
        if !self.shells.is_empty() {
            let prepared = prepared.unwrap_or_else(|| self.weapons.prepare(physics, DT));
            let pre_shells = std::mem::take(&mut self.shells);
            let post_motions: std::collections::BTreeMap<u64, engine_rapier::world::BodyMotion> =
                pre_shells
                    .iter()
                    .filter_map(|shell| Some((shell.source, self.motion(physics, shell.body)?)))
                    .collect();
            let health_before = self.tanks.map(|tank| tank.health);
            let armor_capacity = armor::armor().remaining_precise();
            let tank_circles = self.tank_circles(physics);
            let entities = self.tanks.map(|tank| tank.body.entity);
            let live_entities =
                std::array::from_fn(|slot| self.retired[slot].is_none().then_some(entities[slot]));
            let scale = self.placement.scale;
            let recipients: &mut dyn Recipients =
                match self.grass.as_deref_mut().filter(|g| g.armed()) {
                    Some(grass) => grass,
                    None => recipients,
                };
            let mut duel_recipients = armor::DuelRecipients::new(
                &mut self.tanks,
                live_entities,
                tank_circles,
                scale,
                &mut self.host_keys,
                recipients,
            );
            duel_recipients.surfaces = self.response.as_deref().map(|trial| response::Surfaces {
                terrain: &self.terrain,
                loose: &self.loose,
                dust: &trial.dust,
            });
            self.weapons
                .settle(prepared, physics, DT, &mut duel_recipients);
            let host_unmodeled = duel_recipients.into_host_unmodeled();
            let events = self.weapons.take_events();
            self.finish_grass_damage(physics, &events);
            let mut summaries = armor::summarize_events(&events, scale, &host_unmodeled);
            let final_health = self.tanks.map(|tank| tank.health);
            let stopped_count = pre_shells
                .iter()
                .filter(|shell| {
                    summaries
                        .get(&shell.source)
                        .is_some_and(|summary| summary.stopped.is_some())
                })
                .count();
            let shell_info: Vec<(PhysicsId, usize, u32, bool)> = pre_shells
                .iter()
                .map(|shell| (shell.body.entity, shell.owner, shell.age, shell.cpu_shot))
                .collect();
            let mut stopped_seen = 0;
            let mut running_health = health_before;
            let mut remaining = Vec::with_capacity(pre_shells.len());
            for mut shell in pre_shells {
                let summary = summaries.remove(&shell.source).unwrap_or_default();
                let target = self
                    .motion(physics, self.tanks[1 - shell.owner].body)
                    .expect("opponent motion")
                    .position;
                if let Some((collider, contact)) = summary.stopped {
                    let world_point = contact.position;
                    stopped_seen += 1;
                    let native_point = self.placement.point_from_world(world_point);
                    if let Some(flight) = &mut shell.flight {
                        flight.observe(shell.position, native_point, target);
                    }
                    self.crater(physics, native_point, world_point);
                    if self.response.is_some()
                        && let Some(&(body, work)) = summary
                            .intercepted
                            .iter()
                            .find(|(id, _)| id.entity == collider.entity)
                    {
                        self.displace(physics, body, contact, work);
                    }
                    let after = if stopped_seen == stopped_count {
                        final_health
                    } else {
                        std::array::from_fn(|slot| {
                            if running_health[slot] > 0.0 {
                                let lost = (100.0 * f64::from(summary.absorbed[slot])
                                    / armor_capacity)
                                    as f32;
                                (running_health[slot] - lost).max(final_health[slot])
                            } else {
                                0.0
                            }
                        })
                    };
                    let damage = std::array::from_fn(|slot| running_health[slot] - after[slot]);
                    running_health = after;
                    self.notify_hits_damage(shell.flight.is_some().then_some(shell.owner), damage);
                    let hit_shell = shell_info
                        .iter()
                        .find(|&&(entity, _, _, _)| entity == collider.entity)
                        .copied();
                    let kind = if hit_shell.is_some() {
                        "shell"
                    } else {
                        struck(self, shell.owner, collider)
                    };
                    // Break lockstep midair CPU-vs-CPU shell-on-shell stalemates
                    // by shifting the later-firing CPU half a reload cycle.
                    let cpu_interception =
                        hit_shell.is_some_and(|(_, other_owner, _, other_cpu)| {
                            other_owner != shell.owner && shell.cpu_shot && other_cpu
                        });
                    if let Some((_, other_owner, other_age, other_cpu)) = hit_shell
                        && other_owner != shell.owner
                        && shell.cpu_shot
                        && other_cpu
                        && self.is_cpu_controlled(shell.owner)
                        && (shell.age < other_age
                            || (shell.age == other_age && shell.owner != self.config.first_to_fire))
                    {
                        self.tanks[shell.owner].next_shot =
                            self.tanks[shell.owner].next_shot.saturating_add(150);
                    }
                    self.impact_events.push(host::Impact {
                        source: host::ShotSource {
                            id: shell.source,
                            owner: entities[shell.owner],
                        },
                        collider,
                        point: world_point,
                        velocity: shell.velocity * scale,
                        ledger: summary.ledger,
                        absorbed: summary.absorbed,
                        pushed: summary.pushed,
                        unmodeled: summary.unmodeled,
                        intercepted: summary.intercepted,
                    });
                    if let Some(grove) = self.grass.as_mut().and_then(|g| g.grove.as_mut()) {
                        grove.wood_hits += u64::from(kind == "wood");
                        grove.last_hit = Some((kind, shell.source));
                    }
                    self.record_outcome(shell, native_point, kind, damage, cpu_interception);
                } else if summary.retired {
                    let end = post_motions
                        .get(&shell.source)
                        .map_or(shell.position, |motion| motion.position);
                    if let Some(flight) = &mut shell.flight {
                        flight.observe(shell.position, end, target);
                    }
                    shell.age += 1;
                    self.record_outcome(shell, end, "expired", [0.0; 2], false);
                } else {
                    let post = post_motions
                        .get(&shell.source)
                        .copied()
                        .or_else(|| self.motion(physics, shell.body));
                    if let Some(motion) = post {
                        if let Some(flight) = &mut shell.flight {
                            flight.observe(shell.position, motion.position, target);
                        }
                        shell.position = motion.position;
                        shell.velocity = motion.linear_velocity;
                    }
                    shell.age += 1;
                    if self.arena().is_none() && !self.placement.bounds.contains(shell.position) {
                        let _ = self.weapons.retire(physics, shell.source);
                        let _ = self.weapons.take_events();
                        let end = shell.position;
                        self.record_outcome(shell, end, "out of bounds", [0.0; 2], false);
                    } else {
                        remaining.push(shell);
                    }
                }
            }
            self.shells = remaining;
            if self.shells.is_empty() && self.grass.is_some() {
                // Keys must stay stable only while a shot can still refer to them.
                self.host_keys = Default::default();
            }
        } else {
            self.finish_grass_damage(physics, &[]);
        }
        if let Some(armor::contacts::TerrainHit {
            target,
            impact,
            receiver,
        }) = ground_impact
        {
            if self.arena().is_some() {
                self.land_fragment(physics, target, impact);
                if let Some((id, hit)) = receiver {
                    self.land_fragment(physics, id, hit);
                }
            } else if target == self.placement.ground() {
                self.chip_ground(physics, impact);
            } else {
                let work = impact.work;
                self.land_fragment(physics, target, impact);
                if let Some((_, bank)) = receiver {
                    self.receive_impact(physics, bank, work);
                }
            }
        }
        self.slump(physics);
        self.fracture_banks(physics);
        self.fracture_impacts(physics);
        self.settle(physics);
        if let Some(trial) = &mut self.response {
            trial.dust.settle(physics, &mut self.terrain[0], self.tick);
            self.weather_seam(physics);
            self.settle_water(physics);
            self.stress_support(physics);
            self.fracture_span(physics);
            self.advance_faults(physics);
            self.load_crossings(physics);
            self.load_structure(physics);
        }
        let moon = self.arena().is_some();
        for (slot, tank) in self.tanks.iter_mut().enumerate() {
            let position = self.placement.point_from_world(
                physics
                    .motion(tank.body)
                    .or(self.retired[slot])
                    .unwrap()
                    .position,
            );
            if !moon && position.y < self.placement.bounds.min.y + 5.0 {
                tank.health = 0.0
            }
        }
        self.tick += 1;
        self.flashes.retain(|(_, tick)| self.tick - tick < 22);
    }
}

impl ScorchedState {
    pub(crate) fn barrel(&self, player: usize) -> Barrel {
        self.duel.barrel(&self.physics, player)
    }
    pub(crate) fn fire(&mut self, player: usize) {
        self.duel.fire(&mut self.physics, player)
    }
    #[cfg(test)]
    pub(crate) fn aim_bot(&mut self, player: usize) {
        self.duel.aim_bot(&mut self.physics, player)
    }
}

impl Duel {
    pub(crate) fn observe(&self, physics: &PhysicsWorld) -> Observation {
        self.observe_with_grass(physics, None)
    }
    pub(super) fn observe_with_grass(
        &self,
        physics: &PhysicsWorld,
        grass: Option<&grass::Trial>,
    ) -> Observation {
        let state = self;
        let motion = |body| {
            let m = state
                .motion(physics, body)
                .expect("retained physical entity");
            [
                m.position.x,
                m.position.y,
                m.angle,
                m.linear_velocity.x,
                m.linear_velocity.y,
                m.angular_velocity,
            ]
        };
        let fields: Vec<_> = state
            .terrain
            .iter()
            .map(|b| (b.id.value(), b.terrain.hash(), motion(b.assembly.body())))
            .collect();
        let grains: Vec<_> = state
            .loose
            .iter()
            .map(|g| (g.body(), g.cell(), motion(g.body())))
            .collect();
        let tanks: Vec<_> = state.tanks.iter().map(|t| (t, motion(t.body))).collect();
        let mut payload = serde_json::json!({
            "seed": state.seed, "tick": state.tick, "shape": format!("{:?}", state.config.shape),
            "limit": state.config.max_grains, "demo": state.config.demo, "selected": state.selected,
            "bombardment_seconds": state.config.bombardment_seconds,
            "settling_hash": state.loose.settling_hash(), "next_id": state.next_id,
            "shots": state.shots, "impacts": state.impacts, "rejected": state.rejected_blasts,
            "deposited": state.deposited_cells(), "fields": fields, "grains": grains,
            "tanks": tanks, "shells": state.shells,
        });
        if state.config.grass == grass::Preset::Pines {
            payload["pine_duel"] = true.into();
        }
        if let Some(grass) = grass {
            payload["grass"] = grass.inspection();
        }
        // Preserve existing observations when the experiment is disabled.
        if let Some(trial) = &state.response {
            payload["dust"] = crate::response::dust::observe(&trial.dust, physics);
            if let Some(flood) = &trial.flood {
                payload["water"] = flood.observe();
            }
            if let Some(lasers) = trial.lasers {
                payload["lasers"] = serde_json::json!(lasers);
            }
            if let Some(d) = &trial.demolition {
                payload["demolition"] = serde_json::json!(d);
            }
            if let Some(c) = &trial.crossing {
                payload["bridge"] = serde_json::json!(c);
            }
            if let Some(f) = state.fault_report() {
                payload["faults"] = serde_json::json!(f);
            }
            if let Some(f) = state.fracture_report() {
                payload["fracture"] = serde_json::json!(f);
            }
            if let Some(press) = state.press_report() {
                payload["press"] = serde_json::json!(press);
            }
            if let Some(seam) = &trial.seam {
                payload["seam"] = serde_json::json!(seam);
            }
            if let Some(cascade) = &trial.cascade {
                payload["cascade"] = serde_json::json!(cascade);
            }
            if let Some(support) = &trial.support {
                payload["support"] = serde_json::json!(support);
            }
            if let Some(guns) = trial.guns {
                payload["dirt_guns"] = serde_json::json!(guns);
            }
        }
        if let Some(course) = state.config.course {
            payload["course"] = serde_json::json!(course);
            // History remains part of replay even while manual/range driving
            // suspends the goal. Only Reset or a new course creates a new goal.
            if state.config.course_goal_driving || state.course_decision.is_some() {
                payload["course_goal_driving"] =
                    serde_json::json!(state.config.course_goal_driving);
                payload["course_goal"] = serde_json::json!(state.course_goal);
                payload["course_decision"] = serde_json::json!(state.course_decision);
            }
        }
        if state.config.roof {
            payload["roof"] = serde_json::json!(true);
        }
        if state.config.hillside {
            payload["hillside"] = serde_json::json!(true);
        }
        if state.config.undercut {
            payload["undercut"] = serde_json::json!(true);
        }
        if let Some(height) = state.config.drop_height {
            payload["drop_height"] = serde_json::json!(height.label());
        }
        if state.config.breakup {
            payload["breakup"] = serde_json::json!(true);
        }
        if state.config.cpu_driving || state.driving.iter().any(|d| d.has_history()) {
            payload["cpu_driving"] = serde_json::json!(state.config.cpu_driving);
            payload["driving"] = serde_json::json!(state.driving);
        }
        if state.config.cpu_footing.iter().any(|enabled| *enabled) {
            payload["cpu_footing"] = serde_json::json!(state.config.cpu_footing);
        }
        if state.config.cpu_dodging.iter().any(|enabled| *enabled) {
            payload["cpu_dodging"] = serde_json::json!(state.config.cpu_dodging);
        }
        if state.config.cpu_policy != [CpuPolicy::Sweep; 2] {
            payload["cpu_policy"] = serde_json::json!(state.config.cpu_policy);
            payload["bots"] = serde_json::json!(state.bots);
            payload["flight_observations"] =
                serde_json::json!(state.shells.iter().map(|s| s.flight).collect::<Vec<_>>());
            payload["shot_observations"] = serde_json::json!(state.shot_observations);
        }
        if state.config.wheel_tuning != WheelTuning::REFERENCE {
            payload["wheel_tuning"] = serde_json::json!(state.config.wheel_tuning);
        }
        payload["wheel_motion"] = serde_json::json!(
            state
                .running_gear
                .iter()
                .enumerate()
                .map(|(slot, gear)| {
                    (state.retired[slot].is_none()).then(|| gear.bodies().map(motion))
                })
                .collect::<Vec<_>>()
        );
        Observation {
            payload: serde_json::to_vec(&payload).expect("finite scenario observation"),
        }
    }
}
