//! Two tools with independent controls. The tank creates the load,
//! then the cutter works the rock beneath it. No prescribed failures.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuarryCut {
    Idle,
    Chip,
    PierFirst,
    WallFirst,
    Short,
    Through,
    Roof(u8),
}

impl QuarryCut {
    /// The tank aims for this many ticks on both sides of a comparison.
    pub const PAIRS: [([Self; 2], u64); 3] = [
        ([Self::Idle, Self::Chip], 14),
        ([Self::PierFirst, Self::WallFirst], 13),
        ([Self::Short, Self::Through], 0),
    ];

    /// Shoot at 5° and repeat each excavation with and without
    /// redistribution after the first pressure fracture.
    pub const RUPTURE: [Self; 3] = [Self::Idle, Self::Through, Self::Short];
    pub const RUPTURE_TICKS: u64 = 720;

    /// One second of cutting beneath the same 5° shot.
    pub const DIVIDE: [Self; 3] = [Self::Roof(62), Self::Roof(55), Self::Roof(50)];
    pub const DIVIDE_TICKS: u64 = 900;

    pub const START: u64 = 181;
    pub const PIER: u8 = 34;
    pub const WALL: u8 = 90;

    /// Degrees from local horizontal and the trigger for this tick.
    pub fn input(self, tick: u64) -> (u8, bool) {
        let n = tick.saturating_sub(Self::START);
        let (angle, pulses) = match self {
            Self::Idle => (Self::PIER, 0),
            Self::Chip => (Self::PIER, 20),
            Self::PierFirst => (if n < 20 { Self::PIER } else { Self::WALL }, 100),
            Self::WallFirst => (if n < 80 { Self::WALL } else { Self::PIER }, 100),
            Self::Short => (Self::WALL, 79),
            Self::Through => (Self::WALL, 80),
            Self::Roof(angle) => (angle, 60),
        };
        (angle, tick >= Self::START && n < pulses)
    }
}
