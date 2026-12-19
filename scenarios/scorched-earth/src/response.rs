//! Opt-in, standalone encounter. The trials use the same material, tanks,
//! contact law, and release path. Valley also offers a dirt load.
use super::*;

mod dust;
pub use dust::DustReport;

pub mod planet;
mod pulse;
mod release;
mod valley;
pub(super) use release::Surfaces;
pub use valley::{DirtFeed, DirtGun};

/// Fine grains touch rounds, but cannot obstruct a barrel.
pub(super) const FINES: u32 = 1 << 27;

#[cfg(test)]
mod tests;

pub(super) const HARDNESS: u8 = 100;
/// Original surface under the marked strip on the two bank profiles.
pub(super) const CREST: Vec2 = Vec2::new(0.5 * CELL_SIZE, 6.5 * CELL_SIZE);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Landscape {
    Bank,
    Ridge,
    Canopy,
    Split,
    Valley,
}

impl Landscape {
    pub const ALL: [Self; 5] = [
        Self::Bank,
        Self::Ridge,
        Self::Canopy,
        Self::Split,
        Self::Valley,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Bank => "Bank",
            Self::Ridge => "Ridge",
            Self::Canopy => "Overhang",
            Self::Split => "Split",
            Self::Valley => "Valley",
        }
    }

    pub(super) fn terrain(self) -> Terrain {
        Terrain::generate(
            FIELD_WIDTH,
            FIELD_HEIGHT,
            CELL_SIZE,
            vec![Material {
                id: DIRT,
                hardness: HARDNESS,
            }],
            |c| {
                // Half-metre cells. All profiles start on the same level ground.
                let x = c.x - FIELD_WIDTH as i32 / 2;
                let y = c.y - FIELD_HEIGHT as i32 / 2;
                let bank = x >= -7 && y <= 6 - (x - 4).max(0);
                let feature = match self {
                    Self::Valley => false,
                    Self::Bank => bank,
                    Self::Split => bank && !(-5..=-4).contains(&x),
                    Self::Ridge => {
                        ((-7..=-6).contains(&x) && y <= 3) || y <= -3 - (x + 5).abs() / 4
                    }
                    Self::Canopy => {
                        ((-7..=-5).contains(&x) && y <= 2)
                            || ((-4..=21).contains(&x) && (1..=10).contains(&y))
                    }
                };
                let floor = if self == Self::Canopy && x >= -4 {
                    -34
                } else if self == Self::Valley {
                    valley::floor(x)
                } else {
                    -10
                };
                if y <= floor || feature {
                    DIRT
                } else {
                    MaterialId::VOID
                }
            },
        )
        .expect("bounded trial field")
    }

    pub(super) fn spawn(self, seat: usize) -> Vec2 {
        let x = match (seat, self) {
            (0, Self::Valley) => -11.,
            (_, Self::Valley) => 11.,
            (0, _) => -18.,
            (_, Self::Canopy) => 8.,
            _ => 18.,
        };
        Vec2::new(
            x,
            if seat == 1 && self == Self::Canopy {
                -15.4
            } else {
                -3.4
            },
        )
    }
}

/// Last impact in the standalone trial. Work and losses are in tonne m²/s².
/// Ejection energy is measured in the frame of each departing cell's parent.
#[derive(Debug, Clone, Default)]
pub struct ResponseReport {
    pub work: f32,
    pub fracture: f32,
    pub kinetic: f32,
    /// Work reaching a field through touching clods, included in `work`.
    pub transmitted: f32,
    /// Resting packets lifted from this field by an outward-moving surface.
    pub shaken: usize,
    /// Subset of `shaken` from the optional starting layer.
    pub crest_shaken: usize,
    /// Cells damaged but still solid.
    pub cracked: usize,
    /// Cells converted to loose material, including those split into fines.
    pub released: usize,
    /// Whole cells from this impact that became fine packets.
    pub pulverized: usize,
    /// Disconnected regions, each carried by a separate body.
    pub detached: usize,
    pub detached_tonnes: f32,
    pub refused: bool,
}

#[derive(Clone)]
pub(super) struct Trial {
    pub scene: Landscape,
    pub last: ResponseReport,
    pub dust: dust::Dust,
    pub guns: Option<[DirtGun; 2]>,
}

impl Trial {
    pub(super) fn new(scene: Landscape) -> Self {
        Self {
            scene,
            last: ResponseReport::default(),
            dust: dust::Dust::new(),
            guns: (scene == Landscape::Valley).then(|| [DirtGun::new(true), DirtGun::new(false)]),
        }
    }
}

impl ScorchedState {
    /// Opt in to the terrain sections, with two manually controlled tanks.
    pub fn terrain_trial(scene: Landscape, seed: u64) -> Self {
        let mut physics = Self::mechanics();
        assert!(host::capture_contacts(&mut physics));
        let mut state = Self::standalone(
            physics,
            ScorchedConfig {
                cpu_driving: false,
                max_grains: 384,
                ..Default::default()
            },
            seed,
            Some(scene),
        );
        // A level start and a common sight setting let people compare the
        // sections with one tap. Only physical encounters change the path.
        state.tanks[0].elevation = 24.0_f32.to_radians();
        state.tanks[0].speed = 20.;
        if scene == Landscape::Valley {
            state.tanks[0].elevation = 62f32.to_radians();
            state.tanks[0].speed = 14.;
            state.tanks[1].elevation = cannon::MIN_ELEVATION;
            state.tanks[1].speed = 31.;
            state.initial_cells += state.stored_cells();
        }
        state
    }

    pub fn response_report(&self) -> Option<&ResponseReport> {
        self.response.as_ref().map(|trial| &trial.last)
    }

    pub fn dust_report(&self) -> Option<DustReport> {
        self.response.as_ref().map(|trial| trial.dust.report())
    }

    pub(super) fn trial_command(&mut self, command: Command) -> bool {
        let scene = self.response.as_ref().unwrap().scene;
        let next = match command {
            Command::Bank => Landscape::Bank,
            Command::Hillside => Landscape::Ridge,
            Command::Roof => Landscape::Canopy,
            Command::Collapse => Landscape::Split,
            Command::Drop => Landscape::Valley,
            Command::Barrage if scene == Landscape::Valley => {
                let selected = self.selected;
                self.valley_gun_mut(selected).switch();
                return true;
            }
            Command::Demo => match scene {
                Landscape::Bank => Landscape::Ridge,
                Landscape::Ridge => Landscape::Canopy,
                Landscape::Canopy => Landscape::Split,
                Landscape::Split => Landscape::Valley,
                Landscape::Valley => Landscape::Bank,
            },
            Command::Strength if !matches!(scene, Landscape::Bank | Landscape::Split) => {
                return true;
            }
            Command::Reset | Command::Shape | Command::Barrage | Command::Strength => scene,
            Command::AimUp
            | Command::AimDown
            | Command::PowerUp
            | Command::PowerDown
            | Command::Select
            | Command::DriveLeft
            | Command::DriveRight
            | Command::Fire => return false,
            _ => return true,
        };
        let two = self.config.two_player;
        let previous = &self.response.as_ref().unwrap().dust.totals;
        let fine = next == Landscape::Valley
            || command == Command::Strength
            || (previous.enabled ^ (command == Command::Barrage));
        let coat = fine
            && matches!(next, Landscape::Bank | Landscape::Split)
            && ((previous.initial_cells > 0) ^ (command == Command::Strength));
        let labels = std::mem::take(&mut self.duel.seat_labels);
        *self = Self::terrain_trial(next, self.seed);
        let dust = &mut self.duel.response.as_mut().unwrap().dust;
        dust.totals.enabled = fine;
        if coat {
            dust.coat(
                &mut self.physics,
                &mut self.duel.next_id,
                &self.duel.terrain[0],
            );
            self.duel.initial_cells += 1;
            self.duel.tanks[0].elevation = 30f32.to_radians();
        }
        self.set_two_player(two);
        self.set_seat_labels(labels);
        true
    }
}
