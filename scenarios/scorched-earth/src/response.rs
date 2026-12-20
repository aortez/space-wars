//! Opt-in, standalone encounter. The trials use the same material, tanks,
//! contact law, and release path. Valley also offers a dirt load.
use super::*;

mod beam;
mod cascade;
pub use cascade::{CascadeMode, CascadeReport};
mod crossing;
mod demolition;
pub use demolition::{DemolitionReport, LoadPath, Site};
pub(super) mod dust;
pub use crossing::{Crossing, CrossingReport};
pub use dust::DustReport;

mod fault;
mod flood;
pub use fault::{FaultReport, FaultStep, Outcrop};
mod fracture;
pub use fracture::{FractureReport, JointReading, Span, Stone, SupportLayout};
mod laser;
pub use laser::{BeamTrace, Laser, LaserStop};
pub mod planet;
mod press;
use engine_rapier::terrain::pulse;
pub use press::{Press, PressReport};
mod release;
pub(super) mod seam;
pub use seam::{Formation, SeamReport};
mod stress;
pub use stress::{Bearing, SupportReport};
mod valley;
pub use flood::{
    FloodReport, MudReport, ReservoirMode, ReservoirReport, SedimentReport, SoilReport, WaterGun,
};
pub(super) use release::Surfaces;
pub use valley::{DirtFeed, DirtGun};

/// Fine grains touch rounds, but cannot obstruct a barrel.
pub(super) use engine_rapier::terrain::fines::FINES;

#[cfg(test)]
mod tests;

pub(super) use engine_rapier::terrain::pulse::HARDNESS;
/// Cell row of the upper road, relative to the centre of the field.
const ROAD: i32 = -10;
const PIT_FLOOR: i32 = -34;
/// Original surface under the marked strip on the two bank profiles.
pub(super) const CREST: Vec2 = Vec2::new(0.5 * CELL_SIZE, 6.5 * CELL_SIZE);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Landscape {
    Bank,
    Ridge,
    Canopy,
    Split,
    Valley,
    Dam,
    Quarry,
    Cascade,
    Flooded,
    Seam(Formation),
    Press(Press),
    Fracture(Span),
    Faults(Outcrop),
    Crossing(Crossing),
    Demolition(Site),
}

impl Landscape {
    pub const ALL: [Self; 16] = [
        Self::Bank,
        Self::Ridge,
        Self::Canopy,
        Self::Split,
        Self::Valley,
        Self::Dam,
        Self::Quarry,
        Self::Cascade,
        Self::Flooded,
        Self::Seam(Formation::Clay),
        Self::Press(Press::Heavy),
        Self::Fracture(Span::BRIDGE),
        Self::Faults(Outcrop::Right),
        Self::Crossing(Crossing::Upper),
        Self::Demolition(Site::Tower),
        Self::MOON,
    ];

    pub(super) fn has_laser(self) -> bool {
        matches!(
            self,
            Self::Quarry
                | Self::Cascade
                | Self::Flooded
                | Self::Seam(_)
                | Self::Press(_)
                | Self::Fracture(_)
                | Self::Faults(_)
                | Self::Crossing(_)
                | Self::Demolition(_)
        )
    }

    pub(super) fn deep(self) -> bool {
        self == Self::Canopy || self.has_laser()
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Bank => "Bank",
            Self::Ridge => "Ridge",
            Self::Canopy => "Overhang",
            Self::Split => "Split",
            Self::Valley => "Valley",
            Self::Dam => "Dam",
            Self::Quarry => "Quarry",
            Self::Cascade => "Cascade",
            Self::Flooded => "Flooded",
            Self::Seam(_) => "Seam",
            Self::Press(_) => "Press",
            Self::Fracture(_) => "Fracture",
            Self::Faults(_) => "Faults",
            Self::Crossing(_) => "Bridge",
            Self::Demolition(Site::Moon(_)) => "Moon",
            Self::Demolition(_) => "Wreck",
        }
    }

    pub(super) fn terrain(self) -> Terrain {
        if let Self::Demolition(site) = self {
            return site.terrain();
        }
        if let Self::Crossing(scene) = self {
            return scene.terrain();
        }
        if let Self::Faults(scene) = self {
            return scene.terrain();
        }
        if let Self::Fracture(span) = self {
            return span.terrain();
        }
        if let Self::Press(press) = self {
            return press.terrain();
        }
        if let Self::Seam(formation) = self {
            return formation.terrain();
        }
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
                    Self::Valley
                    | Self::Dam
                    | Self::Seam(_)
                    | Self::Press(_)
                    | Self::Fracture(_)
                    | Self::Faults(_)
                    | Self::Crossing(_)
                    | Self::Demolition(_) => false,
                    Self::Quarry | Self::Flooded => laser::rock(x, y),
                    Self::Cascade => laser::rock(x, y) || cascade::rock(x, y),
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
                let floor = if self == Self::Flooded {
                    flood::quarry_floor(x)
                } else if (self == Self::Canopy && x >= -4)
                    || (matches!(self, Self::Quarry | Self::Cascade) && x >= 0)
                {
                    PIT_FLOOR
                } else if self == Self::Valley {
                    valley::floor(x)
                } else if self == Self::Dam {
                    flood::floor(x)
                } else {
                    ROAD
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
        if let Self::Demolition(site) = self {
            return site.spawn(seat);
        }
        if matches!(self, Self::Crossing(_)) {
            return Crossing::spawn(seat);
        }
        if let Self::Faults(scene) = self {
            return scene.spawn(seat);
        }
        if let Self::Fracture(span) = self {
            return span.spawn(seat);
        }
        if let Self::Press(mode) = self {
            return if seat == 0 {
                Vec2::new(-18., 1.1)
            } else {
                Vec2::new(if mode == Press::Offset { 8.25 } else { 3.25 }, -15.4)
            };
        }
        if matches!(self, Self::Seam(_)) {
            return if seat == 0 {
                Vec2::new(-18., 1.1)
            } else {
                Vec2::new(11., 3.6)
            };
        }
        if self == Self::Dam {
            let x = if seat == 0 { -36 } else { 20 };
            return Vec2::new(
                x as f32 * CELL_SIZE,
                flood::floor(x) as f32 * CELL_SIZE + 1.6,
            );
        }
        let x = match (seat, self) {
            (0, Self::Valley) => -11.,
            (_, Self::Valley) => 11.,
            (0, _) => -18.,
            (_, Self::Canopy | Self::Quarry) => 8.,
            (_, Self::Cascade) => 6.5,
            (_, Self::Flooded) => 18.,
            _ => 18.,
        };
        Vec2::new(
            x,
            if seat == 1 && self.deep() {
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
    pub lasers: Option<[Laser; 2]>,
    pub support: Option<stress::Support>,
    pub cascade: Option<CascadeReport>,
    pub guns: Option<[DirtGun; 2]>,
    pub flood: Option<Box<flood::Flood>>,
    pub seam: Option<Box<seam::Seam>>,
    pub demolition: Option<Box<demolition::Structure>>,
    pub crossing: Option<Box<crossing::SpanLoad>>,
    pub fault: Option<Box<fault::Fault>>,
    pub fracture: Option<Box<fracture::Bridge>>,
    pub press: Option<Box<PressReport>>,
}

impl Trial {
    pub(super) fn new(scene: Landscape) -> Self {
        Self {
            scene,
            last: ResponseReport::default(),
            dust: dust::Dust::new(),
            flood: None,
            seam: None,
            fault: None,
            crossing: None,
            demolition: None,
            fracture: if let Landscape::Fracture(span) = scene {
                Some(Box::new(fracture::Bridge::new(span)))
            } else {
                None
            },
            press: matches!(
                scene,
                Landscape::Press(_)
                    | Landscape::Seam(_)
                    | Landscape::Fracture(_)
                    | Landscape::Faults(_)
                    | Landscape::Crossing(_)
                    | Landscape::Demolition(_)
            )
            .then(|| Box::new(PressReport::new())),
            support: None,
            cascade: (scene == Landscape::Cascade).then(CascadeReport::default),
            lasers: scene.has_laser().then(|| [Laser::new(); 2]),
            guns: (scene == Landscape::Valley).then(|| [DirtGun::new(true), DirtGun::new(false)]),
        }
    }
}

impl ScorchedState {
    /// Opt in to the terrain sections, with two manually controlled tanks.
    pub fn terrain_trial(scene: Landscape, seed: u64) -> Self {
        Self::start_trial(scene, seed, ReservoirMode::Coupled)
    }

    fn start_trial(scene: Landscape, seed: u64, reservoir: ReservoirMode) -> Self {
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
        if scene.has_laser() {
            if matches!(
                scene,
                Landscape::Cascade | Landscape::Flooded | Landscape::Seam(_)
            ) {
                state.enable_support(false);
            }
            if matches!(
                scene,
                Landscape::Flooded
                    | Landscape::Seam(_)
                    | Landscape::Fracture(_)
                    | Landscape::Faults(_)
                    | Landscape::Crossing(_)
                    | Landscape::Demolition(_)
            ) {
                let rotation = engine_rapier::terrain::GrainRotation::Wide;
                state.loose.set_grain_rotation(rotation);
                state.response.as_mut().unwrap().dust.rotation = rotation;
            }
            if let Landscape::Fracture(span) = scene {
                span.seat(&mut state);
            }
            if let Landscape::Demolition(site) = scene {
                state.enable_demolition(site);
            } else if let Landscape::Crossing(mode) = scene {
                state.enable_crossing(mode);
            } else if let Landscape::Faults(outcrop) = scene {
                state.enable_faults(outcrop);
            } else if let Landscape::Seam(formation) = scene {
                state.enable_seam(formation);
            } else {
                if scene == Landscape::Flooded {
                    let water = flood::Flood::reservoir(&state.terrain[0], reservoir);
                    state.response.as_mut().unwrap().flood = Some(Box::new(water));
                }
                state.tanks[0].elevation =
                    if matches!(scene, Landscape::Press(_) | Landscape::Fracture(_)) {
                        cannon::MIN_ELEVATION
                    } else {
                        14f32.to_radians()
                    };
            }
        } else if scene == Landscape::Valley {
            state.tanks[0].elevation = 62f32.to_radians();
            state.tanks[0].speed = 14.;
            state.tanks[1].elevation = cannon::MIN_ELEVATION;
            state.tanks[1].speed = 31.;
            state.initial_cells += state.stored_cells();
        } else if scene == Landscape::Dam {
            state.tanks[0].elevation = cannon::MIN_ELEVATION;
            state.tanks[0].speed = 12.2;
            state.tanks[1].elevation = 19f32.to_radians();
            state.tanks[1].speed = 39.;
            let water = flood::Flood::new(&state.terrain[0]);
            state.response.as_mut().unwrap().flood = Some(Box::new(water));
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
            Command::Course => Landscape::Dam,
            Command::Quarry => Landscape::Quarry,
            Command::Cascade => Landscape::Cascade,
            Command::Flooded => Landscape::Flooded,
            Command::Moon => Landscape::MOON,
            Command::Demolition => Landscape::Demolition(Site::Tower),
            Command::Strength if let Landscape::Demolition(kind) = scene => {
                Landscape::Demolition(kind.next())
            }
            Command::Crossing => Landscape::Crossing(Crossing::Upper),
            Command::Strength if let Landscape::Crossing(kind) = scene => {
                Landscape::Crossing(kind.next())
            }
            Command::Faults => Landscape::Faults(Outcrop::Right),
            Command::Strength if let Landscape::Faults(kind) = scene => {
                Landscape::Faults(kind.next())
            }
            Command::Fracture => Landscape::Fracture(Span::BRIDGE),
            Command::Strength if let Landscape::Fracture(span) = scene => {
                Landscape::Fracture(span.next())
            }
            Command::Press => Landscape::Press(Press::Heavy),
            Command::Seam => Landscape::Seam(Formation::Clay),
            Command::Strength if let Landscape::Press(mode) = scene => {
                Landscape::Press(mode.next())
            }
            Command::Strength if let Landscape::Seam(mode) = scene => Landscape::Seam(mode.next()),
            Command::Mud | Command::Debris | Command::Ruts | Command::Slides
                if scene == Landscape::Dam =>
            {
                scene
            }
            Command::Barrage if scene.has_laser() => {
                self.duel.switch_laser(self.duel.selected);
                return true;
            }
            Command::Barrage if scene == Landscape::Dam => {
                let selected = self.selected;
                self.flood_mut().unwrap().guns[selected].switch();
                return true;
            }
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
                Landscape::Valley => Landscape::Dam,
                Landscape::Dam => Landscape::Quarry,
                Landscape::Quarry => Landscape::Cascade,
                Landscape::Cascade => Landscape::Flooded,
                Landscape::Flooded => Landscape::Seam(Formation::Clay),
                Landscape::Seam(_) => Landscape::Press(Press::Heavy),
                Landscape::Press(_) => Landscape::Fracture(Span::BRIDGE),
                Landscape::Fracture(_) => Landscape::Faults(Outcrop::Right),
                Landscape::Faults(_) => Landscape::Crossing(Crossing::Upper),
                Landscape::Crossing(_) => Landscape::Demolition(Site::Tower),
                Landscape::Demolition(Site::Moon(_)) => Landscape::Bank,
                Landscape::Demolition(_) => Landscape::MOON,
            },
            Command::Strength
                if !matches!(
                    scene,
                    Landscape::Bank
                        | Landscape::Split
                        | Landscape::Dam
                        | Landscape::Quarry
                        | Landscape::Cascade
                        | Landscape::Flooded
                ) =>
            {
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
        let fine = matches!(
            next,
            Landscape::Valley
                | Landscape::Dam
                | Landscape::Quarry
                | Landscape::Cascade
                | Landscape::Flooded
                | Landscape::Seam(_)
                | Landscape::Press(_)
                | Landscape::Fracture(_)
                | Landscape::Faults(_)
                | Landscape::Crossing(_)
                | Landscape::Demolition(_)
        ) || command == Command::Strength
            || (previous.enabled ^ (command == Command::Barrage));
        let coat = fine
            && matches!(next, Landscape::Bank | Landscape::Split)
            && ((previous.initial_cells > 0) ^ (command == Command::Strength));
        let labels = std::mem::take(&mut self.duel.seat_labels);
        let erosion = scene == Landscape::Dam
            && next == Landscape::Dam
            && (matches!(
                command,
                Command::Mud | Command::Debris | Command::Ruts | Command::Slides
            ) || (self.sediment_report().is_some() ^ (command == Command::Strength)));
        let soil = self.soil_report().unwrap_or_default();
        let ruts = (soil.ruts ^ (command == Command::Ruts)) && command != Command::Mud;
        let slides = soil.slides ^ (command == Command::Slides);
        let mud = ruts || (self.mud_report().is_some() ^ (command == Command::Mud));
        let debris = self.debris_displaced().is_some() ^ (command == Command::Debris);
        let mut support = self.support_report().map(|s| s.on_top);
        if command == Command::Strength && scene == Landscape::Quarry {
            support = match support {
                None => Some(false),
                Some(false) => Some(true),
                Some(true) => None,
            };
        }
        let cascade = self.cascade_report().map(|c| {
            if command == Command::Strength {
                c.mode.next()
            } else {
                c.mode
            }
        });
        let reservoir = self.reservoir_report().map(|r| {
            if command == Command::Strength {
                r.mode.next()
            } else {
                r.mode
            }
        });
        *self = Self::start_trial(next, self.seed, reservoir.unwrap_or_default());
        if let Some(mode) = cascade
            && let Some(trial) = self.response.as_mut()
            && let Some(report) = trial.cascade.as_mut()
        {
            report.mode = mode;
        }
        if scene == next
            && next == Landscape::Quarry
            && let Some(on_top) = support
        {
            self.enable_support(on_top);
        }
        if erosion {
            let flood = self.flood_mut().unwrap();
            flood.enable_erosion();
            if mud {
                flood.enable_mud();
            }
            flood.debris = debris;
            if ruts || slides {
                flood.enable_soil(ruts, slides);
            }
        }
        let dust = &mut self.duel.response.as_mut().unwrap().dust;
        dust.totals.enabled = fine;
        if coat {
            dust.coat(
                &mut self.physics,
                &mut self.duel.next_id,
                &self.duel.terrain[0],
                CREST,
            );
            self.duel.initial_cells += 1;
            self.duel.tanks[0].elevation = 30f32.to_radians();
        }
        self.set_two_player(two);
        self.set_seat_labels(labels);
        true
    }
}

impl ScorchedState {
    /// Mass, centre of mass and angle of each moving terrain body.
    pub fn moving_terrain(&self) -> impl Iterator<Item = (f32, Vec2, f32)> + '_ {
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
