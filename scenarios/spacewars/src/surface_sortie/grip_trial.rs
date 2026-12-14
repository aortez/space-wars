//! Single-player practice with the material planet's ordinary transfer rules.
//! Walk the pilot clear before laying a loose beam across the near hatch.
use super::*;
use engine_rapier::{tree::LooseWood, world::BodySpec};

impl SurfaceSortieScenario {
    pub fn init_grip_trial(seed: u64) -> Option<SurfaceSortieState> {
        let mut state =
            Self::init_material_surface(seed, 1, engine_terrain::TerrainSurface::Interpolated);
        // Leave the practice site free of the automatic capture flag.
        state.claims.clear();
        state.enable_loose_terrain();
        Self::prepare_blocked_hatch(&mut state)?;
        state.grip_trial = true;
        Some(state)
    }

    pub(super) fn prepare_blocked_hatch(state: &mut SurfaceSortieState) -> Option<()> {
        advance(state, 0.0, false, 120);
        advance(state, 0.0, true, 1);
        advance(state, 0.0, false, 65);
        advance(state, 1.0, false, 24);
        advance(state, 0.0, false, 36);
        state.lay_beam()?;
        advance(state, 0.0, false, 36);
        // Start with a bent arm. From full reach, just closing the hand
        // can shift the beam enough to clear a spot beside the hatch.
        for _ in 0..100 {
            if let Some(SurfaceHand::Reachable { point, .. }) = state.hand(0)
                && point.distance_to(state.spaceling_snapshot(0)?.motion.position) <= 0.5
            {
                break;
            }
            advance(state, -0.3, false, 1);
        }
        advance(state, 0.0, false, 26);
        (matches!(state.hand(0), Some(SurfaceHand::Reachable { .. }))
            && state.boarding_access(0)[0].is_none()
            && state.ship_readiness(0) == TransferResult::TooFar)
            .then_some(())
    }
}

fn advance(state: &mut SurfaceSortieState, horizontal: f32, interact_held: bool, ticks: usize) {
    let action = SurfaceSortieAction {
        horizontal,
        interact_held,
        ..Default::default()
    }
    .encode(PlayerId::PLAYER_1);
    for _ in 0..ticks {
        SurfaceSortieScenario::step(
            state,
            std::slice::from_ref(&action),
            Duration::from_secs_f64(1.0 / 60.0),
        );
    }
}

impl SurfaceSortieState {
    pub fn is_grip_trial(&self) -> bool {
        self.grip_trial
    }

    fn lay_beam(&mut self) -> Option<()> {
        let (foot, up) = self.boarding_access(0)[0]?;
        let frame = self.planet_motion(0);
        let wood = LooseWood {
            body: physics::primary_body(PhysicsId::new(41_000)),
            half: Vec2::new(1.0, 0.125),
            rounded: false,
        };
        let position = foot + up * (wood.half.y + 0.055);
        let pilot = self.spaceling_snapshot(0)?;
        if (pilot.motion.position - foot).dot(Vec2::new(up.y, -up.x))
            < wood.half.x + Self::spec().radius
        {
            return None;
        }
        let body = BodySpec {
            position,
            angle: rotation_for_direction(up),
            linear_velocity: motion::point_velocity(frame, position),
            angular_velocity: frame.angular_velocity,
            ccd_enabled: true,
            ..Default::default()
        };
        wood.insert(&mut self.world.physics.world, body)
            .then_some(())?;
        self.world.terrain.wood.insert(wood.body.entity, wood);
        Some(())
    }
}
