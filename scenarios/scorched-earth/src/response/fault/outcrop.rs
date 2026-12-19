//! Only this fixture knows the location of the weak strata.
use super::*;
use seam::{BEDROCK, CLAY, SANDSTONE};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub enum Outcrop {
    #[default]
    Right,
    Left,
    Plain,
    Band,
    Tooth,
    Flat,
    Lens,
}

impl Outcrop {
    pub fn label(self) -> &'static str {
        match self {
            Self::Right => "Rise right",
            Self::Left => "Rise left",
            Self::Plain => "Sandstone",
            Self::Band => "Hard band",
            Self::Tooth => "Spur",
            Self::Flat => "Flat",
            Self::Lens => "Lenses",
        }
    }
    pub(in crate::response) fn next(self) -> Self {
        match self {
            Self::Right => Self::Left,
            Self::Left => Self::Plain,
            Self::Plain => Self::Band,
            Self::Band => Self::Tooth,
            Self::Tooth => Self::Flat,
            Self::Flat => Self::Lens,
            Self::Lens => Self::Right,
        }
    }
    pub(in crate::response) fn spawn(self, seat: usize) -> Vec2 {
        if seat == 0 {
            Vec2::new(-18., -8.9)
        } else {
            Vec2::new(
                if matches!(self, Self::Tooth | Self::Flat) {
                    5.5
                } else {
                    -1.25
                },
                -15.4,
            )
        }
    }
    pub(in crate::response) fn terrain(self) -> Terrain {
        Terrain::generate(
            FIELD_WIDTH,
            FIELD_HEIGHT,
            CELL_SIZE,
            seam::MATERIALS
                .map(|id| Material {
                    id,
                    hardness: seam::hardness(id),
                })
                .to_vec(),
            |at| {
                let x = at.x - FIELD_WIDTH as i32 / 2;
                let y = at.y - FIELD_HEIGHT as i32 / 2;
                if y <= PIT_FLOOR
                    || (x <= -23 && y <= -21)
                    || (x >= 26 && y <= 10)
                    || self == Self::Tooth && (-5..=-2).contains(&x) && y <= -20
                {
                    return BEDROCK;
                }
                if x < -13 || !(0..=10).contains(&y) {
                    return MaterialId::VOID;
                }
                let sign = if self == Self::Left { -1 } else { 1 };
                match self {
                    Self::Band if (6..=8).contains(&y) => BEDROCK,
                    Self::Lens
                        if y >= 4
                            && ((x + 2 * y).rem_euclid(7) <= 2 && y % 3 != 0
                                || (x - y).rem_euclid(9) == 0) =>
                    {
                        CLAY
                    }
                    Self::Left | Self::Right | Self::Tooth | Self::Flat
                        if y >= 5 && x == 5 + sign * (y - 5) =>
                    {
                        CLAY
                    }
                    _ => SANDSTONE,
                }
            },
        )
        .expect("bounded outcrop")
    }
}

impl ScorchedState {
    pub(in crate::response) fn enable_faults(&mut self, kind: Outcrop) {
        self.tanks[0].elevation = 30f32.to_radians();
        self.tanks[0].speed = 32.;
        let initial = seam::MATERIALS.map(|id| {
            self.terrain[0]
                .terrain
                .cells()
                .iter()
                .filter(|c| c.material == id)
                .count() as u64
        });
        let trial = self.response.as_mut().unwrap();
        for gun in trial.lasers.as_mut().unwrap() {
            gun.enabled = false;
        }
        trial.fault = Some(Box::new(Fault {
            report: FaultReport {
                kind,
                initial,
                ..Default::default()
            },
            ..Default::default()
        }));
    }
}
impl ScorchedState {
    /// Mass, centre of mass and angle of each moving terrain body.
    pub fn fault_pieces(&self) -> impl Iterator<Item = (f32, Vec2, f32)> + '_ {
        self.terrain.iter().skip(1).map(|p| {
            let body = p.assembly.body();
            (
                self.physics.body_mass(body).unwrap(),
                self.physics.center_of_mass(body).unwrap(),
                self.physics.motion(body).unwrap().angle,
            )
        })
    }
}
