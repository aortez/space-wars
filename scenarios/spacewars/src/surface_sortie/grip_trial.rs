//! Initial conditions for the hand and the return to the ship. Everything
//! after setup, including whether a hatch is open, uses the ordinary world.
use super::*;
use engine_rapier::{tree::LooseWood, world::BodySpec};

/// Layout is only an input to the constructor. No controller sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HatchTrial {
    Clear,
    Beam,
    Jammed,
    Rock,
}

impl SurfaceSortieScenario {
    pub fn init_grip_trial(seed: u64) -> Option<SurfaceSortieState> {
        Self::hatch_practice(seed, HatchTrial::Beam, false)
    }

    pub fn init_hatch_trial(seed: u64, layout: HatchTrial) -> Option<SurfaceSortieState> {
        Self::hatch_practice(seed, layout, true)
    }

    fn hatch_practice(seed: u64, layout: HatchTrial, jetpack: bool) -> Option<SurfaceSortieState> {
        let mut state =
            Self::init_material_surface(seed, 1, engine_terrain::TerrainSurface::Interpolated);
        state.claims.clear();
        state.enable_loose_terrain();
        if jetpack {
            state.enable_recovery();
            state.enable_jetpacks();
        }
        Self::prepare_hatch_trial(&mut state, layout)?;
        state.grip_trial = true;
        Some(state)
    }

    /// Also usable at the start of a material match, without changing the
    /// match's pilots, equipment or rules. Walk P1 clear before laying a load.
    pub fn prepare_hatch_trial(state: &mut SurfaceSortieState, layout: HatchTrial) -> Option<()> {
        advance(state, 0.0, false, 120);
        advance(state, 0.0, true, 1);
        advance(state, 0.0, false, 65);
        let walk = match layout {
            HatchTrial::Clear => 12,
            HatchTrial::Beam => 24,
            HatchTrial::Jammed => 29,
            HatchTrial::Rock => 36,
        };
        advance(state, 1.0, false, walk);
        advance(state, 0.0, false, 36);
        if layout == HatchTrial::Clear {
            // A tempting distraction within reach of an already clear door.
            state.lay_log()?;
            advance(state, 0.0, false, 40);
            return (matches!(state.hand(0), Some(SurfaceHand::Reachable { .. }))
                && state.ship_readiness(0) == TransferResult::Ready)
                .then_some(());
        }
        let (foot, up) = state.boarding_access(0)[0]?;
        let half = match layout {
            HatchTrial::Jammed => Vec2::new(1.2, 0.175),
            HatchTrial::Rock => Vec2::new(1.0, 0.5),
            _ => Vec2::new(1.0, 0.125),
        };
        let pilot = state.spaceling_snapshot(0)?;
        if (pilot.motion.position - foot).dot(Vec2::new(up.y, -up.x))
            < half.x + SurfaceSortieState::spec().radius
        {
            return None;
        }
        if layout == HatchTrial::Rock {
            let block = state.resting_motion(foot + up * (half.y + 0.07), up);
            terrain::place_rock(&mut state.world, block);
        } else {
            state.lay_wood(41_000, half, foot + up * (half.y + 0.055), up)?;
        }
        advance(state, 0.0, false, 36);
        // Approach from outside. At full reach, closing the hand alone can
        // shift the beam enough to open a spot beside the hatch.
        for _ in 0..150 {
            if let Some(SurfaceHand::Reachable { point, .. }) = state.hand(0)
                && point.distance_to(state.spaceling_snapshot(0)?.motion.position) <= 0.5
            {
                break;
            }
            advance(state, -0.3, false, 1);
        }
        advance(state, 0.0, false, 26);
        if layout == HatchTrial::Jammed {
            state.lay_log()?;
            advance(state, 0.0, false, 40);
        }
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

    fn resting_motion(&self, position: Vec2, up: Vec2) -> BodyMotion {
        let frame = self.planet_motion(0);
        BodyMotion {
            position,
            angle: rotation_for_direction(up),
            linear_velocity: motion::point_velocity(frame, position),
            angular_velocity: frame.angular_velocity,
        }
    }

    fn lay_log(&mut self) -> Option<()> {
        let p = self.spaceling_snapshot(0)?;
        let right = Vec2::new(p.up.y, -p.up.x);
        let half = Vec2::new(0.5, 0.2);
        let query = p.motion.position + right * (half.x + 0.24) + p.up;
        let hit = self
            .world
            .physics
            .material_ground_ray(0, query, -p.up, 4.0)?;
        self.lay_wood(
            41_001,
            half,
            hit.point + hit.normal * (half.y + 0.035),
            hit.normal,
        )
    }

    pub(super) fn lay_wood(&mut self, id: u64, half: Vec2, position: Vec2, up: Vec2) -> Option<()> {
        let wood = LooseWood {
            body: physics::primary_body(PhysicsId::new(id)),
            half,
            rounded: false,
        };
        let motion = self.resting_motion(position, up);
        let body = BodySpec {
            position,
            angle: motion.angle,
            linear_velocity: motion.linear_velocity,
            angular_velocity: motion.angular_velocity,
            ccd_enabled: true,
            ..Default::default()
        };
        wood.insert(&mut self.world.physics.world, body)
            .then_some(())?;
        self.world.terrain.wood.insert(wood.body.entity, wood);
        Some(())
    }
}
