//! Three profiles of loose fill along the same rotating road.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bed {
    Flat,
    Step,
    Bank,
}

impl Bed {
    pub const ALL: [Self; 3] = [Self::Flat, Self::Step, Self::Bank];

    pub(crate) fn surface(self, x: i32) -> i32 {
        let (lip, rise) = match self {
            Self::Flat => (8, 0),
            Self::Step => (8, 1),
            Self::Bank => (9, 2),
        };
        if (lip..24).contains(&x) {
            68 + rise
        } else {
            68
        }
    }

    /// Give both flat runs 270 powered ticks. On the bank each driver
    /// gets the same 60 ticks of reverse, after a different run-up.
    pub fn input(self, second: bool, tick: u64) -> SurfaceTankAction {
        let wait = if second { 30 } else { 0 };
        let reverse = if second { 180 } else { 90 };
        let drive = match self {
            _ if !(1..=300).contains(&tick) => 0.,
            Self::Flat if !(1 + wait..=270 + wait).contains(&tick) => 0.,
            Self::Step if second => 0.65,
            Self::Bank if tick > reverse + 60 => 0.,
            Self::Bank if tick > reverse => -1.,
            _ => 1.,
        };
        SurfaceTankAction {
            drive,
            brake: drive == 0.,
            ..Default::default()
        }
    }
}
