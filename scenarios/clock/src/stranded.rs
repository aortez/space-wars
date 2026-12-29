//! A spaceling the hills of a Tanks fight left behind, staying on the clock
//! for a while.
//!
//! A loser's spaceling that gets out may draw no beam: the winner goes up,
//! the hills withdraw, and it is left. From then it is a visitor with a body
//! in the run's arena, as the crow is, one at a time. Its body is the fight's
//! spaceling, at the fight's size and in the fight's fall, standing and
//! walking as the physics crate's spaceling does on whatever holds it up. Its
//! jetpack uses the same energy, gravity and collisions as the suit in
//! Spacewars. Only the rescue beam can lift it through an obstruction.
//!
//! It stands on the lit digit blocks that rest at their places in the face,
//! as the face's surfaces say, on the topmost of a column as the crow
//! perches, and it walks the closed floor. It brings a perch for the block
//! it stands on or is going to. Landing on a digit with no flag standing, it
//! plants one, which stands until that block goes, whether or not the
//! spaceling is still here. While it rains it shelters on a block with
//! another lit block of its column over it, if the face has one, and keeps
//! off the floor's pools. If runoff soaks its boots, it tries a nearby
//! ledge it has seen stay dry. When a pool reaches it, it swims for the
//! surface and waits for a dry ledge. It keeps clear of a crow. Losing
//! its block or the floor under it, or a knock that leaves it down, sends
//! it to another place on its jetpack. With nowhere to stand for
//! the moment, as while a duck's course lies over the floor and the digits'
//! reels turn, its jetpack holds it aloft where it is.
//!
//! On a quiet floor it can use the same hand as in Spaceling Lab to haul
//! loose wood or build a step. With another log and a route to higher
//! ground, it can build on a second digit. Either step can support it
//! again in a later storm, until the wood or the cell goes.
//!
//! Falling's bars fall in its world. On a digit it takes off as its block
//! drops away, and on the floor it runs from the bars it sees coming down
//! at it. A blow hard enough kills it, as the change in its velocity says,
//! and its remains turn to dirt in the floor's soil, where a grass seed may
//! take root.
//!
//! The beam comes for it at the start of an event it cannot stay for,
//! when it cannot land or recover, when it runs out of air underwater, or
//! at the first change of time once it has stayed 20 minutes. A resize
//! ends its stay at once.
use std::{f32::consts::SQRT_2, ops::RangeInclusive};

use engine_common::{
    ClockEventKind, ClockStrandedAccounting, ClockStrandedFlag, ClockStrandedSpaceling,
    ClockStrandedState,
};
pub(crate) use engine_common::{ClockStrandedDeparture as Departure, ClockStrandedPhase as Phase};
use engine_core::Vec2;
use engine_rapier::{
    spaceling::{
        SpacelingAssembly, SpacelingBalance, SpacelingControl, SpacelingSnapshot, SpacelingSpec,
    },
    world::{
        BodyId, BodyKind, BodyMotion, BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec,
        CollisionGroups, PhysicsId, PhysicsWorld, RayCastOptions,
    },
};
use rand::{Rng, SeedableRng, rngs::StdRng};

use crate::{
    DIGIT_SLOT_COUNT, GridCell,
    arena::ids::canonical,
    digit_surfaces::{
        CELL_HALF, DigitSurface, Footprint, GRID_CELLS, SurfaceId, SurfaceSource, bit,
    },
    events::{
        FIXED_HZ,
        tanks::{BEAM_UP_TICKS, pod, survivor, wreck::Puff},
    },
    layout::Layout,
};

mod flight;
pub(crate) mod launch;
mod ledges;
use flight::Flight;
mod shelter;
mod swimming;
#[cfg(test)]
mod tests;
mod workshop;

mod scavenging;

/// The perches a stranded spaceling has in the arena: one, under the block
/// it stands on or is going to.
pub(crate) const PERCHES: usize = 1;
const SECOND: u64 = FIXED_HZ as u64;
const DT: f32 = 1.0 / FIXED_HZ as f32;
/// The longest it stays before the next change of the time sends its beam.
const STAY_TICKS: u64 = 20 * 60 * SECOND;
/// How long past that its beam waits for the time to change, as it never
/// does while the time is unknown.
const GRACE_TICKS: u64 = 90 * SECOND;
/// Contact allowance for remains lying on the ground.
const LANDING_GAP: f32 = 0.02;
/// How often its jetpack leaves a puff of smoke behind it, and how long a
/// puff lasts.
const JET_TRAIL_TICKS: u64 = 3;
const PUFF_TICKS: u64 = SECOND;
/// How far to rise while waiting for a landing site, in meters.
const HOVER_RISE: f32 = 3.0;
/// How long it stands on a digit block before it moves on, and on the floor
/// between its walks there.
const BLOCK_STAY: RangeInclusive<u64> = 6 * SECOND..=14 * SECOND;
const FLOOR_PAUSE: RangeInclusive<u64> = 3 * SECOND / 2..=4 * SECOND;
/// How long it stays put once the rain has stopped.
const AFTER_RAIN: RangeInclusive<u64> = 2 * SECOND..=4 * SECOND;
/// How often it looks the other way as it stands.
const LOOK: RangeInclusive<u64> = 3 * SECOND / 2..=7 * SECOND / 2;
/// The walks it takes on the floor before it flies on, and how far each
/// goes, in the fight's units.
const WALKS: RangeInclusive<u32> = 1..=3;
const WALK: RangeInclusive<f32> = 6.0..=24.0;
/// Its stroll, as a share of its walking pace.
const STROLL: f32 = 0.45;
/// How near where it is going a walk ends, and within how far of it the
/// walk slows, in the fight's units.
const REACH: f32 = 0.5;
const SLOWING: f32 = 3.0;
/// How long a walk may make no headway before it stops where it is, and the
/// headway that counts, in the fight's units.
const STUCK_TICKS: u64 = 3 * SECOND / 2;
const HEADWAY: f32 = 0.5;
/// How often it goes down to the floor from a digit, when the floor is
/// there to go to.
const FLOOR_SHARE: f64 = 0.4;
/// How far across from where it stands it comes down to the floor, in the
/// fight's units, and how far it keeps from the frame's sides.
const FLOOR_DRIFT: f32 = 25.0;
const FLOOR_MARGIN: f32 = 2.0;
/// How far above the floor it looks for the ground it will stand on, and how
/// far below, in the fight's units.
const GROUND_ABOVE: f32 = 6.0;
const GROUND_BELOW: f32 = 2.0;
/// The nearest digit blocks it picks its next from.
const NEAR_BLOCKS: usize = 8;
/// How long it takes to plant its flag.
const PLANT_TICKS: u64 = 4 * SECOND / 5;
/// Where it plants its flag from the middle of its block, toward the way it
/// faces, in pitches.
const FLAG_OFFSET: f32 = 0.22;
/// How far it keeps from a crow, and from where a crow is going, in pitches,
/// and how long it waits before it looks for a clearer place again.
const BIRD_CLEAR: f32 = 3.0;
const WARY_TICKS: u64 = SECOND;
/// How many places it may have to keep clear of crows at: where each crow of
/// a visit to the face is and where it is going.
pub(crate) const BIRDS: usize = 2 * crate::crow::MAX_CROWS;
/// How far from the middle of its block, and how far below its top, its feet
/// may be, in pitches, before it has been knocked off it.
const OFF_BLOCK: f32 = CELL_HALF;
const BELOW_BLOCK: f32 = 0.25;
/// How long its beam takes to come down on it, how long until it has lifted
/// it out, and how far it lifts it, in the fight's units, as the rescue beam
/// does.
const BEAM_DESCENT_TICKS: u64 = survivor::RESCUE_DESCENT_TICKS;
const BEAM_TICKS: u64 = BEAM_UP_TICKS;
const BEAM_RISE: f32 = 10.0;
/// Give the body time to fall, settle and try again if something blocks
/// a recovery. The beam can lift a trapped pilot. The pack needs balance.
const GET_UP_TICKS: u64 = 6 * SECOND;
const PRESS_TICKS: u64 = SECOND / 2;
const STAND_TICKS: u32 = FIXED_HZ / 5;
/// A spaceling slower than this, in the fight's units a second, and turning
/// slower than this, in radians a second, is still.
const REST_SPEED: f32 = 0.5;
const REST_SPIN: f32 = 1.5;
/// How far below the floor or beyond the frame's sides its feet may go, in
/// the fight's units, before it has left the view.
const LOST: f32 = 8.0;
/// Friction of its perch, as the digits' other solids have.
const PERCH_FRICTION: f32 = 0.65;

/// How long it takes to look up at Falling's bars once they begin to come
/// down, and how often it looks again while it runs from them.
const DODGE_REACTION: u64 = SECOND / 5;
const DODGE_LOOK: u64 = SECOND / 20;
/// How far ahead it reckons where the bars come down, in seconds. The bars'
/// times here, and their speeds, are those they had at the room's old pull,
/// 85 m/s² on the cabinet, slowed by sqrt(85 / 18), 2.17, as the bars are,
/// and they go with another display's pace as the bars do,
/// `Layout::room_pace`.
const DODGE_AHEAD: f32 = 3.3;
/// How far clear of a bar it means to be, in units of its fight.
const DODGE_CLEAR: f32 = 0.5;
/// The share of its walking speed it counts on running at.
const DODGE_PACE: f32 = 0.85;
/// A bar's cell on the floor slower than this, in units of the fight a
/// second, lies in its way rather than coming at it.
const BAR_REST: f32 = 0.92;
/// How far ahead a bar's cell along the floor is reckoned to slide, in
/// seconds.
const SLIDE_AHEAD: f32 = 0.87;
/// A blow that changes its velocity by this many times what knocks it down
/// kills it: about what a bar falling from the face onto it squarely gives
/// at the room's pull on the cabinet, where one that bounced, slid or glanced
/// off it knocks it down. It goes with the bars' pace elsewhere.
const LETHAL: f32 = 2.3;
/// How long it lies still on the floor dead before it turns to dirt, how
/// long that takes, and the longest it lies anywhere before it does.
const LIE_TICKS: u32 = FIXED_HZ;
const CRUMBLE_TICKS: u64 = SECOND;
const DEAD_TICKS: u64 = 10 * SECOND;
/// The columns of the floor's soil to either side of the one under its
/// remains that they turn to as well.
pub(crate) const REMAINS_REACH: i32 = 1;

/// Its body: the fight's spaceling, which meets everything in the arena.
fn spec(scale: f32) -> SpacelingSpec {
    SpacelingSpec {
        collision_groups: CollisionGroups::ALL,
        ..survivor::spec(scale)
    }
}

const fn body() -> BodyId {
    BodyId::new(PhysicsId::new(canonical::STRANDED.start), BodyRole::PRIMARY)
}

const fn perch() -> PhysicsId {
    PhysicsId::new(canonical::STRANDED_PERCHES.start)
}

/// A lit digit block at rest at its place in the face, with nothing lit
/// directly over it, so a spaceling can stand on it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Block {
    /// The surface of the face it is.
    pub surface: SurfaceId,
    /// Its digit slot, grid column and grid row.
    pub key: [u8; 3],
    /// The middle of its top.
    pub feet: Vec2,
    /// Whether another lit block of its column stands over it, and how many
    /// cells lie free between them.
    pub covered: bool,
    pub headroom: u8,
}

/// The digit slot and the cell of its grid whose place in the face `at` is,
/// if it is one.
fn cell_at(layout: Layout, at: Vec2) -> Option<(usize, GridCell)> {
    (0..DIGIT_SLOT_COUNT).find_map(|slot| {
        let corner = layout.digit_origin(slot);
        let x = (at.x - corner.x) / layout.pitch - 0.5;
        let y = (at.y - corner.y) / layout.pitch - 0.5;
        let (column, row) = (x.round(), y.round());
        let on = (x - column).abs() < 1e-3
            && (y - row).abs() < 1e-3
            && (0.0..6.0).contains(&column)
            && (0.0..9.0).contains(&row);
        on.then_some((
            slot,
            GridCell {
                x: column as i8,
                y: row as i8,
            },
        ))
    })
}

/// The blocks of the face a spaceling can stand on, as its `surfaces` stand:
/// in each digit slot whose every lit cell rests whole at a place in the
/// face, each cell with none lit directly over it. A cell counts where it
/// is, which after a Cell Swap is not where it was lit. A slot an event is
/// moving, fading or has broken has none.
pub(crate) fn blocks(layout: Layout, surfaces: &[DigitSurface]) -> Vec<Block> {
    let mut resting = [[None; GRID_CELLS]; DIGIT_SLOT_COUNT];
    let mut moving = [false; DIGIT_SLOT_COUNT];
    for surface in surfaces {
        let place = cell_at(layout, surface.origin);
        let at_rest = surface.source == SurfaceSource::Anchored
            && !surface.departing
            && surface.angle == 0.0
            && surface.opacity >= 1.0
            && surface.footprint == Footprint::CELL;
        match (at_rest, place) {
            (true, Some((slot, cell))) => resting[slot][bit(cell)] = Some(surface.id),
            // On its way: the slot it was lit in is not at rest, nor is the
            // one it is passing through.
            (_, place) => {
                moving[usize::from(surface.slot)] = true;
                if let Some((slot, _)) = place {
                    moving[slot] = true;
                }
            }
        }
    }
    let mut blocks = Vec::new();
    for slot in (0..DIGIT_SLOT_COUNT).filter(|slot| !moving[*slot]) {
        for x in 0..6 {
            let lit = |y: i8| resting[slot][bit(GridCell { x, y })];
            for y in 0..9 {
                let Some(surface) = lit(y) else {
                    continue;
                };
                if y < 8 && lit(y + 1).is_some() {
                    continue;
                }
                let cover = (y + 2..9).find(|above| lit(*above).is_some());
                blocks.push(Block {
                    surface,
                    key: [slot as u8, x as u8, y as u8],
                    feet: layout.slot_cell_center(slot, GridCell { x, y })
                        + Vec2::new(0.0, CELL_HALF * layout.pitch),
                    covered: cover.is_some(),
                    headroom: cover.map_or(0, |above| (above - y - 1) as u8),
                });
            }
        }
    }
    blocks
}

/// Where a stranded spaceling stands, or is going.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Place {
    Block(Block),
    /// The floor, with its feet here.
    Floor(Vec2),
    /// Swimming in a pool.
    Water(Vec2),
    /// The air, with its feet about here, while it has nowhere to stand.
    Air(Vec2),
}

impl Place {
    fn feet(self) -> Vec2 {
        match self {
            Self::Block(block) => block.feet,
            Self::Water(feet) | Self::Floor(feet) | Self::Air(feet) => feet,
        }
    }

    fn block(self) -> Option<Block> {
        match self {
            Self::Block(block) => Some(block),
            Self::Water(_) | Self::Floor(_) | Self::Air(_) => None,
        }
    }
}

/// The flag a stranded spaceling planted on a digit block.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Flag {
    /// The side the spaceling that planted it fought on, and world units
    /// per unit of its fight.
    pub slot: usize,
    pub scale: f32,
    /// The block it stands on.
    pub surface: SurfaceId,
    pub key: [u8; 3],
    /// The foot of its stick, on the block's top.
    pub foot: Vec2,
    /// Which way its cloth flies: 1 to the right, -1 to the left.
    pub facing: f32,
    /// The run's tick it was planted on.
    pub planted: u64,
}

/// What a stranded spaceling goes by.
#[derive(Clone, Copy)]
pub(crate) struct Surroundings<'a> {
    /// The lit digit cells as the face last published them.
    pub surfaces: &'a [DigitSurface],
    /// Pools the spaceling can swim in.
    pub pools: &'a [engine_water::Pool],
    /// A new observation of runoff, never a second look when the face
    /// synchronizes between ticks.
    pub rain_step: Option<&'a crate::rain::RainEvent>,
    /// The event under way.
    pub event: Option<ClockEventKind>,
    /// Whether the ordinary floor lies closed, with no visit's course in its
    /// place.
    pub floor: bool,
    /// Snow's moving panels can support a landing while the trees grow
    /// or the snow melts. A duck's course can replace them.
    pub snow_panels: bool,
    /// Rain can also use a visit's course, where these panels are absent.
    pub rain_panels: bool,
    /// While the ordinary floor's drain is open, with no visit's course in
    /// its place, the drain's half-width: it stands on either bank.
    pub drain: Option<f32>,
    /// Whether Falling's bars fall in the world it stands in, where they can
    /// meet it.
    pub falling: bool,
    /// Where each crow in the scene is, and where it is going.
    pub birds: [Option<Vec2>; BIRDS],
    /// The digits the face shows.
    pub digits: [Option<u8>; DIGIT_SLOT_COUNT],
    pub grove: &'a [crate::evergreen::Evergreen],
    /// The run's tick.
    pub tick: u64,
}

impl Surroundings<'_> {
    fn quiet_floor(&self) -> bool {
        self.floor && self.event.is_none()
    }

    fn near_crow(&self, at: Vec2, pitch: f32) -> bool {
        self.birds
            .iter()
            .flatten()
            .any(|bird| bird.distance_to(at) <= BIRD_CLEAR * pitch)
    }

    fn raining(&self) -> bool {
        self.event == Some(ClockEventKind::Rain)
    }

    fn floor_surface(&self, collider: ColliderId) -> bool {
        let id = collider.entity.value();
        canonical::ARENA_FLOOR.contains(&id)
            || ((self.snow_panels || self.rain_panels)
                && canonical::RESPONSIVE_PANELS.contains(&id))
    }

    /// Whether Falling's bars are coming down where it is.
    fn bars_falling(&self) -> bool {
        self.falling && self.event == Some(ClockEventKind::Falling)
    }
}

/// The lit cells of Falling's bars as the face shows them: each one's
/// middle, its velocity, and how far its corners reach from its middle.
/// The face is a step behind the bodies, so each cell is carried on by it.
fn bars(world: &PhysicsWorld, surfaces: &[DigitSurface]) -> Vec<(Vec2, Vec2, f32)> {
    surfaces
        .iter()
        .filter(|surface| surface.source == SurfaceSource::Rigid)
        .filter_map(|surface| {
            let motion = world.motion(surface.body?)?;
            let arm = surface.origin - motion.position;
            let velocity =
                motion.linear_velocity + Vec2::new(-arm.y, arm.x) * motion.angular_velocity;
            Some((
                surface.origin + velocity * DT,
                velocity,
                CELL_HALF * SQRT_2 * surface.scale,
            ))
        })
        .collect()
}

/// How a stranded spaceling's stay ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Gone {
    /// Its beam lifted it out.
    Left(Departure),
    /// It built and rode a crewed heavy rocket out the top of the Clock.
    EscapedByRocket,
    /// It left the view.
    Lost,
    /// A resize ended its stay.
    Cleared,
    /// A blow killed it.
    Died,
}

/// A spaceling as its fight leaves it behind.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Strand {
    /// The side its tank fought on.
    pub slot: usize,
    /// Its body as it stood.
    pub motion: BodyMotion,
    /// Which way it faced: 1 to the right, -1 to the left.
    pub facing: f32,
    /// World units per unit of the fight.
    pub scale: f32,
    /// How fast the fight's bodies fall, in world units a second squared.
    pub fall: f32,
    /// Energy remaining when the survivor leaves the hills.
    pub energy: f32,
    /// Only an empty pod left by this survivor can yield a jet.
    pub pod: Option<BodyId>,
    /// The fight's seed.
    pub seed: u64,
}

/// In Art Studio the pilot flies in just above the colon, with the same
/// suit and charged pack it would have after leaving a tank. No duel or
/// scheduled event is drawn to start this visit.
fn preview_position(layout: Layout) -> Vec2 {
    Vec2::new(0.0, layout.digit_band()[1] + 2.0)
}

impl crate::ClockState {
    pub(crate) fn spaceling_outlook(&self) -> crate::ActivityOutlook {
        use crate::{
            ActivityOutcome, ActivityOutlook::*, ActivityRefusal, Unavailable, arena::Owner,
        };
        if self.stranded.spaceling.is_some() {
            return Ready(ActivityOutcome::Current);
        }
        if !self.heard_the_time() {
            return Refused(ActivityRefusal::NoTime);
        }
        if self.time_unknown() {
            return Refused(ActivityRefusal::TimeUnknown);
        }
        if self.active_event.is_some()
            || self.chess_visit.is_some()
            || self.duck_visit.is_some()
            || self.crow_visit.is_some()
            || self.spider.is_some()
        {
            return Refused(ActivityRefusal::SpacelingWaits);
        }
        let mut owners = self.arena_owners();
        if !owners.contains(&Owner::Stranded) {
            owners.push(Owner::Stranded);
        }
        if let Err(why) = self.arena.admissible(&owners) {
            return Refused(ActivityRefusal::Arena(why));
        }
        if let Some(world) = self.arena.world() {
            let body = spec(1.0);
            if !world.current_cuboid_is_clear(
                preview_position(Layout::new(self.aspect_ratio())),
                0.0,
                Vec2::new(body.radius, body.half_height()),
                body.collision_groups,
                &[],
            ) {
                return Refused(ActivityRefusal::Arena(Unavailable::Placement));
            }
        }
        Ready(ActivityOutcome::Start)
    }

    pub(crate) fn start_spaceling_preview(&mut self) {
        let layout = Layout::new(self.aspect_ratio());
        let around = Surroundings {
            surfaces: &self.published,
            ..self.stranded_view()
        };
        let world = self
            .arena
            .ensure_resident(crate::arena::Owner::Stranded, layout);
        let slot = (self.stranded.accounting.escaped_by_rocket as usize) & 1;
        let strand = Strand {
            slot,
            motion: BodyMotion {
                position: preview_position(layout),
                angle: 0.0,
                linear_velocity: Vec2::ZERO,
                angular_velocity: 0.0,
            },
            facing: 1.0,
            scale: 1.0,
            fall: -world.gravity().y,
            energy: 1.0,
            pod: None,
            seed: self.schedule.next_seed(ClockEventKind::Tanks),
        };
        self.stranded
            .admit(world, layout, strand, self.schedule.event_id, around);
    }
}

/// A spaceling the hills left behind, from when they begin to withdraw
/// until its beam has lifted it out.
pub(crate) struct Stranded {
    layout: Layout,
    /// World units per unit of the fight that left it behind.
    pub scale: f32,
    /// How fast it falls, in world units a second squared.
    fall: f32,
    /// The side its tank fought on.
    pub slot: usize,
    fight_id: u64,
    /// Whether the fight that left it behind is still under way.
    home: bool,
    /// Its own stream, from the fight's seed.
    rng: StdRng,
    /// The ticks it has stayed.
    pub age: u64,
    pub phase: Phase,
    /// The age it began its phase at.
    pub since: u64,
    /// The same physical suit walks, flies, swims and lands. Only the
    /// rescue beam takes it through solid objects.
    spaceling: SpacelingAssembly,
    /// What its body is told at the next step.
    control: SpacelingControl,
    swim: swimming::Swim,
    shelter: shelter::Shelter,
    /// Where its feet are, and its angle from upright.
    pub feet: Vec2,
    pub angle: f32,
    /// Which way it faces: 1 to the right, -1 to the left.
    pub facing: f32,
    /// Where it stands, or is going.
    place: Place,
    flight: Option<Flight>,
    /// The block its perch in the arena is under.
    perch: Option<Block>,
    /// The age its stay where it stands ends at.
    until: u64,
    /// The age it next looks the other way at.
    look: u64,
    /// The walks it has left on the floor before it flies on.
    walks: u32,
    /// The age it last made headway on a walk at, and where across it was.
    headway: (u64, f32),
    /// The age it next looks for a place clear of a crow at.
    wary: u64,
    /// The age of its last request to get up.
    pressed: Option<u64>,
    /// The ticks it has stood still for.
    still: u32,
    /// The digits the face last showed it.
    digits: [Option<u8>; DIGIT_SLOT_COUNT],
    /// Its velocity after the next step were nothing to meet it, while its
    /// body is the spaceling's.
    expected: Option<Vec2>,
    /// The hardest blow it has taken: the change in its velocity it least
    /// expected, in world units a second.
    hardest: f32,
    /// The age Falling's bars began to come down at, while they do.
    bars_since: Option<u64>,
    /// The age it next looks at the bars at while it runs from them.
    looked: u64,
    /// Dead, where across the floor its remains turn to dirt, until the run
    /// takes them into the soil, and the age they began to.
    burial: Option<f32>,
    crumbling: Option<u64>,
    /// Why its beam came, and where its feet were when it did.
    leaving: Option<(Departure, Vec2)>,
    /// The smoke its jetpack left behind it, by the age it was left at.
    pub puffs: Vec<Puff>,
    flights: u32,
    flags: u32,
    knockdowns: u32,
    dodges: u32,
    trip: Option<scavenging::Trip>,
    pub workshop: Option<workshop::Workshop>,
    pub(crate) launch_prep: Option<launch::LaunchPrep>,
    pub launch: Option<launch::PadLaunch>,
    pub(crate) heavy_launch: Option<launch::HeavyPadLaunch>,
    /// Continuous quiet ticks spent inside a completed home before the
    /// spaceling begins milling propellant for a rocket launch.
    home_quiet_ticks: u64,
    /// Continuous quiet ticks after the Tier-1 beacon rocket departed before
    /// an orbital recovery pod descends for Stage-2 crewed escape.
    beacon_quiet_ticks: u64,
    /// Continuous quiet ticks spent on a Clock with an intact standing
    /// `HeavyMonument` before calling in an orbital resupply pod to
    /// recommission the existing spaceport.
    monument_quiet_ticks: u64,
    /// True while a recovery or spaceport-resupply drop is pending or
    /// descending, holding `Departure::TimeUp` cleanly.
    recovery_pending: bool,
    /// Last fastened step and the block used to secure it. Keep the
    /// search mark separately from the shelters we can still land on.
    fastened: Option<(scavenging::StepMark, BodyId)>,
}

impl Stranded {
    /// Takes the place in `world` of the spaceling a fight's hills leave
    /// behind as they begin to withdraw. Its jetpack lifts it off them and
    /// onto the nearest digit block it can stand on top of. With none, it
    /// hovers over them.
    pub fn new(
        world: &mut PhysicsWorld,
        layout: Layout,
        strand: Strand,
        fight_id: u64,
        around: Surroundings<'_>,
    ) -> Self {
        let spec = spec(strand.scale);
        let BodyMotion {
            position, angle, ..
        } = strand.motion;
        let feet = position - Vec2::Y.rotate_radians(angle) * spec.half_height();
        let mut spaceling = SpacelingAssembly::insert(world, body().entity, position, angle, spec)
            .expect("the room kept for a stranded spaceling");
        assert!(spaceling.equip_jetpack(strand.energy));
        assert!(world.set_velocity(
            spaceling.body(),
            strand.motion.linear_velocity,
            strand.motion.angular_velocity,
            true
        ));
        let mut stranded = Self {
            layout,
            scale: strand.scale,
            fall: strand.fall,
            slot: strand.slot,
            fight_id,
            home: true,
            rng: StdRng::seed_from_u64(strand.seed ^ 0x5354_5241_4e44_4544),
            age: 0,
            phase: Phase::Standing,
            since: 0,
            spaceling,
            control: SpacelingControl::default(),
            swim: swimming::Swim::default(),
            shelter: shelter::Shelter::default(),
            feet,
            angle,
            facing: strand.facing,
            place: Place::Floor(feet),
            flight: None,
            perch: None,
            until: 0,
            look: 0,
            walks: 0,
            headway: (0, feet.x),
            wary: 0,
            pressed: None,
            still: 0,
            digits: around.digits,
            expected: None,
            hardest: 0.0,
            bars_since: None,
            looked: 0,
            burial: None,
            crumbling: None,
            leaving: None,
            puffs: Vec::new(),
            flights: 0,
            flags: 0,
            knockdowns: 0,
            dodges: 0,
            trip: None,
            workshop: strand
                .pod
                .and_then(|pod| pod::release_thruster(world, pod, strand.scale))
                .map(|jet| workshop::Workshop::new(jet, world)),
            launch_prep: None,
            launch: None,
            heavy_launch: None,
            home_quiet_ticks: 0,
            beacon_quiet_ticks: 0,
            monument_quiet_ticks: 0,
            recovery_pending: false,
            fastened: None,
        };
        let nearest = blocks(layout, around.surfaces)
            .into_iter()
            .filter(|block| {
                !block.covered
                    && stranded.reachable(world, block.feet)
                    && stranded.clear_perch(world, block)
            })
            .min_by(|a, b| {
                a.feet
                    .distance_to(feet)
                    .total_cmp(&b.feet.distance_to(feet))
            });
        match nearest {
            Some(block) => stranded.fly(Place::Block(block)),
            None => stranded.hover(world),
        }
        stranded
    }

    /// Start a stranded spaceling directly on an elevated timber launch
    /// trestle with its canonical `Launcher` ready to work.
    pub(crate) fn new_at_launch(
        world: &mut PhysicsWorld,
        layout: Layout,
        strand: Strand,
        fight_id: u64,
        around: Surroundings<'_>,
        pad: launch::PadLaunch,
    ) -> Self {
        let spec = spec(strand.scale);
        let BodyMotion {
            position, angle, ..
        } = strand.motion;
        let feet = position - Vec2::Y.rotate_radians(angle) * spec.half_height();
        let mut spaceling = SpacelingAssembly::insert(world, body().entity, position, angle, spec)
            .expect("the room kept for a stranded spaceling");
        assert!(spaceling.equip_jetpack(strand.energy));
        Self {
            layout,
            scale: strand.scale,
            fall: strand.fall,
            slot: strand.slot,
            fight_id,
            home: false,
            rng: StdRng::seed_from_u64(strand.seed ^ 0x5354_5241_4e44_4544),
            age: 0,
            phase: Phase::Standing,
            since: 0,
            spaceling,
            control: SpacelingControl::default(),
            swim: swimming::Swim::default(),
            shelter: shelter::Shelter::default(),
            feet,
            angle,
            facing: strand.facing,
            place: Place::Floor(feet),
            flight: None,
            perch: None,
            until: 0,
            look: 0,
            walks: 0,
            headway: (0, feet.x),
            wary: 0,
            pressed: None,
            still: 0,
            digits: around.digits,
            expected: None,
            hardest: 0.0,
            bars_since: None,
            looked: 0,
            burial: None,
            crumbling: None,
            leaving: None,
            puffs: Vec::new(),
            flights: 0,
            flags: 0,
            knockdowns: 0,
            dodges: 0,
            trip: None,
            workshop: None,
            launch_prep: None,
            launch: Some(pad),
            heavy_launch: None,
            home_quiet_ticks: 0,
            beacon_quiet_ticks: 0,
            monument_quiet_ticks: 0,
            recovery_pending: false,
            fastened: None,
        }
    }

    /// Start a stranded spaceling directly on an elevated Tier-2 heavy timber
    /// launch complex with canonical `CrewLauncher` ready to assemble, fuel,
    /// harness, launch, stage, and climb out the top of the Clock.
    pub(crate) fn new_at_crewed_launch(
        world: &mut PhysicsWorld,
        layout: Layout,
        strand: Strand,
        fight_id: u64,
        around: Surroundings<'_>,
        heavy: launch::HeavyPadLaunch,
    ) -> Self {
        let spec = spec(strand.scale);
        let BodyMotion {
            position, angle, ..
        } = strand.motion;
        let feet = position - Vec2::Y.rotate_radians(angle) * spec.half_height();
        let mut spaceling = SpacelingAssembly::insert(world, body().entity, position, angle, spec)
            .expect("the room kept for a stranded spaceling");
        assert!(spaceling.equip_jetpack(strand.energy));
        Self {
            layout,
            scale: strand.scale,
            fall: strand.fall,
            slot: strand.slot,
            fight_id,
            home: false,
            rng: StdRng::seed_from_u64(strand.seed ^ 0x5354_5241_4e44_4544),
            age: 0,
            phase: Phase::Standing,
            since: 0,
            spaceling,
            control: SpacelingControl::default(),
            swim: swimming::Swim::default(),
            shelter: shelter::Shelter::default(),
            feet,
            angle,
            facing: strand.facing,
            place: Place::Floor(feet),
            flight: None,
            perch: None,
            until: 0,
            look: 0,
            walks: 0,
            headway: (0, feet.x),
            wary: 0,
            pressed: None,
            still: 0,
            digits: around.digits,
            expected: None,
            hardest: 0.0,
            bars_since: None,
            looked: 0,
            burial: None,
            crumbling: None,
            leaving: None,
            puffs: Vec::new(),
            flights: 0,
            flags: 0,
            knockdowns: 0,
            dodges: 0,
            trip: None,
            workshop: None,
            launch_prep: None,
            launch: None,
            heavy_launch: Some(heavy),
            home_quiet_ticks: 0,
            beacon_quiet_ticks: 0,
            monument_quiet_ticks: 0,
            recovery_pending: false,
            fastened: None,
        }
    }

    /// Drop any load before leaving a job to seek safety.
    fn abandon_work(&mut self, world: &mut PhysicsWorld) {
        self.abandon_wood(world);
        self.interrupt_workshop(world);
        self.pause_launch_prep(world);
        self.pause_launch(world);
        self.pause_heavy_launch(world);
    }

    fn enter(&mut self, phase: Phase) {
        self.phase = phase;
        self.since = self.age;
        self.still = 0;
        self.control = SpacelingControl::default();
    }

    /// Its body, where it is drawn: its middle, and its angle.
    pub fn motion(&self) -> BodyMotion {
        BodyMotion {
            position: self.middle(self.feet, self.angle),
            angle: self.angle,
            linear_velocity: Vec2::ZERO,
            angular_velocity: 0.0,
        }
    }

    pub(crate) fn swimmer_hull(&self) -> Option<(Vec2, f32)> {
        (self.phase == Phase::Swimming)
            .then(|| (self.motion().position, spec(self.scale).half_height()))
    }

    pub(crate) fn is_alive(&self) -> bool {
        self.phase != Phase::Dead
    }

    fn middle(&self, feet: Vec2, angle: f32) -> Vec2 {
        feet + Vec2::Y.rotate_radians(angle) * spec(self.scale).half_height()
    }

    /// How far its beam has lifted it `ticks` into it, from not at all, while
    /// the beam comes down on it, to out.
    fn lifted(ticks: u64) -> f32 {
        (ticks.saturating_sub(BEAM_DESCENT_TICKS) as f32 / (BEAM_TICKS - BEAM_DESCENT_TICKS) as f32)
            .min(1.0)
    }

    /// How far it has faded from view in its beam, or as its remains turn
    /// to dirt, from not at all to gone.
    pub fn fade(&self) -> f32 {
        match (self.leaving, self.crumbling) {
            (Some(_), _) => Self::lifted(self.age - self.since),
            (None, Some(since)) => ((self.age - since) as f32 / CRUMBLE_TICKS as f32).min(1.0),
            (None, None) => 0.0,
        }
    }

    /// Its beam: where its feet were when it came, and how far down from the
    /// top of the view it has come, from not at all to all the way.
    pub fn beam(&self) -> Option<(Vec2, f32)> {
        let (_, from) = self.leaving?;
        let descent = (self.age - self.since) as f32 / BEAM_DESCENT_TICKS as f32;
        Some((from, descent.min(1.0)))
    }

    /// Where the foot of the flag it plants on `block` stands.
    fn flag_foot(&self, block: Block) -> Vec2 {
        block.feet + Vec2::X * (self.facing * FLAG_OFFSET * self.layout.pitch)
    }

    /// The flag it is planting, while it is: where its foot stands, and how
    /// far up it is, from down to planted.
    pub fn planting(&self) -> Option<(Vec2, f32)> {
        match (self.phase, self.place) {
            (Phase::Planting, Place::Block(block)) => Some((
                self.flag_foot(block),
                ((self.age - self.since) as f32 / PLANT_TICKS as f32).min(1.0),
            )),
            _ => None,
        }
    }

    /// Its beam comes for it, `why`.
    fn leave(&mut self, world: &mut PhysicsWorld, why: Departure) {
        self.abandon_work(world);
        let body = self.spaceling.body();
        assert!(
            world.set_body_kind(body, BodyKind::KinematicPosition, true)
                && world.set_collision_groups(self.spaceling.collider(), CollisionGroups::NONE),
            "a stranded spaceling's body"
        );
        self.flight = None;
        self.leaving = Some((why, self.feet));
        self.enter(Phase::BeamedUp);
    }

    fn watch_block(&mut self) {
        self.until = self.age + self.rng.random_range(BLOCK_STAY);
        self.enter(Phase::Standing);
        self.notice_fall();
    }

    /// What it does where it has come to stand: out of the rain there, it
    /// shelters. On a digit with no flag standing, it plants one. Otherwise
    /// it stands a while, and on the floor it has some walks ahead of it. In
    /// the air it hovers.
    fn settle(&mut self, raining: bool, flagged: bool) {
        self.look = self.age + self.rng.random_range(LOOK);
        match self.place {
            Place::Block(block) if raining && block.covered => self.enter(Phase::Sheltering),
            Place::Block(block) if !raining && !flagged && !block.covered => {
                self.enter(Phase::Planting);
            }
            Place::Block(_) => self.watch_block(),
            Place::Floor(_) => {
                self.walks = self.rng.random_range(WALKS);
                self.until = self.age + self.rng.random_range(FLOOR_PAUSE);
                self.enter(Phase::Standing);
            }
            Place::Water(_) => unreachable!("a jetpack landing needs dry ground"),
            Place::Air(_) => self.enter(Phase::Hovering),
        }
    }

    /// The ground under `x` for its feet, where the floor is: none where
    /// nothing holds it up there.
    fn ground(&self, world: &PhysicsWorld, around: Surroundings<'_>, x: f32) -> Option<Vec2> {
        let above = GROUND_ABOVE * self.scale;
        let hit = world.cast_ray(
            Vec2::new(x, self.layout.floor_y + above),
            Vec2::new(0.0, -1.0),
            RayCastOptions {
                max_distance: above + GROUND_BELOW * self.scale,
                exclude_entity: Some(self.spaceling.body().entity),
                ..Default::default()
            },
        )?;
        // A branch or loose fragment can roll away before arrival.
        // The arena's slabs and moving panels are actual footholds.
        (around.floor_surface(hit.collider) && hit.distance > 1e-3 * self.scale)
            .then_some(hit.point)
    }

    fn pause_on_floor(&mut self) {
        self.place = Place::Floor(self.feet);
        self.until = self.age + self.rng.random_range(FLOOR_PAUSE);
        self.look = self.age + self.rng.random_range(LOOK);
        self.enter(Phase::Standing);
    }

    /// How far across the floor it may stand: inside the frame's sides.
    fn floor_span(&self) -> [f32; 2] {
        let inset = self.layout.frame_width + FLOOR_MARGIN * self.scale;
        [
            self.layout.bounds_min.x + inset,
            self.layout.bounds_max.x - inset,
        ]
    }

    /// While it rains, seek a low roof, favoring proven shelter within
    /// a short detour. Otherwise one of the nearest blocks it can stand on top
    /// of, other than its own, or the floor some of the time, where it lies
    /// closed and dry. It keeps clear of the `birds`. With nowhere new, it
    /// stays where it stands if that still holds, and with nowhere at all,
    /// there is none: not the air it hovers in.
    fn choose(
        &mut self,
        world: &PhysicsWorld,
        blocks: &[Block],
        around: Surroundings<'_>,
    ) -> Option<Place> {
        let can_wait = self.holds(blocks, around)
            && !around.raining()
            && !around.near_crow(self.feet, self.layout.pitch)
            && !self.off_place();
        let clear = |pilot: &Self, at: Vec2| {
            !around.near_crow(at, pilot.layout.pitch)
                && !around.wet(at)
                && pilot.reachable(world, at)
                && (!can_wait || pilot.clear_crossing(world, at))
        };
        let from = self.feet;
        let nearer = |a: &Block, b: &Block| {
            a.feet
                .distance_to(from)
                .total_cmp(&b.feet.distance_to(from))
        };
        let own = self.place.block().map(|block| block.surface);
        let blocks: &[Block] = if around.bars_falling() { &[] } else { blocks };
        if around.raining()
            && let Some(cover) = self.rain_cover(world, blocks, around)
        {
            return Some(Place::Block(cover));
        }
        let mut tops: Vec<Block> = blocks
            .iter()
            .copied()
            .filter(|block| {
                !block.covered
                    && Some(block.surface) != own
                    && clear(self, block.feet)
                    && self.clear_perch(world, block)
            })
            .collect();
        tops.sort_by(nearer);
        tops.truncate(NEAR_BLOCKS);
        let on_floor = matches!(self.place, Place::Floor(_));
        // On taller faces a covered ledge can be the only way back up
        // from the floor. Rest there, then look for an exposed top again.
        if on_floor
            && tops.is_empty()
            && let Some(ledge) = blocks
                .iter()
                .filter(|b| b.covered && clear(self, b.feet) && self.clear_perch(world, b))
                .min_by(|a, b| nearer(a, b))
        {
            return Some(Place::Block(*ledge));
        }
        // A long climb back from the floor can leave the step floating
        // before we arrive. Keep exploring the tops when we have a choice.
        let stay_high = can_wait
            && !on_floor
            && around.quiet_floor()
            && !tops.is_empty()
            && self.has_floating_risk(world, blocks, around);
        let down = if (around.floor
            || around.drain.is_some()
            || self.needs_panel(blocks, around)
            || around.event == Some(ClockEventKind::Meltdown))
            && !around.raining()
            && !on_floor
            && !stay_high
        {
            let [left, right] = self.bank(around);
            let x = if around.bars_falling() {
                // Head for the outside of this bank, past the digits.
                if from.x < 0. { left } else { right }
            } else {
                let drift = self.rng.random_range(-FLOOR_DRIFT..=FLOOR_DRIFT) * self.scale;
                (from.x + drift).clamp(left, right)
            };
            self.ground(world, around, x).filter(|spot| {
                // The flight check ignores the takeoff perch. It will
                // still be there beneath a step, so leave room to pass.
                let pitch = self.layout.pitch;
                clear(self, *spot)
                    && !self.perch.is_some_and(|b| {
                        (spot.x - b.feet.x).abs() < CELL_HALF * pitch + self.spaceling.spec().radius
                            && b.holds_wood(world, around.grove, pitch)
                    })
            })
        } else {
            None
        };
        if let Some(spot) = down
            && (tops.is_empty() || self.rng.random_bool(FLOOR_SHARE))
        {
            return Some(Place::Floor(spot));
        }
        if !tops.is_empty() {
            return Some(Place::Block(tops[self.rng.random_range(0..tops.len())]));
        }
        self.holds(blocks, around).then_some(self.place)
    }

    /// Whether the place it stands on or is going to still holds: its block
    /// at rest in the face, which no block is while Falling's bars come
    /// down, or the floor.
    fn holds(&self, blocks: &[Block], around: Surroundings<'_>) -> bool {
        match self.place {
            Place::Block(own) => {
                !around.bars_falling() && blocks.iter().any(|block| block.surface == own.surface)
            }
            Place::Floor(spot) => {
                self.floor_holds(around, spot.x) || self.needs_panel(blocks, around)
            }
            Place::Water(_) | Place::Air(_) => false,
        }
    }

    /// Prefer a digit to weathering a storm on a moving panel. In a tall
    /// room even a full charge can leave every digit beyond the suit.
    fn needs_panel(&self, blocks: &[Block], around: Surroundings<'_>) -> bool {
        around.snow_panels
            && blocks
                .iter()
                .all(|b| self.departure_energy(b.feet - self.feet) > 1.)
    }

    /// The closed floor, Meltdown's moving panels or either drain bank.
    fn floor_holds(&self, around: Surroundings<'_>, x: f32) -> bool {
        around.floor
            || around.event == Some(ClockEventKind::Meltdown)
            || around
                .drain
                .is_some_and(|lip| x.abs() >= lip + spec(self.scale).radius)
    }

    /// The stretch of the floor it can run along: inside the frame's sides,
    /// and while the drain is open, its own bank.
    fn bank(&self, around: Surroundings<'_>) -> [f32; 2] {
        let [left, right] = self.floor_span();
        match around.drain {
            Some(lip) => {
                let lip = lip + spec(self.scale).radius;
                if self.feet.x < 0.0 {
                    [left, -lip]
                } else {
                    [lip, right]
                }
            }
            None => [left, right],
        }
    }

    /// Flies to the place it next chooses, stays where it stands if that is
    /// the place, or hovers with nowhere to go.
    fn move_on(&mut self, world: &mut PhysicsWorld, blocks: &[Block], around: Surroundings<'_>) {
        match self.choose(world, blocks, around) {
            Some(place) if place == self.place => {
                // Even the lowest lit ledge can be beyond a full charge
                // in portrait. Keep exploring the floor in that case.
                if matches!(place, Place::Floor(_)) && around.floor {
                    self.walks = self.rng.random_range(WALKS);
                }
                self.until = self.age + self.rng.random_range(BLOCK_STAY);
            }
            Some(place) => self.fly(place),
            None => self.hover(world),
        }
    }

    /// Whether the event under way leaves it no digit to stand on: one that
    /// takes the digits apart or away, or the next fight.
    /// Falling's bars it can meet are no reason to go, and it stays to dodge
    /// them.
    fn evicted(&self, around: Surroundings<'_>) -> bool {
        match around.event {
            Some(ClockEventKind::Tanks) => !self.home,
            Some(ClockEventKind::Falling) => !around.falling,
            Some(kind) => matches!(
                kind,
                ClockEventKind::Explosion | ClockEventKind::Coins | ClockEventKind::Marquee
            ),
            None => false,
        }
    }

    /// Whether something has knocked it off the block it stands on, or down
    /// through the floor's open drain, even while it is down.
    fn off_place(&self) -> bool {
        let pitch = self.layout.pitch;
        match (self.phase, self.place) {
            (Phase::Flying | Phase::BeamedUp | Phase::Dead, _)
            | (_, Place::Water(_) | Place::Air(_)) => false,
            // The top of a fallen bar is temporary. Stepping off it
            // onto the closed floor is not a fall through the drain.
            (_, Place::Floor(spot)) => {
                self.feet.y < spot.y.min(self.layout.floor_y) - BELOW_BLOCK * pitch
            }
            (Phase::GettingUp, _) => false,
            (_, Place::Block(block)) => {
                (self.feet.x - block.feet.x).abs() > OFF_BLOCK * pitch
                    || self.feet.y < block.feet.y - BELOW_BLOCK * pitch
            }
        }
    }

    /// Goes by what is around it now, whether or not time has moved: its
    /// beam comes when an event that leaves it no digit begins, and once it
    /// has stayed as long as it may and the time changes. It takes off for
    /// another place when the one it stands on or is going to no longer
    /// holds, when a crow comes too near it, when it rains with cover to be
    /// had, and when it has been knocked off its block, back onto which it
    /// flies, or down the floor's open drain. With no place to go to it
    /// hovers, and from the air it takes the first place there is. As
    /// Falling's bars begin to come down, it stops where it walks to look
    /// up, and once they have gone it stands a while. Dead, it goes by
    /// nothing.
    fn react(&mut self, world: &mut PhysicsWorld, around: Surroundings<'_>) {
        if self.leaving.is_some()
            || self.phase == Phase::Dead
            || self
                .heavy_launch
                .as_ref()
                .is_some_and(|heavy| heavy.flight.is_some())
        {
            return;
        }
        let step_back = self.interrupt_work(world, around);
        if around.event != Some(ClockEventKind::Tanks) {
            self.home = false;
        }
        let previous = std::mem::replace(&mut self.digits, around.digits);
        let changed = previous != around.digits;
        if previous.last() != around.digits.last()
            && let Some(shop) = &mut self.workshop
        {
            shop.last_minute = Some(self.age);
        }
        if changed {
            for (slot, digit) in previous.iter().enumerate() {
                if *digit != around.digits[slot] {
                    self.shelter.forget_digit(slot);
                }
            }
        }
        self.forget_washed_pair(around);
        if changed {
            self.notice_fall();
        }
        if self.evicted(around) {
            return self.leave(world, Departure::Event);
        }
        if !self.committed_to_spaceflight()
            && ((self.age >= STAY_TICKS && changed) || self.age >= STAY_TICKS + GRACE_TICKS)
        {
            return self.leave(world, Departure::TimeUp);
        }
        if around.bars_falling() != self.bars_since.is_some() {
            self.bars_since = around.bars_falling().then_some(self.age);
            if matches!(self.phase, Phase::Walking | Phase::Dodging) {
                self.place = Place::Floor(self.feet);
                self.until = self.age + self.rng.random_range(FLOOR_PAUSE);
                self.enter(Phase::Standing);
            }
        }
        let blocks = blocks(self.layout, around.surfaces);
        if self.lost_step_site(world, &blocks) {
            self.abandon_work(world);
        }
        // Give it the launch press on the last step of a vanishing
        // ledge, even if the face was published twice between steps.
        // A pilot already waiting for charge loses that support.
        if self.age > self.since
            && self.flight.is_some_and(|flight| !flight.launched)
            && self.perch.is_some_and(|old| {
                around.bars_falling() || !blocks.iter().any(|block| block.surface == old.surface)
            })
        {
            self.remove_perch(world);
        }
        let drier = if self.can_shelter_under_canopy(world) {
            None
        } else {
            self.better_shelter(world, &blocks, around)
        };
        if self.swim(world, around, &blocks) {
            return;
        }
        let held = self.holds(&blocks, around) || self.can_land_for_charge(world, &blocks, around);
        if self.phase == Phase::GettingUp {
            // It cannot launch while down. Let it fall with the loss
            // of its block and get up wherever it comes to rest.
            if !held && self.place.block().is_some() {
                self.remove_perch(world);
                self.place = Place::Floor(self.feet);
            }
            return;
        }
        // A crow too near where it stands, or where it is going.
        let pitch = self.layout.pitch;
        let near = |at: Vec2| around.near_crow(at, pitch);
        let crowded = self.age >= self.wary && (near(self.place.feet()) || near(self.feet));
        // Under a roof the pilot checks the real joints, eave and water
        // level. Walk out of the doorway before lighting the pack.
        if self
            .workshop
            .as_ref()
            .is_some_and(|shop| shop.manages_exit(self, world, around))
        {
            if crowded && let Some(shop) = &mut self.workshop {
                shop.evacuate();
            }
            return;
        }
        // Under an intact Field Foundry blast canopy on the elevated trestle,
        // ride out Rain or Falling bars right on the dry hearth unless a crow
        // forces evacuation or a broken anchor invalidates the roof.
        if !crowded
            && (around.raining() || around.bars_falling())
            && self.can_shelter_under_canopy(world)
        {
            return;
        }
        // Postpone the pickup. The dry log can still give the pilot
        // a place to recharge before the climb to cover.
        if !crowded && around.raining() && self.landing_on_log(world, around) {
            return;
        }
        // An exposed pilot in rain tries its own step first. If the wood
        // moves during a return, choose again even if the digit still holds.
        let covered = self.place.block().is_some_and(|block| block.covered)
            || self.under_foundry_canopy(world)
            || self.can_shelter_under_canopy(world);
        let returning = self.flight.is_some_and(|f| f.step.is_some());
        if !crowded
            && (returning || step_back || (around.raining() && !covered))
            && self.return_to_step(world, &blocks, around)
        {
            return;
        }
        let exposed = around.raining()
            && !covered
            && blocks
                .iter()
                .any(|b| self.accessible_cover(world, b, around));
        // A change can both dislodge the pilot and restore the roof.
        // Check for a useful destination before picking a random one.
        if !crowded && self.revisit_step(world, around, &blocks) {
            return;
        }
        if held && !crowded && !exposed && !returning {
            if around.snow_panels && self.phase == Phase::Walking {
                self.pause_on_floor();
            } else if self.off_place() {
                self.fly(self.place);
            } else if let Some(refuge) = drier {
                self.shelter.moved = true;
                match refuge {
                    shelter::Refuge::Roof(block) => self.fly(Place::Block(block)),
                    shelter::Refuge::Step(site, wood, top) => self.fly_to_step(site, wood, top),
                }
            } else if self.phase == Phase::Sheltering
                && self.still == STAND_TICKS
                && around.rain_step.is_some()
                && !self.shelter.moved
                && let Some(trip) = self.trip
            {
                self.return_from_build(world, around, trip);
            }
            return;
        }
        // A diversion interrupts the job. Release a real grip before
        // attempting a solo takeoff, even for a crow between events.
        self.abandon_work(world);
        self.wary = self.age + WARY_TICKS;
        match self.choose(world, &blocks, around) {
            Some(place) if place == self.place => {
                if returning {
                    self.land_on_ledge();
                } else if self.off_place() {
                    self.fly(place);
                }
            }
            Some(place) => {
                self.fly(place);
            }
            None => {
                if let Some(block) = self.replacement_below(world, &blocks, around) {
                    self.place = Place::Block(block);
                    self.land_on_ledge();
                } else {
                    self.hover(world);
                }
            }
        }
    }

    /// Its part of the tick before the arena's step: its perch goes under
    /// the block it stands on or is going to, and its body takes what its
    /// jetpack, its beam or its own legs do next.
    pub fn drive(&mut self, world: &mut PhysicsWorld, around: Surroundings<'_>) {
        let body = self.spaceling.body();
        self.run_engine(world, around);
        self.run_launch_engine(world, around);
        self.run_heavy_launch_engine(world, around);
        if let Some((_, from)) = self.leaving {
            self.bring_perch(world);
            let feet =
                from + Vec2::Y * (BEAM_RISE * self.scale * Self::lifted(self.age + 1 - self.since));
            world.set_next_kinematic_pose(body, self.middle(feet, self.angle), self.angle);
            return;
        }

        debug_assert_eq!(-world.gravity().y, self.fall);
        if self.phase != Phase::Dead {
            self.steer(world);
            self.spaceling
                .apply_control(world, self.control, world.gravity(), DT);
        }
        // Keep the takeoff support through the actual launch press. The next
        // step needs the destination collider so the boots can land on it.
        self.bring_perch(world);
        if !around.pools.is_empty() {
            self.water_forces(world, around.pools);
        }
        self.expected = world
            .motion(body)
            .map(|motion| motion.linear_velocity + world.gravity() * DT);
    }

    fn remove_perch(&mut self, world: &mut PhysicsWorld) {
        if self.perch.take().is_some() {
            assert!(world.remove_entity(perch()), "a placed perch");
        }
    }

    /// Its perch: a fixed square where the block it stands on or is going to
    /// is drawn, solid for whatever meets it but the birds, which have
    /// perches of their own.
    fn bring_perch(&mut self, world: &mut PhysicsWorld) {
        if self.flight.is_some_and(|f| !f.launched) {
            return;
        }
        let wanted = match (self.leaving, self.phase) {
            (Some(_), _) | (None, Phase::Dead) => None,
            (None, _) => self.place.block(),
        };
        if self.perch == wanted {
            return;
        }
        self.remove_perch(world);
        if let Some(block) = wanted {
            block.insert(world, self.layout.pitch, perch());
            self.perch = Some(block);
        }
    }

    /// True while the spaceling is actively building, fueling, launching, or
    /// awaiting an orbital recovery/resupply pod so `Departure::TimeUp` never
    /// beams it out mid-countdown. Halted (`Stopped`) builds release the hold.
    pub(crate) fn committed_to_spaceflight(&self) -> bool {
        self.recovery_pending
            || self
                .launch_prep
                .as_ref()
                .is_some_and(|prep| prep.stage != launch::PrepStage::Stopped)
            || self.launch.as_ref().is_some_and(|pad| {
                !pad.departed
                    && pad.launcher.stage()
                        != engine_rapier::spaceling::shelter::launch::LaunchStage::Stopped
            })
            || self
                .heavy_launch
                .as_ref()
                .is_some_and(|heavy| !heavy.is_stopped())
    }

    /// Its tick after the arena's step. It reads its body back, goes by what
    /// is around it, and carries on with what it was doing. `flag` is the
    /// flag that stands, which it plants when none does. Answers how its
    /// stay ended, once it has.
    pub fn step(
        &mut self,
        world: &mut PhysicsWorld,
        around: Surroundings<'_>,
        flag: &mut Option<Flag>,
        monument: Option<&mut launch::HeavyMonument>,
    ) -> Option<Gone> {
        if let Some(shop) = &self.workshop {
            let motor = shop.jet.body();
            // A washed-out mill can lose the motor with the timber.
            // Stop its fall but keep its slot until the pilot leaves.
            // Removing it mid-visit can reorder the remaining contacts
            // and change how an unrelated tread settles on a digit.
            if world
                .body_solid_bounds(motor)
                .is_some_and(|(_, top)| top.y < self.layout.debris_cutoff())
                && world.joints_on(motor).next().is_none()
            {
                world.set_body_enabled(motor, false);
            } else {
                world.clear_body_forces(motor);
            }
        }
        if let Some(prep) = &self.launch_prep
            && world.contains_body(prep.jet.body())
        {
            world.clear_body_forces(prep.jet.body());
        }
        if let Some(pad) = &mut self.launch {
            pad.post_step(world, self.layout, &mut self.puffs, self.age + 1);
        }
        let escaped = self.heavy_launch.as_mut().is_some_and(|heavy| {
            heavy.post_step(
                &mut self.spaceling,
                world,
                self.layout,
                &mut self.puffs,
                self.age + 1,
            )
        });
        self.age += 1;
        let age = self.age;
        self.puffs.retain(|puff| age - puff.tick < PUFF_TICKS);
        if escaped {
            return Some(Gone::EscapedByRocket);
        }
        let ticks = self.age - self.since;
        if let Some((why, from)) = self.leaving {
            self.feet = from + Vec2::Y * (BEAM_RISE * self.scale * Self::lifted(ticks));
            return (ticks >= BEAM_TICKS).then_some(Gone::Left(why));
        }
        world.clear_body_forces(self.spaceling.body());
        let snapshot = self
            .spaceling
            .snapshot(world)
            .expect("a stranded spaceling's body");
        self.angle = snapshot.motion.angle;
        self.feet = snapshot.motion.position
            - Vec2::Y.rotate_radians(self.angle) * spec(self.scale).half_height();
        let blow = self.expected.take().map_or(0.0, |expected| {
            (snapshot.motion.linear_velocity - expected).length()
        });
        self.hardest = self.hardest.max(blow);
        let beyond = LOST * self.scale;
        let out = self.feet.y < self.layout.floor_y - beyond
            || self.feet.x.abs() > self.layout.bounds_max.x + beyond;
        if self.phase == Phase::Dead {
            return self.lie(around, snapshot, out);
        }
        if out {
            return Some(Gone::Lost);
        }
        if blow
            >= LETHAL * self.layout.room_pace() * spec(self.scale).balance.knockdown_velocity_change
        {
            // Limp, it takes the friction a body comes to rest by,
            // for its grip was its controller's.
            self.abandon_work(world);
            self.spaceling.go_limp(world);
            self.flight = None;
            self.enter(Phase::Dead);
            return None;
        }
        if self.jet().is_some() && ticks.is_multiple_of(JET_TRAIL_TICKS) {
            self.smoke();
        }
        self.breathe(around);
        // Following the panel down on foot is not a fall through the
        // drain. Keep the last real foothold in case contact is lost.
        if around.snow_panels
            && self.phase == Phase::Standing
            && matches!(self.place, Place::Floor(_))
            && snapshot
                .support
                .is_some_and(|s| around.floor_surface(s.collider))
        {
            self.place = Place::Floor(self.feet);
        }
        self.track_load(world);
        self.track_engine(world);
        let flying = self.flight.is_some();
        self.check_flight(world, snapshot, around, flag.is_some());
        if let Some(rain) = around.rain_step {
            self.observe_shelter(world, snapshot, rain);
        }
        self.react(world, around);
        if !flying
            && !matches!(
                self.phase,
                Phase::Swimming | Phase::Flying | Phase::Hovering | Phase::BeamedUp
            )
        {
            self.act(world, around, snapshot, flag, monument);
        } else if let Some(monument) = monument {
            monument.reset_repair();
            monument.reset_salvage();
        }
        // The last stride of an unsuccessful search can itself bring
        // the missing piece into view.
        self.watch_for_step(world, around);
        None
    }

    /// True while the pilot stands directly beneath its own anchored overhead
    /// Field Foundry blast canopy.
    pub(crate) fn under_foundry_canopy(&self, world: &PhysicsWorld) -> bool {
        self.heavy_launch
            .as_ref()
            .is_some_and(|heavy| heavy.canopy_covers(world, self.feet))
    }

    /// True while the pilot is at its heavy launch complex and an intact
    /// overhead blast canopy is available right on the hearth to shelter under.
    fn can_shelter_under_canopy(&self, world: &PhysicsWorld) -> bool {
        self.heavy_launch.as_ref().is_some_and(|heavy| {
            heavy.flight.is_none()
                && heavy.canopy_intact(world)
                && (heavy.near_complex(self.feet)
                    || self
                        .spaceling
                        .snapshot(world)
                        .is_some_and(|suit| heavy.on_complex(suit)))
        })
    }

    /// Its jetpack leaves a puff of smoke behind it.
    fn smoke(&mut self) {
        let nozzle = Vec2::new(-self.facing * 0.33, -0.9) * (survivor::SUIT_SCALE * self.scale);
        self.puffs.push(Puff {
            point: self.middle(self.feet, self.angle) + nozzle.rotate_radians(self.angle),
            tick: self.age,
        });
    }

    /// Goes by what is around it between ticks, as when the time or the
    /// format changes while the clock is paused, without moving or aging.
    pub fn synchronize(&mut self, world: &mut PhysicsWorld, around: Surroundings<'_>) {
        self.react(world, around);
    }

    /// Carries on with what it was doing on its feet, or gets back onto
    /// them, and settles what its body is told at the next step.
    fn act(
        &mut self,
        world: &mut PhysicsWorld,
        around: Surroundings<'_>,
        snapshot: SpacelingSnapshot,
        flag: &mut Option<Flag>,
        monument: Option<&mut launch::HeavyMonument>,
    ) {
        let scale = self.scale;
        let ticks = self.age - self.since;
        let raining = around.raining();
        let standing = snapshot.balance == SpacelingBalance::Balanced
            && snapshot.grounded()
            && !snapshot.needs_get_up()
            && snapshot.relative_speed.abs() < REST_SPEED * scale
            && snapshot.motion.angular_velocity.abs() < REST_SPIN;
        self.still = if standing { self.still + 1 } else { 0 };
        self.control = SpacelingControl::default();
        let midair_salvage_carry = monument
            .as_deref()
            .is_some_and(|m| m.salvage.carry.is_some_and(|c| c.launched()) && !snapshot.grounded());
        if self.phase != Phase::GettingUp && snapshot.needs_get_up() && !midair_salvage_carry {
            self.abandon_work(world);
            if let Some(monument) = monument {
                monument.reset_repair();
                monument.reset_salvage();
            }
            self.knockdowns += 1;
            self.pressed = None;
            return self.enter(Phase::GettingUp);
        }
        if self.bars_since.is_some()
            && matches!(self.place, Place::Floor(_))
            && matches!(self.phase, Phase::Standing | Phase::Dodging)
            && !self.under_foundry_canopy(world)
        {
            return self.dodge(world, around);
        }
        self.try_start_launch_prep(world, snapshot, around);
        if self.tend_heavy_launch(world, snapshot, around) {
            return;
        }
        if let Some(monument) = monument
            && (self.tend_monument_repair(world, snapshot, around, monument)
                || self.tend_monument_salvage(world, snapshot, around, monument))
        {
            return;
        }
        if self.tend_launch(world, snapshot, around)
            || self.tend_launch_prep(world, snapshot, around)
            || self.tend_workshop(world, snapshot, around)
            || self.tend_wood(world, snapshot, around)
        {
            return;
        }
        match self.phase {
            Phase::GettingUp => {
                let walker = spec(scale);
                if self.still >= STAND_TICKS {
                    // On its feet again where it fell: its place, if it is
                    // the floor, and otherwise it flies back to it.
                    if let Place::Floor(_) = self.place {
                        self.place = Place::Floor(self.feet);
                    }
                    self.until = self.age + self.rng.random_range(FLOOR_PAUSE);
                    self.enter(Phase::Standing);
                } else if ticks >= GET_UP_TICKS {
                    // Lift requires balance. A trapped pilot needs its beam.
                    self.leave(world, Departure::NoPlace);
                } else {
                    let press = snapshot.needs_get_up()
                        && snapshot.contacts > 0
                        && snapshot.motion.linear_velocity.length() < walker.balance.settle_speed
                        && snapshot.motion.angular_velocity.abs()
                            < walker.balance.settle_angular_speed
                        && self
                            .pressed
                            .is_none_or(|pressed| self.age - pressed >= PRESS_TICKS);
                    if press {
                        self.pressed = Some(self.age);
                    }
                    self.control.jump_held = press;
                }
            }
            Phase::Planting => {
                if let (true, Place::Block(block)) = (ticks >= PLANT_TICKS, self.place) {
                    *flag = Some(Flag {
                        slot: self.slot,
                        scale,
                        surface: block.surface,
                        key: block.key,
                        foot: self.flag_foot(block),
                        facing: self.facing,
                        planted: around.tick,
                    });
                    self.flags += 1;
                    self.watch_block();
                }
            }
            Phase::Sheltering => {
                if raining {
                    if let Some(rain) = around.rain_step
                        && self.change_level(world, snapshot, rain)
                    {
                        return;
                    }
                    self.balance_on_step(world, snapshot);
                } else {
                    self.until = self.age + self.rng.random_range(AFTER_RAIN);
                    self.enter(Phase::Standing);
                }
            }
            Phase::Walking => {
                let to = self.place.feet();
                let gap = to.x - self.feet.x;
                if (self.feet.x - self.headway.1).abs() >= HEADWAY * scale {
                    self.headway = (self.age, self.feet.x);
                }
                let stuck = self.age - self.headway.0 >= STUCK_TICKS;
                if (gap.abs() <= REACH * scale && snapshot.grounded()) || stuck {
                    self.pause_on_floor();
                } else {
                    self.facing = gap.signum();
                    let pace = (gap.abs() / (SLOWING * scale)).clamp(0.5, 1.0);
                    self.control.walk = self.facing * STROLL * pace;
                }
            }
            Phase::Standing => {
                if self.age >= self.look {
                    self.facing = -self.facing;
                    self.look = self.age + self.rng.random_range(LOOK);
                }
                // Look for a second job once during the watch. A
                // block left on the floor is already part of this job.
                let pause = if self.restored_step().is_some() {
                    scavenging::WORK_PAUSE
                } else {
                    *BLOCK_STAY.start()
                };
                let check = self.until.min(self.since + pause);
                if self.age == check && self.consider_spare(world, around) {
                    return;
                }
                // It waits out the rain where it is.
                if self.age < self.until || raining {
                    return;
                }
                if self.seek_wood(world, around) {
                    return;
                }
                match self.place {
                    Place::Floor(_) if self.walks > 0 && around.floor => {
                        self.walks -= 1;
                        let [left, right] = self.floor_span();
                        let way = if self.rng.random_bool(0.5) { 1.0 } else { -1.0 };
                        let length = self.rng.random_range(WALK) * scale;
                        let mut step = way * length;
                        if self.crosses_delivery(world, step) {
                            step = -step;
                        }
                        let x = (self.feet.x + step).clamp(left, right);
                        self.place = Place::Floor(Vec2::new(x, self.feet.y));
                        self.headway = (self.age, self.feet.x);
                        self.enter(Phase::Walking);
                    }
                    _ => {
                        let blocks = blocks(self.layout, around.surfaces);
                        self.move_on(world, &blocks, around);
                    }
                }
            }
            Phase::Flying
            | Phase::Hovering
            | Phase::BeamedUp
            | Phase::Swimming
            | Phase::Dodging
            | Phase::Dead => {}
        }
    }

    /// On the floor as Falling's bars come down: once it has had a moment to
    /// see them, it reckons where their cells will come down through its
    /// height, and runs for the nearest stretch of its bank that none will
    /// come down on before it gets there, looking again as it goes.
    fn dodge(&mut self, world: &PhysicsWorld, around: Surroundings<'_>) {
        let since = self.bars_since.expect("bars coming down");
        if self.age < since + DODGE_REACTION {
            return;
        }
        let reach = REACH * self.scale;
        if self.phase != Phase::Dodging || self.age >= self.looked {
            self.looked = self.age + DODGE_LOOK;
            match self.refuge(world, around) {
                Some(x) if (x - self.feet.x).abs() > reach => {
                    if self.phase != Phase::Dodging {
                        self.dodges += 1;
                        self.enter(Phase::Dodging);
                    }
                    self.place = Place::Floor(Vec2::new(x, self.feet.y));
                }
                _ if self.phase == Phase::Dodging => {
                    self.place = Place::Floor(self.feet);
                    self.enter(Phase::Standing);
                }
                _ => {}
            }
        }
        if self.phase == Phase::Dodging {
            let gap = self.place.feet().x - self.feet.x;
            if gap.abs() <= reach {
                self.place = Place::Floor(self.feet);
                self.enter(Phase::Standing);
            } else {
                self.facing = gap.signum();
                self.control.walk = self.facing;
            }
        }
    }

    /// Where it runs to from Falling's bars: none while none of their cells
    /// will come down through its height where it stands within
    /// `DODGE_AHEAD`. Otherwise the nearest place along its bank, short of
    /// any cell lying on the floor in its way, that none will come down on,
    /// and that it can run to past those coming down between before they
    /// do; failing that, the nearest that none will come down on, and
    /// failing that, the one they come down on last.
    fn refuge(&self, world: &PhysicsWorld, around: Surroundings<'_>) -> Option<f32> {
        let walker = spec(self.scale);
        let (x, floor) = (self.feet.x, self.feet.y);
        let head = floor + 2.0 * walker.half_height();
        let [mut left, mut right] = self.bank(around);
        // Where each cell comes down through its height: the stretch of the
        // floor it sweeps, widened by its reach and the spaceling's, and the
        // seconds before it gets there.
        let mut threats: Vec<(f32, f32, f32)> = Vec::new();
        // The bars fall at the world's pull, as it does, and at the room's
        // pace.
        let fall = -world.gravity().y;
        let pace = self.layout.room_pace();
        let (rest, slide_ahead, ahead) = (BAR_REST * pace, SLIDE_AHEAD / pace, DODGE_AHEAD / pace);
        for (cell, velocity, reach) in bars(world, around.surfaces) {
            let low = cell.y - reach;
            if cell.y + reach < floor {
                continue;
            }
            let wide = reach + walker.radius + DODGE_CLEAR * self.scale;
            if low <= floor + 0.5 * reach && velocity.length() < rest * self.scale {
                // It cannot run through a cell lying on the floor.
                if cell.x + wide < x {
                    left = left.max(cell.x + reach + walker.radius);
                } else if cell.x - wide > x {
                    right = right.min(cell.x - reach - walker.radius);
                }
                continue;
            }
            let down_to = |height: f32| {
                let above = low - height;
                if above <= 0.0 {
                    0.0
                } else {
                    let up = velocity.y;
                    (up + (up * up + 2.0 * fall * above).sqrt()) / fall
                }
            };
            let (start, end) = if low <= head {
                (0.0, slide_ahead)
            } else {
                (down_to(head), down_to(floor))
            };
            if start > ahead {
                continue;
            }
            let (from, to) = (cell.x + velocity.x * start, cell.x + velocity.x * end);
            threats.push((from.min(to) - wide, from.max(to) + wide, start));
        }
        let over = |at: f32| {
            threats
                .iter()
                .filter(move |(lo, hi, _)| *lo <= at && at <= *hi)
        };
        over(x).next()?;
        let speed = DODGE_PACE * walker.walk_speed;
        let gap = 1e-3 * self.scale;
        let mut places = vec![left, right];
        for (lo, hi, _) in &threats {
            places.extend([lo - gap, hi + gap]);
        }
        places.retain(|at| (left..=right).contains(at));
        let clear = |at: &f32| over(*at).next().is_none();
        // Each cell coming down across its way, it must be past first.
        let first = |at: &f32| {
            threats.iter().all(|(lo, hi, start)| {
                let (near, far) = if *at > x { (*lo, *hi) } else { (-*hi, -*lo) };
                let (from, to) = if *at > x { (x, *at) } else { (-x, -*at) };
                far < from || near > to || (far - from) / speed < *start
            })
        };
        let nearest = |a: &&f32, b: &&f32| (**a - x).abs().total_cmp(&(**b - x).abs());
        let latest = |at: &f32| {
            over(*at)
                .map(|(_, _, start)| *start)
                .fold(f32::INFINITY, f32::min)
        };
        places
            .iter()
            .filter(|at| clear(at) && first(at))
            .min_by(nearest)
            .or_else(|| places.iter().filter(|at| clear(at)).min_by(nearest))
            .or_else(|| places.iter().max_by(|a, b| latest(a).total_cmp(&latest(b))))
            .copied()
    }

    /// Dead, it lies where it fell until it has lain still on the floor for
    /// a second, or anywhere once the bars have gone, or for at most
    /// `DEAD_TICKS`, and then turns to dirt over a second, in the floor's
    /// soil under it. An event it would not stay for turns it to dirt at
    /// once. Answers that its stay has ended once it has, or once it has
    /// left the view, as down the drain, with no soil to turn to.
    fn lie(
        &mut self,
        around: Surroundings<'_>,
        snapshot: SpacelingSnapshot,
        out: bool,
    ) -> Option<Gone> {
        if let Some(since) = self.crumbling {
            return (self.age - since >= CRUMBLE_TICKS).then_some(Gone::Died);
        }
        if out {
            return Some(Gone::Died);
        }
        let scale = self.scale;
        let walker = spec(scale);
        let resting = snapshot.motion.linear_velocity.length() < REST_SPEED * scale
            && snapshot.motion.angular_velocity.abs() < REST_SPIN;
        self.still = if resting { self.still + 1 } else { 0 };
        let middle = snapshot.motion.position;
        let down = middle.y <= self.layout.floor_y + walker.half_height() + LANDING_GAP * scale;
        let bars = around
            .surfaces
            .iter()
            .any(|surface| surface.source == SurfaceSource::Rigid && surface.body.is_some());
        let lain = self.still >= LIE_TICKS && (down || !bars);
        if lain || self.age - self.since >= DEAD_TICKS || self.evicted(around) {
            self.burial = Some(middle.x);
            self.crumbling = Some(self.age);
        }
        None
    }

    /// How long it has walked or run for, in seconds, while it does.
    pub fn stride(&self) -> Option<f32> {
        matches!(self.phase, Phase::Walking | Phase::Dodging)
            .then(|| (self.age - self.since) as f32 * DT)
    }

    /// How long its jetpack has burned for, in seconds, while it flies or
    /// hovers.
    pub fn jet(&self) -> Option<f32> {
        self.spaceling
            .jetpack()
            .filter(|p| {
                p.active
                    && self.leaving.is_none()
                    && !matches!(self.phase, Phase::Dead | Phase::Swimming)
            })
            .map(|p| p.burn_seconds)
    }

    pub fn diagnostics(&self) -> ClockStrandedSpaceling {
        ClockStrandedSpaceling {
            fight_id: self.fight_id,
            slot: self.slot as u8,
            phase: self.phase,
            phase_tick: self.age - self.since,
            age_ticks: self.age,
            position_milli: [self.feet.x, self.feet.y].map(|v| (v * 1000.0).round() as i32),
            facing_right: self.facing > 0.0,
            perch: self.place.block().map(|block| block.key),
            wood_trip: self.trip.map(|trip| trip.diagnostics()),
            workshop: self
                .workshop
                .as_ref()
                .map(|shop| shop.diagnostics(self.age)),
            launch: self.launch.as_ref().map(launch::PadLaunch::diagnostics),
            crew_launch: self
                .heavy_launch
                .as_ref()
                .map(launch::HeavyPadLaunch::diagnostics),
            flags: self.flags,
            flights: self.flights,
            energy_milli: (self.spaceling.energy() * 1000.).round() as u16,
            jetpack_active: self.jet().is_some(),
            knockdowns: self.knockdowns,
            dodges: self.dodges,
            breath_used_ticks: self.swim.breath_used,
            leaving: self.leaving.map(|(why, _)| why),
        }
    }
}

/// The run's stranded spaceling, if a fight's hills have left one behind,
/// the flag one planted, and what became of those the run has had.
#[derive(Default)]
pub(crate) struct Scene {
    pub spaceling: Option<Stranded>,
    pub flag: Option<Flag>,
    /// Digit cells still supporting offcuts, even after a visit ends.
    ledges: Vec<Block>,
    /// Retro-braked orbital recovery drop answering a living Clock's Tier-1
    /// beacon rocket before unpacking the Tier-2 heavy launch complex.
    pub(crate) recovery_drop: Option<launch::RecoveryDrop>,
    /// Persistent Tier-2 heavy launch gantry, locked crawler sled, and spent
    /// Stage-1 booster retained on the Clock floor after crewed rocket escape.
    pub(crate) monument: Option<launch::HeavyMonument>,
    pub accounting: ClockStrandedAccounting,
    pub launch_preview: bool,
    pub crewed_launch_preview: bool,
}

impl Scene {
    /// A fight's hills leave `strand` behind in `world`, which the caller
    /// has claimed for it.
    pub fn admit(
        &mut self,
        world: &mut PhysicsWorld,
        layout: Layout,
        strand: Strand,
        fight_id: u64,
        around: Surroundings<'_>,
    ) {
        assert!(self.spaceling.is_none(), "one stranded spaceling at a time");
        self.spaceling = Some(Stranded::new(world, layout, strand, fight_id, around));
        self.accounting.stranded += 1;
    }

    pub(crate) fn admit_launch(
        &mut self,
        world: &mut PhysicsWorld,
        layout: Layout,
        strand: Strand,
        fight_id: u64,
        around: Surroundings<'_>,
        pad: launch::PadLaunch,
    ) {
        assert!(self.spaceling.is_none(), "one stranded spaceling at a time");
        self.spaceling = Some(Stranded::new_at_launch(
            world, layout, strand, fight_id, around, pad,
        ));
        self.accounting.stranded += 1;
        self.launch_preview = true;
    }

    pub(crate) fn admit_crewed_launch(
        &mut self,
        world: &mut PhysicsWorld,
        layout: Layout,
        strand: Strand,
        fight_id: u64,
        around: Surroundings<'_>,
        heavy: launch::HeavyPadLaunch,
    ) {
        assert!(self.spaceling.is_none(), "one stranded spaceling at a time");
        self.spaceling = Some(Stranded::new_at_crewed_launch(
            world, layout, strand, fight_id, around, heavy,
        ));
        self.accounting.stranded += 1;
        self.crewed_launch_preview = true;
    }

    pub(crate) fn drive_recovery_drop(&mut self, world: &mut PhysicsWorld, layout: Layout) {
        if let Some(drop) = &mut self.recovery_drop {
            drop.drive_retro(world, layout);
        }
    }

    pub(crate) fn step_monument(&mut self, world: &mut PhysicsWorld, layout: Layout) {
        if let Some(monument) = &mut self.monument {
            monument.step(world, layout);
        }
    }

    pub(crate) fn finish_monument_timber_cut(
        &mut self,
        world: &mut PhysicsWorld,
        grove: &mut [crate::evergreen::Evergreen],
    ) {
        if let Some(monument) = &mut self.monument {
            monument.finish_timber_cut(world, grove);
        }
    }

    pub(crate) fn cutting(
        &self,
    ) -> Option<(BodyId, Vec2, f32, Option<engine_rapier::tree::Crosscut>)> {
        self.spaceling
            .as_ref()
            .and_then(|s| {
                s.cutting()
                    .map(|(id, hand, p, cut)| (id, hand, p, Some(cut)))
            })
            .or_else(|| self.monument.as_ref().and_then(|m| m.timber_cut()))
    }

    /// The flag stands until its block goes: until its digit changes, or an
    /// event moves it or takes it apart.
    pub fn tend_flag(&mut self, layout: Layout, surfaces: &[DigitSurface]) {
        if let Some(flag) = self.flag
            && !blocks(layout, surfaces)
                .iter()
                .any(|block| block.surface == flag.surface)
        {
            self.flag = None;
        }
    }

    /// The spaceling's tick after the arena's step in `world`, which answers
    /// whether its stay has ended, so that the caller lets its claim go.
    pub fn step(&mut self, world: &mut PhysicsWorld, around: Surroundings<'_>) -> bool {
        let Some(spaceling) = &mut self.spaceling else {
            return false;
        };
        let beacon_waiting = !self.launch_preview
            && !self.crewed_launch_preview
            && self.accounting.rockets_launched >= 1
            && self.monument.is_none()
            && spaceling.heavy_launch.is_none()
            && spaceling.launch.as_ref().is_some_and(|pad| pad.departed);
        let monument_intact = self
            .monument
            .as_ref()
            .is_some_and(|monument| monument.intact(world));
        let monument_repairable = self
            .monument
            .as_ref()
            .is_some_and(|monument| monument.repairable_trestles(world));
        let holding_monument_salvage = self.monument.as_ref().is_some_and(|monument| {
            spaceling.spaceling.grip(world).is_some_and(|g| {
                monument
                    .tank
                    .as_ref()
                    .is_some_and(|t| g.collider == t.collider())
                    || monument
                        .salvaged_ingot
                        .is_some_and(|ingot| g.collider.entity == ingot.body.entity)
                    || monument
                        .is_harvest_timber_collider(world, around.grove, g.collider)
                        .is_some()
            })
        });
        let monument_salvaging = self.monument.as_ref().is_some_and(|monument| {
            monument.intact(world)
                && (monument.stage_returning(world, spaceling.layout)
                    || monument.tank_salvageable(world)
                    || monument.booster_salvageable(world)
                    || monument.timber_salvageable(world, around.grove)
                    || holding_monument_salvage)
        });
        let monument_waiting = spaceling.heavy_launch.is_none()
            && spaceling.launch.is_none()
            && spaceling.launch_prep.is_none()
            && monument_intact
            && !monument_salvaging;
        let monument_repairing = spaceling.heavy_launch.is_none()
            && spaceling.launch.is_none()
            && spaceling.launch_prep.is_none()
            && (monument_repairable || monument_salvaging);
        spaceling.recovery_pending = self.recovery_drop.is_some()
            || beacon_waiting
            || monument_waiting
            || monument_repairing;

        let gone = spaceling.step(world, around, &mut self.flag, self.monument.as_mut());
        if let Some(pad) = &mut spaceling.launch
            && std::mem::take(&mut pad.departure_pending)
        {
            self.accounting.rockets_launched += 1;
        }
        if gone.is_none() {
            // Living Clock Act I -> Act II & Generational Spaceport Reuse:
            // - After a Tier-1 beacon rocket clears the top of the Clock, an
            //   orbital `InitialHeavyKit` capsule descends onto a clear bank
            //   and unpacks the dry Tier-2 heavy launch & Field Foundry complex.
            // - When a later stranded survivor arrives on a Clock with an
            //   intact standing `HeavyMonument`, a lightweight
            //   `SpaceportResupply` capsule lands on the monument's right
            //   trestle apron so the new pilot recommissions the exact same
            //   physical trestle, anchored Field Foundry, gantry, and sled.
            if let Some(drop) = &mut self.recovery_drop {
                let landed =
                    drop.post_step(world, spaceling.layout, &mut spaceling.puffs, spaceling.age);
                if landed && around.quiet_floor() {
                    let kind = drop.kind;
                    let pad_x = drop.pad_x;
                    drop.remove(world);
                    self.recovery_drop = None;
                    let pilot_entity = spaceling.spaceling.body().entity;
                    match kind {
                        launch::RecoveryDropKind::InitialHeavyKit => {
                            if let Some(mut heavy) = launch::HeavyPadLaunch::insert(
                                world,
                                spaceling.layout,
                                pad_x,
                                pilot_entity,
                            ) {
                                heavy.paused = true;
                                spaceling.heavy_launch = Some(heavy);
                            }
                        }
                        launch::RecoveryDropKind::SpaceportResupply => {
                            if self
                                .monument
                                .as_ref()
                                .is_some_and(|monument| monument.intact(world))
                                && let Some(monument) = self.monument.take()
                                && let Some(heavy) = launch::HeavyPadLaunch::recommission_monument(
                                    monument,
                                    world,
                                    pilot_entity,
                                )
                            {
                                spaceling.heavy_launch = Some(heavy);
                            }
                        }
                    }
                    spaceling.beacon_quiet_ticks = 0;
                    spaceling.monument_quiet_ticks = 0;
                }
            } else if monument_waiting {
                let pilot_settled = spaceling
                    .spaceling
                    .snapshot(world)
                    .is_some_and(|s| s.grounded() && !s.needs_get_up());
                if around.quiet_floor() && pilot_settled {
                    spaceling.monument_quiet_ticks += 1;
                    if spaceling.monument_quiet_ticks >= launch::MONUMENT_SURVEY_DELAY
                        && let Some(monument) = &self.monument
                        && monument.intact(world)
                        && !monument.stage_returning(world, spaceling.layout)
                        && !monument.tank_salvageable(world)
                        && !monument.booster_salvageable(world)
                        && !monument.timber_salvageable(world, around.grove)
                        && spaceling.spaceling.grip(world).is_none()
                    {
                        self.recovery_drop = launch::RecoveryDrop::insert_resupply(
                            world,
                            spaceling.layout,
                            monument.pad_x,
                            monument.deck_y,
                        );
                        spaceling.monument_quiet_ticks = 0;
                    }
                } else {
                    spaceling.monument_quiet_ticks = 0;
                }
            } else if beacon_waiting {
                spaceling.monument_quiet_ticks = 0;
                if around.quiet_floor() {
                    spaceling.beacon_quiet_ticks += 1;
                    if spaceling.beacon_quiet_ticks >= launch::BEACON_RESPONSE_DELAY {
                        let mut avoid_xs = Vec::new();
                        if let Some(pad) = &spaceling.launch {
                            avoid_xs.push(pad.pad_x);
                        }
                        if let Some(shop) = &spaceling.workshop
                            && let Some(stand) = shop.stand
                            && let Some(m) = world.motion(stand.timber.body)
                        {
                            avoid_xs.push(m.position.x);
                        }
                        if let Some(pad_x) = launch::choose_heavy_pad_x(
                            spaceling.layout,
                            around.grove,
                            world,
                            &avoid_xs,
                        ) {
                            self.recovery_drop =
                                launch::RecoveryDrop::insert(world, spaceling.layout, pad_x);
                            spaceling.beacon_quiet_ticks = 0;
                        }
                    }
                } else {
                    spaceling.beacon_quiet_ticks = 0;
                }
            } else {
                spaceling.monument_quiet_ticks = 0;
            }
        }
        let Some(gone) = gone else {
            return false;
        };
        self.end(world, gone);
        true
    }

    /// Where across the floor the spaceling's remains turn to dirt, once, as
    /// they begin to, for the run to take into the floor's soil.
    pub fn take_burial(&mut self) -> Option<f32> {
        self.spaceling.as_mut()?.burial.take()
    }

    /// The spaceling's stay is over, as `gone` says. Its flag stays.
    pub fn end(&mut self, world: &mut PhysicsWorld, gone: Gone) {
        let Some(mut pilot) = self.spaceling.take() else {
            return;
        };
        if let Some(drop) = self.recovery_drop.take() {
            drop.remove(world);
        }
        // Only remove Stranded's temporary test-stand peg. Grove-owned
        // house/mill pegs stay with the wood after the pilot leaves.
        if let Some(ref shop) = pilot.workshop
            && let Some(stand) = shop.stand
            && stand.foot.entity == shop.jet.body().entity
        {
            world.remove_connection(stand.foot);
        }
        if let Some(ref prep) = pilot.launch_prep
            && prep.stand.foot.entity == prep.jet.body().entity
        {
            world.remove_connection(prep.stand.foot);
        }
        if gone == Gone::EscapedByRocket {
            // The spaceling truly left the Clock under its own power: remove
            // its suit body and perch while preserving the elevated heavy
            // launch gantry, crawler sled, and spent Stage-1 booster as a live
            // floor monument.
            pilot.remove_perch(world);
            world.remove_entity(pilot.spaceling.body().entity);
            if let Some(heavy) = pilot.heavy_launch.take() {
                self.monument = Some(heavy.into_monument(pilot.layout));
            }
            self.accounting.rockets_launched += 1;
            self.accounting.escaped_by_rocket += 1;
            return;
        }
        let count = match gone {
            Gone::Left(Departure::TimeUp) => &mut self.accounting.time_up,
            Gone::Left(Departure::Event) => &mut self.accounting.event,
            Gone::Left(Departure::OutOfAir) => &mut self.accounting.out_of_air,
            Gone::Left(Departure::NoPlace) => &mut self.accounting.no_place,
            Gone::EscapedByRocket => unreachable!(),
            Gone::Lost => &mut self.accounting.lost,
            Gone::Cleared => &mut self.accounting.cleared,
            Gone::Died => &mut self.accounting.died,
        };
        *count += 1;
    }

    /// The scene as Clock's state publishes it, at the run's `tick`: none
    /// until a fight has left a spaceling behind.
    pub fn state(
        &self,
        tick: u64,
        world: Option<&PhysicsWorld>,
        grove: &[crate::evergreen::Evergreen],
    ) -> Option<ClockStrandedState> {
        (self.accounting.stranded > 0).then(|| ClockStrandedState {
            spaceling: self.spaceling.as_ref().map(Stranded::diagnostics),
            flag: self.flag.map(|flag| ClockStrandedFlag {
                slot: flag.slot as u8,
                block: flag.key,
                age_ticks: tick.saturating_sub(flag.planted),
            }),
            monument: self
                .monument
                .as_ref()
                .zip(world)
                .map(|(monument, world)| monument.diagnostics(world, grove)),
            accounting: self.accounting,
        })
    }

    pub fn spaceling_velocity(&self, world: Option<&PhysicsWorld>) -> Option<[f32; 2]> {
        let pilot = self.spaceling.as_ref()?;
        let snapshot = pilot.spaceling.snapshot(world?)?;
        let v = snapshot.motion.linear_velocity;
        Some([v.x, v.y])
    }
}
