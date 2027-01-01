//! Optimistic distance through observed free space for a standing-pose goal.
//! Gravity, jump limits and hazards remain the rollout's job. This field only
//! guides beam retention around walls instead of measuring through them.

use crate::sketch::{Ground, Sketch, Support};
use smb_model::frame::{
    BELOW_THE_FIELD_ROW, PLAYER_BOX, PLAYER_FEET_OFFSET_PIXELS, TOP_CROP_PIXELS,
};
use std::collections::VecDeque;

pub fn clear(ground: &impl Ground, x: u16, y: i16) -> bool {
    [PLAYER_BOX.west, PLAYER_BOX.east].into_iter().all(|dx| {
        [PLAYER_BOX.north, PLAYER_BOX.south - 1]
            .into_iter()
            .all(|dy| {
                let col = (x.wrapping_add(dx) / 8) as i16;
                let row = (y + dy as i16 - TOP_CROP_PIXELS).div_euclid(8);
                ground.support(col, row) != Support::Unknown && !ground.blocks_side(col, row)
            })
    })
}

/// The furthest observed standing pose at the required height, inside the
/// current frontier. If the surface is not visible yet, retain the ordinary
/// exploration goal rather than inventing one beyond the map.
pub fn standing_goal<G: Ground + Clone>(seed: &Sketch<G>, front: u16, y: i16) -> Option<u16> {
    let mut probe = seed.clone();
    probe.y = y;
    probe.grounded = true;
    ((seed.x / 16)..(front / 16)).rev().find_map(|col| {
        let x = col * 16;
        probe.x = x;
        (x > seed.x && clear(&seed.ground, x, y) && probe.stands_on() == Support::Solid)
            .then_some(x)
    })
}

pub struct Field {
    left: u16,
    width: usize,
    height: usize,
    costs: Vec<u16>,
}

impl Field {
    pub fn new(seed: &Sketch<impl Ground>, goal_x: u16, goal_y: i16) -> Self {
        let left = seed.x.min(goal_x).saturating_sub(256) / 8;
        let right = (seed.x.max(goal_x) / 8 + 1).min(u16::MAX / 8);
        let width = usize::from(right.saturating_sub(left) + 1);
        let height =
            (BELOW_THE_FIELD_ROW + TOP_CROP_PIXELS / 8 - PLAYER_FEET_OFFSET_PIXELS / 8) as usize;
        let mut field = Self {
            left,
            width,
            height,
            costs: vec![u16::MAX; width * height],
        };
        let free: Vec<_> = (0..width * height)
            .map(|i| {
                clear(
                    &seed.ground,
                    (left + (i % width) as u16) * 8,
                    (i / width) as i16 * 8,
                )
            })
            .collect();
        let mut queue = VecDeque::new();
        if goal_y >= 0 && (goal_y as usize / 8) < height {
            let i = (goal_y as usize / 8) * width + usize::from(goal_x / 8 - left);
            if free[i] {
                field.costs[i] = 0;
                queue.push_back(i);
            }
        }
        while let Some(i) = queue.pop_front() {
            let x = i % width;
            let y = i / width;
            for (dx, dy) in [(1isize, 0isize), (-1, 0), (0, 1), (0, -1)] {
                let nx = x as isize + dx;
                let ny = y as isize + dy;
                if nx < 0 || ny < 0 || nx >= width as isize || ny >= height as isize {
                    continue;
                }
                let n = ny as usize * width + nx as usize;
                if free[n] && field.costs[n] == u16::MAX {
                    field.costs[n] = field.costs[i] + 8;
                    queue.push_back(n);
                }
            }
        }
        field
    }

    pub fn distance(&self, x: u16, y: i16) -> u32 {
        let mut best = u32::MAX;
        for col in [x / 8, x / 8 + 1] {
            for row in [y.div_euclid(8), y.div_euclid(8) + 1] {
                if col < self.left
                    || usize::from(col - self.left) >= self.width
                    || row < 0
                    || row as usize >= self.height
                {
                    continue;
                }
                let cost = self.costs[row as usize * self.width + usize::from(col - self.left)];
                if cost != u16::MAX {
                    best = best.min(
                        u32::from(cost)
                            + u32::from(x.abs_diff(col * 8))
                            + u32::from(y.abs_diff(row * 8)),
                    );
                }
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn body_clearance_uses_the_same_crop_as_the_ground() {
        let ground = |_: i16, row: i16| {
            if row >= 25 {
                Support::Solid
            } else {
                Support::Air
            }
        };
        assert!(clear(&ground, 40, 176));
        assert!(!clear(&ground, 40, 184));
        let mut seed = Sketch::new(ground);
        seed.x = 40;
        seed.y = 176;
        seed.grounded = true;
        assert_eq!(standing_goal(&seed, 256, 176), Some(240));
        let field = Field::new(&seed, 240, 176);
        assert_eq!(field.distance(40, 176), 200);
        assert_eq!(field.distance(240, 176), 0);
    }
}
