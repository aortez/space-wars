//! A rotating, destructible planetary launch pad built from pegged timber
//! sills bridging an excavated exhaust pit, using the canonical `LaunchCradle`
//! and `VerticalFlight` from `engine-rapier`.
use super::*;
use engine_material::{Beam, Connection, WOOD};
use engine_rapier::{
    spaceling::{
        joinery::{LaunchCradle, TimberPeg, VerticalFlight},
        shelter::{
            build::{FLOORBOARD_HALF, Fastening},
            launch::{LaunchView, Launcher},
        },
    },
    thruster::{self, PropellantTank, Thruster, tank},
    tree::{DRAG, LooseWood},
    world::{
        BodyMotion, BodySpec, ColliderId, ColliderRole, ConnectionSpec, JointId, JointRole,
        PhysicsWorld,
    },
};
use engine_terrain::{Brush, EditMode, TerrainEdit};

pub(crate) const LEFT_SILL: PhysicsId = PhysicsId::new(43_000);
pub(crate) const RIGHT_SILL: PhysicsId = PhysicsId::new(43_001);
pub(crate) const TABLE: PhysicsId = PhysicsId::new(43_002);
pub(crate) const STOP: PhysicsId = PhysicsId::new(43_003);
pub(crate) const BOARD: PhysicsId = PhysicsId::new(43_004);
pub(crate) const MOTOR: PhysicsId = PhysicsId::new(43_005);
pub(crate) const CHEEK: PhysicsId = PhysicsId::new(43_006);
pub(crate) const TANK: PhysicsId = PhysicsId::new(43_007);
pub(crate) const FEEDSTOCK: [PhysicsId; 2] = [PhysicsId::new(43_008), PhysicsId::new(43_009)];

const SILL_HALF: Vec2 = Vec2::new(0.75, 0.10);
const SILL_TOP: f32 = 2. * SILL_HALF.y;
const VENT_HALF: f32 = 0.112;
const SLOT: f32 = thruster::HALF.y + 0.002;
const STOP_OFFSET: f32 = 0.2495;
const STEP: Duration = Duration::from_nanos(16_666_667);

#[derive(Debug, Clone)]
pub(crate) struct Launch {
    pub(crate) sills: [TimberPeg; 2],
    pub(crate) cradle: LaunchCradle,
    pub(crate) jet: Thruster,
    pub(crate) tank: Option<PropellantTank>,
    pub(crate) feedstock: Vec<LooseWood>,
    pub(crate) flight: Option<VerticalFlight>,
    tool: Fastening,
    trigger: bool,
    burning: bool,
    origin_radius: f32,
    apogee: f32,
    speed: f32,
    escape_speed: f32,
    specific_energy: f32,
    escaped: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct TankObservation {
    pub position: Vec2,
    pub angle: f32,
    pub fuel: f32,
    pub capacity: f32,
    pub mass: f32,
    pub burn_seconds: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct LaunchObservation {
    pub motor: Vec2,
    pub angle: f32,
    pub remaining: f32,
    pub burning: bool,
    pub airborne: bool,
    pub mounted: bool,
    pub restrained: bool,
    pub ready: bool,
    pub proof_ready: bool,
    pub exhaust_clear: bool,
    pub broken: bool,
    pub sills: [Option<Vec2>; 2],
    pub guides: [Option<Vec2>; 2],
    pub clamp: Option<(Vec2, f32)>,
    pub restraint: Option<Vec2>,
    pub hand: Option<Vec2>,
    pub progress: f32,
    pub withdrawing: bool,
    pub pressing_fuel: bool,
    pub height: f32,
    pub apogee: f32,
    pub tank: Option<TankObservation>,
    pub feedstock_count: usize,
    pub speed: f32,
    pub escape_speed: f32,
    pub specific_energy: f32,
    pub escaped: bool,
}

fn solid(wood: LooseWood) -> ColliderId {
    ColliderId::new(wood.body.entity, ColliderRole::PRIMARY, 0)
}

fn insert_wood_at(
    state: &mut SurfaceSortieState,
    id: PhysicsId,
    half: Vec2,
    position: Vec2,
    angle: f32,
    frame: motion::SurfaceFrame,
) -> Option<LooseWood> {
    let wood = LooseWood {
        body: physics::primary_body(id),
        half,
        rounded: false,
    };
    let body = BodySpec {
        position,
        angle,
        linear_velocity: motion::point_velocity(frame, position),
        angular_velocity: frame.angular_velocity,
        ccd_enabled: true,
        ..Default::default()
    };
    if !wood.insert(&mut state.world.physics.world, body) {
        return None;
    }
    state.world.terrain.wood.insert(id, wood);
    Some(wood)
}

impl SurfaceSortieScenario {
    /// Start the opt-in planetary launch trial on the rotating, destructible
    /// 60 m planet with an excavated exhaust pit, two anchored timber sills
    /// forming the vent throat, loose pad guides, a workshop-equivalent nose
    /// board, and a seated salvaged thruster.
    pub fn init_launch_trial(seed: u64) -> Option<SurfaceSortieState> {
        Self::init_pad_trial(seed, false)
    }

    /// Start the opt-in planetary escape trial: same rotating, destructible
    /// 60 m planet and timber launch pad, but with a spent 0.0 s salvaged
    /// thruster, a dry 12.5 kg `PropellantTank`, and two 11.25 kg workshop
    /// floorboards staged on the left sill for mass-conserving refueling.
    pub fn init_escape_trial(seed: u64) -> Option<SurfaceSortieState> {
        Self::init_pad_trial(seed, true)
    }

    fn init_pad_trial(seed: u64, escape: bool) -> Option<SurfaceSortieState> {
        let mut s =
            Self::init_material_surface(seed, 1, engine_terrain::TerrainSurface::Interpolated);
        // Use the 1 m world-scale solver tolerance (matching Spaceling Lab and
        // Clock) instead of Spacewars' legacy 10 m ship-scale length_unit so
        // 1 cm bearing lips aren't smaller than Rapier's allowed_linear_error.
        s.world.physics.world.set_length_unit(1.0);
        s.claims.clear();
        s.enable_loose_terrain();
        s.pilots[0].recovery = None;
        s.world.ships[0].dead = true;
        s.world.ships[0].life = 0.;
        Self::step(&mut s, &[], STEP);

        // Excavate a real 1 m-cell exhaust pit in destructible planet rock.
        let frame = s.planet_motion(0);
        let up = Vec2::new(0.8, 0.6);
        let center_hit = s.world.physics.material_ground_ray(
            0,
            frame.position + up * (SURFACE_RADIUS + 2.),
            -up,
            5.,
        )?;
        let local_surface = (center_hit.point - frame.position).rotate_radians(-frame.angle);
        let local_up = up.rotate_radians(-frame.angle);
        let edits: Vec<_> = {
            let field = &s.world.terrain.planets.get(&0)?.field;
            // Excavate a narrow mouth so the rock banks at ±0.86 m stay intact,
            // opening into a wider underground exhaust chamber below.
            [(0.45, 0), (1.35, 0), (1.95, 1), (2.45, 1)]
                .into_iter()
                .filter_map(|(depth, radius)| {
                    Some((
                        field.local_to_cell(local_surface - local_up * depth)?,
                        radius,
                    ))
                })
                .collect()
        };
        for (cell, radius) in edits {
            s.world
                .queue_planet_edit(
                    0,
                    TerrainEdit {
                        brush: Brush::Circle {
                            center: cell,
                            radius,
                        },
                        mode: EditMode::Remove,
                    },
                )
                .ok()?;
        }
        for _ in 0..3 {
            Self::step(&mut s, &[], STEP);
        }

        // Measure the surviving rock banks on both sides of the excavated pit
        // and lay two timber cribbing sills anchored to bedrock to form the
        // 23 cm vent throat.
        let frame = s.planet_motion(0);
        let pad_up = local_up.rotate_radians(frame.angle);
        let right = Vec2::new(pad_up.y, -pad_up.x);
        let left_sill_half = if escape {
            Vec2::new(0.95, SILL_HALF.y)
        } else {
            SILL_HALF
        };
        let sill_xs = [-VENT_HALF - left_sill_half.x, VENT_HALF + SILL_HALF.x];
        let bank_hits = [sill_xs[0], sill_xs[1]].map(|x| {
            s.world.physics.material_ground_ray(
                0,
                frame.position + pad_up * (SURFACE_RADIUS + 3.) + right * x,
                -pad_up,
                6.,
            )
        });
        let [Some(left_hit), Some(right_hit)] = bank_hits else {
            return None;
        };
        let base_r = (left_hit.point - frame.position)
            .dot(pad_up)
            .max((right_hit.point - frame.position).dot(pad_up));
        let pad_origin = frame.position + pad_up * base_r;
        let pad_angle = rotation_for_direction(pad_up);
        let upright_angle = libm::atan2f(pad_up.y, pad_up.x);
        let ground = s.world.terrain.planets.get(&0)?.assembly.body();

        let left_sill = insert_wood_at(
            &mut s,
            LEFT_SILL,
            left_sill_half,
            pad_origin + right * sill_xs[0] + pad_up * SILL_HALF.y,
            pad_angle,
            frame,
        )?;
        let right_sill = insert_wood_at(
            &mut s,
            RIGHT_SILL,
            SILL_HALF,
            pad_origin + right * sill_xs[1] + pad_up * SILL_HALF.y,
            pad_angle,
            frame,
        )?;
        for sill in [left_sill, right_sill] {
            s.world.physics.world.set_damping(sill.body, DRAG, DRAG);
        }
        let sill_pegs = [(left_sill, left_hit), (right_sill, right_hit)].map(|(piece, hit)| {
            let foot = JointId::new(piece.body.entity, JointRole::PRIMARY);
            s.world
                .physics
                .world
                .insert_connection(
                    foot,
                    ConnectionSpec {
                        root_body: ground,
                        body: piece.body,
                        root: hit.point,
                        axis: pad_up,
                        connection: Connection::new(WOOD, Beam::new(0.40, 0.35, SILL_TOP))
                            .expect("valid sill beam"),
                        bends: false,
                    },
                )
                .ok()?;
            Some(TimberPeg {
                timber: piece,
                support: hit.collider,
                foot,
            })
        });
        let [Some(left_peg), Some(right_peg)] = sill_pegs else {
            return None;
        };

        let table_half = Vec2::new(0.151, thruster::HALF.x);
        // Tall enough to catch the nose payload cleanly without extending above
        // it where Coriolis drift would snag the rising craft on a rotating
        // planet. The taller propellant tank only needs a 3 cm catch lip above
        // the loading table so it clears the stop cleanly under lower initial TWR.
        let stop_half = if escape {
            Vec2::new(0.16, 0.195)
        } else {
            Vec2::new(0.16, 0.22)
        };
        let table = insert_wood_at(
            &mut s,
            TABLE,
            table_half,
            pad_origin + right * (-SLOT - table_half.x) + pad_up * (SILL_TOP + table_half.y),
            pad_angle,
            frame,
        )?;
        let stop = insert_wood_at(
            &mut s,
            STOP,
            stop_half,
            pad_origin + right * (STOP_OFFSET + stop_half.x) + pad_up * (SILL_TOP + stop_half.y),
            pad_angle,
            frame,
        )?;
        // Right guide cheek bracing the motor casing opposite the loading
        // table, 3 mm below the nose (matching Spaceling Lab's launch cradle)
        // so the payload slides flush to the stop without rocking.
        let cheek_half = Vec2::new(
            (STOP_OFFSET - 0.002 - SLOT) * 0.5,
            thruster::HALF.x - 0.0015,
        );
        let cheek_x = SLOT + cheek_half.x;
        let cheek = insert_wood_at(
            &mut s,
            CHEEK,
            cheek_half,
            pad_origin + right * cheek_x + pad_up * (SILL_TOP + cheek_half.y),
            pad_angle,
            frame,
        )?;
        for anchored in [table, stop, cheek] {
            s.world.physics.world.set_damping(anchored.body, DRAG, DRAG);
        }
        s.world
            .physics
            .world
            .insert_connection(
                JointId::new(CHEEK, JointRole::PRIMARY),
                ConnectionSpec {
                    root_body: right_sill.body,
                    body: cheek.body,
                    root: pad_origin + right * cheek_x + pad_up * SILL_TOP,
                    axis: pad_up,
                    connection: Connection::new(
                        WOOD,
                        Beam::new(0.10, cheek_half.x * 2., cheek_half.y * 2.),
                    )
                    .expect("valid cheek beam"),
                    bends: false,
                },
            )
            .ok()?;
        let (board, tank, feedstock, jet, restraint) = if escape {
            let tank_pos =
                pad_origin + right * -0.38 + pad_up * (SILL_TOP + 2. * table_half.y + tank::HALF.x);
            let tank = PropellantTank::insert(
                &mut s.world.physics.world,
                TANK,
                BodyMotion {
                    position: tank_pos,
                    angle: upright_angle,
                    linear_velocity: motion::point_velocity(frame, tank_pos),
                    angular_velocity: frame.angular_velocity,
                },
                0.0,
            )?;
            let mut feedstock = Vec::with_capacity(FEEDSTOCK.len());
            for (i, id) in FEEDSTOCK.into_iter().enumerate() {
                let piece = insert_wood_at(
                    &mut s,
                    id,
                    FLOORBOARD_HALF,
                    pad_origin
                        + right * -1.72
                        + pad_up * (SILL_TOP + (2 * i + 1) as f32 * FLOORBOARD_HALF.x),
                    upright_angle,
                    frame,
                )?;
                feedstock.push(piece);
            }
            let motor_pos = pad_origin + pad_up * (SILL_TOP + thruster::HALF.x);
            let jet = Thruster::insert_with_charge(
                &mut s.world.physics.world,
                MOTOR,
                BodyMotion {
                    position: motor_pos,
                    angle: upright_angle,
                    linear_velocity: motion::point_velocity(frame, motor_pos),
                    angular_velocity: frame.angular_velocity,
                },
                0.0,
            )?;
            let payload = tank.as_payload();
            (
                payload,
                Some(tank),
                feedstock,
                jet,
                JointId::new(TANK, JointRole::PRIMARY),
            )
        } else {
            let board = insert_wood_at(
                &mut s,
                BOARD,
                FLOORBOARD_HALF,
                pad_origin
                    + right * -0.38
                    + pad_up * (SILL_TOP + 2. * table_half.y + FLOORBOARD_HALF.x),
                upright_angle,
                frame,
            )?;
            let motor_pos = pad_origin + pad_up * (SILL_TOP + thruster::HALF.x);
            let jet = Thruster::insert(
                &mut s.world.physics.world,
                MOTOR,
                BodyMotion {
                    position: motor_pos,
                    angle: upright_angle,
                    linear_velocity: motion::point_velocity(frame, motor_pos),
                    angular_velocity: frame.angular_velocity,
                },
            )?;
            (
                board,
                None,
                Vec::new(),
                jet,
                JointId::new(BOARD, JointRole::PRIMARY),
            )
        };
        let motor_pos = pad_origin + pad_up * (SILL_TOP + thruster::HALF.x);
        let cradle = LaunchCradle {
            guides: [
                TimberPeg {
                    timber: table,
                    support: solid(left_sill),
                    foot: JointId::new(TABLE, JointRole::PRIMARY),
                },
                TimberPeg {
                    timber: stop,
                    support: solid(right_sill),
                    foot: JointId::new(STOP, JointRole::PRIMARY),
                },
            ],
            board,
            clamp: JointId::new(MOTOR, JointRole::PRIMARY),
            restraint,
        };
        let origin_radius = motor_pos.distance_to(frame.position);
        s.world.terrain.launch = Some(Box::new(Launch {
            sills: [left_peg, right_peg],
            cradle,
            jet,
            tank,
            feedstock,
            flight: None,
            tool: Fastening::default(),
            trigger: false,
            burning: false,
            origin_radius,
            apogee: 0.,
            speed: 0.,
            escape_speed: 0.,
            specific_energy: 0.,
            escaped: false,
        }));

        let spec = SurfaceSortieState::spec();
        let center = pad_origin + right * 0.92 + pad_up * (SILL_TOP + spec.half_height() + 0.02);
        let body = SpacelingAssembly::insert(
            &mut s.world.physics.world,
            pilot_physics_id(PlayerId::PLAYER_1),
            center,
            pad_angle,
            spec,
        )?;
        s.world.physics.world.set_velocity(
            body.body(),
            motion::point_velocity(frame, center),
            frame.angular_velocity,
            true,
        );
        s.pilots[0].set_on_foot(body);
        s.pilots[0].facing = -1.;
        s.enable_jetpacks();
        s.world.physics.material_queries_dirty = true;
        for _ in 0..45 {
            Self::step(&mut s, &[], STEP);
        }
        Some(s)
    }
}

impl SurfaceSortieAction {
    /// The planetary launch trial uses the same tool (J / RB) and valve
    /// (K / pad X) buttons as the Spacewars workshop.
    pub fn with_launch(self, player: PlayerId, tool: bool, fire: bool) -> [Action; 3] {
        self.with_workshop(player, tool, fire)
    }
}

impl Launch {
    pub(crate) fn height(&self, world: &PhysicsWorld, planet_center: Vec2) -> f32 {
        world.motion(self.jet.body()).map_or(0., |pose| {
            pose.position.distance_to(planet_center) - self.origin_radius
        })
    }

    pub(crate) fn burn(
        &mut self,
        pilot: Option<&SurfacePilot>,
        world: &mut PhysicsWorld,
        planet_center: Vec2,
        dt: f32,
    ) {
        let held = std::mem::take(&mut self.trigger);
        self.burning = if !held {
            false
        } else if let Some(flight) = &self.flight {
            // Releasing the valve in flight cuts the burn; no second ignition.
            self.burning && flight.fire_with_tank(world, &mut self.jet, self.tank.as_mut(), dt) > 0.
        } else if let Some(body) = pilot.and_then(SurfacePilot::body) {
            if self.cradle.restrained(world) {
                self.cradle
                    .proof_fire_with_tank(body, world, &mut self.jet, self.tank.as_mut(), dt)
                    > 0.
            } else {
                self.flight = self.cradle.ignite_with_tank(
                    body,
                    world,
                    &mut self.jet,
                    self.tank.as_mut(),
                    dt,
                );
                if self.flight.is_some()
                    && let Some(pose) = world.motion(self.jet.body())
                {
                    self.origin_radius = pose.position.distance_to(planet_center);
                    self.apogee = 0.;
                    self.escaped = false;
                }
                self.flight.is_some()
            }
        } else {
            false
        };
    }

    pub(crate) fn record_flight(
        &mut self,
        world: &PhysicsWorld,
        planet: &PlanetState,
        planet_vel: Vec2,
        dt: f32,
    ) {
        let Some(pose) = world.motion(self.jet.body()) else {
            return;
        };
        let rel_pos = pose.position - planet.position;
        let radius = rel_pos.length();
        if radius > 1e-4 && dt > 0.0 {
            let mu = crate::GRAVITY * planet.mass / dt;
            let rel_vel = pose.linear_velocity - planet_vel;
            self.speed = rel_vel.length();
            self.escape_speed = libm::sqrtf(2.0 * mu / radius);
            self.specific_energy = 0.5 * self.speed * self.speed - mu / radius;
            let outward = rel_vel.dot(rel_pos / radius);
            self.escaped = self.flight.is_some() && self.specific_energy > 0.0 && outward > 0.0;
        }
        if self.flight.is_some() {
            let h = radius - self.origin_radius;
            if h > self.apogee {
                self.apogee = h;
            }
        }
    }
}

impl SurfaceSortieState {
    pub fn is_launch_trial(&self) -> bool {
        self.world.terrain.launch.is_some()
    }

    pub fn is_escape_trial(&self) -> bool {
        self.world
            .terrain
            .launch
            .as_ref()
            .is_some_and(|pad| pad.tank.is_some())
    }

    fn launch_view(&self) -> Option<LaunchView<'_>> {
        let pad = self.world.terrain.launch.as_ref()?;
        Some(LaunchView {
            cradle: pad.cradle,
            jet: &pad.jet,
            tank: pad.tank.as_ref(),
            feedstock: &pad.feedstock,
            airborne: pad.flight.is_some(),
        })
    }

    /// Hand off a launch or escape pad to the canonical autonomous `Launcher`
    /// controller without altering the pilot's grip or the physics world.
    pub fn launch_controller(&self) -> Option<Launcher> {
        let view = self.launch_view()?;
        Some(Launcher::resume(
            view,
            self.pilots.first()?.body()?,
            &self.world.physics.world,
        ))
    }

    /// Compute one 60 Hz action packet from the canonical `Launcher` using
    /// only ordinary on-foot hand, tool, and valve controls.
    pub fn launcher_actions(&self, launcher: &mut Launcher) -> Option<[Action; 3]> {
        let view = self.launch_view()?;
        let pilot = self.pilots.first()?;
        let input = launcher.decide(
            view,
            pilot.body()?,
            &self.world.physics.world,
            pilot.facing,
            STEP.as_secs_f32(),
        );
        Some(SurfaceSortieAction::from_hand(input).with_launch(
            pilot.owner,
            launcher.tool_held(),
            launcher.fire_held(),
        ))
    }

    pub fn launch(&self, player: usize) -> Option<LaunchObservation> {
        let pad = self.world.terrain.launch.as_ref()?;
        let world = &self.world.physics.world;
        let pose = world.motion(pad.jet.body())?;
        let pilot = self.pilots.get(player)?.body()?;
        let planet_center = self.world.planets[0].position;
        let queries_ok = !self.world.physics.material_queries_dirty;
        let mounted = pad.cradle.mounted(world, &pad.jet);
        let restrained = pad.cradle.restrained(world);
        let all_joints = [
            pad.sills[0].foot,
            pad.sills[1].foot,
            pad.cradle.guides[0].foot,
            pad.cradle.guides[1].foot,
            pad.cradle.clamp,
            pad.cradle.restraint,
        ];
        let tank = pad.tank.as_ref().and_then(|t| {
            let p = world.motion(t.body())?;
            Some(TankObservation {
                position: p.position,
                angle: p.angle,
                fuel: t.fuel(),
                capacity: t.capacity(),
                mass: t.mass(),
                burn_seconds: t.burn_seconds(),
            })
        });
        let remaining =
            pad.jet.remaining() + pad.tank.as_ref().map_or(0.0, PropellantTank::burn_seconds);
        Some(LaunchObservation {
            motor: pose.position,
            angle: pose.angle,
            remaining,
            burning: pad.burning,
            airborne: pad.flight.is_some(),
            mounted,
            restrained,
            ready: queries_ok
                && pad.flight.is_none()
                && pad
                    .cradle
                    .ready_with_tank(pilot, world, &pad.jet, pad.tank.as_ref()),
            proof_ready: queries_ok
                && pad.flight.is_none()
                && pad
                    .cradle
                    .proof_ready_with_tank(pilot, world, &pad.jet, pad.tank.as_ref()),
            exhaust_clear: queries_ok && pad.jet.exhaust_clear(world),
            broken: all_joints
                .into_iter()
                .any(|id| world.connection(id).is_some_and(|c| c.failure.is_some())),
            sills: pad
                .sills
                .map(|sill| world.connection_pose(sill.foot).map(|p| p.0)),
            guides: pad
                .cradle
                .guides
                .map(|guide| world.connection_pose(guide.foot).map(|p| p.0)),
            clamp: world.connection_pose(pad.cradle.clamp),
            restraint: world.connection_pose(pad.cradle.restraint).map(|p| p.0),
            hand: pad.tool.hand(),
            progress: pad.tool.progress(),
            withdrawing: pad.tool.withdrawing(),
            pressing_fuel: pad.tool.pressing_fuel(),
            height: pad.height(world, planet_center),
            apogee: pad.apogee,
            tank,
            feedstock_count: pad.feedstock.len(),
            speed: pad.speed,
            escape_speed: pad.escape_speed,
            specific_energy: pad.specific_energy,
            escaped: pad.escaped,
        })
    }

    pub(super) fn control_launch(&mut self, player: usize, dt: f32) {
        let mining = self.mining_observation(player).is_some_and(|m| m.held);
        let pilot = &mut self.pilots[player];
        let physics = &mut self.world.physics;
        let terrain = &mut self.world.terrain;
        let Some(pad) = terrain.launch.as_mut() else {
            return;
        };
        let world = &mut physics.world;
        let input = pilot.input;
        let tool = pilot.wing_input;
        let fire = self.damage.held[player];
        let Occupancy::OnFoot(body) = &mut pilot.occupancy else {
            pad.tool.interrupt(tool);
            return;
        };
        if !pilot.controls_armed
            || physics.material_queries_dirty
            || mining
            || input.brake_held
            || input.interact_held
            || input.claim_held
            || input.primary_held
            || tool == fire
        {
            pad.tool.interrupt(tool);
            return;
        }
        if fire {
            pad.tool.interrupt(false);
            pad.trigger = pad.flight.is_some() || input.horizontal == 0.;
            return;
        }
        if pad.flight.is_some() {
            pad.tool.interrupt(tool);
            return;
        }
        if let Some(consumed) = pad.tool.work_launch_with_press(
            pad.cradle,
            &pad.jet,
            pad.tank.as_mut(),
            &pad.feedstock,
            body,
            world,
            pilot.facing,
            true,
            dt,
        ) {
            pad.feedstock.retain(|p| p.body.entity != consumed);
            terrain.wood.remove(&consumed);
        }
    }
}

#[cfg(test)]
mod tests;
