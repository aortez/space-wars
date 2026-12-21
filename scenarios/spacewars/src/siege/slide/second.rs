//! Fire back into the bank the first landslide left behind.
//! All timings here are controller inputs. The bank may still be moving.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SecondStrike {
    pub departure: u64,
    /// Ticks of right pan from minimum elevation. The gun points left.
    pub pan: u8,
    pub fire: bool,
    /// First fire the 61 degree shot and let the soil settle again.
    pub repeat: bool,
}

impl SecondStrike {
    pub const TICKS: u64 = 1440;
    pub const FIRST: u64 = 708;
    pub const SECOND: u64 = 1176;

    const fn salvo(departure: u64, pan: u8, fire: bool, repeat: bool) -> Self {
        Self {
            departure,
            pan,
            fire,
            repeat,
        }
    }

    pub const RUNS: [[Self; 3]; 3] = [
        [
            Self::salvo(220, 75, false, false),
            Self::salvo(220, 75, true, false),
            Self::salvo(220, 84, true, false),
        ],
        [
            Self::salvo(160, 77, false, false),
            Self::salvo(160, 77, true, false),
            Self::salvo(160, 84, true, false),
        ],
        [
            Self::salvo(220, 84, false, true),
            Self::salvo(220, 84, true, true),
            Self::salvo(220, 80, true, true),
        ],
    ];

    pub fn start(self, seed: u64) -> Siege {
        SlideTrial::Drive(self.departure).start(seed, Slope::Bank(Bank::Deep))
    }

    /// Last firing decision. A manual player can take over on this tick.
    pub fn trigger(self) -> u64 {
        if self.repeat {
            Self::SECOND
        } else {
            Self::FIRST
        }
    }

    pub fn driver(self, tick: u64) -> SurfaceTankAction {
        let mut action = SlideTrial::Drive(self.departure).driver(tick);
        // Lower power from 48 to 12 m/s after the drive. Changing the
        // departure changes the bank, even with identical gun inputs.
        if (421..=600).contains(&tick) {
            action.power = -1.;
        }
        let first = if self.repeat { 84 } else { self.pan };
        if (601..601 + u64::from(first)).contains(&tick) {
            action.aim = 1.;
        }
        action.fire = tick == Self::FIRST && (self.fire || self.repeat);
        if self.repeat {
            let change = i16::from(self.pan) - i16::from(first);
            if (1147..1147 + u64::from(change.unsigned_abs())).contains(&tick) {
                action.aim = f32::from(change.signum());
            }
            action.fire |= tick == Self::SECOND && self.fire;
        }
        action
    }

    pub fn step(self, g: &mut Siege) {
        let tick = g.tick() + 1;
        let (degrees, fire) = SlideTrial::Cut(77).cutter(tick);
        g.aim_tunnel(degrees, fire);
        g.step(Default::default(), self.driver(tick));
    }
}
