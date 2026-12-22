//! An opt-in, two-seat encounter on one moving Spacewars planet.
//! The openings supply controls. Neither the shots nor their results are scripted.
use super::*;
use engine_rapier::terrain::{GrainRotation, ImpactFractureConfig};
use engine_terrain::{Material, MaterialId, Terrain, TerrainSurface};
mod aftershock;
mod cleave;
mod excavation;
mod fault;
mod hill;
mod pressure;
mod quarry;
mod rescue;
mod shaft;
mod shear;
mod slide;
mod traction;
mod transfer;
pub use aftershock::{Brace, Roof};
pub use cleave::CleaveTrial;
pub use excavation::Excavation;
pub use fault::FaultTrial;
pub use hill::Hill;
pub use pressure::Pressure;
pub use quarry::QuarryCut;
pub use rescue::Rescue;
pub use shaft::Floor;
pub use shear::ShearTrial;
pub use shelf::{Reading as JointReading, Report as ShelfReport};
pub use slide::{
    ChainTrial, Clearance, Crater, Escape, Ledges, Reaction, Runout, SecondStrike, SlideTrial,
    Slope, Stage, TankStrike,
};
use surface_sortie::{SpacelingId, SurfaceTankAction};
use tanks::{TankCommand, TankId, TankLease};
pub use terrain::fracture::bank::{Bank, Clod, Excavated, Flow, Summit};
pub use terrain::fracture::cleave::{Layer as RoofLayer, Section as RoofSection, Span};
pub use terrain::fracture::collision::{Collision, Collisions, Pinch};
pub use terrain::fracture::creep::{Bearing, Creep};
pub use terrain::fracture::flexure::{
    Flexure, RoofPanel, Section, StoneFailure, StoneStress, StressMap,
};
pub use terrain::fracture::landing::{Landings, Touchdown};
pub use terrain::fracture::shear::ShearReport;
use terrain::fracture::shelf;
pub use terrain::fracture::soil::Soil;
pub use traction::{Recovery, Traction};
pub use transfer::TransferTrial;
mod bed;
pub use bed::Bed;
pub use terrain::fracture::flexure::fault::shatter::{Burst, Shatter, Split};
pub use terrain::fracture::flexure::fault::{
    Crack, Face as FaultFace, Fall, Report as FaultReport,
};

pub use crate::terrain::fracture::{Impact, TunnelCutter, rockfall::Rockfall};
use engine_rapier::terrain::{cutter::Laser, fines::DustReport};

pub const STEP: Duration = Duration::from_nanos(16_666_667);
pub(super) const WARMUP: u64 = 90;
pub(crate) const ROAD: f32 = 34.25;
// The second seat drives directly. There is no dismount or pilot body in this trial.
const DRIVER: TankLease = TankLease::Crewed(SpacelingId(1));

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Site {
    Crag,
    Pass,
    Spire,
    Ridge,
    Rift,
    Seam,
    Pillar,
    Shelf,
    Crossing,
    WidePier,
    NarrowPier,
    Gallery,
    Lintel,
    Vault,
    Causeway,
    Crown,
    Scree,
    Slide,
    Caprock,
    Press,
    Burial,
    Overload,
    Reversal,
    Deck,
    Arch,
    Soil(Bed),
    Shock(Hill),
}

impl Site {
    pub const ORIGINAL: [Self; 3] = [Self::Crag, Self::Pass, Self::Spire];

    /// Left and right runs. Only the first pair changes the geology.
    pub const COMPARISONS: [[Self; 2]; 3] = [
        [Self::Ridge, Self::Rift],
        [Self::Seam; 2],
        [Self::Pillar; 2],
    ];

    /// Same input clock in all three pairs. The pier comparison changes only the width.
    pub const LOAD: [[Self; 2]; 3] = [
        [Self::Shelf; 2],
        [Self::Crossing; 2],
        [Self::WidePier, Self::NarrowPier],
    ];

    /// Each pair uses identical rock. Only the tank inputs differ.
    pub const DIG: [Self; 3] = [Self::Gallery, Self::Lintel, Self::Vault];

    /// Match the flat deck and arch, move a tank onto the flat deck,
    /// then cut through the crown of the arch.
    pub const SPAN: [[Self; 2]; 3] = [
        [Self::Deck, Self::Arch],
        [Self::Causeway; 2],
        [Self::Crown; 2],
    ];

    /// Steering, slab thickness and the timing of reverse, in that order.
    pub const PRESSURE: [[Self; 2]; 3] = [
        [Self::Press; 2],
        [Self::Burial, Self::Overload],
        [Self::Reversal; 2],
    ];

    /// The second driver holds the cutter for one extra tick after the collapse.
    pub const ROCKFALL: [Self; 3] = [Self::Scree, Self::Slide, Self::Caprock];

    fn pressure(self) -> bool {
        matches!(self, Self::Soil(_) | Self::Shock(_))
            || Self::ROCKFALL.contains(&self)
            || Self::PRESSURE.iter().flatten().any(|&site| site == self)
    }

    fn bridge(self) -> bool {
        Self::SPAN.iter().flatten().any(|&site| site == self)
    }

    fn layout(self) -> Option<shelf::Layout> {
        match self {
            Self::Shelf | Self::Crossing => Some(shelf::Layout::Ledge),
            Self::WidePier => Some(shelf::Layout::Pier { columns: 7 }),
            Self::NarrowPier => Some(shelf::Layout::Pier { columns: 3 }),
            _ => None,
        }
    }

    fn field(self) -> Terrain {
        let rock = MaterialId(1);
        let ore = MaterialId(2);
        // Half-metre cells. The road is a chord through the top of the sphere.
        // Keep the same anchoring and margin for falling pieces on all sites.
        Terrain::generate(
            193,
            265,
            0.5,
            {
                let mut materials = vec![
                    Material {
                        id: rock,
                        hardness: 100,
                    },
                    Material {
                        id: ore,
                        hardness: 100,
                    },
                ];
                if matches!(self, Self::Shock(_)) {
                    materials.push(Material {
                        id: hill::BED,
                        hardness: 100,
                    });
                }
                materials
            },
            |cell| {
                let x = cell.x - 96;
                let y = cell.y - 132;
                let overhang = match self {
                    Self::Crag | Self::Pillar => {
                        (-24..-22).contains(&x) && (69..94).contains(&y)
                            || (-24..=20).contains(&x) && (94..=124).contains(&y)
                    }
                    Self::Spire => {
                        (-11..-9).contains(&x) && (69..78).contains(&y)
                            || (-11..-2).contains(&x) && (78..=113).contains(&y)
                    }
                    Self::Ridge | Self::Rift => {
                        (-6..=4).contains(&x)
                            && (69..=80).contains(&y)
                            && (self == Self::Ridge || x != 2)
                            || x == -6 && y == 81
                    }
                    Self::Seam => {
                        (-12..=-11).contains(&x) && (69..=80).contains(&y)
                            || (-12..=0).contains(&x) && (81..=90).contains(&y)
                    }
                    Self::Shelf | Self::Crossing | Self::WidePier | Self::NarrowPier => {
                        self.layout().unwrap().rock(x, y)
                    }
                    // Unpartitioned rock. The weapons create the free edges.
                    Self::Gallery => (-23..=0).contains(&x) && (69..=76).contains(&y),
                    Self::Lintel => {
                        (-19..-11).contains(&x) && (69..86).contains(&y)
                            || (-11..5).contains(&x) && (82..86).contains(&y)
                            || x == 4 && (69..82).contains(&y)
                    }
                    Self::Vault => {
                        (-23..23).contains(&x)
                            && (69..85).contains(&y)
                            && (y >= 82 || !(-15..16).contains(&x))
                    }
                    Self::Crown | Self::Causeway | Self::Deck | Self::Arch => {
                        // Identical 16 m spans, with three cells in every
                        // column. Lift the middle by 2 m for the arch.
                        let edge = (x + 16).min(15 - x);
                        if edge < 0 {
                            let bank = if self == Self::Causeway { 11 } else { 9 };
                            edge >= -bank && (69..85).contains(&y)
                        } else {
                            let rise = if matches!(self, Self::Arch | Self::Crown) {
                                (edge + 2) / 4
                            } else {
                                0
                            };
                            (82 + rise..85 + rise).contains(&y)
                        }
                    }
                    Self::Press | Self::Burial | Self::Overload | Self::Reversal => {
                        // A single corner connects this slab to the left wall.
                        // The cutter removes that corner on its twentieth pulse.
                        let rows = match self {
                            Self::Burial => 18,
                            Self::Overload => 24,
                            _ => 36,
                        };
                        let wall = (-26..-23).contains(&x) && (69..=75).contains(&y)
                            || x == -23 && y == 75;
                        wall || (-22..22).contains(&x) && (75..75 + rows).contains(&y)
                    }
                    Self::Scree | Self::Slide | Self::Caprock => {
                        let wall = (-26..-23).contains(&x) && (69..=75).contains(&y)
                            || x == -23 && y == 75;
                        let (end, rows) = match self {
                            Self::Scree => (2, (5 - (x + 2).abs() / 2).max(1)),
                            Self::Slide => (1, 10),
                            _ => (22, 38),
                        };
                        wall || (-22..end).contains(&x) && (75..75 + rows).contains(&y)
                    }
                    Self::Shock(hill) => {
                        if let Some(material) = hill.cell(x, y) {
                            return material;
                        }
                        false
                    }
                    Self::Soil(bed) => {
                        let top = bed.surface(x);
                        if x.abs() < 30 && (top - 3..=top).contains(&y) {
                            return ore;
                        }
                        false
                    }
                    Self::Pass => false,
                };
                if overhang {
                    ore
                } else if y <= 68 && (x * x + y * y) as f32 <= 80.5 * 80.5 {
                    rock
                } else {
                    MaterialId::VOID
                }
            },
        )
        .expect("siege field")
    }

    /// Each pair varies either the terrain, a shot, or the duration of a control.
    /// Ticks start at one, after suspension settling.
    pub fn opening(self, reply: bool, tick: u64) -> (ShipIntent, SurfaceTankAction) {
        if let Self::Shock(hill) = self {
            return (ShipIntent::default(), hill.opening(reply, tick));
        }
        let cannon = tick == 1
            && match self {
                Self::Crag | Self::Spire => true,
                Self::Pass | Self::Pillar => reply,
                _ => false,
            };
        let reverse = match self {
            Self::Press if !reply => Some(21),
            Self::Reversal => Some(if reply { 49 } else { 39 }),
            _ => None,
        };
        let drive = if reverse.is_some_and(|start| (start..start + 180).contains(&tick)) {
            -1.
        } else if (self == Self::Crag && reply && (1..204).contains(&tick))
            || (self == Self::Scree && (106..346).contains(&tick))
            || (self == Self::Slide && (95..345).contains(&tick))
            || (self == Self::Causeway && tick <= if reply { 93 } else { 91 })
            || (self == Self::Crossing && (1..=51 + u64::from(reply)).contains(&tick))
        {
            1.
        } else {
            0.
        };
        let fire = match self {
            Self::Scree => tick <= 20 || (62..=100 + u64::from(reply)).contains(&tick),
            Self::Slide => tick <= 20 || (48..=66 + u64::from(reply)).contains(&tick),
            Self::Caprock => tick <= 20 || (45..=103 + u64::from(reply)).contains(&tick),
            Self::Gallery => (1..=109 + u64::from(reply)).contains(&tick),
            Self::Lintel => (31..=50).contains(&tick),
            Self::Vault => tick == 33,
            Self::Press | Self::Burial | Self::Overload | Self::Reversal => {
                (1..=20).contains(&tick)
            }
            Self::Crown => (19..=78).contains(&tick),
            Self::Causeway | Self::Soil(_) | Self::Shock(_) => false,
            Self::Deck | Self::Arch => tick == 1,
            Self::Shelf => (1..=12 + u64::from(reply)).contains(&tick),
            Self::Crossing | Self::Crag => false,
            Self::WidePier | Self::NarrowPier | Self::Pass => tick == 1,
            Self::Spire => reply && tick == 40,
            Self::Ridge | Self::Rift => tick == 16,
            Self::Seam => tick <= 59 + u64::from(reply),
            Self::Pillar => !reply && tick <= 40,
        };
        (
            ShipIntent {
                cannon,
                ..Default::default()
            },
            SurfaceTankAction {
                drive,
                brake: drive == 0.,
                aim: match self {
                    Self::Ridge | Self::Rift if tick <= 15 => 1.,
                    Self::Lintel if !reply && tick <= 24 => -1.,
                    Self::Crown if reply && tick <= 15 => 1.,
                    Self::Vault if !reply && tick <= 30 => 1.,
                    _ => 0.,
                },
                fire,
                ..Default::default()
            },
        )
    }
}

#[derive(Clone, Debug)]
pub struct Siege {
    pub world: SpacewarsState,
    pub tank: TankId,
    /// The second, surface tank in the underground rescue trial.
    surface_gun: Option<TankId>,
    pub site: Site,
    pub pressure: Option<Pressure>,
    pub traction: Option<Traction>,
    pub soil: Option<Soil>,
    pub flow: Option<Box<Flow>>,
    encoder: ShipIntentEncoder,
}

impl Siege {
    pub fn new(seed: u64, site: Site) -> Self {
        // Road position in metres, then ship depression and tank elevation in degrees.
        let (x, nose, elevation): (f32, f32, f32) = match site {
            Site::Scree | Site::Slide | Site::Caprock => (0., 32., 5.),
            Site::Gallery => (4., 32., 9.),
            Site::Lintel => (-2., 32., 29.),
            Site::Vault => (0., 32., 65.),
            Site::Press | Site::Burial | Site::Overload | Site::Reversal => (0., 32., 5.),
            Site::Deck | Site::Arch => (0., 32., 23.),
            Site::Causeway => (-11.5, 32., 29.),
            Site::Crown => (0., 32., 75.),
            Site::Shelf => (0., 32., 40.),
            Site::Crossing => (-8., 32., 12.),
            Site::WidePier | Site::NarrowPier => (0., 32., 30.),
            Site::Shock(Hill::Rockslide(Slope::Overhang)) => (6.5, 32., 5.),
            Site::Shock(Hill::Rockslide(_)) => (4., 32., 5.),
            Site::Shock(Hill::Transfer { .. } | Hill::Cleave { .. } | Hill::Fault { .. }) => {
                (0., 32., 5.)
            }
            Site::Shock(_) if site.under_slab() => (Rescue::SPAWN.x, 32., 5.),
            Site::Shock(_) => (9., 32., 5.),
            Site::Soil(_) => (0., 32., 12.),
            Site::Crag => (8., 34., 45.),
            Site::Pass => (0., 33., 52.),
            Site::Spire => (6., 31., 15.),
            Site::Ridge | Site::Rift => (6., 31., 15.),
            Site::Seam => (6., 31., 5.),
            Site::Pillar => (8., 34., 5.),
        };
        let mut state = SpacewarsScenario::init_tank_proving_ground(seed);
        let orbit: f32 = 260.;
        let omega: f32 = 0.025;
        let sun = SunState {
            position: Vec2::new(500., 500.),
            radius: 24.,
            // Match the prescribed orbit's acceleration at the planet centre.
            mass: orbit.powi(3) * omega.powi(2) / (60. * GRAVITY),
            color: Color::rgb(1., 0.9, 0.55),
        };
        state.sun = Some(sun);
        state.config.use_starfield = true;
        state.starfield = build_starfield(&state.config, seed);
        state.ships.truncate(1);
        state.players.truncate(1);
        state.sides.truncate(1);
        state.rover_builds[0].owner_id = None;
        let p = &mut state.planets[0];
        p.radius = 40.25;
        p.mass = surface_mass(p.radius);
        p.orbit_radius = orbit;
        p.orbit_angle = 0.;
        p.orbit_omega = omega;
        p.position = sun.position + Vec2::X * orbit;
        p.owner_id = None;
        p.wrapper_omega = 0.08;
        let warm_seconds = WARMUP as f32 / 60.;
        p.wrapper_angle = -warm_seconds * p.wrapper_omega;

        // Launch once with the planet's drift plus the local circular speed.
        // Both gravitating bodies and the pilot act on the ship from here on.
        let ship = &mut state.ships[0];
        let radius = 92.;
        let speed = (60. * GRAVITY * p.mass / radius).sqrt();
        let angle = 134_f32.to_radians() + speed / radius * warm_seconds;
        let out = Vec2::from_radians(angle);
        ship.color = Color::rgb(0.38, 0.95, 0.79);
        ship.position = p.position + out * radius;
        ship.velocity = planet_surface_velocity(p, p.position) + Vec2::new(out.y, -out.x) * speed;
        ship.direction = Vec2::from_radians(-nose.to_radians());
        ship.rotation_radians = rotation_for_direction(ship.direction);
        ship.omega = 0.;
        state.physics =
            physics::SpacewarsPhysics::new(500., &state.ships, state.sun, &state.planets);
        state.terrain = terrain::TerrainState::default();
        state.terrain.fixture = true;
        state.terrain.legacy_services = false;
        state.terrain.siege = true;
        state.terrain.surface = TerrainSurface::Interpolated;
        state
            .install_planet_field(0, site.field())
            .expect("siege planet");
        refresh_player_planet_counts(&mut state);
        let mut config = surface_sortie::dirt_config(engine_common::DirtMode::Angular);
        config.max_grains = 384;
        config.impact_fracture = Some(ImpactFractureConfig::default());
        state.enable_loose_terrain(config).expect("angular terrain");
        state
            .terrain
            .loose
            .as_mut()
            .unwrap()
            .set_grain_rotation(GrainRotation::Wide);

        // Establish the first planet pose before casting onto the road.
        SpacewarsScenario::step(&mut state, &[], STEP);
        let p = state.planets[0];
        let ridge = matches!(site, Site::Ridge | Site::Rift);
        let pier = matches!(site, Site::WidePier | Site::NarrowPier);
        if !Site::ORIGINAL.contains(&site) {
            terrain::fracture::enable(
                &mut state,
                !ridge
                    && !pier
                    && !matches!(site, Site::Shock(_) | Site::Vault | Site::Arch | Site::Deck),
            );
        }
        let shoulders = matches!(site, Site::Shock(hill) if hill.bends());
        if Site::DIG.contains(&site) || shoulders {
            let trial = state.terrain.fracture.as_mut().unwrap();
            trial.survey = Some(shelf::Survey::new(
                &state.terrain.planets[&0].field,
                shoulders,
            ));
        }
        let local = Vec2::new(
            x,
            if site.under_slab() {
                Rescue::SPAWN.y
            } else if site.pressure() {
                ROAD + 1.93
            } else if site == Site::Causeway {
                49.
            } else if site == Site::Crossing {
                shelf::TOP + 3.
            } else {
                ROAD + 3.
            },
        );
        let mut tank = state
            .place_tank_within(
                p.position + local.rotate_radians(p.wrapper_angle),
                (-Vec2::Y).rotate_radians(p.wrapper_angle),
                Allegiance::INITIAL_GOVERNMENT,
                65536,
            )
            .expect("siege tank on road");
        if ridge {
            terrain::fracture::coat(&mut state, Vec2::new(-1., 40.25));
        }
        if let Site::Shock(_) = site {
            state.terrain.fracture.as_mut().unwrap().wave =
                Some(engine_rapier::terrain::pulse::Wave::new(hill::BED));
            // The bearing trials count only debris shed from the slab and bank.
            if matches!(site, Site::Shock(Hill::Fault { .. } | Hill::Rockslide(_))) {
                let trial = state.terrain.fracture.as_mut().unwrap();
                trial.fault = Some(Box::default());
                let mut landings = Landings::new(hill::BED);
                if matches!(site, Site::Shock(Hill::Rockslide(_))) {
                    landings.rotation = GrainRotation::Wide;
                }
                trial.landings = Some(Box::new(landings));
                terrain::fracture::flexure::fault::advance(&mut state, 0);
            } else if !matches!(site, Site::Shock(h) if h.suspended()) {
                terrain::fracture::coat(&mut state, hill::CREST);
            }
        }
        if let Site::Shock(
            Hill::Shaft(floor)
            | Hill::Collision(floor)
            | Hill::Cascade(floor)
            | Hill::Pinch(floor)
            | Hill::Creep(floor)
            | Hill::Flexure(floor)
            | Hill::Keystone(floor),
        ) = site
            && floor != Floor::Fixed
        {
            state.terrain.fracture.as_mut().unwrap().landings =
                Some(Box::new(Landings::new(hill::BED)));
        }
        if let Site::Shock(
            hill @ (Hill::Collision(_)
            | Hill::Cascade(_)
            | Hill::Pinch(_)
            | Hill::Creep(_)
            | Hill::Flexure(_)
            | Hill::Keystone(_)),
        ) = site
        {
            state.terrain.fracture.as_mut().unwrap().collisions =
                Some(Box::new(Collisions::new(hill::BED, hill)));
        }
        if matches!(
            site,
            Site::Shock(Hill::Creep(_) | Hill::Flexure(_) | Hill::Keystone(_))
        ) {
            state.terrain.fracture.as_mut().unwrap().creep = Some(Box::default());
        }
        if let Site::Shock(hill @ (Hill::Flexure(floor) | Hill::Keystone(floor))) = site {
            state.terrain.fracture.as_mut().unwrap().flexure = Some(Box::new(Flexure::new(
                floor,
                hill::BED,
                matches!(hill, Hill::Keystone(_)),
            )));
        }
        if site.under_slab()
            || matches!(site, Site::Shock(Hill::Fault { .. } | Hill::Rockslide(_)))
            || matches!(
                site,
                Site::Shock(Hill::Keystone(
                    Floor::Quarry | Floor::Rupture | Floor::Divide | Floor::Rescue
                ))
            )
        {
            let mut tool = TunnelCutter::default();
            match site {
                Site::Shock(Hill::Fault { .. }) => tool.mount = Vec2::new(-4.45, 35.),
                Site::Shock(Hill::Rockslide(Slope::Bank(_))) => {
                    tool.mount = Vec2::new(Bank::WALL as f32 * 0.5 + 0.05, 49.5)
                }
                Site::Shock(Hill::Rockslide(_)) => tool.mount = Vec2::new(-12.45, 49.5),
                _ => {}
            }
            tool.mount.x += match site {
                Site::Shock(Hill::Transfer { .. }) => 5.,
                Site::Shock(Hill::Cleave { .. }) => 3.,
                _ => 0.,
            };
            tool.sight = tool.mount;
            state.terrain.fracture.as_mut().unwrap().tunnel = Some(tool);
        }
        if site.bridge() {
            shelf::bridges(&mut state);
        }
        if let Some(layout) = site.layout() {
            layout.install(&mut state);
        }
        if let Site::Shock(hill) = site
            && hill.suspended()
        {
            if let Hill::Cleave { heavy } = hill {
                terrain::fracture::cleave::install(&mut state, heavy);
            } else {
                terrain::fracture::shear::install(&mut state, hill);
            }
        }
        let mut surface_gun = None;
        // Insertion invalidates placement queries until the next physics step.
        // Leave the gun on the surface and settle the second tank below it.
        for step in 1..WARMUP {
            if step == 2 && site == Rescue::Timing.site() {
                surface_gun = Some(tank);
                let p = state.planets[0];
                tank = state
                    .place_tank_within(
                        p.position + Rescue::SPAWN.rotate_radians(p.wrapper_angle),
                        (-Vec2::Y).rotate_radians(p.wrapper_angle),
                        Allegiance::INITIAL_GOVERNMENT,
                        65536,
                    )
                    .expect("tank fits below the left half of the roof");
            }
            state.command_tank(
                tank,
                TankCommand {
                    brake: true,
                    ..Default::default()
                },
            );
            SpacewarsScenario::step(&mut state, &[], STEP);
            if site.layout().is_some()
                || site.bridge()
                || matches!(site, Site::Shock(h) if h.suspended())
            {
                shelf::advance(&mut state, 0);
            }
        }
        let physics = &mut state.physics;
        assert!(physics.tanks.lease_to(&mut physics.world, tank, DRIVER));
        let opening = TankCommand {
            brake: true,
            facing: if pier || site == Site::Lintel {
                1.
            } else {
                -1.
            },
            elevation: elevation.to_radians(),
            power: 48.,
            ..Default::default()
        };
        assert!(
            physics
                .tanks
                .command_for(&mut physics.world, tank, DRIVER, opening)
        );
        if let Some(gun) = surface_gun {
            assert!(state.command_tank(gun, opening));
        }
        state.terrain.rockfall = match site {
            // Keep the same dry joints for rock freed directly by the
            // shot on both the rigid and flexible banks.
            Site::Shock(hill) if hill.hollow() => Some(Rockfall::new(4, 3, 7)),
            Site::Soil(_) | Site::Shock(_) => Some(Rockfall::new(1, 1, 0)),
            Site::Scree => Some(Rockfall::new(4, 2, 5)),
            Site::Slide => Some(Rockfall::new(5, 3, 10)),
            Site::Caprock => Some(Rockfall::new(4, 2, 4)),
            _ => None,
        }
        .map(Box::new);
        let pressure = site.pressure().then(|| Pressure::attach(&mut state, tank));
        let mut game = Self {
            world: state,
            tank,
            surface_gun,
            site,
            pressure,
            traction: None,
            soil: None,
            flow: None,
            encoder: Default::default(),
        };
        if matches!(site, Site::Shock(Hill::Rockslide(_))) {
            game.enable_shatter();
            let mut report = Box::<Runout>::default();
            if matches!(
                site,
                Site::Shock(Hill::Rockslide(Slope::Chain(_) | Slope::Overhang))
            ) {
                report.reaction = Some(Reaction::default());
            }
            game.world.terrain.rockfall.as_mut().unwrap().runout = Some(report);
        }
        if let Site::Shock(Hill::Rockslide(Slope::Bank(bank))) = site {
            game.flow = Some(Box::new(bank.pour(&mut game.world)));
        }
        if matches!(site, Site::Soil(_)) {
            game.soil = Some(Soil::default());
        }
        if matches!(site, Site::Soil(_) | Site::Shock(_)) {
            game.attach_drive(true);
        }
        if site == Rescue::Timing.site() {
            let (angle, burn) = Rescue::Timing.cutter(0);
            game.aim_tunnel(angle, burn);
        }
        game
    }

    /// Solid cells, full clods and loose fines in full-cell equivalents.
    pub fn material_cells(&self) -> u64 {
        let d = self.world.terrain_diagnostics();
        d.occupied_cells
            + d.loose_cells as u64
            + self
                .world
                .terrain
                .fracture
                .as_ref()
                .map_or(0, |t| t.dust.cells() as u64)
    }

    pub fn flexure(&self) -> Option<&Flexure> {
        self.world.terrain.fracture.as_ref()?.flexure.as_deref()
    }

    pub fn creep(&self) -> Option<&Creep> {
        self.world.terrain.fracture.as_ref()?.creep.as_deref()
    }

    pub fn collisions(&self) -> Option<&Collisions> {
        self.world.terrain.fracture.as_ref()?.collisions.as_deref()
    }

    pub fn landings(&self) -> Option<&Landings> {
        self.world.terrain.fracture.as_ref()?.landings.as_deref()
    }

    pub fn impact(&self) -> Option<&Impact> {
        Some(&self.world.terrain.fracture.as_ref()?.last)
    }
    pub fn dust(&self) -> DustReport {
        self.world
            .terrain
            .fracture
            .as_ref()
            .map(|t| t.dust.report())
            .unwrap_or_default()
    }
    pub fn lasers(&self) -> Option<&[Laser; 2]> {
        Some(&self.world.terrain.fracture.as_ref()?.guns)
    }

    pub fn tunnel_cutter(&self) -> Option<&TunnelCutter> {
        self.world.terrain.fracture.as_ref()?.tunnel.as_ref()
    }

    /// Set the sight in planet coordinates. Fire only lasts one simulation tick.
    pub fn aim_tunnel(&mut self, degrees: u8, fire: bool) {
        if let Some(t) = self
            .world
            .terrain
            .fracture
            .as_mut()
            .and_then(|f| f.tunnel.as_mut())
        {
            t.aim(degrees, fire);
        }
    }
    pub fn toggle_cutter(&mut self) {
        if let Some(t) = &mut self.world.terrain.fracture {
            t.guns[1].enabled ^= true;
        }
    }

    /// Spend the falling side's share of a ground impact on internal fracture.
    pub fn enable_shatter(&mut self) {
        let trial = self.world.terrain.fracture.as_mut().unwrap();
        assert!(trial.fault.is_some());
        trial
            .landings
            .as_mut()
            .unwrap()
            .shatter
            .get_or_insert_with(Default::default);
    }

    pub fn shatter(&self) -> Option<&Shatter> {
        self.landings()?.shatter.as_deref()
    }

    pub fn fault(&self) -> Option<&FaultReport> {
        Some(&self.world.terrain.fracture.as_ref()?.fault.as_ref()?.report)
    }
    pub fn span(&self) -> Option<&Span> {
        Some(&self.world.terrain.fracture.as_ref()?.slab.as_ref()?.report)
    }

    pub fn shear(&self) -> Option<&ShearReport> {
        Some(
            &self
                .world
                .terrain
                .fracture
                .as_ref()?
                .supports
                .first()?
                .report,
        )
    }

    /// West and east bearings, including their last readings after release.
    pub fn bearings(&self) -> Option<[&ShearReport; 2]> {
        let [west, east] = self.world.terrain.fracture.as_ref()?.supports.as_slice() else {
            return None;
        };
        Some([&west.report, &east.report])
    }
    pub fn shelf(&self) -> Option<&ShelfReport> {
        self.shelves().last()
    }

    pub fn shelves(&self) -> impl DoubleEndedIterator<Item = &ShelfReport> {
        self.world
            .terrain
            .fracture
            .iter()
            .flat_map(|t| t.shelves.iter().map(|s| &s.report))
    }
    pub fn tick(&self) -> u64 {
        self.world.tick - WARMUP
    }

    pub fn step(&mut self, intent: ShipIntent, input: SurfaceTankAction) -> StepResult {
        let actions = self.encoder.encode(0, intent);
        self.step_actions(&actions, input)
    }

    /// Native clients already encode change-only ship inputs.
    pub fn step_actions(&mut self, actions: &[Action], mut input: SurfaceTankAction) -> StepResult {
        if let Some(gun) = self.surface_gun {
            self.surface_shot(gun);
        }
        let cut = input.fire && self.lasers().is_some_and(|pair| pair[1].enabled);
        input.fire &= !cut;
        let physics = &mut self.world.physics;
        if let Some(previous) = physics.tanks.current_command(self.tank) {
            let command = input.command(previous, STEP.as_secs_f32());
            physics
                .tanks
                .command_for(&mut physics.world, self.tank, DRIVER, command);
        }
        let result = SpacewarsScenario::step(&mut self.world, actions, STEP);
        if let Some(meter) = &mut self.pressure {
            meter.record(&mut self.world, self.tank);
        }
        if let Some(meter) = &mut self.traction {
            meter.record(&self.world, self.tank, self.soil.is_some());
        }
        if let Some(soil) = &mut self.soil {
            soil.step(&mut self.world, self.tank);
        }
        if let Some(flow) = &mut self.flow {
            flow.contacts(&self.world, self.tank);
        }
        slide::contacts(&mut self.world, self.tank);
        terrain::fracture::fire(&mut self.world, self.tank, cut);
        if let Some(soil) = &mut self.soil {
            soil.refresh(&self.world);
        }
        let tick = self.tick();
        shelf::advance(&mut self.world, tick);
        terrain::fracture::flexure::fault::advance(&mut self.world, tick);
        if let Some(flow) = &mut self.flow {
            flow.measure(&self.world, self.tank);
        }
        result
    }

    pub fn local(&self, at: Vec2) -> Vec2 {
        let p = self.world.planets[0];
        (at - p.position).rotate_radians(-p.wrapper_angle)
    }

    pub fn rockfall(&self) -> Option<&Rockfall> {
        self.world.terrain.rockfall.as_deref()
    }

    /// Total mass of the detached, still solid bodies, in tonnes.
    pub fn detached_tonnes(&self) -> f32 {
        self.world
            .terrain_fragments()
            .filter(|f| {
                !self.world.terrain.fracture.as_ref().is_some_and(|t| {
                    t.shelves.iter().any(|s| s.attached(f.id))
                        || t.supports.iter().any(|s| s.attached(f.id))
                        || t.slab.as_ref().is_some_and(|s| s.attached(f.id))
                })
            })
            .filter_map(|f| self.world.physics.world.body_mass(f.assembly.body()))
            .sum()
    }

    pub fn frame(&self, camera: Camera2) -> RenderFrame {
        let mut frame = render_state_with_camera(
            &self.world,
            camera,
            RenderOptions {
                show_ship_labels: false,
                ..RenderOptions::player()
            },
        );
        terrain::fracture::draw(&self.world, &mut frame);
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tanks::{ShotBody, ShotOutcome, ShotStop, TankDamageCause};

    fn run(site: Site, reply: bool, steps: u64, mut observe: impl FnMut(&Siege)) -> Siege {
        let mut game = Siege::new(7, site);
        let initial = game.world.terrain_diagnostics().occupied_cells;
        let planet = game.world.planets[0];
        assert_eq!(game.tick(), 0);
        for tick in 1..=steps {
            let (ship, tank) = site.opening(reply, tick);
            game.step(ship, tank);
            if tick % 60 == 0 || tick == steps {
                let d = game.world.terrain_diagnostics();
                assert!(d.issues.is_empty(), "{:?}", d.issues);
                assert_eq!(d.occupied_cells + d.loose_cells as u64, initial);
                assert_eq!(d.rejected_releases, 0);
            }
            observe(&game);
        }
        assert!(game.world.planets[0].position.distance_to(planet.position) > 5.);
        assert!(game.world.planets[0].wrapper_angle > planet.wrapper_angle + 0.1);
        game
    }

    fn tank_x(game: &Siege) -> f32 {
        game.local(
            game.world
                .tank_snapshot(game.tank)
                .unwrap()
                .assembly
                .chassis
                .position,
        )
        .x
    }

    #[test]
    fn roof_drops_onto_the_frame_or_the_empty_road() {
        for drive in [false, true] {
            let mut loss = None;
            let mut last_armor = 0.;
            let mut peak = 0f32;
            let game = run(Site::Crag, drive, 240, |g| {
                peak = peak.max(g.detached_tonnes());
                if let Some(t) = g.world.tank_snapshot(g.tank) {
                    last_armor = t.health;
                }
                if let Some(l) = g.world.tank_losses.first() {
                    loss = Some(l.damage.cause);
                }
            });
            assert!(peak > 350.);
            assert_eq!(game.world.terrain_cannon_hits(), 1);
            // The press can buckle the frame in a single load window.
            assert_eq!(last_armor, 100.);
            if drive {
                assert!(loss.is_none());
                assert!(tank_x(&game) > 14.);
                let tank = game.world.tank_snapshot(game.tank).unwrap();
                assert_eq!(tank.frame_integrity, 1.);
                assert_eq!(tank.health, 100.);
            } else {
                assert_eq!(loss, Some(TankDamageCause::Crush));
                assert!(game.world.tank_snapshot(game.tank).is_none());
            }
            let d = game.world.terrain_diagnostics();
            assert!(d.deposited_cells > 0 && d.impact_fracture.released_cells > 0);
        }
    }

    #[test]
    fn recoil_carries_the_ship_out_of_the_tanks_line_of_fire() {
        for fire in [false, true] {
            let mut hit = false;
            let game = run(Site::Pass, fire, 150, |g| {
                hit |= g.world.tank_shots_ended.iter().any(|shot| {
                    shot.end.as_ref().is_some_and(|end| {
                        end.outcome
                            == ShotOutcome::Burst {
                                on: Some(ShotStop::Body(ShotBody::Ship(0))),
                            }
                    })
                });
            });
            assert_eq!(hit, !fire);
            let ship = &game.world.ships[0];
            assert_eq!(ship.life == ship.life_max, fire);
            assert_eq!(game.world.terrain_cannon_hits(), u64::from(fire));
        }
    }

    #[test]
    fn tank_can_intercept_a_detached_tower() {
        for reply in [false, true] {
            let mut ground_hit = false;
            let game = run(Site::Spire, reply, 300, |g| {
                if g.tick() == 40 {
                    assert!(g.detached_tonnes() > 70.);
                }
                ground_hit |= g.world.tank_shots_ended.iter().any(|shot| {
                    shot.end.as_ref().is_some_and(|end| {
                        end.outcome
                            == ShotOutcome::Burst {
                                on: Some(ShotStop::Ground),
                            }
                    })
                });
            });
            assert_eq!(ground_hit, reply);
            if reply {
                assert!(tank_x(&game) < 8.);
            } else {
                assert!(tank_x(&game) > 13.);
            }
        }
    }

    #[test]
    fn driver_pans_through_vertical_while_the_ship_turns() {
        let mut game = Siege::new(7, Site::Pass);
        let nose = game.world.ships[0].direction;
        for _ in 0..65 {
            game.step(
                ShipIntent {
                    turn: 1.,
                    ..Default::default()
                },
                SurfaceTankAction {
                    aim: 1.,
                    drive: -1.,
                    ..Default::default()
                },
            );
        }
        assert_ne!(game.world.ships[0].direction, nose);
        let tank = game.world.tank_snapshot(game.tank).unwrap();
        assert_eq!(tank.command.facing, 1.);
        assert!(tank.command.elevation.to_degrees() > 83.);
        assert!(tank.command.drive < 0.);
    }
}
