//! A stranded pilot and the simplest shelter from the spaceling workshop.
//! All timber, including the optional impact load, stays in terrain.wood.
use super::*;
use engine_rapier::{
    spaceling::{
        joinery::TimberPeg,
        shelter::build::{Fastening, ShelterBuilder, ShelterSite},
    },
    tree::DRAG,
    world::{CollisionGroups, JointId, JointRole, RayCastOptions},
};

const BASE: u64 = 41_000;
const BLOCK: u64 = 41_001;
const ROOF: u64 = 41_002;
const OFFCUT: u64 = 41_003;
const STEP: Duration = Duration::from_nanos(16_666_667);

fn pin(timber: u64) -> JointId {
    JointId::new(PhysicsId::new(timber), JointRole::PRIMARY)
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct FieldBuildObservation {
    /// Live roots in world coordinates, from the ground up.
    pub pins: [Option<Vec2>; 3],
    pub hand: Option<Vec2>,
    pub progress: f32,
    pub withdrawing: bool,
    pub broken: bool,
    pub load_dropped: bool,
}

impl SurfaceSortieScenario {
    pub fn init_field_build_trial(seed: u64) -> Option<SurfaceSortieState> {
        let mut state =
            Self::init_material_surface(seed, 1, engine_terrain::TerrainSurface::Interpolated);
        state.claims.clear();
        state.enable_loose_terrain();
        state.pilots[0].recovery = None;
        state.world.ships[0].dead = true;
        state.world.ships[0].life = 0.;
        // Publish the planet's actual surface and point velocities first.
        Self::step(&mut state, &[], STEP);
        let frame = state.planet_motion(0);
        // At this bearing the post straddles two terrain chunks.
        let up = Vec2::new(0.8, 0.6);
        let right = Vec2::new(up.y, -up.x);
        let ground = |state: &SurfaceSortieState, offset| {
            state.world.physics.material_ground_ray(
                0,
                frame.position + up * (SURFACE_RADIUS + 2.) + right * offset,
                -up,
                5.,
            )
        };
        let half = Vec2::splat(0.25);
        for (id, x, size) in [
            (BASE, 0., half),
            (BLOCK, 1.7, half),
            (ROOF, -2.15, Vec2::new(0.8, 0.125)),
        ] {
            let hit = ground(&state, x)?;
            state.lay_wood(
                id,
                size,
                hit.point + hit.normal * (size.y + 0.025),
                hit.normal,
            )?;
            let timber = state.world.terrain.wood[&PhysicsId::new(id)];
            state
                .world
                .physics
                .world
                .set_damping(timber.body, DRAG, DRAG);
        }
        let hit = ground(&state, 0.63)?;
        let center = hit.point + up * (SurfaceSortieState::spec().half_height() + 0.04);
        let actor = SpacelingAssembly::insert(
            &mut state.world.physics.world,
            pilot_physics_id(PlayerId::PLAYER_1),
            center,
            rotation_for_direction(up),
            SurfaceSortieState::spec(),
        )?;
        state.world.physics.world.set_velocity(
            actor.body(),
            motion::point_velocity(frame, center),
            frame.angular_velocity,
            true,
        );
        state.pilots[0].set_on_foot(actor);
        state.pilots[0].facing = -1.;
        state.pilots[0].fastening = Some(Fastening::default());
        state.enable_jetpacks();
        state.world.physics.material_queries_dirty = true;
        for _ in 0..60 {
            Self::step(&mut state, &[], STEP);
        }
        Some(state)
    }
}

// Locate the reference face under the actual base. The pilot can move
// the stock, and a terrain edit can replace the collider behind a pin.
fn site(world: &SpacewarsState) -> Option<ShelterSite> {
    let physics = &world.physics;
    if physics.material_queries_dirty {
        return None;
    }
    let wood = |id| world.terrain.wood.get(&PhysicsId::new(id)).copied();
    let timber = wood(BASE)?;
    let center = physics.world.motion(timber.body)?.position;
    let support = physics
        .world
        .cast_ray_keeping(
            center,
            world.planets[0].position - center,
            RayCastOptions {
                max_distance: SURFACE_RADIUS,
                ..Default::default()
            },
            |c| physics::is_planet_surface_support(c, 0),
        )?
        .collider;
    Some(ShelterSite {
        base: TimberPeg {
            timber,
            support,
            foot: pin(BASE),
        },
        floor: None,
        block: wood(BLOCK)?,
        roof: wood(ROOF)?.into(),
        wall_joint: pin(BLOCK),
        roof_joint: pin(ROOF),
        inside_foot: None,
    })
}

impl SurfaceSortieAction {
    /// The existing Wings button doubles as the empty-hand tool on foot
    /// in the field trial. Send its release as well as its press.
    pub fn with_fastening(self, player: PlayerId, held: bool) -> [Action; 2] {
        [
            self.encode(player),
            SurfaceWingAction { closed: held }.encode(player),
        ]
    }
}

impl SurfaceSortieState {
    pub(super) fn control_fastening(&mut self, player: usize, dt: f32) {
        let mining = self.pilots[player].fastening.is_some()
            && self.mining_observation(player).is_some_and(|m| m.held);
        let pilot = &mut self.pilots[player];
        let Some(work) = &mut pilot.fastening else {
            return;
        };
        if pilot.wing_input
            && pilot.controls_armed
            && !mining
            && !self.damage.held[player]
            && pilot.input == SurfaceSortieAction::default()
            && let Occupancy::OnFoot(body) = &pilot.occupancy
            && let Some(site) = site(&self.world)
        {
            work.work_shelter(
                site,
                body,
                &mut self.world.physics.world,
                pilot.facing,
                true,
                dt,
            );
        } else {
            work.interrupt(pilot.wing_input);
        }
    }

    pub fn is_field_build_trial(&self) -> bool {
        self.pilots.first().is_some_and(|p| p.fastening.is_some())
    }

    pub fn field_build(&self, player: usize) -> Option<FieldBuildObservation> {
        let tool = self.pilots.get(player)?.fastening?;
        let world = &self.world.physics.world;
        let ids = [BASE, BLOCK, ROOF].map(pin);
        Some(FieldBuildObservation {
            pins: ids.map(|id| world.connection_pose(id).map(|p| p.0)),
            broken: ids
                .into_iter()
                .any(|id| world.connection(id).is_some_and(|c| c.failure.is_some())),
            hand: tool.hand(),
            progress: tool.progress(),
            withdrawing: tool.withdrawing(),
            load_dropped: self
                .world
                .terrain
                .wood
                .contains_key(&PhysicsId::new(OFFCUT)),
        })
    }

    /// The script only reads the live site and issues ordinary player inputs.
    pub fn field_build_actions(&self, builder: &mut ShelterBuilder) -> Option<[Action; 2]> {
        let pilot = &self.pilots[0];
        pilot.fastening?;
        let input = builder.decide(
            site(&self.world)?,
            pilot.body()?,
            &self.world.physics.world,
            pilot.facing,
            STEP.as_secs_f32(),
        );
        Some(
            SurfaceSortieAction::from_hand(input)
                .with_fastening(pilot.owner, builder.fasten_held()),
        )
    }

    /// The impact control releases one offcut over the exposed eave.
    /// Gravity, contact and the material connections carry the load.
    pub(super) fn drop_field_load(&mut self) -> Option<()> {
        let site = site(&self.world)?;
        let physics = &self.world.physics.world;
        if !site.intact(physics)
            || self
                .world
                .terrain
                .wood
                .contains_key(&PhysicsId::new(OFFCUT))
        {
            return None;
        }
        let roof = physics.motion(site.roof.middle.body)?;
        let up = (roof.position - self.world.planets[0].position).normalized();
        let position = roof.position + up * 1.5 + Vec2::new(up.y, -up.x) * 0.35;
        let half = Vec2::new(0.25, 0.08);
        if !physics.current_cuboid_is_clear(
            position,
            rotation_for_direction(up),
            half,
            CollisionGroups::ALL,
            &[],
        ) {
            return None;
        }
        self.lay_wood(OFFCUT, half, position, up)?;
        self.world.physics.material_queries_dirty = true;
        Some(())
    }
}

#[cfg(test)]
mod tests;
