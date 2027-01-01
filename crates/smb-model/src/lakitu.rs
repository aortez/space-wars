//! Lakitu's horizontal pursuit, from `MoveLakitu` and `PlayerLakituDiff`.
//! The caller supplies the current player's speed and this frame's camera travel.

pub fn rate(
    x: u16,
    player_x: u16,
    player_speed: u8,
    scroll: u8,
    speed: u8,
    direction: &mut u8,
) -> u8 {
    let difference = x.wrapping_sub(player_x);
    let side = u8::from(difference & 0x8000 != 0);
    let mut distance = if side != 0 {
        (difference as u8).wrapping_neg()
    } else {
        difference as u8
    };
    if distance >= 60 {
        distance = 60;
        if side != *direction {
            if *direction != 0 {
                let slower = speed.wrapping_sub(1);
                if slower != 0 {
                    return slower;
                }
            }
            *direction = side;
        }
    }
    let mut row = 0;
    if player_speed != 0 && scroll != 0 {
        row = if player_speed >= 25 && scroll >= 2 {
            2
        } else {
            1
        };
        // The direction shares the native vertical-speed byte for this kind.
        if *direction == 0 {
            row = 0;
        }
    }
    [0x15u8, 0x30, 0x40][row].wrapping_sub(((distance & 0x3c) >> 2) + 1)
}
