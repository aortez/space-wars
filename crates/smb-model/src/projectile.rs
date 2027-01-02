//! Held and flying hammers in the cartridge's nine miscellaneous slots.
//!
//! The previous collision rectangle and the shared off-screen byte are state:
//! `$BB28` asks contact before `$BB2B..$BB34` refreshes either of them. Motion
//! alone cannot reproduce a hammer hit. The Hammer Bro handler requests births;
//! non-hammer miscellaneous handlers remain outside this model.

use crate::{frame::object_box_row, motion};

pub const SLOTS: usize = 9;

/// Four stored screen bytes, including rectangles that wrap at 256.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScreenBox {
    pub left: u8,
    pub top: u8,
    pub right: u8,
    pub bottom: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlatformSide {
    Left,
    Right,
}

/// `$DBBC-$DC14`, after overlap and the caller's visibility gates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlatformContact {
    pub velocity: u8,
    pub riding: bool,
    pub side: Option<PlatformSide>,
}

impl ScreenBox {
    pub fn platform_contact(self, platform: Self, velocity: u8) -> Option<PlatformContact> {
        if !self.overlaps(platform) {
            return None;
        }
        let velocity = if self.rising_into_underside(platform, velocity) {
            1
        } else {
            velocity
        };
        let riding = self.bottom.wrapping_sub(platform.top) < 6 && velocity & 0x80 == 0;
        let side = if riding {
            None
        } else if self.right.wrapping_sub(platform.left) < 8 {
            Some(PlatformSide::Right)
        } else if platform.right.wrapping_sub(self.left).wrapping_sub(1) < 9 {
            Some(PlatformSide::Left)
        } else {
            None
        };
        Some(PlatformContact {
            velocity,
            riding,
            side,
        })
    }

    /// $DBBC-$DBCD: the platform bottom touches the rising player's box top.
    pub fn rising_into_underside(self, platform: Self, velocity: u8) -> bool {
        velocity & 0x80 != 0
            && self.overlaps(platform)
            && platform.bottom.wrapping_sub(self.top) < 4
    }

    /// `$E325..$E387`, with the player as the first rectangle.
    pub fn overlaps(self, other: Self) -> bool {
        fn axis(lo: u8, hi: u8, other_lo: u8, other_hi: u8) -> bool {
            if other_lo < lo {
                if other_lo < hi {
                    hi < lo || other_hi >= lo
                } else {
                    other_lo == hi || other_hi < other_lo || other_hi >= lo
                }
            } else if other_lo == lo || other_lo <= hi {
                true
            } else {
                other_lo > other_hi && other_hi >= lo
            }
        }
        axis(self.left, self.right, other.left, other.right)
            && axis(self.top, self.bottom, other.top, other.bottom)
    }

    pub fn at(row: u8, x: u8, y: u8) -> Option<Self> {
        let row = object_box_row(row)?;
        Some(Self {
            left: x.wrapping_add(row.west as u8),
            top: y.wrapping_add(row.north as u8),
            right: x.wrapping_add(row.east as u8),
            bottom: y.wrapping_add(row.south as u8),
        })
    }

    /// `$E2DE` clips using its caller's position index. Ordinary enemies supply
    /// their own X; hammer callers supply the position four slots behind.
    pub fn clip(&mut self, reference_x: u16, camera: u16) {
        if reference_x >= camera.wrapping_add(128) {
            if self.right & 0x80 == 0 {
                if self.left & 0x80 == 0 {
                    self.left = 0xff;
                }
                self.right = 0xff;
            }
        } else if self.left >= 0xa0 {
            if self.right & 0x80 != 0 {
                self.right = 0;
            }
            self.left = 0;
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Slot {
    /// `$002A+n`: high bit selects the hammer handler; low bits count down
    /// while held, then remain at 1 during flight.
    pub state: u8,
    /// `$06AE+n`, the ordinary enemy slot whose hand holds the projectile.
    pub owner: u8,
    pub x: u16,
    pub y: u16,
    pub motion: u8,
    pub x_remainder: u8,
    pub velocity: u8,
    pub force: u8,
    pub y_remainder: u8,
    pub box_row: u8,
    pub collision_box: ScreenBox,
    pub contact_latch: bool,
}

impl Slot {
    pub fn is_hammer(&self) -> bool {
        self.state & 0x80 != 0
    }

    /// `$BAC8..$BB26`. Returns whether this frame reaches the contact call.
    fn advance(&mut self, owner: Thrower) -> bool {
        if self.state & 0x7f >= 2 {
            if self.state & 0x7f == 2 {
                self.velocity = 0xfe;
                self.motion = if owner.facing == 1 { 0x10 } else { 0xf0 };
            }
            self.state = self.state.wrapping_sub(1);
            self.x = owner.x.wrapping_add(2);
            self.y = 0x100 | u16::from(owner.y.wrapping_sub(10));
            false
        } else {
            let moved = motion::mover_y(
                self.y_remainder,
                self.velocity,
                self.force,
                self.y as u8,
                0x10,
                4,
                false,
                0,
            );
            self.y = (u16::from(((self.y >> 8) as u8).wrapping_add(moved.page)) << 8)
                | u16::from((self.y as u8).wrapping_add(moved.delta));
            self.y_remainder = moved.remainder;
            self.velocity = moved.velocity_hi;
            self.force = moved.velocity_lo;
            let moved = motion::mover_x(self.x as u8, self.x_remainder, self.motion);
            self.x = (u16::from(((self.x >> 8) as u8).wrapping_add(moved.page)) << 8)
                | u16::from(moved.x_lo);
            self.x_remainder = moved.remainder;
            true
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Thrower {
    pub x: u16,
    pub y: u8,
    pub facing: u8,
}

/// Timers used by `$D7C4` and `$D92C`. Both immunity timers belong to the
/// slower `$0795..$07A3` group; freeze delays that group's clock as well.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Protection {
    pub freeze: u8,
    pub interval: u8,
    pub injury: u8,
    pub star: u8,
}

impl Protection {
    pub(crate) fn read(peek: &impl Fn(u16) -> u8) -> Self {
        Self {
            freeze: peek(0x0747),
            interval: peek(0x077f),
            injury: peek(0x079e),
            star: peek(0x079f),
        }
    }

    /// `$80F6..$8117`, before the frame's gameplay handlers. Paused frames
    /// never enter this clock and must not call it. Returns the slow timer pulse.
    pub fn tick(&mut self) -> bool {
        self.freeze = self.freeze.saturating_sub(1);
        if self.freeze != 0 {
            return false;
        }
        self.interval = self.interval.wrapping_sub(1);
        if self.interval & 0x80 != 0 {
            self.interval = 20;
            self.injury = self.injury.saturating_sub(1);
            self.star = self.star.saturating_sub(1);
            return true;
        }
        false
    }

    pub fn immune(&self) -> bool {
        self.injury != 0 || self.star != 0
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Field {
    pub slots: [Slot; SLOTS],
    /// Positions at indices 9..12 for `$E2DE`. Later slots reference the
    /// miscellaneous slot four places earlier, including inactive slots.
    pub box_references: [u16; 4],
    /// `$03D6`, shared by the descending slot walk and retained between frames.
    pub offscreen: u8,
}

pub struct Step<'a> {
    pub counter: u8,
    pub camera: u16,
    pub player_box: ScreenBox,
    pub throwers: &'a [Thrower; 5],
    pub frozen: bool,
    /// A star or injury immunity suppresses damage, but not the contact latch
    /// or horizontal reversal. The caller owns these timers.
    pub immune: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Events {
    pub harm: Option<usize>,
    pub reversed: u16,
    pub removed: u16,
    /// Ordinary owner slots whose throwing bit must be cleared at `$BAFA`.
    pub released_owners: u8,
    /// Slots whose non-hammer handler, owner, or box row could not be stepped.
    pub unmodelled: u16,
}

impl Field {
    /// `$BA94`: select one slot, refuse an occupied slot or its sprite group,
    /// then stamp only state, owner and box row. Fractions and latches survive.
    pub fn throw(&mut self, owner: u8, random: u8, active_tail: [bool; 3]) -> Option<usize> {
        let index = usize::from(if random & 7 == 0 {
            random & 8
        } else {
            random & 7
        });
        if self.slots[index].state != 0 || active_tail[index / 3] {
            return None;
        }
        self.slots[index].state = 0x90;
        self.slots[index].owner = owner;
        self.slots[index].box_row = 7;
        Some(index)
    }

    /// Newly observed throws, including reuse of a slot whose old hammer was
    /// still flying at the preceding observation. Held counts only decrease.
    pub fn new_hammers_since(&self, before: &Self) -> u16 {
        self.slots
            .iter()
            .zip(&before.slots)
            .enumerate()
            .fold(0, |mask, (index, (now, old))| {
                let born = now.is_hammer()
                    && (!old.is_hammer()
                        || now.owner != old.owner
                        || now.state & 0x7f > old.state & 0x7f);
                mask | (u16::from(born) << index)
            })
    }

    /// The IR's read boundary. The mover uses the player-first index n+13;
    /// the built-box row uses n+9. These offsets are intentionally different.
    pub(crate) fn read(peek: &impl Fn(u16) -> u8) -> Self {
        let word = |hi, lo| u16::from(peek(hi)) * 256 + u16::from(peek(lo));
        Self {
            slots: std::array::from_fn(|index| {
                let n = index as u16;
                let b = 0x04ac + 4 * (n + 9);
                Slot {
                    state: peek(0x002a + n),
                    owner: peek(0x06ae + n),
                    x: word(0x007a + n, 0x0093 + n),
                    y: word(0x00c2 + n, 0x00db + n),
                    motion: peek(0x0064 + n),
                    x_remainder: peek(0x040d + n),
                    velocity: peek(0x00ac + n),
                    force: peek(0x0440 + n),
                    y_remainder: peek(0x0423 + n),
                    box_row: peek(0x04a2 + n),
                    collision_box: ScreenBox {
                        left: peek(b),
                        top: peek(b + 1),
                        right: peek(b + 2),
                        bottom: peek(b + 3),
                    },
                    contact_latch: peek(0x06be + n) != 0,
                }
            }),
            box_references: std::array::from_fn(|n| word(0x0076 + n as u16, 0x008f + n as u16)),
            offscreen: peek(0x03d6),
        }
    }

    /// `$BB96` visits high slots first. A harm freezes lower slots immediately,
    /// while box rebuilding and off-screen removal still run.
    pub fn step(&mut self, context: Step<'_>) -> Events {
        let mut events = Events::default();
        let mut frozen = context.frozen;
        for index in (0..SLOTS).rev() {
            let reference = if index < 4 {
                self.box_references[index]
            } else {
                self.slots[index - 4].x
            };
            let slot = &mut self.slots[index];
            if !slot.is_hammer() {
                if slot.state != 0 {
                    events.unmodelled |= 1 << index;
                }
                continue;
            }
            if !frozen {
                let owner = context.throwers.get(usize::from(slot.owner));
                if owner.is_none() && slot.state & 0x7f >= 2 {
                    events.unmodelled |= 1 << index;
                    continue;
                }
                if slot.state & 0x7f == 2 {
                    events.released_owners |= 1 << slot.owner;
                }
                let asks = slot.advance(owner.copied().unwrap_or_default());
                if asks && context.counter & 1 != 0 && self.offscreen == 0 {
                    if context.player_box.overlaps(slot.collision_box) {
                        if !slot.contact_latch {
                            slot.contact_latch = true;
                            slot.motion = slot.motion.wrapping_neg();
                            events.reversed |= 1 << index;
                            if !context.immune {
                                events.harm = Some(index);
                                frozen = true;
                            }
                        }
                    } else {
                        slot.contact_latch = false;
                    }
                }
            }
            self.offscreen = offscreen_bits(slot.x, slot.y, context.camera);
            if let Some(mut rect) = ScreenBox::at(
                slot.box_row,
                slot.x.wrapping_sub(context.camera) as u8,
                slot.y as u8,
            ) {
                rect.clip(reference, context.camera);
                slot.collision_box = rect;
            } else {
                events.unmodelled |= 1 << index;
            }
            if self.offscreen & 0xfc != 0 {
                slot.state = 0;
                events.removed |= 1 << index;
            }
        }
        events
    }
}

/// `$F1F6` and `$F239`, including the byte comparison used at page boundaries.
pub(crate) fn offscreen_bits(x: u16, y: u16, camera: u16) -> u8 {
    const X_MASK: [u8; 16] = [
        0x7f, 0x3f, 0x1f, 0x0f, 7, 3, 1, 0, 0x80, 0xc0, 0xe0, 0xf0, 0xf8, 0xfc, 0xfe, 0xff,
    ];
    const Y_MASK: [u8; 9] = [0, 8, 12, 14, 15, 7, 3, 1, 0];
    let mut horizontal = 0;
    let mut vertical = 0;
    for side in [1usize, 0] {
        let difference = camera
            .wrapping_add(if side == 1 { 255 } else { 0 })
            .wrapping_sub(x);
        let high = (difference >> 8) as u8 as i8;
        let mut index = if high < 0 {
            [7, 15][side]
        } else {
            [15, 7][side]
        };
        if high == 0 && (difference as u8) < 0x38 {
            index = usize::from((difference as u8) >> 3) + if side == 0 { 8 } else { 0 };
        }
        horizontal = X_MASK[index];
        if horizontal != 0 {
            break;
        }
    }
    for side in [1usize, 0] {
        let difference = (if side == 1 { 0x100u16 } else { 0x1ff }).wrapping_sub(y);
        let high = (difference >> 8) as u8 as i8;
        let mut index = if high < 0 { [4, 0][side] } else { [0, 4][side] };
        if high == 0 && (difference as u8) < 0x20 {
            index = usize::from((difference as u8) >> 3) + if side == 0 { 4 } else { 0 };
        }
        vertical = Y_MASK[index];
        if vertical != 0 {
            break;
        }
    }
    (horizontal >> 4) | (vertical << 4)
}
