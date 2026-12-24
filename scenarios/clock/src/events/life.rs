//! A solo Clock visit. The arena stays where it is while the presentation
//! advances on fixed ticks. Only admission samples the physical scene.
mod board;
mod mask;
#[cfg(test)]
mod tests;

use super::{EventPhase, FIXED_HZ};
use crate::{ClockState, DisplaySnapshot, layout::Layout, presentation::effects::smoothstep};
use board::Board;
use engine_common::{ClockLifeEnding as Ending, ClockLifePreset as Preset, ClockLifeState};
use mask::Grid;
use rand::{Rng, SeedableRng, rngs::StdRng};

const SECOND: u64 = FIXED_HZ as u64;
pub(crate) const TRANSITION: u64 = 2 * SECOND;
pub(crate) const MAX_TICKS: u64 = 52 * SECOND;
const REPLAY_TICKS: u64 = 2;
// Indexed from the last step (generation 1 back to the captured digits).
// Spend the last second growing those cells, with a short rest at the end.
const REWIND_FINISH: [u64; 7] = [SECOND, 18, 12, 8, 5, 4, 3];

fn rewind_ticks(generation: usize) -> u64 {
    REWIND_FINISH
        .get(generation - 1)
        .copied()
        .unwrap_or(REPLAY_TICKS)
}

#[derive(Clone, Copy)]
struct Profile {
    preset: Preset,
    subdivisions: usize,
    keep_percent: u32,
    generation_ticks: u64,
    generations: usize,
    rewind: bool,
}

impl Profile {
    fn for_visit(preset: Preset, seed: u64) -> (Self, StdRng) {
        let mut rng = StdRng::seed_from_u64(seed ^ 0x4c49_4645);
        (Self::choose(preset, &mut rng), rng)
    }

    fn choose(preset: Preset, rng: &mut StdRng) -> Self {
        let preset = match preset {
            Preset::Random => match rng.random_range(0..20) {
                0 => Preset::LongRewind,
                1..=5 => Preset::Quick,
                6..=12 => Preset::Bloom,
                _ => Preset::Rewind,
            },
            fixed => fixed,
        };
        let (subdivisions, keep_percent, generation_ticks, generations, rewind) = match preset {
            Preset::Bloom => (3, 87, 6, 260, false),
            Preset::Quick => (2, 95, 4, 180, false),
            // The slower finish takes 96 extra ticks, the time previously
            // spent on twelve more generations forward and back.
            Preset::Rewind => (4, 78, 6, 183, true),
            Preset::LongRewind => (4, 86, 6, 348, true),
            Preset::Random => unreachable!(),
        };
        Self {
            preset,
            subdivisions,
            keep_percent,
            generation_ticks,
            generations,
            rewind,
        }
    }

    fn tick_limit(self) -> u64 {
        let mut ticks = 2 * TRANSITION + self.generations as u64 * self.generation_ticks;
        if self.rewind {
            ticks += self.generations.saturating_sub(REWIND_FINISH.len()) as u64 * REPLAY_TICKS
                + REWIND_FINISH.iter().take(self.generations).sum::<u64>();
        }
        ticks
    }
}

/// Peek at the same draw capture will use, without advancing the event
/// schedule or reserving a visit. A quiet board can still turn back early.
pub(super) fn rewind_near_minute(preset: Preset, seed: u64, second: u8) -> bool {
    let (profile, _) = Profile::for_visit(preset, seed);
    let turn = TRANSITION + profile.generations as u64 * profile.generation_ticks;
    profile.rewind && turn.abs_diff(u64::from(60 - second) * SECOND) <= 3 * SECOND
}

pub(crate) struct LifeEvent {
    profile: Profile,
    seed: u64,
    pub grid: Grid,
    board: Board,
    digit_cells: usize,
    scenery_cells: usize,
    pub phase: EventPhase,
    pub phase_tick: u64,
    rewind_tick: u64,
    ticks: u64,
    ending: Option<Ending>,
    // Keep the original reading on the transforming face. The live reading
    // independently drives Afterglow and the destination of the return.
    pub original: DisplaySnapshot,
    pub target: mask::Target,
}

impl LifeEvent {
    pub fn capture(state: &ClockState, seed: u64) -> Self {
        let (profile, mut rng) = Profile::for_visit(state.config.life_preset, seed);
        let layout = Layout::new(state.aspect_ratio());
        let grid = Grid::new(layout, profile.subdivisions);
        let mut board = Board::new(
            grid.size,
            if profile.rewind {
                profile.generations
            } else {
                0
            },
        );
        let original = state.display();
        let scenery = grid.scenery(state);
        let digits = grid.digits(layout, original);
        let mut digit_cells = 0;
        let mut scenery_cells = 0;
        for i in 0..grid.len() {
            if (digits[i] || scenery[i]) && rng.random_ratio(profile.keep_percent, 100) {
                board.seed(i);
                digit_cells += usize::from(digits[i]);
                scenery_cells += usize::from(scenery[i] && !digits[i]);
            }
        }
        Self {
            profile,
            seed,
            grid,
            board,
            digit_cells,
            scenery_cells,
            phase: EventPhase::Opening,
            phase_tick: 0,
            rewind_tick: 0,
            ticks: 0,
            ending: None,
            original,
            target: mask::Target::new(scenery, original),
        }
    }

    fn generation_ticks(&self) -> u64 {
        if self.phase == EventPhase::Rewinding {
            rewind_ticks(self.board.generation)
        } else {
            self.profile.generation_ticks
        }
    }

    pub fn diagnostics(&self) -> ClockLifeState {
        ClockLifeState {
            preset: self.profile.preset,
            seed: self.seed,
            ticks: self.ticks,
            tick_limit: self.profile.tick_limit(),
            generation_ticks: self.generation_ticks(),
            grid: self.grid.size,
            digit_cells: self.digit_cells,
            scenery_cells: self.scenery_cells,
            generation: self.board.generation,
            live: self.board.live(),
            ending: self.ending,
        }
    }

    fn enter(&mut self, phase: EventPhase) {
        self.phase = phase;
        self.phase_tick = 0;
    }

    fn reform(&mut self, layout: Layout, display: DisplaySnapshot) {
        self.enter(EventPhase::Reforming);
        self.target.retarget(self.grid, layout, display, 0);
    }

    pub fn synchronize(&mut self, layout: Layout, display: DisplaySnapshot) {
        if display.is_unknown() && self.ending != Some(Ending::TimeUnknown) {
            self.ending = Some(Ending::TimeUnknown);
            if self.phase != EventPhase::Reforming {
                self.reform(layout, display);
                return;
            }
        }
        if self.phase == EventPhase::Reforming {
            self.target
                .retarget(self.grid, layout, display, self.phase_tick);
        }
    }

    pub fn step(&mut self, layout: Layout, display: DisplaySnapshot) -> bool {
        self.phase_tick += 1;
        self.ticks += 1;
        match self.phase {
            EventPhase::Opening if self.phase_tick == TRANSITION => {
                self.enter(EventPhase::Evolving);
            }
            EventPhase::Evolving
                if self
                    .phase_tick
                    .is_multiple_of(self.profile.generation_ticks) =>
            {
                self.ending = self.board.evolve().or_else(|| {
                    (self.board.generation == self.profile.generations).then_some(Ending::Timeout)
                });
                if self.ending.is_some() {
                    if self.profile.rewind {
                        self.enter(EventPhase::Rewinding);
                    } else {
                        self.reform(layout, display);
                    }
                }
            }
            EventPhase::Rewinding => {
                self.rewind_tick += 1;
                if self.rewind_tick == self.generation_ticks() {
                    self.rewind_tick = 0;
                    self.board.generation -= 1;
                    if self.board.generation == 0 {
                        self.reform(layout, display);
                    }
                }
            }
            EventPhase::Reforming => return self.phase_tick == TRANSITION,
            _ => {}
        }
        false
    }

    pub fn lost_time(&self) -> bool {
        self.ending == Some(Ending::TimeUnknown)
    }

    pub fn strength(&self) -> f32 {
        let t = self.phase_tick as f32 / TRANSITION as f32;
        match self.phase {
            EventPhase::Opening => smoothstep(t * 1.8),
            EventPhase::Reforming => 1.0 - smoothstep((t - 0.50) * 2.0),
            _ => 1.0,
        }
    }

    pub fn restoring_seed(&self) -> bool {
        self.phase == EventPhase::Rewinding && self.board.generation == 1
    }

    /// Rewind can look ahead at the recorded board. Interpolate toward it
    /// before advancing, so even the step into generation zero is visible.
    pub fn cells(&self) -> impl Iterator<Item = (usize, bool, bool)> + '_ {
        let g = self.board.generation;
        let (to, from) = match self.phase {
            EventPhase::Rewinding => (g - 1, g),
            EventPhase::Evolving => (g, g.saturating_sub(1)),
            _ => (g, g),
        };
        let now = self.board.frame(to);
        let before = self.board.frame(from);
        (0..self.grid.len()).map(move |i| (i, Board::occupied(now, i), Board::occupied(before, i)))
    }

    pub fn generation_mix(&self) -> f32 {
        let duration = self.generation_ticks();
        let tick = match self.phase {
            EventPhase::Rewinding => self.rewind_tick,
            EventPhase::Evolving => self.phase_tick % duration,
            _ => return 1.0,
        };
        tick as f32 / duration as f32
    }
}
