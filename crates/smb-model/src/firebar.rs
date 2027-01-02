//! Firebar spin, sprite positions and the cartridge's point-distance contact test.

/// `$CCC7`: eleven radii, each sampled over an eight-step quarter turn.
const POSITIONS: [[u8; 9]; 11] = [
    [0, 1, 3, 4, 5, 6, 7, 7, 8],
    [0, 3, 6, 9, 11, 13, 14, 15, 16],
    [0, 4, 9, 13, 16, 19, 22, 23, 24],
    [0, 6, 12, 18, 22, 26, 29, 31, 32],
    [0, 7, 15, 22, 28, 33, 37, 39, 40],
    [0, 9, 18, 27, 33, 39, 44, 47, 48],
    [0, 11, 21, 31, 39, 46, 51, 55, 56],
    [0, 12, 24, 36, 45, 53, 59, 62, 64],
    [0, 14, 27, 40, 50, 59, 66, 70, 72],
    [0, 15, 31, 45, 56, 66, 74, 78, 80],
    [0, 17, 34, 49, 62, 73, 81, 86, 88],
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bar {
    pub kind: u8,
    pub x: u16,
    /// Native page and low byte, unlike the planner's page-one-origin Y.
    pub y: u16,
    /// `$0058+n` and `$00A0+n`.
    pub fraction: u8,
    pub phase: u8,
    /// `$0388+n` and `$0034+n`.
    pub speed: u8,
    pub direction: u8,
}

impl Bar {
    pub fn read(peek: &impl Fn(u16) -> u8, slot: u16) -> Option<Self> {
        let kind = peek(0x16 + slot);
        let active = peek(0x0f + slot);
        // A long bar's duplicate OAM owner is not a second spinning object.
        if active == 0 || active & 0x80 != 0 || !(0x1b..=0x1f).contains(&kind) {
            return None;
        }
        Some(Self {
            kind,
            x: u16::from(peek(0x6e + slot)) << 8 | u16::from(peek(0x87 + slot)),
            y: u16::from(peek(0xb6 + slot)) << 8 | u16::from(peek(0xcf + slot)),
            fraction: peek(0x58 + slot),
            phase: peek(0xa0 + slot),
            speed: peek(0x388 + slot),
            direction: peek(0x34 + slot),
        })
    }

    /// ProcFirebar stops on offscreen bit 3; frozen bars still draw and apply
    /// the long-bar horizontal-phase correction, but do not spend spin speed.
    pub fn advance(&mut self, camera: u16, frozen: bool) -> bool {
        if crate::projectile::offscreen_bits(self.x, self.y, camera) & 8 != 0 {
            return false;
        }
        if !frozen {
            let word = u16::from(self.phase) << 8 | u16::from(self.fraction);
            let word = if self.direction == 0 {
                word.wrapping_add(u16::from(self.speed))
            } else {
                word.wrapping_sub(u16::from(self.speed))
            };
            self.fraction = word as u8;
            self.phase = (word >> 8) as u8 & 31;
        }
        if self.kind == 0x1f && matches!(self.phase, 8 | 24) {
            self.phase += 1;
        }
        true
    }

    /// OAM-space points, including the pivot. Wrapped X displacements that
    /// differ by 89 or more hide that segment at Y=$F8, as DrawFirebar_Collision does.
    pub fn points(&self, camera: u16) -> impl Iterator<Item = (u8, u8)> + '_ {
        let x = self.x.wrapping_sub(camera) as u8;
        let y = self.y as u8;
        let fold = |phase: u8| {
            let p = phase & 15;
            usize::from(if p <= 8 { p } else { 16 - p })
        };
        let hx = fold(self.phase);
        let vy = fold(self.phase.wrapping_add(8));
        let mirror = [1, 3, 2, 0][usize::from((self.phase & 31) >> 3)];
        let count = if self.kind == 0x1f { 12 } else { 6 };
        (0..count).map(move |part| {
            if part == 0 {
                return (x, y);
            }
            let row = POSITIONS[part - 1];
            let dx = if mirror & 1 != 0 {
                row[hx]
            } else {
                row[hx].wrapping_neg()
            };
            let dy = if mirror & 2 != 0 {
                row[vy]
            } else {
                row[vy].wrapping_neg()
            };
            let px = x.wrapping_add(dx);
            let py = if px.abs_diff(x) >= 0x59 || y == 0xf8 {
                0xf8
            } else {
                y.wrapping_add(dy)
            };
            (px, py)
        })
    }
}

/// FirebarCollision uses current player Y and last frame's sprite-1 X + 4.
/// Small or crouching players have one sample at Y+24; tall players have three.
pub fn touches(point: (u8, u8), sprite_x: u8, y: u16, compact: bool) -> bool {
    if y >> 8 != 1 || point.0 >= 0xf0 {
        return false;
    }
    let near = |a: u8, b: u8| a.wrapping_sub(b).cast_signed().unsigned_abs() < 8;
    if !near(sprite_x.wrapping_add(4), point.0) {
        return false;
    }
    let offsets: &[u8] = if compact { &[24] } else { &[0, 12, 24] };
    offsets
        .iter()
        .any(|offset| near((y as u8).wrapping_add(*offset), point.1))
}
