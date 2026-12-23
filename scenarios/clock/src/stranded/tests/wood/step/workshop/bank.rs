//! Construction exercises start where the pilot takes over from a fight.
//! The suit and the loose motor are physical from the start. The first
//! flood, tree growth, falling digits, cuts and proof burn are all live.
use super::*;

#[derive(Clone, Copy)]
pub(super) enum Bank {
    East,
    West,
}

impl Bank {
    /// Enter the bank while the pilot is flying to a digit. The motor
    /// has already fallen out of the pod. Nothing has been surveyed yet.
    pub(super) fn timber(self) -> ClockState {
        let (seed, reading, before_rain, slot, x, height, motor) = match self {
            Self::East => (3268, [12, 28, 40], 12 * SECOND + 1, 1, 25.45, 7.2, 27.42),
            Self::West => (41660, [12, 28, 45], 3 * SECOND, 0, -24.5, 4.25, -25.5),
        };
        let mut state = ready_with(4. / 3., seed, reading, false);
        state.config.rain_amount = ClockRainAmount::Light;
        if matches!(self, Self::East) {
            for _ in 0..4 {
                advance_clock(&mut state);
            }
        }
        // Consume the combat slot as a handoff, preserving the event
        // schedule for the rain and trees without simulating a duel.
        let pilot_seed = state.schedule.admit_resident(ClockEventKind::Tanks);
        let fight = state.schedule.event_id;
        let layout = Layout::new(state.aspect_ratio());
        let around = Surroundings {
            surfaces: &state.published,
            ..state.stranded_view()
        };
        let world = state.arena.claim_resident(Owner::Stranded, layout);
        let at = |x, height| BodyMotion {
            position: Vec2::new(x, layout.floor_y + height),
            angle: 0.,
            linear_velocity: Vec2::ZERO,
            angular_velocity: 0.,
        };
        let pilot = Strand {
            slot,
            motion: at(x, height),
            facing: -1.,
            scale: 1.,
            fall: -world.gravity().y,
            energy: 1.,
            pod: None,
            seed: pilot_seed,
        };
        state.stranded.admit(world, layout, pilot, fight, around);
        let jet =
            thruster::Thruster::insert(world, pod::POD_JET, at(motor, thruster::HALF.y)).unwrap();
        state.stranded.spaceling.as_mut().unwrap().workshop = Some(Workshop::new(jet, world));

        for _ in 0..before_rain {
            advance_clock(&mut state);
        }
        start(&mut state, ClockEventKind::Rain);
        for _ in 0..120 * SECOND {
            if state.event_kind().is_none() {
                break;
            }
            advance_clock(&mut state);
        }
        assert!(state.event_kind().is_none());
        drop_tree(&mut state, advance_clock);
        state
    }
}
