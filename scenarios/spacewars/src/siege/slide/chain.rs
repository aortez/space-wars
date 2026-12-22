//! One shell at the neck of the summit. Each shelf is solid rock.
//! A mark follows a body through splits, but only a new release from
//! the planet extends the chain.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ledges {
    Open,
    Single,
    Offset,
    High,
    Low,
}

impl Ledges {
    pub(super) fn rock(self, x: i32, y: i32) -> bool {
        // Half-metre grid. Each shelf stands on a narrow pillar.
        let shelf = |left: i32, top: i32, rows: i32, pillar: i32| {
            (left..left + 9).contains(&x) && (top - rows + 1..=top).contains(&y)
                || (left + 1..left + 1 + pillar).contains(&x) && y <= top - rows
        };
        let lower = shelf(-10, 75, 2, 1);
        match self {
            Self::Open => false,
            Self::Single => shelf(-21, 84, 3, 2),
            Self::Offset => shelf(-21, 84, 3, 2) || lower,
            Self::High => shelf(-16, 83, 3, 2) || lower,
            Self::Low => shelf(-14, 80, 3, 1) || lower,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChainTrial {
    pub ledges: Ledges,
    pub pan: u8,
    pub fire: bool,
}

impl ChainTrial {
    pub const TICKS: u64 = 420;
    pub const TRIGGER: u64 = 61;

    const fn shot(ledges: Ledges, pan: u8) -> Self {
        Self {
            ledges,
            pan,
            fire: true,
        }
    }

    pub const RUNS: [[Self; 3]; 3] = [
        [
            Self::shot(Ledges::High, 44),
            Self::shot(Ledges::High, 46),
            Self::shot(Ledges::High, 45),
        ],
        [
            Self {
                fire: false,
                ..Self::shot(Ledges::Offset, 45)
            },
            Self::shot(Ledges::Offset, 45),
            Self::shot(Ledges::Offset, 46),
        ],
        [
            Self::shot(Ledges::Open, 45),
            Self::shot(Ledges::Single, 45),
            Self::shot(Ledges::Low, 45),
        ],
    ];

    pub fn start(self, seed: u64) -> Siege {
        SlideTrial::Cannon(self.pan).start(seed, Slope::Chain(self.ledges))
    }

    pub fn driver(self, tick: u64) -> SurfaceTankAction {
        let mut action = SlideTrial::Cannon(self.pan).driver(tick);
        action.fire &= self.fire;
        action
    }

    pub fn step(self, g: &mut Siege) {
        g.aim_tunnel(90, false);
        g.step(Default::default(), self.driver(g.tick() + 1));
    }
}

#[derive(Clone, Debug)]
pub struct Crater {
    pub tick: u64,
    pub point: Vec2,
    pub work: f32,
    /// Index of the release that supplied the incoming rock. None for a shell.
    pub parent: Option<usize>,
    pub generation: usize,
    pub incoming: f32,
    pub detached: f32,
    /// Centres of cells ejected from the planet as chips or dust.
    pub cells: Vec<Vec2>,
}

#[derive(Clone, Debug, Default)]
pub struct Reaction {
    origins: BTreeMap<u64, usize>,
    pub craters: Vec<Crater>,
}

impl Reaction {
    pub(crate) fn record(
        &mut self,
        mut crater: Crater,
        impactor: Option<u64>,
        released: impl Iterator<Item = u64>,
    ) {
        if let Some(id) = impactor {
            // Gravity failures and tool cuts do not prove a link to a shell.
            let Some(&parent) = self.origins.get(&id) else {
                return;
            };
            crater.parent = Some(parent);
            crater.generation = self.craters[parent].generation + 1;
        }
        let index = self.craters.len();
        self.origins.extend(released.map(|id| (id, index)));
        self.craters.push(crater);
    }

    pub(super) fn inherit(&mut self, parent: u64, kept: bool, children: impl Iterator<Item = u64>) {
        if let Some(&origin) = self.origins.get(&parent) {
            if !kept {
                self.origins.remove(&parent);
            }
            self.origins.extend(children.map(|id| (id, origin)));
        }
    }
}
