//! Evidence from standing in shelter. The host identifies a physical
//! footing and supplies samples only while it supports the spaceling.
//! A flight plan or an unobstructed view alone earns no credit.

pub mod build;
pub mod crew_launch;
pub mod launch;
pub mod loft;
pub mod mill;

/// Both builders brake for a landing with half of gravity in reserve.
fn climb_speed(rise: f32) -> f32 {
    if rise >= 0. {
        (20. * rise).sqrt()
    } else {
        -(-crate::SURFACE_GRAVITY * rise).sqrt()
    }
}

/// Compare only sites that the pilot can reach and use safely right now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Protection {
    RepeatedlyExposed,
    Exposed,
    #[default]
    Untested,
    Proven,
}

impl Protection {
    fn exposed(self) -> bool {
        matches!(self, Self::Exposed | Self::RepeatedlyExposed)
    }
}

/// One record per footing, private to the pilot. A long storm can count
/// only once. A later storm gives a failed site a chance to recover.
#[derive(Debug, Default)]
pub struct ShelterHistory {
    previous: Protection,
    current: Protection,
    last_tick: Option<u64>,
    sheltered: u64,
    exposed: u64,
}

impl ShelterHistory {
    pub fn protection(&self) -> Protection {
        if self.current == Protection::Untested {
            self.previous
        } else {
            self.current
        }
    }

    pub fn begin_storm(&mut self) {
        *self = Self {
            previous: self.protection(),
            ..Self::default()
        };
    }

    /// Credit a full second of shelter. Half a second of exposure
    /// outweighs a dry start. Gaps in support break either streak.
    pub fn observe(&mut self, tick: u64, ticks_per_second: u64, protected: bool) {
        if self.last_tick.is_some_and(|last| tick <= last) || self.current.exposed() {
            return;
        }
        if self.last_tick.is_some_and(|last| tick - last > 1) {
            self.sheltered = 0;
            self.exposed = 0;
        }
        self.last_tick = Some(tick);
        if protected {
            self.exposed = 0;
            self.sheltered += 1;
            if self.sheltered >= ticks_per_second {
                self.current = Protection::Proven;
            }
        } else {
            self.sheltered = 0;
            self.exposed += 1;
            if self.exposed >= ticks_per_second.div_ceil(2) {
                self.current = if self.previous.exposed() {
                    Protection::RepeatedlyExposed
                } else {
                    Protection::Exposed
                };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_continuous_support_counts() {
        let mut record = ShelterHistory::default();
        for t in [1, 2, 3, 5, 5, 6, 7] {
            record.observe(t, 4, true);
        }
        assert_eq!(record.protection(), Protection::Untested);
        record.observe(8, 4, true);
        assert_eq!(record.protection(), Protection::Proven);
        for t in [9, 11] {
            record.observe(t, 4, false);
        }
        assert_eq!(record.protection(), Protection::Proven);
        record.observe(12, 4, false);
        assert_eq!(record.protection(), Protection::Exposed);
    }

    #[test]
    fn one_outcome_per_storm_even_if_it_clears_or_the_pilot_returns() {
        let mut record = ShelterHistory::default();
        for t in 1..100 {
            record.observe(t, 10, t > 50);
        }
        assert_eq!(record.protection(), Protection::Exposed);
        record.begin_storm();
        record.begin_storm();
        assert_eq!(record.protection(), Protection::Exposed);
        for t in 1..=5 {
            record.observe(t, 10, false);
        }
        assert_eq!(record.protection(), Protection::RepeatedlyExposed);
        record.begin_storm();
        for t in 1..=10 {
            record.observe(t, 10, true);
        }
        assert_eq!(record.protection(), Protection::Proven);
    }
}
