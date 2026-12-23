//! Climb once per shower. Leaving the upper board unweighted to chase
//! a brief dry patch below can cost the board as well as the footing.
use super::*;

#[derive(Default)]
pub(super) enum Hop {
    #[default]
    Waiting,
    Crossing {
        site: Block,
        board: BodyId,
        launched: u64,
    },
    Done,
}

impl Stranded {
    pub(in crate::stranded) fn change_level(
        &mut self,
        world: &PhysicsWorld,
        suit: SpacelingSnapshot,
        rain: &RainEvent,
    ) -> bool {
        match self.shelter.hop {
            Hop::Waiting => {
                let Some((site, board)) = self.dry_board(world, suit, rain) else {
                    return false;
                };
                self.shelter.hop = Hop::Crossing {
                    site,
                    board,
                    launched: self.age,
                };
                self.control.jump_held = true;
                true
            }
            Hop::Crossing {
                site,
                board,
                launched,
            } => {
                if !suit.grounded()
                    && self.age - launched < SECOND
                    && self.perch == Some(site)
                    && let Some(top) = site.wood_top(world, board, self.layout.pitch)
                    && let Some(pose) = world.motion(board)
                    && (pose.position.x - site.feet.x).abs() < self.layout.pitch * CELL_HALF
                {
                    // A loose board can rise and tilt during the hop.
                    // Brake for the high corner, even if it's no longer flat.
                    let climbing = suit.motion.linear_velocity.y;
                    let rise = top - self.feet.y;
                    self.control.jump_held =
                        climbing < 0. && self.vertical_burn(rise.min(0.), climbing, Some(rise));
                    self.steer_climb(pose.position.x - self.feet.x, 0.);
                    return true;
                }
                self.shelter.hop = Hop::Done;
                false
            }
            Hop::Done => false,
        }
    }

    fn dry_board(
        &self,
        world: &PhysicsWorld,
        suit: SpacelingSnapshot,
        rain: &RainEvent,
    ) -> Option<(Block, BodyId)> {
        // React at the first splash. Waiting for the usual half-second
        // of wet boots can let runoff lift the loose board off its cleat.
        let site = self.perch?;
        if self.still < STAND_TICKS
            || self.place.block() != Some(site)
            || !site.covered
            || !site.wet_boot(rain, self.feet, self.angle)
        {
            return None;
        }
        let (board, top) = self.higher_tread(world, site, suit.support?.collider)?;
        (!site.wet_boot(rain, top, 0.) && suit.energy >= self.departure_energy(top - self.feet))
            .then_some((site, board))
    }
}
