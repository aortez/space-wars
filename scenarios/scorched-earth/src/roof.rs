//! A bridge over a cave, weakened only by the ordinary tank weapon.
use super::*;

pub(super) fn terrain() -> Terrain {
    Terrain::generate(
        97,
        65,
        1.0,
        vec![Material {
            id: DIRT,
            hardness: 100,
        }],
        |c| {
            let x = c.x - 48;
            let y = c.y - 32;
            let top = 14 - ((x.abs() - 12).max(0) / 2);
            if y <= -10 || (y <= top && (x <= -9 || x >= 8 || y >= 8)) {
                DIRT
            } else {
                MaterialId::VOID
            }
        },
    )
    .unwrap()
}

impl Duel {
    pub(super) fn aim_at_roof(&mut self, physics: &mut PhysicsWorld) {
        self.tanks[1].elevation = 65.0_f32.to_radians();
        let muzzle = self.barrel(physics, 1).muzzle;
        let target = Vec2::new(-4.0, 8.0);
        if let Some(power) = bot::firing_power(
            muzzle,
            self.tanks[1].direction(),
            Vec2::ZERO,
            target,
            cannon::MAX_POWER,
        ) {
            self.tanks[1].speed = power.clamp(cannon::MIN_POWER, cannon::MAX_POWER);
        }
    }
    pub(super) fn advance_roof(&mut self, physics: &mut PhysicsWorld) {
        if self.config.demo && self.tick == 120 {
            self.aim_at_roof(physics);
            self.fire(physics, 1);
        }
    }
}

impl ScorchedState {
    pub(super) fn aim_at_roof(&mut self) {
        self.duel.aim_at_roof(&mut self.physics)
    }
}
