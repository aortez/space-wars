//! Occupancy alone determines the next generation. A rewind reads the
//! original generations in reverse order, including the thinned seed.
use engine_common::ClockLifeEnding;

pub(super) const MAX_SIDE: usize = 160;
const MAX_PERIOD: usize = 8;

#[derive(Clone)]
pub(super) struct Board {
    width: usize,
    height: usize,
    // For forward-only visits this is a ring of the last 17 bitmaps. A
    // rewind keeps the whole performance in one allocation, at most
    // 361 * 160 * 160 bits. Neither playback nor evolution allocates.
    frames: Vec<u64>,
    words: usize,
    neighbors: Vec<u8>,
    pub generation: usize,
}

impl Board {
    pub fn new([width, height]: [usize; 2], rewind_generations: usize) -> Self {
        assert!((1..=MAX_SIDE).contains(&width) && (1..=MAX_SIDE).contains(&height));
        let words = (width * height).div_ceil(64);
        Self {
            width,
            height,
            frames: vec![0; words * (1 + rewind_generations.max(2 * MAX_PERIOD))],
            words,
            neighbors: vec![0; (width + 2) * (height + 2)],
            generation: 0,
        }
    }

    pub fn seed(&mut self, i: usize) {
        debug_assert_eq!(self.generation, 0);
        self.frames[i / 64] |= 1 << (i % 64);
    }

    fn offset(&self, generation: usize) -> usize {
        generation * self.words % self.frames.len()
    }

    pub fn frame(&self, generation: usize) -> &[u64] {
        let first = self.offset(generation);
        &self.frames[first..first + self.words]
    }

    pub fn live(&self) -> usize {
        self.frame(self.generation)
            .iter()
            .map(|word| word.count_ones() as usize)
            .sum()
    }

    pub fn occupied(frame: &[u64], i: usize) -> bool {
        frame[i / 64] & (1 << (i % 64)) != 0
    }

    pub fn evolve(&mut self) -> Option<ClockLifeEnding> {
        let old = self.offset(self.generation);
        self.generation += 1;
        let new = self.offset(self.generation);
        self.frames[new..new + self.words].fill(0);
        self.neighbors.fill(0);
        // The gutter receives contributions beyond the board and never
        // participates in births, even at the four corners.
        let stride = self.width + 2;
        for i in 0..self.width * self.height {
            if Self::occupied(&self.frames[old..], i) {
                let top_left = (i / self.width) * stride + i % self.width;
                for offset in [
                    0,
                    1,
                    2,
                    stride,
                    stride + 2,
                    2 * stride,
                    2 * stride + 1,
                    2 * stride + 2,
                ] {
                    self.neighbors[top_left + offset] += 1;
                }
            }
        }
        for y in 0..self.height {
            for x in 0..self.width {
                let i = y * self.width + x;
                let n = self.neighbors[(y + 1) * stride + x + 1];
                if n == 3 || (n == 2 && Self::occupied(&self.frames[old..], i)) {
                    self.frames[new + i / 64] |= 1 << (i % 64);
                }
            }
        }
        self.ending()
    }

    fn ending(&self) -> Option<ClockLifeEnding> {
        let now = self.frame(self.generation);
        if now.iter().all(|word| *word == 0) {
            return Some(ClockLifeEnding::Extinction);
        }
        // Equal boards have identical successors. Two returns to exactly
        // the same occupancy prove both periods, with no hash collisions.
        for p in 1..=MAX_PERIOD.min(self.generation / 2) {
            if now == self.frame(self.generation - p) && now == self.frame(self.generation - 2 * p)
            {
                return Some(if p == 1 {
                    ClockLifeEnding::Still
                } else {
                    ClockLifeEnding::Cycle(p as u8)
                });
            }
        }
        None
    }
}
