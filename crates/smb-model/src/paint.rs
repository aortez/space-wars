//! The background-column task clock and its gate on ordinary enemy births.
//! `$AF6F` advances the task after enemies; `$C053` reads the previous task byte.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct State {
    /// `$071F`: eight tasks per pair of background columns.
    pub remaining: u8,
    /// `$073D`: accumulated camera pixels, consumed in groups of 32.
    pub pending_scroll: u8,
}

impl State {
    pub(crate) fn read(peek: &impl Fn(u16) -> u8) -> Self {
        Self {
            remaining: peek(0x071f),
            pending_scroll: peek(0x073d),
        }
    }

    pub fn allows_birth(&self) -> bool {
        self.remaining & 7 != 7
    }

    /// `$AFCC`: camera motion accumulates before the ordinary slot loop.
    pub fn scroll(&mut self, pixels: u8) {
        self.pending_scroll = self.pending_scroll.wrapping_add(pixels);
    }

    /// The task dispatched before the end-of-frame decrement, if one runs.
    pub fn task(&self, secondary_graphics_busy: bool) -> Option<u8> {
        if secondary_graphics_busy
            || self.remaining == 0 && (self.pending_scroll.wrapping_sub(32) as i8) < 0
        {
            None
        } else {
            Some(self.remaining.wrapping_sub(1) & 7)
        }
    }

    /// `$AF6F..$AF92`, then `$92B0`: a secondary graphics producer can defer
    /// the task by setting `$0773` to 6. NMI clears that selector every frame.
    pub fn finish(&mut self, secondary_graphics_busy: bool) {
        if secondary_graphics_busy {
            return;
        }
        if self.remaining == 0 {
            // CMP #$20 / BMI tests the subtraction's sign, not its carry.
            if (self.pending_scroll.wrapping_sub(32) as i8) < 0 {
                return;
            }
            self.pending_scroll = self.pending_scroll.wrapping_sub(32);
            self.remaining = 8;
        }
        self.remaining = self.remaining.wrapping_sub(1);
    }
}
