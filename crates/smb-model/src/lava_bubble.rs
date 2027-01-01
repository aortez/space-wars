//! The kind-$0C handler at $C9B0. The caller owns the slow timer and freeze gate.
use crate::motion::hopper_fall;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct State {
    pub y: u16,
    pub velocity: u8,
    pub force: u8,
    pub remainder: u8,
    pub timer: u8,
    pub state: u8,
    pub facing: u8,
    pub box_row: u8,
}

impl State {
    /// $C2F7 resets the launch position and shape, preserving the Y fraction.
    pub fn initialize(&mut self) {
        self.y = 0x0202;
        self.timer = 1;
        self.state = 0;
        self.box_row = 9;
        self.facing = 2;
        self.velocity = 0;
        self.force = 0;
    }

    /// The slot reads $07A8+n after the frame's random-register shift.
    pub fn step(&mut self, random: u8) {
        if self.timer == 0 {
            self.initialize();
            self.force = random | 0x80;
            self.timer = (random & 0x0f) | 6;
            self.velocity = 0xf9;
        }
        let moved = hopper_fall(self.velocity, self.remainder, self.force, self.y as u8);
        self.y = self.y.wrapping_add_signed(i16::from(moved.delta));
        self.velocity = moved.velocity;
        self.force = moved.force;
        self.remainder = moved.y_remainder;
    }
}
