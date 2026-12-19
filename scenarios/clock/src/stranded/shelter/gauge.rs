//! Compare water above two working steps or two possible placements.
//! Only the pilot's actual footing contributes to shelter history.
use super::{BOOT_HEIGHT, SECOND};

#[derive(Clone, Copy, Default)]
struct Flood {
    peak: f32,
    observed: u64,
    wet: u64,
    submerged: u64,
}

impl Flood {
    // Compare equal spans of the same storm. A shorter flood at
    // the boots must not come at the cost of longer under water.
    fn drier_than(self, other: Self) -> bool {
        self.observed == other.observed
            && self.submerged <= other.submerged
            && self.wet + SECOND <= other.wet
    }

    fn saved(self, other: Self) -> Option<u64> {
        if self.observed == 0 || other.observed != self.observed || other.peak > self.peak {
            return None;
        }
        self.wet.checked_sub(other.wet)
    }
}

/// Follow one side of a ledge at a fixed height over two storms.
pub(super) struct StepGauge {
    column: usize,
    initial_depth: Option<f32>,
    boot: f32,
    previous: Flood,
    current: Flood,
}

impl StepGauge {
    pub(super) fn new(peaks: [f32; 2], height: f32) -> Option<Self> {
        let column = usize::from(peaks[0] >= peaks[1]);
        let depth = peaks[column];
        // Only propose moving to a site where a step could have helped.
        (BOOT_HEIGHT..height)
            .contains(&depth)
            .then(|| Self::at(column, height, Some(depth)))
    }

    /// Use the side and height where the step actually settled,
    /// even if the shelf has never seen rain.
    pub(super) fn installed(top: super::Vec2) -> Self {
        Self::at(usize::from(top.x >= 0.), top.y, None)
    }

    fn at(column: usize, height: f32, initial_depth: Option<f32>) -> Self {
        Self {
            column,
            initial_depth,
            boot: height + BOOT_HEIGHT,
            previous: Flood::default(),
            current: Flood::default(),
        }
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

    pub(super) fn observe_step(&mut self, column: usize, depth: f32, visor: f32) {
        self.observe(column, depth);
        if column == self.column && depth >= self.boot - BOOT_HEIGHT + visor {
            self.current.submerged += 1;
        }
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

    /// Compare the same shower. The first drops of the next one
    /// must not erase the pilot's last useful comparison.
    pub(super) fn drier_than(&self, other: &Self) -> bool {
        let full = crate::rain::RAINING_TICKS;
        let (a, b) = if self.current.observed >= full || other.current.observed >= full {
            (self.current, other.current)
        } else {
            (self.previous, other.previous)
        };
        a.observed >= full && a.drier_than(b)
    }

    /// A pilot in rising water may need to leave before this storm ends.
    pub(super) fn drier_now(&self, other: &Self) -> bool {
        self.current.drier_than(other.current)
    }

    pub(super) fn saved(&self, other: &Self) -> Option<u64> {
        if other.initial_depth? > self.initial_depth? {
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
    fn measure_the_installed_step_even_if_the_other_half_was_dry() {
        let peaks = [0., 0.1];
        assert!(StepGauge::new(peaks, 0.25).is_none());
        let mut gauge = StepGauge::installed(engine_core::Vec2::new(0.3, 0.5));
        gauge.observe(0, 0.8);
        gauge.observe(1, 0.45);
        gauge.observe(1, 0.56);
        assert_eq!(gauge.current.observed, 2);
        assert_eq!(gauge.current.wet, 1);
    }

    #[test]
    fn live_runoff_can_justify_an_escape_without_a_complete_shower() {
        let mut here = StepGauge::installed(engine_core::Vec2::new(-0.2, 0.25));
        let mut there = StepGauge::installed(engine_core::Vec2::new(0.2, 0.25));
        for _ in 1..SECOND {
            here.observe_step(0, 0.4, 0.8);
            there.observe_step(1, 0.2, 0.8);
        }
        assert!(!there.drier_now(&here));
        here.observe_step(0, 0.4, 0.8);
        assert!(!there.drier_now(&here)); // Unequal samples.
        there.observe_step(1, 0.2, 0.8);
        assert!(there.drier_now(&here));
        assert!(!there.drier_than(&here)); // Too early to prefer it next time.
        here.observe_step(0, 0.4, 0.8);
        there.observe_step(1, 2.0, 0.8);
        assert!(!there.drier_now(&here)); // Water over the visor.
        here.begin_shower();
        there.begin_shower();
        assert!(!there.drier_now(&here));
    }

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
        there.initial_depth = Some(0.21);
        assert_eq!(here.saved(&there), None);
        there.initial_depth = Some(0.1);
        there.forget_previous();
        assert_eq!(here.saved(&there), None);
    }

    #[test]
    fn compare_matching_rainfall_even_on_the_first_tick_of_a_new_shower() {
        let mut a = StepGauge::new([0.1, 0.2], 0.25).unwrap();
        let mut b = StepGauge::new([0.1, 0.2], 0.25).unwrap();
        for _ in 0..crate::rain::RAINING_TICKS - 1 {
            a.observe(0, 0.2);
            b.observe(0, 0.4);
        }
        assert!(!a.drier_than(&b));
        a.observe(0, 0.2);
        assert!(!a.drier_than(&b));
        b.observe(0, 0.4);
        assert!(a.drier_than(&b));
        assert!(!b.drier_than(&a));
        a.begin_shower();
        b.begin_shower();
        a.observe(0, 0.6);
        b.observe(0, 0.2);
        assert!(a.drier_than(&b));
        for _ in 1..crate::rain::RAINING_TICKS {
            a.observe(0, 0.2);
            b.observe(0, 0.2);
        }
        assert!(!a.drier_than(&b));
        assert!(!b.drier_than(&a)); // Only one wet tick.
    }

    #[test]
    fn choose_between_built_steps_by_time_at_the_boots_and_visor() {
        let make = |height| StepGauge::installed(engine_core::Vec2::new(0.1, height));
        let mut low = make(0.25);
        let mut high = make(0.5);
        let suit = engine_rapier::spaceling::SpacelingSpec::default();
        let visor = suit.half_height() + suit.half_segment;
        for tick in 0..crate::rain::RAINING_TICKS {
            high.observe_step(1, if tick == 0 { 4. } else { 0.5 }, visor);
            low.observe_step(1, 0.4, visor);
        }
        // A wet visor up high and just wet boots below.
        assert!(!high.drier_than(&low));
        high.observe_step(1, 0., visor);
        low.observe_step(1, 2., visor);
        // Now equally long over the face. The higher splash should
        // not outweigh a whole shower with wet boots.
        assert!(high.drier_than(&low));
        assert!(!low.drier_than(&high));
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
