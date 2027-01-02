//! Player head probes and block motion in a searched world.

use crate::sketch::{Blind, Ground, SideLaw, Sketch};
use smb_model::{
    blocks::{Hit, State, Terrain},
    ir::Snapshot,
};

#[derive(Clone, Debug)]
pub struct HeadContact {
    pub blocks: State,
    pub last: Hit,
    /// Opt-in feet coin handling; head coins already follow the native path.
    pub feet_coins: bool,
    /// Opt-in side-probe coin handling (`$DD9F -> $DDA9 -> $DE05`), clearing
    /// `$C2`/`$C3` floating coins without a wall shove or speed reset.
    pub side_coins: bool,
}

struct Map<'a, G>(&'a mut G);

impl<G: Ground> Terrain for Map<'_, G> {
    fn read(&self, x: u16, y: u8) -> Option<u8> {
        self.0
            .probe_byte((x / 8) as i16, (i16::from(y) - 8).div_euclid(8))
    }
    fn write(&mut self, x: u16, y: u8, byte: u8) -> bool {
        self.0
            .write_probe_byte((x / 8) as i16, (i16::from(y) - 8).div_euclid(8), byte)
    }
}

impl<G: Ground> Sketch<G> {
    /// Seed once at a handover. Rollouts only read the model and its terrain.
    pub fn seed_head_contact(&mut self, seen: &Snapshot) {
        assert_eq!(
            self.side_law,
            SideLaw::RomRow,
            "head contact requires native terrain order"
        );
        self.protection = Some(seen.world.protection);
        self.head_contact = Some(HeadContact {
            blocks: seen.world.blocks,
            last: Hit::default(),
            feet_coins: false,
            side_coins: false,
        });
        self.blinds.retain(|blind| *blind != Blind::HeadBonk);
    }

    pub(crate) fn head_probe(&mut self, arriving_y: i16) {
        let Some(head) = &mut self.head_contact else {
            return;
        };
        if !self.in_control {
            return;
        }
        head.last = head.blocks.head(
            self.x,
            arriving_y.wrapping_add(256) as u16,
            (self.v_force >> 8) as i8,
            &mut Map(&mut self.ground),
        );
        if let Some(velocity) = head.last.velocity {
            self.v_force = (i16::from(velocity) << 8) | (self.v_force & 0xff);
        }
        if head.last.contact == smb_model::blocks::Contact::Coin {
            // $DCC9 -> $DD1A -> $DE05 returns without feet or sides. $DC73
            // has already marked an initially grounded/climbing body as falling.
            self.grounded = false;
            if head.blocks.form.swimming {
                self.float_state = 1;
            } else if matches!(self.float_state, 0 | 3) {
                self.float_state = 2;
            }
        }
    }

    pub(crate) fn head_ends_terrain(&self) -> bool {
        self.head_contact
            .as_ref()
            .is_some_and(|head| head.last.contact == smb_model::blocks::Contact::Coin)
    }

    /// $DD01/$DD15 collect the first selected foot coin before the velocity
    /// and support tests. A nonzero west cell masks the east cell.
    pub(crate) fn foot_coin(&mut self, arriving_y: i16) -> bool {
        let Some(head) = &mut self.head_contact else {
            return false;
        };
        if !head.feet_coins
            || !self.in_control
            || head.blocks.form.disabled
            || !(0..0xcf).contains(&arriving_y)
        {
            return false;
        }
        if head.last.contact == smb_model::blocks::Contact::Coin {
            return true;
        }
        let row = (arriving_y + 32 - 8).div_euclid(8);
        for offset in smb_model::ring::FEET_X_OFFS {
            let column = (self.x.wrapping_add(offset) / 8) as i16;
            match self.ground.probe_byte(column, row) {
                Some(0) => continue,
                Some(0xc2 | 0xc3) => {
                    head.last.contact = smb_model::blocks::Contact::Coin;
                    head.last.coins = 1;
                    head.last.unknown |= !self.ground.write_probe_byte(column, row, 0);
                    // $DE05 returns from the entire terrain pass. Preserve the
                    // airborne state that $DC73 establishes before probing.
                    self.grounded = false;
                    if head.blocks.form.swimming {
                        self.float_state = 1;
                    } else if matches!(self.float_state, 0 | 3) {
                        self.float_state = 2;
                    }
                    return true;
                }
                _ => return false,
            }
        }
        false
    }

    pub(crate) fn step_blocks(&mut self) {
        let Some(head) = &mut self.head_contact else {
            return;
        };
        // The model knows its own queue writes. Other graphics producers may
        // delay restoration; their queue scheduling remains outside this arm.
        head.last.unknown |= head
            .blocks
            .restore(&mut Map(&mut self.ground), head.last.graphics_busy);
        head.blocks.step();
        if let Some(projectiles) = &mut self.projectiles {
            projectiles.field.box_references = head.blocks.parts.map(|part| part.x);
        }
    }
}
