//! Loose timbers on level ground. The dry gauge is just inside
//! the future eave. The other gauge stays outside the work site.
use super::*;
use engine_rapier::spaceling::shelter::loft::LoftBuilder;
pub(super) mod mill;
use engine_rapier::spaceling::shelter::mill::{SawStage, Sawyer};
use engine_rapier::spaceling::{
    joinery::{TimberBeam, TimberEnd, TimberPeg},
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
        matches!(
            self,
            Self::Construction | Self::Raised | Self::Spliced | Self::Loft
        )
    }
}

impl Trial {
    pub(crate) fn site(&self) -> Option<ShelterSite> {
        if !self.layout.is_build() || self.layout == Layout::Loft {
            return None;
        }
        let stock = &self.samples;
        let roof = if let Some(mill) = &self.mill {
            let &[far, middle, near] = mill.planks.as_slice() else {
                return None;
            };
            TimberBeam {
                middle,
                ends: Some([far, near].map(|plank| TimberEnd {
                    plank,
                    seam: JointId::new(plank.body.entity, JointRole::PRIMARY),
                })),
            }
        } else {
            stock[2].timber().into()
        };
        let peg = |piece: &wood::Sample| TimberPeg {
            timber: piece.timber(),
            support: ColliderId::new(PLANET_ID, ColliderRole::PRIMARY, 0),
            foot: JointId::new(piece.body.entity, JointRole::PRIMARY),
        };
        Some(ShelterSite {
            base: peg(&stock[0]),
            block: stock[1].timber(),
            roof,
            floor: stock.get(3).map(peg),
            wall_joint: JointId::new(stock[1].body.entity, JointRole::PRIMARY),
            roof_joint: JointId::new(roof.middle.body.entity, JointRole::PRIMARY),
            inside_foot: self
                .mill
                .as_ref()
                .map(|_| JointId::new(stock[0].body.entity, JointRole::new(1))),
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Builder {
    Bank(builder::Builder),
    Mill(Sawyer),
    Construction(ShelterBuilder),
    Loft(LoftBuilder),
}

impl Builder {
    pub(crate) fn resume(state: &mut SpacelingLabState) -> Option<Self> {
        let Ground::Bank(trial) = &mut state.ground else {
            return None;
        };
        let layout = trial.layout;
        let builder = if let Some(mill) = &trial.mill
            && !trial
                .site()
                .is_some_and(|site| site.base.anchored(&state.physics))
        {
            Self::Mill(Sawyer::resume(mill, &state.spaceling, &state.physics))
        } else if layout == Layout::Loft {
            let loft = trial.loft.as_mut()?;
            loft.reassign(&state.spaceling, &state.physics);
            Self::Loft(LoftBuilder::resume(*loft, &state.spaceling, &state.physics))
        } else if layout.is_build() {
            Self::Construction(ShelterBuilder::default())
        } else {
            Self::Bank(builder::Builder::new(state.tick, layout))
        };
        Some(builder)
    }
}

impl SpacelingLabState {
    pub(crate) fn site(&self) -> Option<ShelterSite> {
        match &self.ground {
            Ground::Bank(trial) => trial.site(),
            Ground::Planet(_) | Ground::Launch(_) => None,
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
        let mut next = self.builder?;
        let action = match &mut next {
            Builder::Bank(b) => {
                let action = b.decide(self, trial);
                self.builder = Some(next);
                return Some(action);
            }
            Builder::Mill(sawyer) => {
                let action = sawyer.decide(
                    trial.mill.as_ref()?.view(),
                    &self.spaceling,
                    &self.physics,
                    self.facing,
                    dt,
                );
                let stage = sawyer.stage();
                let fasten_held = sawyer.tool_held();
                if stage == SawStage::Ready {
                    next = Builder::Construction(ShelterBuilder::from_mill());
                }
                SpacelingLabAction {
                    walk: action.walk,
                    jump_held: action.jump_held,
                    grip_held: action.toggle,
                    fasten_held,
                    ..Default::default()
                }
            }
            Builder::Loft(b) => {
                let action = b.decide(
                    trial.loft?,
                    &self.spaceling,
                    &self.physics,
                    self.facing,
                    dt,
                    Self::handles(&self.ground),
                );
                SpacelingLabAction {
                    walk: action.walk,
                    jump_held: action.jump_held,
                    grip_held: action.toggle,
                    fasten_held: b.fasten_held(),
                    ..Default::default()
                }
            }
            Builder::Construction(b) => {
                let action = b.decide(
                    trial.site()?,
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
        if action.grip_held && self.grip_was_held {
            // Release grip for one tick so the builder's edge-triggered
            // toggle pulse is not swallowed by a held grip from the prior tick.
            return Some(SpacelingLabAction {
                grip_held: false,
                ..Default::default()
            });
        }
        self.builder = Some(next);
        Some(action)
    }
}
