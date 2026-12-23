//! Loose timbers on level ground. The dry gauge is just inside
//! the future eave. The other gauge stays outside the work site.
use super::*;
use engine_rapier::spaceling::{
    joinery::TimberPeg,
    shelter::build::{FLOORBOARD_HALF, RAISED_BASE_HALF, ShelterBuilder, ShelterSite},
};

const POST: f32 = 0.65;
pub(super) const START: Vec2 = Vec2::new(POST + 0.63, 0.45);

const fn block(id: u64, name: &'static str, x: f32) -> wood::Sample {
    wood::Sample {
        half: Vec2::new(0.25, 0.25),
        ..wood::Sample::log(id, name, x)
    }
}

pub(super) const STOCK: [wood::Sample; 3] = [
    block(5, "Base", POST),
    block(6, "Block", POST + 1.70),
    wood::Sample {
        along_surface: POST - 2.15,
        ..WOOD[1]
    },
];

// Stand the longer base on end and lay the thin cut on its side.
// Leave a landing between the floorboard and the branch for the extra trip.
pub(super) const RAISED: [wood::Sample; 4] = [
    wood::Sample {
        half: RAISED_BASE_HALF,
        ..STOCK[0]
    },
    STOCK[1],
    wood::Sample {
        along_surface: POST - 2.75,
        ..STOCK[2]
    },
    wood::Sample {
        half: FLOORBOARD_HALF,
        ..wood::Sample::log(7, "Floor", POST - 1.12)
    },
];

impl Layout {
    pub(crate) fn is_build(self) -> bool {
        matches!(self, Self::Construction | Self::Raised)
    }

    pub(crate) fn site(self) -> Option<ShelterSite> {
        if !self.is_build() {
            return None;
        }
        let stock = self.wood();
        let peg = |piece: &wood::Sample| TimberPeg {
            timber: piece.timber(),
            support: ColliderId::new(PLANET_ID, ColliderRole::PRIMARY, 0),
            foot: JointId::new(piece.body.entity, JointRole::PRIMARY),
        };
        Some(ShelterSite {
            base: peg(&stock[0]),
            block: stock[1].timber(),
            branch: stock[2].timber(),
            floor: stock.get(3).map(peg),
            wall_joint: JointId::new(stock[1].body.entity, JointRole::PRIMARY),
            roof_joint: JointId::new(stock[2].body.entity, JointRole::PRIMARY),
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Builder {
    Bank(builder::Builder),
    Construction(ShelterBuilder),
}

impl Builder {
    pub(crate) fn new(tick: u64, layout: Layout) -> Self {
        if layout.is_build() {
            Self::Construction(ShelterBuilder::default())
        } else {
            Self::Bank(builder::Builder::new(tick, layout))
        }
    }
}

impl SpacelingLabState {
    pub(crate) fn site(&self) -> Option<ShelterSite> {
        match &self.ground {
            Ground::Bank(trial) => trial.layout.site(),
            Ground::Planet(_) => None,
        }
    }

    pub(crate) fn bank_builder(&self) -> Option<&builder::Builder> {
        match &self.builder {
            Some(Builder::Bank(b)) => Some(b),
            _ => None,
        }
    }

    pub(crate) fn construction(&self) -> Option<ShelterBuilder> {
        match self.builder {
            Some(Builder::Construction(b)) => Some(b),
            _ => None,
        }
    }

    pub(crate) fn build(&mut self, dt: f32) -> Option<SpacelingLabAction> {
        let Ground::Bank(trial) = &self.ground else {
            return None;
        };
        let mut builder = self.builder?;
        let action = match &mut builder {
            Builder::Bank(b) => b.decide(self, trial),
            Builder::Construction(b) => {
                let action = b.decide(
                    trial.layout.site()?,
                    &self.spaceling,
                    &self.physics,
                    self.facing,
                    dt,
                );
                SpacelingLabAction {
                    walk: action.walk,
                    jump_held: action.jump_held,
                    grip_held: action.toggle,
                    fasten_held: b.fasten_held(),
                    ..Default::default()
                }
            }
        };
        self.builder = Some(builder);
        Some(action)
    }
}
