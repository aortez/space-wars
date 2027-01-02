//! Water level state used by the ordinary player mover, not a level-name rule.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct State {
    pub underwater: bool,
    pub timer: u8,
    pub boosted: bool,
}
impl State {
    pub fn read(peek: &impl Fn(u16) -> u8) -> Self {
        Self {
            underwater: peek(0x704) != 0,
            timer: peek(0x782),
            boosted: peek(0x47d) != 0,
        }
    }
    /// The interrupt decrements $0782 before $B494 tests it on this frame.
    pub fn tick(&mut self) {
        self.timer = self.timer.saturating_sub(1);
    }
    /// $B48B..$B4A2: a fresh A press can renew an airborne stroke while its
    /// grace remains, or when the vertical whole-byte velocity is nonnegative.
    pub fn allows_stroke(&self, grounded: bool, velocity: i16) -> bool {
        self.underwater && (grounded || self.timer != 0 || velocity >= 0)
    }
}
