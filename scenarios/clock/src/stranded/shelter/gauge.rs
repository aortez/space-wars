//! Compare the water above two possible placements of the same step.
//! Only the pilot's actual footing contributes to shelter history.
use super::BOOT_HEIGHT;

#[derive(Clone, Copy, Default)]
struct Flood {
    peak: f32,
    observed: u64,
    wet: u64,
}

impl Flood {
    fn saved(self, other: Self) -> Option<u64> {
        if self.observed == 0 || other.observed != self.observed || other.peak > self.peak {
            return None;
        }
        self.wet.checked_sub(other.wet)
    }
}

/// Follow the half of a ledge that would have worked in the shower
/// that prompted construction. Compare two subsequent storms there.
pub(super) struct StepGauge {
    column: usize,
    depth: f32,
    boot: f32,
    previous: Flood,
    current: Flood,
}

impl StepGauge {
    pub(super) fn new([left, right]: [f32; 2], height: f32) -> Option<Self> {
        let depth = left.min(right);
        // Leave the boot height as freeboard for the displaced water.
        (BOOT_HEIGHT..height).contains(&depth).then_some(Self {
            column: usize::from(left >= right),
            depth,
            boot: height + BOOT_HEIGHT,
            previous: Flood::default(),
            current: Flood::default(),
        })
    }

    pub(super) fn side(&self) -> f32 {
        if self.column == 0 { -1. } else { 1. }
    }

    pub(super) fn begin_shower(&mut self) {
        self.previous = std::mem::take(&mut self.current);
    }

    pub(super) fn forget_previous(&mut self) {
        self.previous = Flood::default();
    }

    pub(super) fn observe(&mut self, column: usize, depth: f32) {
        if column != self.column {
            return;
        }
        let flood = &mut self.current;
        flood.observed += 1;
        flood.peak = flood.peak.max(depth);
        flood.wet += u64::from(depth >= self.boot);
    }

    pub(super) fn saved(&self, other: &Self) -> Option<u64> {
        if other.depth > self.depth {
            return None;
        }
        let last = self.previous.saved(other.previous)?;
        Some(last.min(self.current.saved(other.current)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_move_must_keep_the_first_clearance_and_help_in_both_storms() {
        let mut here = StepGauge::new([0.2, 0.3], 0.25).unwrap();
        let mut there = StepGauge::new([0.3, 0.1], 0.25).unwrap();
        assert_eq!((here.side(), there.side()), (-1., 1.));
        for _ in 0..3 {
            here.observe(0, 0.5);
            there.observe(0, 0.6); // Not the side the pilot would use.
            there.observe(1, 0.2);
        }
        assert_eq!(here.saved(&there), None);
        here.begin_shower();
        there.begin_shower();
        for _ in 0..2 {
            here.observe(0, 0.4);
        }
        there.observe(1, 0.1);
        assert_eq!(here.saved(&there), None); // Incomplete comparison.
        there.observe(1, 0.3);
        assert_eq!(here.saved(&there), Some(1));
        there.depth = 0.21;
        assert_eq!(here.saved(&there), None);
        there.depth = 0.1;
        there.forget_previous();
        assert_eq!(here.saved(&there), None);
    }

    #[test]
    fn a_shorter_but_deeper_flood_is_not_an_improvement() {
        let mut here = StepGauge::new([0.1, 0.2], 0.25).unwrap();
        let mut there = StepGauge::new([0.1, 0.2], 0.25).unwrap();
        for peak in [0.4, 0.6] {
            here.begin_shower();
            there.begin_shower();
            here.observe(0, 0.5);
            here.observe(0, 0.4);
            there.observe(0, peak);
            there.observe(0, 0.2);
        }
        assert_eq!(here.saved(&there), None);
    }
}
