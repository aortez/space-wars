//! One recovered motor, a half log and a pilot. The hand and the
//! fastenings own every change of mounting, including the turn for sawing.
use super::*;
use engine_rapier::{
    spaceling::{
        joinery::{PlankCut, TestStand, TimberPeg},
        shelter::{
            build::Fastening,
            mill::{RoofMill, Sawyer},
        },
    },
    thruster::{self, Thruster},
    tree::LooseWood,
    world::{BodyMotion, JointId, JointRole, PhysicsWorld, RayCastOptions},
};

const STOCK: PhysicsId = PhysicsId::new(42_000);
const MOTOR: PhysicsId = PhysicsId::new(42_001);
const FIRST_DECK: u64 = 42_002;
const STEP: Duration = Duration::from_nanos(16_666_667);

#[derive(Debug, Clone)]
pub(crate) struct Workshop {
    pub(crate) mill: RoofMill,
    tool: Fastening,
    trigger: bool,
    burning: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct WorkshopObservation {
    pub motor: Vec2,
    pub angle: f32,
    pub remaining: f32,
    pub burning: bool,
    pub ready: bool,
    pub carrying_motor: bool,
    pub foot: Option<Vec2>,
    pub clamp: Option<(Vec2, f32)>,
    pub low: bool,
    pub broken: bool,
    pub cuts: usize,
    pub board_pins: [Option<Vec2>; 3],
    pub hand: Option<Vec2>,
    pub progress: f32,
    pub sawing: bool,
    pub withdrawing: bool,
}

impl SurfaceSortieScenario {
    pub fn init_workshop_trial(seed: u64) -> Option<SurfaceSortieState> {
        let mut s =
            Self::init_material_surface(seed, 1, engine_terrain::TerrainSurface::Interpolated);
        s.claims.clear();
        s.enable_loose_terrain();
        s.pilots[0].recovery = None;
        s.world.ships[0].dead = true;
        s.world.ships[0].life = 0.;
        Self::step(&mut s, &[], STEP);

        // As in the shelter trial, put the raw block across a chunk seam.
        // Peg from the right so the bare end stays accessible to the sawyer.
        let frame = s.planet_motion(0);
        let up = Vec2::new(0.8, 0.6);
        let right = Vec2::new(up.y, -up.x);
        let hit = |x: f32| {
            s.world.physics.material_ground_ray(
                0,
                frame.position + up * (SURFACE_RADIUS + 2.) + right * (x + 0.24),
                -up,
                5.,
            )
        };
        let base = hit(0.)?;
        let boots = hit(0.63)?;
        let bell = hit(-2.25)?;
        s.lay_wood(
            STOCK.value(),
            Vec2::splat(0.25),
            base.point + base.normal * 0.275,
            base.normal,
        )?;
        let stand = TestStand {
            timber: s.world.terrain.wood[&STOCK],
            support: base.collider,
            foot: JointId::new(MOTOR, JointRole::new(1)),
            clamp: JointId::new(MOTOR, JointRole::PRIMARY),
        };
        let world = &mut s.world.physics.world;
        world.set_damping(
            stand.timber.body,
            engine_rapier::tree::DRAG,
            engine_rapier::tree::DRAG,
        );
        let position = bell.point + bell.normal * (thruster::HALF.y + 0.025);
        let jet = Thruster::insert(
            world,
            MOTOR,
            BodyMotion {
                position,
                angle: rotation_for_direction(bell.normal),
                linear_velocity: motion::point_velocity(frame, position),
                angular_velocity: frame.angular_velocity,
            },
        )?;
        s.world.terrain.workshop = Some(Box::new(Workshop {
            mill: RoofMill::new(stand, jet),
            tool: Fastening::default(),
            trigger: false,
            burning: false,
        }));
        let spec = SurfaceSortieState::spec();
        let center = boots.point + up * (spec.half_height() + 0.04);
        let body = SpacelingAssembly::insert(
            world,
            pilot_physics_id(PlayerId::PLAYER_1),
            center,
            rotation_for_direction(up),
            spec,
        )?;
        world.set_velocity(
            body.body(),
            motion::point_velocity(frame, center),
            frame.angular_velocity,
            true,
        );
        s.pilots[0].set_on_foot(body);
        s.pilots[0].facing = -1.;
        s.enable_jetpacks();
        s.world.physics.material_queries_dirty = true;
        for _ in 0..60 {
            Self::step(&mut s, &[], STEP);
        }
        Some(s)
    }
}

impl SurfaceSortieAction {
    /// The trial uses the existing on-foot tool and impact buttons.
    pub fn with_workshop(self, player: PlayerId, tool: bool, fire: bool) -> [Action; 3] {
        let [input, wings] = self.with_fastening(player, tool);
        let valve = impact::SurfaceImpactAction {
            held: fire,
            kind: if tool {
                impact::ImpactKind::Heavy
            } else {
                impact::ImpactKind::Light
            },
            oblique: false,
        };
        [input, wings, valve.encode(player)]
    }
}

fn board_pin(board: LooseWood) -> JointId {
    JointId::new(board.body.entity, JointRole::PRIMARY)
}

impl Workshop {
    // The gravity pass resets all user forces. Fire only after that reset
    // and recheck the actual clamp, anchor and exhaust on every step.
    pub(crate) fn proof_burn(
        &mut self,
        pilot: Option<&SurfacePilot>,
        world: &mut PhysicsWorld,
        dt: f32,
    ) {
        self.burning = std::mem::take(&mut self.trigger)
            && pilot.and_then(SurfacePilot::body).is_some_and(|body| {
                self.mill
                    .stand
                    .test_fire(body, world, &mut self.mill.jet, dt)
                    > 0.
            });
    }
}

impl SurfaceSortieState {
    pub fn is_workshop_trial(&self) -> bool {
        self.world.terrain.workshop.is_some()
    }

    pub fn workshop(&self, player: usize) -> Option<WorkshopObservation> {
        let shop = self.world.terrain.workshop.as_ref()?;
        let mill = &shop.mill;
        let world = &self.world.physics.world;
        let pose = world.motion(mill.jet.body())?;
        let stand = mill.stand;
        let clamp = world.connection_pose(stand.clamp);
        let low = clamp.is_some_and(|(_, angle)| {
            Vec2::from_radians(angle).dot(Vec2::from_radians(pose.angle)) < -0.99
        });
        let pilot = self.pilots.get(player)?.body()?;
        Some(WorkshopObservation {
            motor: pose.position,
            angle: pose.angle,
            remaining: mill.jet.remaining(),
            burning: shop.burning,
            ready: !self.world.physics.material_queries_dirty
                && stand.test_ready(pilot, world, &mill.jet),
            carrying_motor: pilot
                .grip(world)
                .is_some_and(|grip| grip.collider == mill.jet.collider()),
            foot: world.connection_pose(stand.foot).map(|p| p.0),
            clamp,
            low,
            broken: [stand.foot, stand.clamp]
                .into_iter()
                .any(|id| world.connection(id).is_some_and(|c| c.failure.is_some())),
            cuts: mill.planks.len(),
            board_pins: std::array::from_fn(|i| {
                world
                    .connection_pose(board_pin(*mill.planks.get(i)?))
                    .map(|p| p.0)
            }),
            hand: shop.tool.hand(),
            progress: shop.tool.progress(),
            sawing: shop.tool.sawing(),
            withdrawing: shop.tool.withdrawing(),
        })
    }

    /// Hand off an assembled mill without changing the grip or the world.
    pub fn workshop_sawyer(&self) -> Option<Sawyer> {
        let mill = &self.world.terrain.workshop.as_ref()?.mill;
        Some(Sawyer::resume(
            mill,
            self.pilots.first()?.body()?,
            &self.world.physics.world,
        ))
    }

    pub fn sawyer_actions(&self, sawyer: &mut Sawyer) -> Option<[Action; 3]> {
        let mill = &self.world.terrain.workshop.as_ref()?.mill;
        let pilot = self.pilots.first()?;
        let input = sawyer.decide(
            mill.view(),
            pilot.body()?,
            &self.world.physics.world,
            pilot.facing,
            STEP.as_secs_f32(),
        );
        Some(SurfaceSortieAction::from_hand(input).with_workshop(
            pilot.owner,
            sawyer.tool_held(),
            false,
        ))
    }

    pub(super) fn control_workshop(&mut self, player: usize, dt: f32) {
        let mining = self.mining_observation(player).is_some_and(|m| m.held);
        let pilot = &mut self.pilots[player];
        let physics = &mut self.world.physics;
        let terrain = &mut self.world.terrain;
        let Some(shop) = terrain.workshop.as_mut() else {
            return;
        };
        let mill = &mut shop.mill;
        let world = &mut physics.world;
        let input = pilot.input;
        let tool = pilot.wing_input;
        let fire = self.damage.held[player];
        let Occupancy::OnFoot(body) = &mut pilot.occupancy else {
            shop.tool.interrupt(tool);
            return;
        };
        // The fastening tool and the valve each need an exclusive press.
        if !pilot.controls_armed
            || physics.material_queries_dirty
            || mining
            || input.brake_held
            || input.interact_held
            || input.claim_held
            || input.primary_held
            || tool == fire
        {
            shop.tool.interrupt(tool);
            return;
        }
        let center = self.world.planets[0].position;
        let support = |wood: LooseWood| {
            let at = world.motion(wood.body)?.position;
            world
                .cast_ray_keeping(
                    at,
                    center - at,
                    RayCastOptions {
                        max_distance: SURFACE_RADIUS,
                        ..Default::default()
                    },
                    |id| physics::is_planet_surface_support(id, 0),
                )
                .map(|hit| hit.collider)
        };
        let Some(ground) = support(mill.stand.timber) else {
            shop.tool.interrupt(tool);
            return;
        };
        mill.stand.support = ground;
        if fire {
            shop.tool.interrupt(false);
            shop.trigger = input.horizontal == 0.;
            return;
        }
        let facing = pilot.facing;
        for &board in &mill.planks {
            if let Some(support) = support(board) {
                let peg = TimberPeg {
                    timber: board,
                    support,
                    foot: board_pin(board),
                };
                if peg.floor_point(body, world, facing).is_some() {
                    shop.tool.plank(peg, body, world, facing, true, dt);
                    return;
                }
            }
        }
        if shop
            .tool
            .work_stand(mill.view(), body, world, facing, true, dt)
        {
            // The old ID follows the top cut. The clamp is rebound to the
            // new lower body by saw_plank, with the original velocity field.
            let next = physics::primary_body(PhysicsId::new(FIRST_DECK + mill.planks.len() as u64));
            if let Some(cut) =
                mill.stand
                    .saw_plank(body, world, &mill.jet, facing, PlankCut::Floor, next)
            {
                mill.planks.push(cut);
                terrain.wood.insert(cut.body.entity, cut);
                terrain.wood.insert(next.entity, mill.stand.timber);
                physics.material_queries_dirty = true;
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
