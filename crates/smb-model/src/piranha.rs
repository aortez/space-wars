//! Kind-$0D launch bounds and parity-gated motion (`$C787`, `$D3B0`).
//! The caller owns the fast timer and the ordinary contact-before-motion pass.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub y: u8,
    /// `$0058+n`: signed whole pixels on each odd motion frame.
    pub speed: u8,
    /// `$00A0+n`: nonzero while travelling between the two bounds.
    pub moving: u8,
    pub timer: u8,
    pub state: u8,
    /// `$0434+n` and `$0417+n` are bounds for this kind, not fractions.
    pub lower: u8,
    pub upper: u8,
    pub attributes: u8,
    pub box_row: u8,
}

impl State {
    pub fn initialize(&mut self) {
        self.speed = 1;
        self.state = 0;
        self.moving = 0;
        self.lower = self.y;
        self.upper = self.y.wrapping_sub(24);
        self.box_row = 9;
    }

    pub fn step(&mut self, x: u16, player_x: u16, counter: u8, frozen: bool) {
        self.attributes = 0x20;
        if self.state != 0 || self.timer != 0 {
            return;
        }
        if self.moving == 0 {
            let difference = x.wrapping_sub(player_x);
            let distance = if difference & 0x8000 != 0 {
                (difference as u8).wrapping_neg()
            } else {
                difference as u8
            };
            // The native distance gate uses the signed difference's low byte.
            // It delays emerging near Mario; retreating always reverses.
            if self.speed & 0x80 == 0 && distance < 33 {
                return;
            }
            self.speed = self.speed.wrapping_neg();
            self.moving = self.moving.wrapping_add(1);
        }
        if counter & 1 == 0 || frozen {
            return;
        }
        let target = if self.speed & 0x80 != 0 {
            self.upper
        } else {
            self.lower
        };
        self.y = self.y.wrapping_add(self.speed);
        if self.y == target {
            self.moving = 0;
            self.timer = 64;
        }
    }
}
