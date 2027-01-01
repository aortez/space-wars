//! The run's shared rigid arena, and who owns which physical identity in it.
//!
//! A visit, the events that lease its arena and the run's residents all
//! simulate in one world, [`ClockArena`]. The world exists exactly while an
//! [`Owner`] holds it: the first owner to need it builds it, and the last to
//! let go takes it away. An owner that lets go while others stay takes its own
//! bodies with it, by the identities [`ids::canonical`] gives it.
//!
//! Each owner has at most its [`Owner::budget`] of bodies, colliders and
//! joints in the arena. A claim is granted only while the budgets of everyone
//! holding the arena stay within [`ARENA_CAPACITY`] and the residents within
//! [`MAX_RESIDENT_CLAIMS`]. Whatever would add an owner asks [`admits`] before
//! it changes anything, and a claim the arena cannot take is [`Unavailable`].
//! In debug builds each step audits that the world holds what its owners
//! claim and nothing else.
//!
//! A resize brings the resting residents within the new view as they are.
//! When they cannot come in that way, the arena keeps its world as it was and
//! takes no visit or event that uses the floor until a resize they fit, as
//! [`ClockArena::remap`] says.
//!
//! Every body, collider and joint in a Clock world is addressed by a
//! scenario-chosen `PhysicsId`. Those numbers used to be reserved in comments
//! beside the code that allocated them, which left five sites reading a range
//! as a meaning - "is this entity the real floor", "which course surface am I
//! standing on" - with nothing checking that two owners had not picked the same
//! number. This module is the one place the ranges are declared, so an
//! allocator and the code that interprets its numbers cannot drift apart.
//!
//! Only the shared arena needs this. A world owned by a single event and shared
//! with nobody - Rain's floats, the developer water lab, a standalone
//! `FallingWorld` before a player adopts it - carries no cross-owner meaning and
//! may reuse any number freely. [`ids::canonical`] is therefore the whole
//! contract, and its ranges must be disjoint apart from the two aliases it
//! declares.

use std::{ops::Range, time::Duration};

use engine_common::{
    ClockArenaClaim, ClockArenaLimits, ClockArenaOwner, ClockArenaState, ClockArenaStep,
    ClockEventKind,
};
use engine_core::Vec2;
use engine_rapier::world::{
    BodyId, BodyKind, BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec, CollisionGroups,
    PhysicsId, PhysicsStepMetrics, PhysicsWorld, PhysicsWorldConfig,
};

use crate::{
    arena_fixture::MAX_FIXTURE_BALLS,
    digits::{DIGIT_SLOT_COUNT, SegmentKind},
    events::{
        ActiveEvent, aquarium::MAX_DIGIT_SOLIDS, duck::ArenaTerrain, duck::planner::MAX_SURFACES,
        explosion::MAX_EXPLOSION_CELLS, meltdown::MAX_MELTDOWN_CELLS,
    },
    floor::{FloorGeometry, responsive::ResponsiveFloor},
    grass::{MAX_SOIL_BODIES, MAX_SOIL_CHUNK_COLLIDERS, SoilHabitat},
    layout::{FACE_WIDTH_UNITS, Layout},
};

// The arena publishes its counts, refusals and remaps as they are.
pub use engine_common::{
    ClockArenaAccounting as ArenaAccounting, ClockArenaPopulation as Population,
    ClockArenaRemap as Remap, ClockArenaUnavailable as Unavailable,
};

/// Who holds the shared arena.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Owner {
    /// A visit's terrain and character. While an event holds the arena, the
    /// claim stays with the terrain after the character leaves, and a player
    /// who rejoins takes it back.
    Visit,
    /// An event leasing the visit's arena.
    Event(ClockEventKind),
    /// Retained soil. It is a resident: once it has material it keeps the
    /// arena for the rest of the run, with or without a visit.
    Soil,
    /// One of the arena fixture's owners, each with balls of its own: a
    /// resident that rests on whatever actually supports it.
    Fixture(u8),
    /// A root ball, its plate and all wood, including broken branches
    /// and any digit supports still occupied by loose wood.
    Evergreen,
    /// Wrapped Christmas presents left on the floor by Santa Duck.
    Presents,
    /// The spider: a temporary actor with its body, its silk line, the frame
    /// it climbs and a proxy for each digit cell it may hold. It comes and
    /// goes like a visit, and a resize cancels it.
    Spider,
    /// The crow: a temporary actor with its body and a perch on top of each
    /// digit column it may land on. It comes and goes like a visit, and a
    /// resize ends it.
    Crow,
    /// A spaceling the hills of a Tanks fight left behind: a temporary actor
    /// with its body, and a perch for the digit block it stands on and for
    /// the one it is going to. It stays a while, and a resize ends its stay.
    Stranded,
    /// The chess visit: the board the crow and the duck play on, a temporary
    /// prop that stands on the floor below the digits, packed or set up, and
    /// the duck that carries it in and out. They come and go together, and a
    /// resize ends the visit.
    Chess,
}

impl Owner {
    fn in_arena(self, owners: &[Owner]) -> Population {
        if self == Owner::Evergreen {
            self.budget().plus(snow_surfaces(owners))
        } else {
            self.budget()
        }
    }

    /// A resident keeps the arena for the rest of the run, whoever else comes
    /// and goes.
    fn resident(self) -> bool {
        matches!(
            self,
            Self::Soil | Self::Fixture(_) | Self::Evergreen | Self::Presents
        )
    }

    /// An owner that rests on the floor, so the arena keeps a floor under it
    /// while no visit's terrain is one. Soil is fixed in place and needs none.
    /// Falling's batch lands on the floor beside the residents, and the chess
    /// board and its duck stand on it.
    fn rests(self) -> bool {
        matches!(
            self,
            Self::Fixture(_)
                | Self::Evergreen
                | Self::Presents
                | Self::Spider
                | Self::Crow
                | Self::Stranded
                | Self::Chess
                | Self::Event(
                    ClockEventKind::Falling
                        | ClockEventKind::Cocoa
                        | ClockEventKind::Santa
                        | ClockEventKind::CountingSheep
                        | ClockEventKind::NightSky
                )
        )
    }

    /// Whether the entity `id` is one of this owner's.
    fn declares(self, id: u64) -> bool {
        self.ranges().iter().any(|range| range.contains(&id))
    }

    /// The most bodies, colliders and joints this owner has in the arena at
    /// once, including the tree’s hinges and root anchors.
    pub(crate) const fn budget(self) -> Population {
        match self {
            // A character, a course of at most `MAX_SURFACES` surfaces with
            // the entrance wall behind it and a brain's far wall, and two door
            // flaps. A drain-joined visit's two banks and two walls, or a
            // responsive floor's two panels, number fewer.
            Self::Visit => {
                let bodies = count(&ids::canonical::DUCK)
                    + MAX_SURFACES
                    + count(&ids::canonical::ENTRANCE_WALL)
                    + count(&ids::canonical::FAR_WALL)
                    + count(&ids::canonical::FLAPS);
                Population::new(bodies, bodies)
            }
            Self::Event(ClockEventKind::Snow | ClockEventKind::Evergreen) => {
                crate::events::snow::BUDGET
            }
            // The duel's own budget, and a fixed compound of the face's cells.
            Self::Event(ClockEventKind::Tanks) => crate::events::tanks::POPULATION,
            // A fixed compound of its solid digit cells and two liner panels.
            Self::Event(ClockEventKind::Aquarium) => Population::new(
                count(&ids::canonical::AQUARIUM_DIGITS) + count(&ids::canonical::AQUARIUM_LINER),
                MAX_DIGIT_SOLIDS + count(&ids::canonical::AQUARIUM_LINER),
            ),
            Self::Event(ClockEventKind::Explosion) => {
                Population::new(MAX_EXPLOSION_CELLS, MAX_EXPLOSION_CELLS)
            }
            // Coins is the same batch with round pieces, and the magpie that
            // comes for them.
            Self::Event(ClockEventKind::Coins) => Population::new(
                MAX_EXPLOSION_CELLS + count(&ids::canonical::MAGPIE),
                MAX_EXPLOSION_CELLS + count(&ids::canonical::MAGPIE),
            ),
            // Its batch, and beside the residents its two walls.
            Self::Event(ClockEventKind::Falling) => FALLING_BATCH.plus(Population::new(
                count(&ids::canonical::FALLING_ARENA_WALLS),
                count(&ids::canonical::FALLING_ARENA_WALLS),
            )),
            Self::Event(ClockEventKind::Meltdown) => {
                Population::new(MAX_MELTDOWN_CELLS, MAX_MELTDOWN_CELLS)
            }
            Self::Event(ClockEventKind::Cocoa) => crate::events::cocoa::BUDGET,
            Self::Event(ClockEventKind::Santa) => crate::events::santa::BUDGET,
            Self::Event(ClockEventKind::CountingSheep) => crate::events::sheep::BUDGET,
            Self::Event(ClockEventKind::NightSky) => crate::events::night_sky::BUDGET,
            Self::Event(_) => Population::NONE,
            Self::Evergreen => {
                let ledges = count(&ids::canonical::WOOD_LEDGES);
                crate::evergreen::BUDGET.plus(Population::new(ledges, ledges))
            }
            Self::Presents => crate::presents::BUDGET,
            Self::Soil => Population::new(MAX_SOIL_BODIES, MAX_SOIL_CHUNK_COLLIDERS),
            Self::Fixture(_) => Population::new(MAX_FIXTURE_BALLS, MAX_FIXTURE_BALLS),
            // Its body, the frame's parts and its proxies for the digit
            // surfaces, each with one collider, and its line.
            Self::Spider => {
                let bodies = count(&ids::canonical::SPIDER)
                    + count(&ids::canonical::SPIDER_FRAME)
                    + count(&ids::canonical::SPIDER_SURFACES);
                Population {
                    bodies,
                    colliders: bodies,
                    joints: 1,
                }
            }
            // Its crows' bodies, their perches, and optional solid digit face
            // for a player/brain-controlled Joust crow.
            Self::Crow => {
                let base = count(&ids::canonical::CROW) + count(&ids::canonical::CROW_PERCHES);
                Population::new(
                    base + count(&ids::canonical::CROW_DIGITS),
                    base + crate::fonts::MAX_DIGIT_CELLS,
                )
            }
            // Suit, perch, optional pod jet, and optional elevated launch trestles
            // (Tier-1 probe trestle + Tier-2 heavy crawler sled, gantry, and booster).
            Self::Stranded => {
                let bodies = count(&ids::canonical::STRANDED)
                    + count(&ids::canonical::STRANDED_PERCHES)
                    + count(&ids::canonical::STRANDED_THRUSTER)
                    + count(&ids::canonical::STRANDED_LAUNCH)
                    + count(&ids::canonical::STRANDED_HEAVY_LAUNCH);
                Population {
                    bodies,
                    colliders: bodies + 20,
                    joints: 24,
                }
            }
            // The board, packed or set up, the duck and the crow, each with
            // one collider.
            Self::Chess => {
                let bodies = count(&ids::canonical::CHESS_BOARD)
                    + count(&ids::canonical::CHESS_CROW)
                    + count(&ids::canonical::CHESS_DUCK);
                Population::new(bodies, bodies)
            }
        }
    }

    /// What this owner takes of the arena beside a visit, if `visit`, or
    /// beside none: its budget, but Falling's batch beside a visit falls in
    /// the visit's terrain and puts up no walls of its own.
    const fn need(self, visit: bool) -> Population {
        match self {
            Self::Event(ClockEventKind::Falling) if visit => FALLING_BATCH,
            _ => self.budget(),
        }
    }

    /// The identities this owner's bodies take. While other owners keep the
    /// world, letting go removes whatever is left in them.
    pub(crate) fn ranges(self) -> &'static [Range<u64>] {
        use ids::canonical::*;
        match self {
            // A drain-joined visit holds both of Falling's walls. The same ids
            // cover a player's entrance wall and a brain's far wall.
            Self::Visit => &[
                DUCK,
                HURDLES,
                COURSE,
                RESPONSIVE_PANELS,
                FALLING_WALLS,
                FLAPS,
            ],
            Self::Event(ClockEventKind::Snow | ClockEventKind::Evergreen) => {
                &[SNOW, SNOW_DIGITS, SNOW_DRIFT, SNOWMAN]
            }
            Self::Event(ClockEventKind::Aquarium) => &[AQUARIUM_LINER, AQUARIUM_DIGITS],
            Self::Event(ClockEventKind::Explosion) => &[EXPLOSION_CELLS],
            Self::Event(ClockEventKind::Coins) => &[COIN_CELLS, MAGPIE],
            Self::Event(ClockEventKind::Tanks) => &[
                TANKS,
                TANKS_CELLS,
                TANKS_DIGITS,
                TANKS_PIECES,
                TANKS_SURVIVORS,
            ],
            Self::Event(ClockEventKind::Falling) => {
                &[FALLING_SEGMENTS, FALLING_LETTERS, FALLING_ARENA_WALLS]
            }
            Self::Event(ClockEventKind::Meltdown) => &[MELTDOWN_CELLS],
            Self::Event(ClockEventKind::Cocoa) => &[COCOA_HEARTH, COCOA_DUCK, COCOA_CROW],
            Self::Event(ClockEventKind::Santa) => &[SANTA_DUCK],
            Self::Event(ClockEventKind::CountingSheep) => &[SHEEP_FENCE, SHEEP],
            Self::Event(ClockEventKind::NightSky) => {
                &[NIGHT_SKY_METEORITES, NIGHT_SKY_DIGITS, NIGHT_SKY_WALLS]
            }
            Self::Event(_) => &[],
            Self::Soil => &[SOIL],
            Self::Evergreen => &[EVERGREEN, WOOD_LEDGES],
            Self::Presents => &[PRESENTS],
            Self::Fixture(index) => &FIXTURE_OWNER_BALLS[index as usize],
            Self::Spider => &[SPIDER, SPIDER_FRAME, SPIDER_SURFACES],
            Self::Crow => &[CROW, CROW_PERCHES, CROW_DIGITS],
            Self::Stranded => &[
                STRANDED,
                STRANDED_PERCHES,
                STRANDED_THRUSTER,
                STRANDED_LAUNCH,
                STRANDED_HEAVY_LAUNCH,
            ],
            Self::Chess => &[CHESS_BOARD, CHESS_CROW, CHESS_DUCK],
        }
    }
}

impl From<Owner> for ClockArenaOwner {
    fn from(owner: Owner) -> Self {
        match owner {
            Owner::Visit => Self::Visit,
            Owner::Event(event) => Self::Event { event },
            Owner::Soil => Self::Soil,
            Owner::Evergreen => Self::Evergreen,
            Owner::Presents => Self::Presents,
            Owner::Fixture(index) => Self::Fixture { index },
            Owner::Spider => Self::Spider,
            Owner::Crow => Self::Crow,
            Owner::Stranded => Self::Stranded,
            Owner::Chess => Self::Chess,
        }
    }
}

const fn count(range: &Range<u64>) -> usize {
    (range.end - range.start) as usize
}

/// The most the floor kept under resting residents has: a slab for each of a
/// course's surfaces at most.
const FLOOR_BUDGET: Population = Population::new(
    count(&ids::canonical::ARENA_FLOOR),
    count(&ids::canonical::ARENA_FLOOR),
);

/// Falling's batch: a bar for each lit segment and one for each of the two
/// meridiem letters, with a collider for each of their cells.
const FALLING_BATCH: Population = Population::new(
    DIGIT_SLOT_COUNT * SegmentKind::ALL.len() + 2,
    crate::fonts::MAX_DIGIT_CELLS + crate::meridiem::MAX_CELLS,
);

/// The largest budget of any event that shares the arena.
const LARGEST_EVENT: Population = {
    let mut largest = Population::NONE;
    let mut index = 0;
    while index < ClockEventKind::ALL.len() {
        if !matches!(
            ClockEventKind::ALL[index],
            ClockEventKind::Tanks | ClockEventKind::Snow | ClockEventKind::Evergreen
        ) {
            largest = largest.max(Owner::Event(ClockEventKind::ALL[index]).budget());
        }
        index += 1;
    }
    largest
};

/// The most bodies, colliders and joints the arena holds at once: a visit
/// and the largest event sharing its arena, with the crow, a stranded
/// spaceling, the chess visit, soil and one arena fixture, and the spider's
/// line. The spider takes no more room than the largest event, so beside a
/// visit and the residents it fits where an event would, and it never shares
/// the arena with an event that has bodies, because the two together do not.
/// The crow can still be in the air when an event that takes its perches
/// starts, and a stranded spaceling in its beam, so their room is kept for
/// them, as [`admits`] says, and so is the chess visit's. Everything Clock
/// ships fits, so only residents beyond those make the arena refuse a claim.
pub const ARENA_CAPACITY: Population = SHARED.plus(LARGEST_EVENT);
const SHARED: Population = Owner::Visit
    .budget()
    .plus(Owner::Crow.budget())
    .plus(Owner::Stranded.budget())
    .plus(Owner::Chess.budget())
    .plus(Owner::Soil.budget())
    .plus(Owner::Fixture(0).budget())
    .plus(Population {
        bodies: 0,
        colliders: 0,
        joints: Owner::Spider.budget().joints,
    });

// Tanks has a separate reservation for chunked terrain and cannot share the
// chess visit. Its larger collider allowance must not relax admissions for the
// existing visitor/event combinations. Ducks (sharing Tanks' hills or hosting
// Tanks on their own course), crows perching on the digits, spiders climbing
// the face and hills, and a spaceling left behind as hills withdraw all keep
// reserved room.
const TANKS_CAPACITY: Population = crate::events::tanks::POPULATION
    .plus(FLOOR_BUDGET)
    .plus(Owner::Visit.budget())
    .plus(Owner::Crow.budget())
    .plus(Owner::Spider.budget())
    .plus(Owner::Stranded.budget())
    .plus(Owner::Soil.budget())
    .plus(Owner::Fixture(0).budget());

fn has_snow(owners: &[Owner]) -> bool {
    owners.iter().any(|o| {
        matches!(
            o,
            Owner::Event(ClockEventKind::Snow | ClockEventKind::Evergreen)
        )
    })
}

fn capacity(owners: &[Owner]) -> Population {
    let ordinary = if owners.contains(&Owner::Event(ClockEventKind::Tanks)) {
        TANKS_CAPACITY
    } else if has_snow(owners) {
        // Snow alone can spend the extra room for its batch and the face.
        SHARED.plus(crate::events::snow::BUDGET)
    } else {
        ARENA_CAPACITY
    };
    // The grove reserves its wood, soil and ledges together, and presents
    // reserve their own gift boxes. Other residents cannot spend either
    // allowance when absent.
    let mut limit = if owners.contains(&Owner::Evergreen) {
        ordinary
            .plus(Owner::Evergreen.budget())
            .plus(snow_surfaces(owners))
    } else {
        ordinary
    };
    if owners.contains(&Owner::Presents) {
        limit = limit.plus(Owner::Presents.budget());
    }
    limit
}

const _: () = assert!(
    Owner::Spider.budget().bodies <= LARGEST_EVENT.bodies
        && Owner::Spider.budget().colliders <= LARGEST_EVENT.colliders,
    "the spider takes no more room than the largest event"
);

fn snow_surfaces(owners: &[Owner]) -> Population {
    if has_snow(owners) && owners.contains(&Owner::Evergreen) {
        Population::new(
            0,
            crate::evergreen::MAX_TREES * crate::evergreen::MAX_FOLIAGE,
        )
    } else {
        Population::NONE
    }
}

/// The most residents that hold the arena at once, soil included.
pub const MAX_RESIDENT_CLAIMS: usize = 4;

/// The most owners that hold the arena at once: a visit, one event sharing
/// its arena or the spider, the crow, a stranded spaceling, the chess visit,
/// and the residents.
pub const MAX_ARENA_CLAIMS: usize = 5 + MAX_RESIDENT_CLAIMS;

const _: () = assert!(
    FLOOR_BUDGET
        .plus(Owner::Soil.budget())
        .within(ARENA_CAPACITY)
);

/// Whether `owners` can hold the arena together: no more residents than it
/// may hold, and budgets that together fit its capacity, with the floor kept
/// under resting residents while no visit's terrain is one, and Falling's
/// walls only then. Soil's claim is reserved for the whole run, so it counts
/// whether or not the soil holds the arena yet, and soil is never refused.
/// Outside the duel the crow's room, and the floor kept under it, is reserved
/// the same way: the crow takes no room that another claim counts on, and is
/// never refused for room. So is the chess visit's. So is a stranded
/// spaceling's, in the duel and out of it. Changes nothing.
pub(crate) fn admits(owners: &[Owner]) -> Result<(), Unavailable> {
    let mut held: Vec<Owner> = Vec::with_capacity(owners.len() + 2);
    for owner in owners.iter().copied().chain([Owner::Soil]) {
        if !held.contains(&owner) {
            held.push(owner);
        }
    }
    let events = held
        .iter()
        .filter(|owner| matches!(owner, Owner::Event(_)))
        .count();
    debug_assert!(events <= 1, "one event at a time: {held:?}");
    if held.iter().filter(|owner| owner.resident()).count() > MAX_RESIDENT_CLAIMS {
        return Err(Unavailable::Residents);
    }
    let tanks = held.contains(&Owner::Event(ClockEventKind::Tanks));
    if tanks && held.contains(&Owner::Chess) {
        return Err(Unavailable::Capacity);
    }
    if !held.contains(&Owner::Crow) {
        held.push(Owner::Crow);
    }
    if tanks && !held.contains(&Owner::Spider) {
        held.push(Owner::Spider);
    }
    if !tanks && !held.contains(&Owner::Chess) {
        held.push(Owner::Chess);
    }
    if !held.contains(&Owner::Stranded) {
        held.push(Owner::Stranded);
    }
    let visit = held.contains(&Owner::Visit);
    let floor = held.iter().any(|owner| owner.rests()) && (!visit || tanks);
    let floor = if floor {
        FLOOR_BUDGET
    } else {
        Population::NONE
    };
    let need = held
        .iter()
        .fold(floor, |need, owner| need.plus(owner.need(visit)))
        .plus(snow_surfaces(&held));
    if need.within(capacity(&held)) {
        Ok(())
    } else {
        Err(Unavailable::Capacity)
    }
}

/// What actually supports a resting resident while no visit's terrain is the
/// floor.
#[derive(Clone, Copy)]
enum Support<'a> {
    /// Fixed slabs, as `FloorGeometry::slabs` or a course gives them.
    Slabs(&'a [(Vec2, Vec2)]),
    /// A standalone event's moving panels.
    Panels(&'a ResponsiveFloor),
}

/// The floor the arena last built under its resting residents.
#[derive(Default)]
enum KeptFloor {
    #[default]
    None,
    Slabs(Vec<(Vec2, Vec2)>),
    Panels(u64),
}

/// Who moves the arena's responsive panels this tick. It is decided once per
/// tick, before anything steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PanelAuthority {
    /// The visit's terrain, or the terrain its character left.
    Visit,
    /// An event that moves them with its own water.
    Event(ClockEventKind),
}

impl PanelAuthority {
    /// Rain moves the panels it rains on, and an event sharing the arena with
    /// its own water moves the panels that water sits on.
    pub(crate) fn of(event: Option<&ActiveEvent>) -> Self {
        match event {
            Some(ActiveEvent::Snow(event)) => Self::Event(event.kind),
            Some(ActiveEvent::Rain(_)) => Self::Event(ClockEventKind::Rain),
            Some(event @ (ActiveEvent::Aquarium(_) | ActiveEvent::Meltdown(_)))
                if event.shares_visit_arena() =>
            {
                Self::Event(event.kind())
            }
            _ => Self::Visit,
        }
    }
}

/// How hard the ground pulls in the room, in meters a second squared: the
/// world scale's [`engine_rapier::SURFACE_GRAVITY`], on every display. Every
/// arena world pulls at it, whoever holds it.
pub(crate) fn gravity(_layout: Layout) -> f32 {
    engine_rapier::SURFACE_GRAVITY
}

/// The settings every arena world is built with, whoever builds it: the
/// room's gravity, and a meter as the solver's length unit.
pub(crate) fn mechanics_config(layout: Layout) -> PhysicsWorldConfig {
    PhysicsWorldConfig {
        gravity: Vec2::new(0.0, -gravity(layout)),
        length_unit: 1.0,
        max_ccd_substeps: 2,
        collect_events: true,
        ..PhysicsWorldConfig::default()
    }
}

/// The collision group of a visit's first crow. The magpie shares it: it
/// comes only for the coins, when the crows have no perches. So do the birds
/// of a visit to the chess board, which keep below the face, where no perch
/// is.
const FIRST_CROW: u32 = 1 << 1;

/// The collision groups the birds belong to, and nothing else does: one for
/// each crow a visit may hold.
pub(crate) const BIRDS: u32 = ((1 << crate::crow::MAX_CROWS) - 1) * FIRST_CROW;

/// A bird, the magpie, a bird at the chess board or a visit's first crow: it
/// meets everything there is but the frame and a visit's later crows.
pub(crate) const BIRD: CollisionGroups = crow(0);

/// Crow `member` of a visit, which meets everything there is but the frame
/// and the visit's other crows: they keep out of its room on the face, and
/// pass it in the air. Each crow has a group of its own, so that a perch can
/// hold one crow while another flies up through it.
pub(crate) const fn crow(member: usize) -> CollisionGroups {
    assert!(member < crate::crow::MAX_CROWS, "a visit's crow");
    CollisionGroups::new(FIRST_CROW << member, !BIRDS | FIRST_CROW)
}

/// A player- or brain-controlled Joust crow: shares crow 0's bird group and
/// includes bit 0 so solid digits (`CROW_DIGITS`) bound it cleanly inside the
/// Clock, while filtering out `SPIDER_SURFACE` so Joust crows never double-hit
/// the spider's digit proxies or frame rails when a spider visits.
pub(crate) const JOUST_CROW: CollisionGroups =
    CollisionGroups::new(FIRST_CROW | 1, (!BIRDS | FIRST_CROW) & !SPIDER_SURFACE);

/// Collision groups for a scripted crow perch when it holds every crow in the
/// visit: excludes the spider body so the spider holds its own `SPIDER_SURFACES`
/// digit proxy without colliding with a duplicate perch collider at the same cell.
pub(crate) const CROW_PERCH_ALL: CollisionGroups = CollisionGroups::new(u32::MAX, !SPIDER_BODY);

/// Collision groups for an ordinary non-Tanks scripted crow perch holding only
/// the crows in `crows`, while remaining invisible to the spider body.
pub(crate) const fn crow_perch(crows: u32) -> CollisionGroups {
    CollisionGroups::new(u32::MAX, (!BIRDS | crows) & !SPIDER_BODY)
}

/// Collision groups for a Tanks standing-digit cell held by the scripted crows
/// in `crows`, keeping the spider body (`!SPIDER_BODY`) and duck hull
/// (`!DUCK_BODY`) excluded while Tanks owns the face.
pub(crate) const fn tanks_crow_perch(crows: u32) -> CollisionGroups {
    CollisionGroups::new(u32::MAX, (!BIRDS | crows) & !(SPIDER_BODY | DUCK_BODY))
}

/// What stands for the edges of the view: the walls at its sides and the
/// frame the spider climbs. It holds in view whatever meets it but the
/// birds, which come and go over the frame from beyond it.
pub(crate) const FRAME: CollisionGroups = CollisionGroups::new(u32::MAX, !BIRDS);

/// Collision groups for Tanks' standing digit compound when no scripted crow is
/// perched on the cell: collides with every Tanks actor (tanks, shells, loose
/// blocks, dirt, wreck pieces, spacelings) and Joust crows, while excluding
/// scripted crows (`!BIRDS`), the spider body (`!SPIDER_BODY`), and the duck
/// hull (`!DUCK_BODY`) so standing clock digits never pinch a duck against
/// raised Tanks hill crests (loose shell-blasted `TANKS_CELLS` still collide
/// with the duck normally).
pub(crate) const TANKS_DIGIT_FRAME: CollisionGroups =
    CollisionGroups::new(u32::MAX, !(BIRDS | SPIDER_BODY | DUCK_BODY));

/// Collision group bit reserved for snow-only catchers (`SNOW_DRIFT`,
/// `SNOW_DIGITS`, and evergreen needle fans) that support snow and snowman
/// tiers without obstructing duck clearance casts.
pub(crate) const SNOW_CATCH: u32 = 1 << 14;

/// Collision group bit reserved for the spider's room frame (`SPIDER_FRAME`)
/// and digit-cell proxies (`SPIDER_SURFACES`). Shares Scorched Earth's
/// `SCENERY` bit so tanks, shells, wreck pieces, survivors, and aiming rays
/// automatically ignore spider-only frame/digit proxies alongside ducks and
/// Joust crows, while the spider's dynamic body itself still collides with
/// tanks, shells, ducks, and crows.
pub(crate) const SPIDER_SURFACE: u32 = scenario_scorched_earth::host::SCENERY;

/// Collision group bit for the spider's dynamic body so overlapping duck edge
/// walls (`ENTRANCE_WALL`/`FAR_WALL`), scripted crow perches (`CROW_PERCHES`),
/// and Tanks' standing digit face (`TANKS_DIGITS`) ignore the spider and let it
/// hold its own `SPIDER_FRAME` and `SPIDER_SURFACES`.
pub(crate) const SPIDER_BODY: u32 = 1 << 16;

/// Collision groups for the spider's dynamic body and silk/grip queries.
pub(crate) const SPIDER_COLLISION: CollisionGroups = CollisionGroups::new(SPIDER_BODY, u32::MAX);

/// Collision groups for the spider's frame rails/ceiling/beam and digit-cell
/// proxies: transparent to scripted crows (`!BIRDS`), to ducks, duck clearance
/// casts, and Joust crows (`!SPIDER_SURFACE`), and to Scorched Earth tanks,
/// shells, loose digit blocks, wreck pieces, survivors, and aiming rays
/// (`!SCENERY`), while remaining solid to the spider, stranded spaceling,
/// evergreen wood, and fixtures.
pub(crate) const SPIDER_SURFACE_COLLISION: CollisionGroups =
    CollisionGroups::new(SPIDER_SURFACE, !BIRDS);

/// Collision group bit for the duck's dynamic hull and clearance queries so
/// standing `TANKS_DIGITS` ignore the duck (preventing impassable pinches
/// between raised Tanks hill crests and digit bottom bars) while loose
/// shell-blasted `TANKS_CELLS`, tanks, shells, hills, spider, and crows stay
/// physically solid to the duck.
pub(crate) const DUCK_BODY: u32 = 1 << 17;

/// Collision groups for the duck's dynamic hull: collides with every ordinary
/// body (including tanks, shells, loose blasted digit blocks, spider body, and
/// crows) while passing in front of spider-only frame/digit proxies and
/// standing `TANKS_DIGITS`.
pub(crate) const DUCK_COLLISION: CollisionGroups = CollisionGroups::new(DUCK_BODY, !SPIDER_SURFACE);

/// Collision groups for snow-only catchers: visible to snow/snowman bodies and
/// default `CollisionGroups::ALL` colliders, excluded from `DUCK_CLEARANCE_GROUPS`.
pub(crate) const SNOW_CATCH_COLLISION: CollisionGroups = CollisionGroups::new(SNOW_CATCH, u32::MAX);

/// Collision filter for duck ledge and clearance queries: sees all solid
/// terrain, walls, flaps, loose blasted digit blocks, and solid snowman tiers,
/// while ignoring snow-only catchers, spider-only frame/digit proxies, and
/// standing `TANKS_DIGITS` that cannot push a duck.
pub(crate) const DUCK_CLEARANCE_GROUPS: CollisionGroups =
    CollisionGroups::new(DUCK_BODY, !(SNOW_CATCH | SPIDER_SURFACE));

/// Exchange a closed bank for its drain panels, or back again. The
/// house pegs stay with the ground while there is still a bearing face.
/// Short-lived fixtures such as the test stand end with the old slab.
fn collect_floor_pins(
    world: &PhysicsWorld,
    range: std::ops::Range<u64>,
) -> Vec<(engine_rapier::world::JointId, Vec2, BodyId)> {
    let body = |id| BodyId::new(PhysicsId::new(id), BodyRole::PRIMARY);
    let mut pins = Vec::new();
    for old in range.map(body) {
        for pin in world.joints_on(old) {
            if let Some(joint) = world.connection(pin)
                && joint.root_body == old
                && (ids::canonical::EVERGREEN.contains(&joint.body.entity.value())
                    || ids::canonical::STRANDED_LAUNCH.contains(&joint.body.entity.value())
                    || ids::canonical::STRANDED_HEAVY_LAUNCH.contains(&joint.body.entity.value()))
                && pin == crate::evergreen::house_pin(joint.body)
                && let Some((at, _)) = world.connection_pose(pin)
            {
                pins.push((pin, at, old));
            }
        }
    }
    pins
}

fn rebind_floor_pins(
    world: &mut PhysicsWorld,
    pins: &[(engine_rapier::world::JointId, Vec2, BodyId)],
    after: std::ops::Range<u64>,
) -> Vec<(engine_rapier::world::JointId, Vec2, BodyId)> {
    let body = |id| BodyId::new(PhysicsId::new(id), BodyRole::PRIMARY);
    let mut rebound = Vec::new();
    for &(pin, at, old) in pins {
        for new in after.clone().map(body) {
            let collider = ColliderId::new(new.entity, ColliderRole::PRIMARY, 0);
            if world
                .nearest_boundary_point(collider, at)
                .is_some_and(|(p, _)| p.distance_to(at) < 0.01)
                && world
                    .motion(new)
                    .zip(world.motion(old))
                    .is_some_and(|(a, b)| (a.angle - b.angle).abs() < 0.01)
                && world.rebind_connection(pin, new).is_ok()
            {
                rebound.push((pin, at, new));
                break;
            }
        }
    }
    rebound
}

fn replace_floor(
    world: &mut PhysicsWorld,
    old: &KeptFloor,
    support: Option<Support<'_>>,
) -> KeptFloor {
    let slab = ids::canonical::ARENA_FLOOR.start;
    let panels = ids::canonical::ARENA_FLOOR.end - 2;
    let body = |id| BodyId::new(PhysicsId::new(id), BodyRole::PRIMARY);
    match (old, support) {
        (KeptFloor::Slabs(slabs), Some(Support::Panels(_))) if slabs.len() == 1 => {
            let pins = collect_floor_pins(world, slab..slab + 1);
            if !pins.is_empty() {
                // The spare IDs let us rebind a live joint without losing
                // its frames, damage or load. No step sees both floors.
                let floor = insert_floor(world, support, panels);
                rebind_floor_pins(world, &pins, panels..panels + 2);
                world.remove_entity(PhysicsId::new(slab));
                return floor;
            }
        }
        (KeptFloor::Panels(start), Some(Support::Slabs(slabs))) if slabs.len() == 1 => {
            let before = *start..*start + 2;
            let pins = collect_floor_pins(world, before.clone());
            if !pins.is_empty() {
                if *start == panels {
                    let floor = insert_floor(world, support, panels);
                    rebind_floor_pins(world, &pins, slab..slab + 1);
                    for old in before.map(body) {
                        world.remove_entity(old.entity);
                    }
                    return floor;
                }
                // Panels used the primary slab IDs (because no bank pins existed
                // when the event began). Stage the closing slab on a disjoint spare
                // ID first so live pins driven during rain survive the swap.
                let (min, max) = slabs[0];
                let stage = PhysicsId::new(panels);
                assert!(world.insert_body(
                    BodyId::new(stage, BodyRole::PRIMARY),
                    BodySpec {
                        kind: BodyKind::Fixed,
                        position: (min + max) * 0.5,
                        ..BodySpec::default()
                    },
                    &[ColliderSpec::cuboid(
                        ColliderId::new(stage, ColliderRole::PRIMARY, 0),
                        (max.x - min.x) * 0.5,
                        (max.y - min.y) * 0.5,
                    )],
                ));
                let staged = rebind_floor_pins(world, &pins, panels..panels + 1);
                for old in before.map(body) {
                    world.remove_entity(old.entity);
                }
                let floor = insert_floor(world, support, slab);
                rebind_floor_pins(world, &staged, slab..slab + 1);
                world.remove_entity(stage);
                return floor;
            }
        }
        _ => {
            if let Some(Support::Slabs(slabs)) = support
                && !slabs.is_empty()
            {
                let pins = collect_floor_pins(world, ids::canonical::ARENA_FLOOR);
                if !pins.is_empty() {
                    let used: Vec<u64> =
                        pins.iter().map(|(_, _, old)| old.entity.value()).collect();
                    if let Some(stage_raw) = ids::canonical::ARENA_FLOOR
                        .rev()
                        .find(|id| !used.contains(id))
                    {
                        let stage = PhysicsId::new(stage_raw);
                        let stage_body = BodyId::new(stage, BodyRole::PRIMARY);
                        world.remove_entity(stage);
                        assert!(world.insert_body(
                            stage_body,
                            BodySpec {
                                kind: BodyKind::Fixed,
                                position: Vec2::ZERO,
                                ..BodySpec::default()
                            },
                            &[],
                        ));
                        let mut staged = Vec::new();
                        for &(pin, at, _old) in &pins {
                            if world.rebind_connection(pin, stage_body).is_ok() {
                                staged.push((pin, at, stage_body));
                            }
                        }
                        for id in ids::canonical::ARENA_FLOOR {
                            if id != stage_raw {
                                world.remove_entity(PhysicsId::new(id));
                            }
                        }
                        let floor = insert_floor(world, support, slab);
                        rebind_floor_pins(world, &staged, slab..slab + slabs.len() as u64);
                        world.remove_entity(stage);
                        return floor;
                    }
                }
            }
        }
    }
    // Keep the ordinary removal and insertion order in every other visit.
    remove_floor(world);
    insert_floor(world, support, slab)
}

fn remove_floor(world: &mut PhysicsWorld) {
    for id in ids::canonical::ARENA_FLOOR {
        world.remove_entity(PhysicsId::new(id));
    }
}

/// The arena's own floor as `support` shapes it: fixed slabs, as Falling's
/// banks are, or moving panels.
fn insert_floor(
    world: &mut PhysicsWorld,
    support: Option<Support<'_>>,
    first_panel: u64,
) -> KeptFloor {
    match support {
        None => KeptFloor::None,
        Some(Support::Slabs(slabs)) => {
            assert!(slabs.len() <= ids::canonical::ARENA_FLOOR.count());
            for (index, (min, max)) in slabs.iter().enumerate() {
                let entity = PhysicsId::new(ids::canonical::ARENA_FLOOR.start + index as u64);
                assert!(world.insert_body(
                    BodyId::new(entity, BodyRole::PRIMARY),
                    BodySpec {
                        kind: BodyKind::Fixed,
                        position: (*min + *max) * 0.5,
                        ..BodySpec::default()
                    },
                    &[ColliderSpec::cuboid(
                        ColliderId::new(entity, ColliderRole::PRIMARY, 0),
                        (max.x - min.x) * 0.5,
                        (max.y - min.y) * 0.5
                    )],
                ));
            }
            KeptFloor::Slabs(slabs.to_vec())
        }
        Some(Support::Panels(floor)) => {
            floor.insert_panels_at(world, first_panel);
            KeptFloor::Panels(first_panel)
        }
    }
}

/// The world a visit, the events leasing its arena and the run's residents
/// simulate in, the owners that keep it, and the terrain a visit's character
/// left while an event held the arena.
#[derive(Default)]
pub(crate) struct ClockArena {
    world: Option<PhysicsWorld>,
    owners: Vec<Owner>,
    /// The terrain of a visit whose character left while an event held the
    /// arena. The visit's claim stays with it.
    pub vacant: Option<ArenaTerrain>,
    /// The floor kept under resting residents, as last built.
    floor: KeptFloor,
    /// While the resting residents have not fitted the view since a resize,
    /// the layout they last fitted, whose floor the arena keeps under them.
    fitted: Option<Layout>,
    /// What the last resize did to the resting residents.
    last_remap: Option<Remap>,
    surface_drives: Vec<engine_rapier::world::SurfaceDrive>,
    /// The last step's timings and populations.
    metrics: PhysicsStepMetrics,
    granted: u64,
    released: u64,
    refused: u64,
    steps: u64,
    worlds: u64,
}

impl ClockArena {
    pub fn world(&self) -> Option<&PhysicsWorld> {
        self.world.as_ref()
    }

    pub fn world_mut(&mut self) -> Option<&mut PhysicsWorld> {
        self.world.as_mut()
    }

    /// The world, while `owner` holds it. A visit that has let go no longer
    /// reaches the world residents keep after it.
    pub fn held(&self, owner: Owner) -> Option<&PhysicsWorld> {
        self.world.as_ref().filter(|_| self.holds(owner))
    }

    pub fn held_mut(&mut self, owner: Owner) -> Option<&mut PhysicsWorld> {
        if self.holds(owner) {
            self.world.as_mut()
        } else {
            None
        }
    }

    /// Nobody holds the arena, so there is no world.
    pub fn idle(&self) -> bool {
        self.owners.is_empty()
    }

    pub fn holds(&self, owner: Owner) -> bool {
        self.owners.contains(&owner)
    }

    /// The owners holding the arena, in the order they claimed it.
    pub fn owners(&self) -> &[Owner] {
        &self.owners
    }

    /// Whether the arena can take `owners` together, as [`admits`] says,
    /// unless a visit or an event is among them while the resting residents
    /// do not fit the view. Changes nothing.
    pub fn admissible(&self, owners: &[Owner]) -> Result<(), Unavailable> {
        if self.fitted.is_some() && owners.iter().any(|owner| !owner.resident()) {
            return Err(Unavailable::LayoutIncompatible);
        }
        admits(owners)
    }

    /// Whether the arena can take `owners` together, as
    /// [`ClockArena::admissible`] says, counting a refusal. Changes nothing
    /// else.
    pub fn admit(&mut self, owners: &[Owner]) -> Result<(), Unavailable> {
        self.admissible(owners).inspect_err(|_| self.refused += 1)
    }

    /// Counts a refusal made on the arena's behalf, as of an event that
    /// would use the floor while the resting residents do not fit the view.
    pub fn count_refusal(&mut self) {
        self.refused += 1;
    }

    /// Every claim is admitted before whatever asks for it changes anything.
    fn debug_assert_admitted(&self, owner: Owner) {
        if cfg!(debug_assertions) {
            let mut owners = self.owners.clone();
            owners.push(owner);
            assert!(
                self.admissible(&owners).is_ok(),
                "{owner:?} claims the arena beside {:?} unadmitted",
                self.owners
            );
        }
    }

    /// `owner` is the first to need a world and brings `world` with it.
    pub fn build(&mut self, owner: Owner, world: PhysicsWorld) -> &mut PhysicsWorld {
        assert!(self.idle(), "the arena has one world");
        self.debug_assert_admitted(owner);
        self.floor = KeptFloor::None;
        self.owners.push(owner);
        self.granted += 1;
        self.worlds += 1;
        self.world.insert(world)
    }

    /// `owner` joins the world another owner built.
    pub fn claim(&mut self, owner: Owner) -> &mut PhysicsWorld {
        assert!(!self.holds(owner), "{owner:?} already holds the arena");
        self.debug_assert_admitted(owner);
        let world = self
            .world
            .as_mut()
            .expect("a claim joins an existing world");
        self.owners.push(owner);
        self.granted += 1;
        world
    }

    /// An owner that brings no world of its own, as a resident or the spider
    /// does, claims the arena, building the world if nobody holds one.
    pub fn claim_resident(&mut self, owner: Owner, layout: Layout) -> &mut PhysicsWorld {
        if self.idle() {
            self.build(owner, PhysicsWorld::new(mechanics_config(layout)))
        } else {
            self.claim(owner)
        }
    }

    /// Ensures `owner` holds the arena, reusing an existing claim when a
    /// persistent resident structure (such as a standing launch monument)
    /// already holds it.
    pub fn ensure_resident(&mut self, owner: Owner, layout: Layout) -> &mut PhysicsWorld {
        if self.holds(owner) {
            self.world
                .as_mut()
                .expect("an existing claim keeps a world")
        } else {
            self.claim_resident(owner, layout)
        }
    }

    /// The soil's body takes the soil's current shape. The run calls this once
    /// per tick that moves time, just before the arena's step, where contacts
    /// with the soil form. Soil with material claims the arena the first time,
    /// and keeps it for the rest of the run.
    pub fn bind_soil(&mut self, soil: &mut SoilHabitat, layout: Layout) {
        if soil.accounting().added == 0 {
            return;
        }
        let world = if self.holds(Owner::Soil) {
            self.world.as_mut().expect("the soil's claim keeps a world")
        } else {
            self.claim_resident(Owner::Soil, layout)
        };
        soil.bind_current(world);
    }

    /// `owner` brings `world`, which becomes the arena's world as it is, with
    /// its contacts and settings. Residents that already keep a world move
    /// their bodies into it, which leaves only their contact history behind.
    /// With a jointed resident, the loose batch moves instead.
    pub fn adopt(&mut self, owner: Owner, mut world: PhysicsWorld) -> &mut PhysicsWorld {
        assert!(!self.holds(owner), "{owner:?} already holds the arena");
        self.debug_assert_admitted(owner);
        if self.holds(Owner::Evergreen) || self.holds(Owner::Stranded) {
            // Hinges, timber pins, and bolted launch/foundry structures belong
            // to this world. Falling brings only loose bars, banks and walls.
            self.floor = KeptFloor::None;
            let kept = self.claim(owner);
            let entities: Vec<_> = world.entity_ids().collect();
            let incoming_floor: Vec<u64> = entities
                .iter()
                .map(|id| id.value())
                .filter(|v| {
                    ids::canonical::ARENA_FLOOR.contains(v)
                        || ids::canonical::DRAIN_BANKS.contains(v)
                })
                .collect();
            let pins = collect_floor_pins(kept, ids::canonical::ARENA_FLOOR);
            let stage_id = if !pins.is_empty() {
                ids::canonical::ARENA_FLOOR
                    .rev()
                    .find(|id| !incoming_floor.contains(id))
            } else {
                None
            };
            let mut staged = Vec::new();
            if let Some(stage_raw) = stage_id {
                let stage_entity = PhysicsId::new(stage_raw);
                let stage_body = BodyId::new(stage_entity, BodyRole::PRIMARY);
                kept.remove_entity(stage_entity);
                assert!(kept.insert_body(
                    stage_body,
                    BodySpec {
                        kind: BodyKind::Fixed,
                        position: Vec2::ZERO,
                        ..Default::default()
                    },
                    &[],
                ));
                for &(pin, at, _old) in &pins {
                    if kept.rebind_connection(pin, stage_body).is_ok() {
                        staged.push((pin, at, stage_body));
                    }
                }
            }
            for id in ids::canonical::ARENA_FLOOR {
                if Some(id) != stage_id {
                    kept.remove_entity(PhysicsId::new(id));
                }
            }
            for entity in entities {
                assert!(
                    world.transfer_entity(entity, kept),
                    "a loose Falling entity"
                );
            }
            if let Some(stage_raw) = stage_id {
                for &(pin, at, stage_body) in &staged {
                    for &floor_raw in &incoming_floor {
                        let new_body = BodyId::new(PhysicsId::new(floor_raw), BodyRole::PRIMARY);
                        let collider = ColliderId::new(new_body.entity, ColliderRole::PRIMARY, 0);
                        if kept
                            .nearest_boundary_point(collider, at)
                            .is_some_and(|(p, _)| p.distance_to(at) < 0.01)
                            && kept
                                .motion(new_body)
                                .zip(kept.motion(stage_body))
                                .is_some_and(|(a, b)| (a.angle - b.angle).abs() < 0.01)
                            && kept.rebind_connection(pin, new_body).is_ok()
                        {
                            break;
                        }
                    }
                }
                kept.remove_entity(PhysicsId::new(stage_raw));
            }
            return kept;
        }
        if let Some(mut kept) = self.world.take() {
            let entities: Vec<_> = kept.entity_ids().collect();
            for entity in entities {
                // The adopted world brings its own floor.
                if ids::canonical::ARENA_FLOOR.contains(&entity.value()) {
                    continue;
                }
                assert!(
                    kept.transfer_entity(entity, &mut world),
                    "{entity:?} moves into the adopted world"
                );
            }
        }
        self.floor = KeptFloor::None;
        self.owners.push(owner);
        self.granted += 1;
        self.worlds += 1;
        self.world.insert(world)
    }

    /// `owner` lets go, if it held the arena. The last owner to leave takes the
    /// world with it. Otherwise only `owner`'s own bodies go.
    pub fn release(&mut self, owner: Owner) {
        if owner == Owner::Visit {
            assert!(
                self.vacant.is_none(),
                "vacant terrain keeps its visit's claim"
            );
        }
        let held = self.holds(owner);
        self.surface_drives
            .retain(|drive| !owner.declares(drive.collider.entity.value()));
        self.owners.retain(|other| *other != owner);
        self.released += u64::from(held);
        if self.owners.is_empty() {
            assert!(
                self.vacant.is_none(),
                "vacant terrain keeps its visit's claim"
            );
            self.world = None;
            self.floor = KeptFloor::None;
            self.fitted = None;
        } else if held {
            let world = self.world.as_mut().expect("a held arena");
            if owner == Owner::Visit {
                let bank_pins = collect_floor_pins(world, ids::canonical::DRAIN_BANKS);
                if !bank_pins.is_empty() {
                    let mut staged_banks = Vec::new();
                    for (idx, bank_raw) in ids::canonical::DRAIN_BANKS.enumerate() {
                        let old_body = BodyId::new(PhysicsId::new(bank_raw), BodyRole::PRIMARY);
                        if !bank_pins.iter().any(|(_, _, old)| *old == old_body) {
                            continue;
                        }
                        if let Some((min, max)) = world.body_solid_bounds(old_body) {
                            let floor_id =
                                PhysicsId::new(ids::canonical::ARENA_FLOOR.start + idx as u64);
                            let floor_body = BodyId::new(floor_id, BodyRole::PRIMARY);
                            world.remove_entity(floor_id);
                            assert!(world.insert_body(
                                floor_body,
                                BodySpec {
                                    kind: BodyKind::Fixed,
                                    position: (min + max) * 0.5,
                                    ..BodySpec::default()
                                },
                                &[ColliderSpec::cuboid(
                                    ColliderId::new(floor_id, ColliderRole::PRIMARY, 0),
                                    (max.x - min.x) * 0.5,
                                    (max.y - min.y) * 0.5,
                                )],
                            ));
                            staged_banks.push((old_body, floor_body));
                        }
                    }
                    for &(pin, _, old_body) in &bank_pins {
                        if let Some(&(_, floor_body)) =
                            staged_banks.iter().find(|&&(o, _)| o == old_body)
                        {
                            let _ = world.rebind_connection(pin, floor_body);
                        }
                    }
                }
            }
            let owned: Vec<_> = world
                .entity_ids()
                .filter(|id| owner.declares(id.value()))
                .collect();
            for id in owned {
                world.remove_entity(id);
            }
            if (owner.rests()
                || matches!(owner, Owner::Event(ClockEventKind::Tanks) | Owner::Visit))
                && !self.owners.iter().any(|owner| owner.rests())
                && !(self.owners.contains(&Owner::Visit)
                    && self.owners.contains(&Owner::Event(ClockEventKind::Tanks)))
            {
                remove_floor(world);
                self.floor = KeptFloor::None;
                // Nothing left beyond the view.
                self.fitted = None;
            }
        }
    }

    /// The vacant terrain and the world it stands in, borrowed together.
    pub fn vacant_with_world(&mut self) -> Option<(&mut ArenaTerrain, &mut PhysicsWorld)> {
        Some((self.vacant.as_mut()?, self.world.as_mut()?))
    }

    /// A resting owner holds the arena, which keeps a floor under it.
    pub fn keeps_floor(&self) -> bool {
        self.owners.iter().any(|owner| owner.rests())
    }

    /// The resting residents have not fitted the view since a resize.
    pub fn layout_incompatible(&self) -> bool {
        self.fitted.is_some()
    }

    /// The layout of the floor under resting residents: the view's, unless
    /// they have not fitted it since a resize, when it is the one they last
    /// fitted.
    pub fn floor_layout(&self, view: Layout) -> Layout {
        self.fitted.unwrap_or(view)
    }

    /// The arena's part of a resize to `floor`'s layout from `previous`, once
    /// visits and events have finished and only residents hold it. A resting
    /// resident that lies beyond the new view's edges moves in just far
    /// enough to lie within them, and one whose bottom lies under the face
    /// rests on the floor and rises or sinks as far as the floor does. Each
    /// keeps its angle and motion, so the world creates, heals and resets
    /// nothing. What lies on the face stays. Soil keeps its coordinates and
    /// accounts what a narrower view loses.
    ///
    /// A resident that could only move by landing in another resident, in
    /// `floor` or in the face, or that is wider than the view, cannot move.
    /// The arena then declines the remap and keeps the world exactly as it
    /// was, with the floor of the layout its residents last fitted. The view
    /// shows the part of that world within its bounds, and the arena takes no
    /// visit or event that uses the floor until a resize the residents fit,
    /// or until the last of them leaves.
    pub fn remap(&mut self, floor: FloorGeometry, previous: Layout) -> Remap {
        let layout = floor.layout();
        let Some(world) = &mut self.world else {
            return *self.last_remap.insert(Remap::Exact);
        };
        debug_assert!(
            self.owners.iter().all(|owner| owner.resident()),
            "a resize finishes visits and events first: {:?}",
            self.owners
        );
        // The floor the residents rest on, and how far the new one lies above
        // it.
        let rested = self.fitted.unwrap_or(previous);
        let rise = layout.floor_y - rested.floor_y;
        // Each resting body's box, and how far it moves to lie within the view
        // and on the floor.
        let mut bodies = Vec::new();
        let mut fits = true;
        for owner in self.owners.iter().filter(|owner| owner.rests()) {
            let first = bodies.len();
            for range in owner.ranges() {
                for id in range.clone() {
                    let body = BodyId::new(PhysicsId::new(id), BodyRole::PRIMARY);
                    // The root plate is a mass sensor. It must take the same
                    // translation as the solids hinged to it.
                    let Some((min, max)) = world.body_solid_bounds(body).or_else(|| {
                        let at = world.motion(body)?.position;
                        Some((at, at))
                    }) else {
                        continue;
                    };
                    fits &= max.x - min.x <= layout.bounds_max.x - layout.bounds_min.x;
                    let across = if min.x < layout.bounds_min.x {
                        layout.bounds_min.x - min.x
                    } else {
                        (layout.bounds_max.x - max.x).min(0.0)
                    };
                    let up = if min.y < rested.face_origin.y {
                        rise
                    } else {
                        0.0
                    };
                    bodies.push((body, min, max, Vec2::new(across, up)));
                }
            }
            if *owner == Owner::Evergreen {
                // Move the assembly as a unit, including fallen wood.
                // The crown is behind the digits, the root ball on the floor.
                let parts = &mut bodies[first..];
                let left = parts.iter().map(|p| p.1.x).fold(f32::INFINITY, f32::min);
                let right = parts
                    .iter()
                    .map(|p| p.2.x)
                    .fold(f32::NEG_INFINITY, f32::max);
                let across =
                    (layout.bounds_min.x - left).max(0.) + (layout.bounds_max.x - right).min(0.);
                fits &= right - left <= layout.bounds_max.x - layout.bounds_min.x;
                for part in parts {
                    part.3 = Vec2::new(across, rise);
                }
            }
        }
        // Resting bodies in contact overlap by the solver's allowed error, a
        // thousandth of its length unit. Ten times that is a landing.
        let slack = world.length_unit() * 0.01;
        let meet = |(a_min, a_max): (Vec2, Vec2), (b_min, b_max): (Vec2, Vec2)| {
            a_max.x.min(b_max.x) - a_min.x.max(b_min.x) > slack
                && a_max.y.min(b_max.y) - a_min.y.max(b_min.y) > slack
        };
        let landed =
            |&(_, min, max, shift): &(BodyId, Vec2, Vec2, Vec2)| (min + shift, max + shift);
        let slabs: Vec<_> = floor.support().collect();
        let [face_bottom, face_top] = layout.digit_band();
        let face = (
            Vec2::new(layout.face_origin.x, face_bottom),
            Vec2::new(
                layout.face_origin.x + FACE_WIDTH_UNITS * layout.pitch,
                face_top,
            ),
        );
        // Each body that moves lands clear of the floor and of every body that
        // moves otherwise, and one that moves with the floor clear of the face.
        // Bodies that move together, as a stack does, keep their places to
        // each other. Boxes stand in for shapes, so a remap can decline balls
        // that would have come in clear, but never lands one in another.
        fits &= bodies
            .iter()
            .filter(|body| body.3 != Vec2::ZERO)
            .all(|moving| {
                let place = landed(moving);
                !slabs.iter().any(|slab| meet(place, *slab))
                    && (moving.3.y == 0.0
                        || Owner::Evergreen.declares(moving.0.entity.value())
                        || !meet(place, face))
                    && !bodies
                        .iter()
                        .any(|other| other.3 != moving.3 && meet(place, landed(other)))
            });
        let remap = if fits {
            let mut moved = 0;
            for &(body, _, _, shift) in bodies.iter().filter(|body| body.3 != Vec2::ZERO) {
                let motion = world.motion(body).expect("a resting resident's body");
                assert!(world.set_pose(body, motion.position + shift, motion.angle, false));
                moved += 1;
            }
            self.fitted = None;
            if moved == 0 {
                Remap::Exact
            } else {
                Remap::Clamped { moved }
            }
        } else {
            self.fitted.get_or_insert(previous);
            Remap::Declined
        };
        self.last_remap = Some(remap);
        if !matches!(remap, Remap::Declined) {
            // The residents rest on the new floor now, so the world has it at
            // once, not only from the next tick's binding: a resize that moves
            // the floor leaves the old one where the residents have gone.
            self.bind_floor(None, floor);
        }
        remap
    }

    /// The floor under resting residents takes the shape of what actually
    /// supports them now. The run calls this once per tick that moves time,
    /// just before the arena's step. A visit's terrain is the floor while the
    /// visit holds the arena, so the arena keeps none of its own. Otherwise
    /// an event with its own floor is the floor: Rain's course or panels, or
    /// Meltdown's or Aquarium's panels. Otherwise the ordinary `floor` is,
    /// open at the drain or closed. A floor that closes at once, as Rain's
    /// panels do when Rain finishes part-way open, can appear under a resident
    /// resting below its surface, and the solver lifts the resident out.
    /// True when a Duck visit is sharing Tanks' raised hills without course
    /// slabs of its own, so the arena keeps the closed room floor beneath the
    /// hills even if no resting resident holds the arena.
    fn needs_tanks_hill_floor(&self, event: Option<&ActiveEvent>) -> bool {
        self.holds(Owner::Visit)
            && matches!(event, Some(ActiveEvent::Tanks(tanks)) if tanks.has_own_terrain())
    }

    pub fn bind_floor(&mut self, event: Option<&ActiveEvent>, floor: FloorGeometry) {
        let keep = self.keeps_floor() || self.needs_tanks_hill_floor(event);
        if !keep {
            if !matches!(self.floor, KeptFloor::None)
                && let Some(world) = self.world.as_mut()
            {
                remove_floor(world);
                self.floor = KeptFloor::None;
            }
            return;
        }
        let slabs: Vec<_>;
        let visit_owns_floor = self.holds(Owner::Visit) && !self.needs_tanks_hill_floor(event);
        let support = if visit_owns_floor {
            None
        } else {
            match event {
                Some(ActiveEvent::Rain(rain)) => match rain.course() {
                    Some(course) => {
                        slabs = course.slabs();
                        Some(Support::Slabs(&slabs))
                    }
                    None => rain.responsive_floor().map(Support::Panels),
                },
                Some(ActiveEvent::Meltdown(event)) => event.floor.as_ref().map(Support::Panels),
                Some(ActiveEvent::Aquarium(event)) => Some(Support::Panels(&event.floor)),
                _ => {
                    slabs = floor.support().collect();
                    Some(Support::Slabs(&slabs))
                }
            }
        };
        let world = self.world.as_mut().expect("a held arena");
        match (support, &self.floor) {
            (None, KeptFloor::None) => {}
            (Some(Support::Panels(floor)), KeptFloor::Panels(start)) => {
                floor.move_panels_at(world, *start);
            }
            (Some(Support::Slabs(slabs)), KeptFloor::Slabs(kept)) if slabs == kept.as_slice() => {}
            _ => {
                self.floor = replace_floor(world, &self.floor, support);
            }
        }
    }

    /// Surface drives for this tick's step, which applies them once.
    pub fn queue_drives(&mut self, drives: Vec<engine_rapier::world::SurfaceDrive>) {
        self.surface_drives.extend(drives);
    }

    /// The arena's one rigid step this tick, whoever holds it, residents with
    /// nobody else included. Nothing else steps the arena's world.
    pub fn step(&mut self, dt: f32) {
        self.metrics = PhysicsStepMetrics::default();
        if self.world.is_none() {
            return;
        }
        #[cfg(debug_assertions)]
        self.audit();
        let world = self.world.as_mut().expect("a held arena");
        if has_snow(&self.owners) {
            crate::events::snow::prepare_contacts(world);
        } else if self
            .owners
            .contains(&Owner::Event(ClockEventKind::NightSky))
        {
            crate::events::night_sky::prepare_contacts(world);
        }
        self.metrics = world.step_with_surface_drives(dt, &self.surface_drives);
        self.surface_drives.clear();
        self.steps += 1;
    }

    /// The arena's integrity, checked before each step in debug builds. Its
    /// owners are distinct, within the claim limits and admitted together.
    /// The world's identities and Rapier's objects name each other one to
    /// one. Every entity belongs to exactly one owner holding the arena, by
    /// the identities it declares, or to the floor kept under resting
    /// owners while no visit's terrain is one. Each owner has no more than
    /// its budget, joints included.
    #[cfg(debug_assertions)]
    fn audit(&self) {
        let world = self.world.as_ref().expect("a held arena");
        for (index, owner) in self.owners.iter().enumerate() {
            assert!(
                !self.owners[index + 1..].contains(owner),
                "{owner:?} holds the arena twice"
            );
        }
        assert!(self.owners.len() <= MAX_ARENA_CLAIMS, "{:?}", self.owners);
        assert!(
            self.admissible(&self.owners).is_ok(),
            "{:?} hold the arena unadmitted",
            self.owners
        );
        if let Some(fault) = world.identity_fault() {
            panic!("the arena's identities: {fault}");
        }
        let tanks_hill_floor = self.holds(Owner::Visit)
            && self.holds(Owner::Event(ClockEventKind::Tanks))
            && !world.entity_ids().any(|e| {
                let v = e.value();
                ids::canonical::COURSE.contains(&v) || ids::canonical::HURDLES.contains(&v)
            });
        let floor = (self.keeps_floor() && !self.holds(Owner::Visit)) || tanks_hill_floor;
        for entity in world.entity_ids() {
            let id = entity.value();
            #[cfg(test)]
            if ids::canonical::TEST_OBSTACLES.contains(&id) {
                continue;
            }
            if ids::canonical::ARENA_FLOOR.contains(&id) {
                assert!(floor, "floor {id} with no resting owner on it");
                continue;
            }
            match self
                .owners
                .iter()
                .filter(|owner| owner.declares(id))
                .count()
            {
                0 => panic!("entity {id} belongs to no owner of {:?}", self.owners),
                1 => {}
                _ => panic!("entity {id} has two owners"),
            }
        }
        let (populations, floor) = self.populations();
        for (owner, population) in self.owners.iter().zip(&populations) {
            let budget = owner.in_arena(&self.owners);
            assert!(
                population.within(budget),
                "{owner:?} has {population:?}, more than {budget:?}"
            );
        }
        assert!(
            floor.within(FLOOR_BUDGET),
            "the floor has {floor:?}, more than {FLOOR_BUDGET:?}"
        );
    }

    /// What each owner holding the arena has in its world, in the order they
    /// claimed it, and what the floor kept under resting owners has. An
    /// entity no owner declares counts for nobody, and a joint counts for the
    /// owner of the entity it is named by.
    fn populations(&self) -> (Vec<Population>, Population) {
        let mut owners = vec![Population::NONE; self.owners.len()];
        let mut floor = Population::NONE;
        let Some(world) = &self.world else {
            return (owners, floor);
        };
        let mut tally = |entity: PhysicsId, add: fn(&mut Population)| {
            let id = entity.value();
            if ids::canonical::ARENA_FLOOR.contains(&id) {
                add(&mut floor);
            } else if let Some(index) = self.owners.iter().position(|owner| owner.declares(id)) {
                add(&mut owners[index]);
            }
        };
        for body in world.body_ids() {
            tally(body.entity, |population| population.bodies += 1);
        }
        for collider in world.collider_ids() {
            tally(collider.entity, |population| population.colliders += 1);
        }
        for joint in world.joint_ids() {
            tally(joint.entity, |population| population.joints += 1);
        }
        (owners, floor)
    }

    /// This tick's step's timings and populations, or none on a tick that
    /// did not step the arena.
    pub fn metrics(&self) -> PhysicsStepMetrics {
        self.metrics
    }

    pub fn accounting(&self) -> ArenaAccounting {
        let world = self.world.as_ref();
        ArenaAccounting {
            claims: self.owners.len(),
            residents: self.owners.iter().filter(|owner| owner.resident()).count(),
            bodies: world.map_or(0, PhysicsWorld::body_count),
            colliders: world.map_or(0, PhysicsWorld::collider_count),
            joints: world.map_or(0, PhysicsWorld::joint_count),
            granted: self.granted,
            released: self.released,
            refused: self.refused,
            steps: self.steps,
            worlds: self.worlds,
            layout_incompatible: self.layout_incompatible(),
            last_remap: self.last_remap,
        }
    }

    /// What the arena publishes: its accounting, what each of its owners and
    /// its floor have in its world, its last step and its limits.
    pub fn state(&self) -> ClockArenaState {
        let (populations, floor) = self.populations();
        let micros = |time: Duration| time.as_micros() as u64;
        let metrics = self.metrics;
        ClockArenaState {
            evergreen: None,
            additional_evergreens: Vec::new(),
            accounting: self.accounting(),
            claims: self
                .owners
                .iter()
                .zip(populations)
                .map(|(&owner, population)| ClockArenaClaim {
                    owner: owner.into(),
                    resident: owner.resident(),
                    population,
                    budget: owner.in_arena(&self.owners),
                })
                .collect(),
            floor,
            last_step: (self.steps > 0).then(|| ClockArenaStep {
                wall_us: micros(metrics.wall_time),
                collision_detection_us: micros(metrics.collision_detection_time),
                solver_us: micros(metrics.solver_time),
                ccd_substeps: metrics.ccd_substeps,
                active_bodies: metrics.active_bodies,
                sleeping_bodies: metrics.sleeping_bodies,
                candidate_pairs: metrics.candidate_pairs,
                contact_pairs: metrics.contact_pairs,
                contacts: metrics.contacts,
            }),
            limits: ClockArenaLimits {
                claims: MAX_ARENA_CLAIMS,
                residents: MAX_RESIDENT_CLAIMS,
                capacity: capacity(&self.owners),
            },
        }
    }
}

/// The rigid world the run's events are simulating, whoever is using it.
///
/// That is the run's arena unless an event simulates in its own world:
/// Falling's or Explosion's before a player joins, Meltdown's water lab, or
/// Rain's floats. Residents such as soil stay in the arena meanwhile, apart
/// from that event. `visit` says whether a visit exists, because Rain's floats
/// stop being canonical as soon as one does, before its first step has built
/// the arena. The parts are taken as separate borrows rather than through
/// `ClockState` because callers hold the soil and the plants at the same time.
pub(crate) fn canonical_world<'a>(
    event: &'a Option<ActiveEvent>,
    visit: bool,
    arena: &'a ClockArena,
) -> Option<&'a PhysicsWorld> {
    match event {
        Some(event) if event.simulates_apart(visit) => event.own_world(),
        _ => arena.world(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replace_floor_preserves_house_pin_driven_onto_primary_panels() {
        use engine_material::{Beam, Connection, WOOD};
        use engine_rapier::world::{AnchorSpec, PhysicsWorldConfig};

        let layout = Layout::new(4. / 3.);
        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::new(0., -engine_rapier::SURFACE_GRAVITY),
            ..Default::default()
        });
        let slabs = [(
            Vec2::new(layout.bounds_min.x, layout.floor_y - 2.),
            Vec2::new(layout.bounds_max.x, layout.floor_y),
        )];
        let kept = replace_floor(&mut world, &KeptFloor::None, Some(Support::Slabs(&slabs)));
        let panels = ResponsiveFloor::new(crate::floor::responsive::FloorShape::clock(layout), 0.0);
        // No pins yet: panels reuse the primary ARENA_FLOOR.start IDs.
        let kept = replace_floor(&mut world, &kept, Some(Support::Panels(&panels)));
        assert!(matches!(
            kept,
            KeptFloor::Panels(start) if start == ids::canonical::ARENA_FLOOR.start
        ));

        // Drive a grove-owned house_pin onto the left panel during the event.
        let panel_body = BodyId::new(
            PhysicsId::new(ids::canonical::ARENA_FLOOR.start),
            BodyRole::PRIMARY,
        );
        let wood_entity = PhysicsId::new(ids::canonical::EVERGREEN.start + 1);
        let wood = BodyId::new(wood_entity, BodyRole::PRIMARY);
        let x = layout.bounds_min.x + 2.0;
        assert!(world.insert_body(
            wood,
            BodySpec {
                position: Vec2::new(x, layout.floor_y + 0.25),
                ..Default::default()
            },
            &[ColliderSpec::cuboid(
                ColliderId::new(wood_entity, ColliderRole::PRIMARY, 0),
                0.25,
                0.25,
            )],
        ));
        let pin = crate::evergreen::house_pin(wood);
        assert!(
            world
                .insert_anchor(
                    pin,
                    AnchorSpec {
                        support: panel_body,
                        body: wood,
                        at: Vec2::new(x, layout.floor_y),
                        axis: Vec2::Y,
                        connection: Connection::new(WOOD, Beam::new(0.1, 0.1, 0.5)).unwrap(),
                    },
                )
                .is_ok()
        );

        // Closing back to the single slab must preserve and rebind the house_pin.
        let kept = replace_floor(&mut world, &kept, Some(Support::Slabs(&slabs)));
        assert!(matches!(kept, KeptFloor::Slabs(_)));
        let joint = world
            .connection(pin)
            .expect("house_pin must survive panel->slab transition");
        assert!(joint.failure.is_none());
        assert_eq!(
            joint.root_body,
            BodyId::new(
                PhysicsId::new(ids::canonical::ARENA_FLOOR.start),
                BodyRole::PRIMARY,
            )
        );
        assert_eq!(joint.body, wood);
    }

    #[test]
    fn the_arena_takes_everything_clock_ships_beside_soil_and_one_fixture() {
        for kind in ClockEventKind::ALL {
            if kind == ClockEventKind::Tanks {
                assert_eq!(
                    admits(&[
                        Owner::Event(kind),
                        Owner::Visit,
                        Owner::Crow,
                        Owner::Spider,
                        Owner::Stranded,
                        Owner::Soil,
                        Owner::Fixture(0),
                    ]),
                    Ok(())
                );
                assert_eq!(
                    admits(&[Owner::Event(kind), Owner::Chess]),
                    Err(Unavailable::Capacity),
                    "Chess remains excluded from Tanks"
                );
                continue;
            }
            let owners = [
                Owner::Visit,
                Owner::Event(kind),
                Owner::Soil,
                Owner::Fixture(0),
            ];
            assert_eq!(admits(&owners), Ok(()), "{kind:?}");
            let owners = [
                Owner::Visit,
                Owner::Event(kind),
                Owner::Crow,
                Owner::Stranded,
                Owner::Chess,
                Owner::Soil,
                Owner::Fixture(0),
            ];
            assert_eq!(admits(&owners), Ok(()), "{kind:?}");
            // A second fixture leaves no room for the largest events.
            let owners = [
                Owner::Visit,
                Owner::Event(kind),
                Owner::Fixture(0),
                Owner::Fixture(1),
            ];
            let largest = matches!(
                kind,
                ClockEventKind::Snow
                    | ClockEventKind::Evergreen
                    | ClockEventKind::Aquarium
                    | ClockEventKind::Explosion
                    | ClockEventKind::Coins
                    | ClockEventKind::Meltdown
            );
            let refused = largest.then_some(Unavailable::Capacity);
            assert_eq!(admits(&owners).err(), refused, "{kind:?}");
        }
        // Soil's place is reserved among the residents.
        let fixtures: Vec<_> = (0..MAX_RESIDENT_CLAIMS as u8).map(Owner::Fixture).collect();
        assert_eq!(admits(&fixtures[..MAX_RESIDENT_CLAIMS - 1]), Ok(()));
        assert_eq!(admits(&fixtures), Err(Unavailable::Residents));
    }

    #[test]
    fn the_chess_visits_room_is_kept_for_it_whoever_else_holds_the_arena() {
        // Its board, its duck and its crow, each a body with one collider.
        assert_eq!(Owner::Chess.budget(), Population::new(3, 3));
        // Outside the duel, whoever may hold the arena may hold it beside a
        // visit to the board, and nobody takes the room the visit needs.
        let fixtures = [Owner::Fixture(0), Owner::Fixture(1), Owner::Fixture(2)];
        for kind in ClockEventKind::ALL {
            if kind == ClockEventKind::Tanks {
                continue;
            }
            for visit in [false, true] {
                for others in [&[][..], &[Owner::Spider], &[Owner::Crow, Owner::Stranded]] {
                    for count in 0..=fixtures.len() {
                        let mut owners = vec![Owner::Event(kind)];
                        owners.extend(visit.then_some(Owner::Visit));
                        owners.extend(others);
                        owners.extend(&fixtures[..count]);
                        let without = admits(&owners);
                        owners.push(Owner::Chess);
                        assert_eq!(admits(&owners), without, "{owners:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn fallings_bars_and_walls_fit_beside_a_stranded_spaceling_and_two_fixtures() {
        // With no visit, the arena keeps its floor under them all and Falling
        // puts up its walls, and the crow's room is kept too. The two fixture
        // owners a run can start with leave the bars room beside the
        // spaceling. A third, which nothing starts, does not, and Falling then
        // falls in a world of its own.
        let mut owners = vec![
            Owner::Stranded,
            Owner::Crow,
            Owner::Event(ClockEventKind::Falling),
            Owner::Fixture(0),
            Owner::Fixture(1),
        ];
        assert_eq!(admits(&owners), Ok(()));
        owners.push(Owner::Fixture(2));
        assert_eq!(admits(&owners), Err(Unavailable::Capacity));
    }

    #[test]
    fn a_refusal_is_counted_and_changes_nothing_else() {
        let mut arena = ClockArena::default();
        let fixtures: Vec<_> = (0..MAX_RESIDENT_CLAIMS as u8).map(Owner::Fixture).collect();
        assert_eq!(
            arena.admit(&fixtures),
            Err(Unavailable::Residents),
            "soil's place is reserved"
        );
        assert_eq!(
            arena.accounting(),
            ArenaAccounting {
                refused: 1,
                ..ArenaAccounting::default()
            }
        );
        assert!(arena.idle());
    }

    /// A box of fixture 0's at `center`, as a resting resident with any
    /// shape would be.
    fn resident_box(arena: &mut ClockArena, slot: u64, center: Vec2, half: Vec2) -> BodyId {
        let entity = PhysicsId::new(ids::canonical::FIXTURE_OWNER_BALLS[0][0].start + slot);
        let body = BodyId::new(entity, BodyRole::PRIMARY);
        let world = arena.world_mut().expect("the fixture's world");
        assert!(world.insert_body(
            body,
            BodySpec {
                position: center,
                ..BodySpec::default()
            },
            &[ColliderSpec::cuboid(
                ColliderId::new(entity, ColliderRole::PRIMARY, 0),
                half.x,
                half.y
            )],
        ));
        body
    }

    #[test]
    fn pins_follow_both_halves_of_the_floor_only_at_the_same_height() {
        use crate::floor::responsive::FloorShape;
        use engine_material::{Beam, Connection, WOOD};
        use engine_rapier::world::{AnchorSpec, JointId, JointRole};

        let layout = Layout::new(4. / 3.);
        let mut arena = ClockArena::default();
        arena.claim_resident(Owner::Evergreen, layout);
        let plain = FloorGeometry::closed(layout);
        arena.bind_floor(None, plain);
        let slab = BodyId::new(
            PhysicsId::new(ids::canonical::ARENA_FLOOR.start),
            BodyRole::PRIMARY,
        );
        let points = [-4., 4., 8.].map(|x| Vec2::new(x, layout.floor_y));
        let [left, right, temporary] = std::array::from_fn(|i| {
            let at = points[i];
            let entity = PhysicsId::new(ids::canonical::EVERGREEN.start + i as u64);
            let body = BodyId::new(entity, BodyRole::PRIMARY);
            let timber = engine_rapier::tree::LooseWood {
                body,
                half: Vec2::new(0.25, 0.25),
                rounded: false,
            };
            assert!(timber.insert(
                arena.world_mut().unwrap(),
                BodySpec {
                    position: at + Vec2::Y * 0.25,
                    ..BodySpec::default()
                }
            ));
            let pin = if i < 2 {
                crate::evergreen::house_pin(body)
            } else {
                JointId::new(body.entity, JointRole::new(1))
            };
            let spec = AnchorSpec {
                support: slab,
                body,
                at,
                axis: Vec2::Y,
                connection: Connection::new(WOOD, Beam::new(0.15, 0.15, 0.5)).unwrap(),
            };
            arena.world_mut().unwrap().insert_anchor(pin, spec).unwrap();
            pin
        });
        let original = std::mem::take(&mut arena.floor);
        let world = arena.world_mut().unwrap();
        world.step(1. / 60.);
        let pins = [left, right];
        let before = pins.map(|pin| world.connection(pin).unwrap());
        let shape = FloorShape::clock(layout);
        let panels = ResponsiveFloor::new(shape, 0.);
        let moving = replace_floor(world, &original, Some(Support::Panels(&panels)));
        let KeptFloor::Panels(first) = moving else {
            panic!("missing panels")
        };
        assert!(!world.contains_body(slab));
        assert!(world.connection(temporary).is_none());
        for (i, pin) in pins.into_iter().enumerate() {
            let now = world.connection(pin).unwrap();
            assert_eq!(now.root_body.entity.value(), first + i as u64);
            assert_eq!(before[i].load, now.load);
            assert_eq!(before[i].connection, now.connection);
            assert!(world.connection_pose(pin).unwrap().0.distance_to(points[i]) < 1e-4);
        }
        let slabs: Vec<_> = plain.support().collect();
        let fixed = replace_floor(world, &moving, Some(Support::Slabs(&slabs)));
        for pin in pins {
            assert_eq!(world.connection(pin).unwrap().root_body, slab);
        }
        let lower = ResponsiveFloor::new(
            FloorShape {
                floor_y: shape.floor_y - 0.07,
                ..shape
            },
            0.,
        );
        replace_floor(world, &fixed, Some(Support::Panels(&lower)));
        for pin in pins {
            assert!(world.connection(pin).is_none());
        }
    }

    #[test]
    fn a_resize_brings_residents_in_together_or_keeps_the_world_as_it_was() {
        // Every view from 5:9 to 9:4 is 136 m wide, so the views narrow here
        // from the 4:1 strip's 242 m.
        let (wide, narrow, narrower) = (Layout::new(4.0), Layout::new(3.0), Layout::new(1.0));
        let mut arena = ClockArena::default();
        assert_eq!(
            arena.remap(FloorGeometry::closed(narrow), wide),
            Remap::Exact,
            "no world"
        );
        arena.claim_resident(Owner::Soil, wide);
        arena.claim_resident(Owner::Fixture(0), wide);
        // One box resting on another, overlapping it, both beyond the right
        // edge of the narrower view. They move together.
        let half = Vec2::new(2.0, 2.0);
        let lower = resident_box(&mut arena, 0, Vec2::new(100.0, 0.0), half);
        let upper = resident_box(&mut arena, 1, Vec2::new(100.0, 3.0), half);
        assert_eq!(
            arena.remap(FloorGeometry::closed(narrow), wide),
            Remap::Clamped { moved: 2 }
        );
        let world = arena.world().expect("the world");
        let at = |body| world.motion(body).expect("a resident").position;
        let edge = narrow.bounds_max.x - half.x;
        for (body, y) in [(lower, 0.0), (upper, 3.0)] {
            assert!(
                at(body).distance_to(Vec2::new(edge, y)) < 1e-4,
                "{:?}",
                at(body)
            );
        }
        assert!(!arena.layout_incompatible());

        // A resident wider than the view cannot come in, so nothing moves.
        let wide_box = resident_box(&mut arena, 2, Vec2::new(0.0, 20.0), Vec2::new(75.0, 1.0));
        let poses = |arena: &ClockArena| {
            let world = arena.world().expect("the world");
            [lower, upper, wide_box].map(|body| world.motion(body).expect("a resident").position)
        };
        let before = poses(&arena);
        assert_eq!(
            arena.remap(FloorGeometry::closed(narrower), narrow),
            Remap::Declined
        );
        assert_eq!(poses(&arena), before);
        assert!(arena.layout_incompatible());
        assert_eq!(
            arena.floor_layout(narrower).bounds_max.x,
            narrow.bounds_max.x
        );
        assert_eq!(
            arena.admissible(&[Owner::Soil, Owner::Fixture(0), Owner::Visit]),
            Err(Unavailable::LayoutIncompatible)
        );
        assert_eq!(
            arena.admissible(&[Owner::Soil, Owner::Fixture(0), Owner::Fixture(1)]),
            Ok(())
        );
        // A further resize that still does not fit keeps the layout the
        // residents last fitted.
        assert_eq!(
            arena.remap(FloorGeometry::closed(Layout::new(0.6)), narrower),
            Remap::Declined
        );
        assert_eq!(
            arena.floor_layout(narrower).bounds_max.x,
            narrow.bounds_max.x
        );
        assert_eq!(arena.accounting().last_remap, Some(Remap::Declined));
        // Without its resting residents the world fits any view.
        arena.release(Owner::Fixture(0));
        assert!(!arena.layout_incompatible());
        assert_eq!(arena.admissible(&[Owner::Soil, Owner::Visit]), Ok(()));
    }

    #[test]
    fn a_resize_that_moves_the_floor_carries_what_rests_on_it() {
        // A shorter room has its floor higher: the HyperPixel's floor lies
        // above the cabinet's, and the 4:1 strip's above that.
        let (before, raised, higher) = (
            Layout::new(4.0 / 3.0),
            Layout::new(800.0 / 480.0),
            Layout::new(4.0),
        );
        let mut arena = ClockArena::default();
        arena.claim_resident(Owner::Soil, before);
        arena.claim_resident(Owner::Fixture(0), before);
        // A stack of two boxes 12 m tall on the floor under the face, and a
        // box on the face.
        let half = Vec2::new(2.0, 2.0);
        let lower = resident_box(&mut arena, 0, Vec2::new(0.0, before.floor_y + 2.01), half);
        let upper = resident_box(
            &mut arena,
            1,
            Vec2::new(0.0, before.floor_y + 8.0),
            Vec2::new(2.0, 4.2),
        );
        let on_face = resident_box(
            &mut arena,
            2,
            Vec2::new(0.0, before.digit_band()[1] + 2.0),
            half,
        );
        let poses = |arena: &ClockArena| {
            let world = arena.world().expect("the world");
            [lower, upper, on_face].map(|body| world.motion(body).expect("a resident").position)
        };
        let start = poses(&arena);
        assert_eq!(
            arena.remap(FloorGeometry::closed(raised), before),
            Remap::Clamped { moved: 2 }
        );
        let rise = Vec2::new(0.0, raised.floor_y - before.floor_y);
        assert_eq!(
            poses(&arena),
            [start[0] + rise, start[1] + rise, start[2]],
            "the stack rises with the floor, and the face keeps its box"
        );
        assert!(!arena.layout_incompatible());

        // A floor that would lift the stack into the face cannot carry it, so
        // nothing moves, and the residents keep the floor they rest on.
        let carried = poses(&arena);
        assert_eq!(
            arena.remap(FloorGeometry::closed(higher), raised),
            Remap::Declined
        );
        assert_eq!(poses(&arena), carried);
        assert!(arena.layout_incompatible());
        assert_eq!(arena.floor_layout(higher).floor_y, raised.floor_y);
    }

    /// Debug builds catch a claim nobody admitted.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "unadmitted")]
    fn a_claim_beyond_the_arenas_capacity_fails_in_debug_builds() {
        let mut arena = ClockArena::default();
        arena.claim_resident(Owner::Fixture(0), Layout::new(1.0));
        arena.claim(Owner::Visit);
        arena.claim(Owner::Event(ClockEventKind::Meltdown));
        arena.claim_resident(Owner::Fixture(1), Layout::new(1.0));
    }
}

pub(crate) mod ids {
    /// The one shared arena, which the visit and its leasing events all insert
    /// into. Disjoint except for the aliases noted below, which the
    /// `canonical_entity_ranges_are_disjoint` test holds.
    pub(crate) mod canonical {
        use std::ops::Range;

        use engine_rapier::world::PhysicsId;

        use crate::{
            arena_fixture::{MAX_FIXTURE_BALLS, MAX_FIXTURES},
            digits::{DIGIT_SLOT_COUNT, SegmentKind},
            events::{
                duck::planner::MAX_SURFACES,
                explosion::MAX_EXPLOSION_CELLS,
                meltdown::MAX_MELTDOWN_CELLS,
                tanks::{MAX_BLOCKS, MAX_PIECES, MAX_SURVIVOR_BODIES},
            },
        };

        /// The duck character itself.
        pub(crate) const DUCK: Range<u64> = 1..2;
        /// Default pit and hurdle geometry, used when there is no course.
        pub(crate) const HURDLES: Range<u64> = 100..100 + MAX_SURFACES as u64;
        /// The floor the arena keeps under resting residents while no visit's
        /// terrain is one: slabs, a course's surfaces or two moving panels.
        pub(crate) const ARENA_FLOOR: Range<u64> = 800..800 + MAX_SURFACES as u64;
        /// Obstacle-course surfaces. A surface's index is recovered by
        /// subtracting this range's start, so the two must stay adjacent.
        pub(crate) const COURSE: Range<u64> = 1000..1000 + MAX_SURFACES as u64;
        /// Falling's two drain banks. Deliberately inside `COURSE`: a
        /// drain-joined player is given a fabricated two-surface course whose
        /// indices address these already-present bodies rather than inserting
        /// its own. See `DuckEvent::new_drain_player`.
        pub(crate) const DRAIN_BANKS: Range<u64> = 1000..1002;
        /// Responsive floor panels. Moved clear of `COURSE` so that the two are
        /// provably disjoint instead of merely never co-resident.
        pub(crate) const RESPONSIVE_PANELS: Range<u64> = 1900..1902;
        /// The boundary a player or brain needs behind the entrance.
        pub(crate) const ENTRANCE_WALL: Range<u64> = 2000..2001;
        /// The boundary a brain-driven visit keeps at the far end. Its doorway
        /// opens with the exit. Drain-joined visits have players, never brains.
        pub(crate) const FAR_WALL: Range<u64> = 2001..2002;
        /// Falling's standalone side walls. Deliberately overlaps
        /// `ENTRANCE_WALL` and `FAR_WALL`: a drain-joined player inherits
        /// Falling's left wall instead of inserting its own. See
        /// `DuckEvent::insert_entrance_wall`.
        pub(crate) const FALLING_WALLS: Range<u64> = 2000..2002;
        /// Falling's side walls while its batch falls in the arena beside the
        /// residents, with no visit's terrain to bound it.
        pub(crate) const FALLING_ARENA_WALLS: Range<u64> = 2002..2004;
        /// The two hinged door flaps.
        pub(crate) const FLAPS: Range<u64> = 2100..2102;
        /// Falling's bars: `DIGIT_SLOT_COUNT` slots of `SegmentKind::ALL`.
        pub(crate) const FALLING_SEGMENTS: Range<u64> =
            3001..3001 + (DIGIT_SLOT_COUNT * SegmentKind::ALL.len()) as u64;
        /// Falling's AM/PM letters.
        pub(crate) const FALLING_LETTERS: Range<u64> = 3032..3032 + DIGIT_SLOT_COUNT as u64;
        /// Meltdown's released cells.
        pub(crate) const MELTDOWN_CELLS: Range<u64> = 4001..4001 + MAX_MELTDOWN_CELLS as u64;
        /// Explosion's scattered cells.
        pub(crate) const EXPLOSION_CELLS: Range<u64> = 5001..5001 + MAX_EXPLOSION_CELLS as u64;
        /// Coins' pieces: Explosion's batch, round.
        pub(crate) const COIN_CELLS: Range<u64> = 5501..5501 + MAX_EXPLOSION_CELLS as u64;
        /// Aquarium's lower liner, a second moving floor.
        pub(crate) const AQUARIUM_LINER: Range<u64> = 6001..6003;
        /// Aquarium's solid digit compound.
        pub(crate) const AQUARIUM_DIGITS: Range<u64> = 6100..6101;
        /// Tanks' digit compound, which shells burst on.
        pub(crate) const TANKS_DIGITS: Range<u64> = 6200..6201;
        /// The digit cells Tanks' shells have knocked loose.
        pub(crate) const TANKS_CELLS: Range<u64> = 6400..6400 + MAX_BLOCKS as u64;
        /// The pieces Tanks' losers blow apart into.
        pub(crate) const TANKS_PIECES: Range<u64> = 6300..6300 + MAX_PIECES as u64;
        /// The losers' spacelings that get out, then their escape pods, by
        /// side.
        pub(crate) const TANKS_SURVIVORS: Range<u64> = 6320..6320 + MAX_SURVIVOR_BODIES as u64;
        /// The arena fixture's balls, `MAX_FIXTURE_BALLS` for each of its
        /// owners.
        pub(crate) const FIXTURE_BALLS: Range<u64> =
            7001..7001 + (MAX_FIXTURES * MAX_FIXTURE_BALLS) as u64;
        /// Each fixture owner's share of `FIXTURE_BALLS`.
        pub(crate) static FIXTURE_OWNER_BALLS: [[Range<u64>; 1]; MAX_FIXTURES] = {
            let mut owners = [const { [0..0] }; MAX_FIXTURES];
            let mut index = 0;
            while index < MAX_FIXTURES {
                let start = FIXTURE_BALLS.start + (index * MAX_FIXTURE_BALLS) as u64;
                owners[index] = [start..start + MAX_FIXTURE_BALLS as u64];
                index += 1;
            }
            owners
        };
        /// The spider's body.
        pub(crate) const SPIDER: Range<u64> = 8001..8002;
        /// The frame the spider climbs: the two side rails, the ceiling on
        /// either side of its hatch, and the beam above the hatch.
        pub(crate) const SPIDER_FRAME: Range<u64> = 8010..8015;
        /// The spider's proxies for the digit surfaces, by the proxy table's
        /// index.
        pub(crate) const SPIDER_SURFACES: Range<u64> =
            8100..8100 + crate::spider::MAX_PROXIES as u64;
        /// The crows' bodies, by member.
        pub(crate) const CROW: Range<u64> = 8501..8501 + crate::crow::MAX_CROWS as u64;
        /// The crow's perches, one on top of each digit column, by column.
        pub(crate) const CROW_PERCHES: Range<u64> = 8510..8510 + crate::crow::PERCH_COLUMNS as u64;
        /// Solid compound collider of anchored lit digit cells for a controlled Joust crow.
        pub(crate) const CROW_DIGITS: Range<u64> = 8540..8541;
        /// The magpie's body, which comes for the coins.
        pub(crate) const MAGPIE: Range<u64> = 8601..8602;
        /// A stranded spaceling's body.
        pub(crate) const STRANDED: Range<u64> = 8701..8702;
        /// The auxiliary jet a stranded survivor can take from its pod.
        pub(crate) const STRANDED_THRUSTER: Range<u64> = 8702..8703;
        /// A stranded spaceling's perches: the digit block it stands on, and
        /// the one it is going to.
        pub(crate) const STRANDED_PERCHES: Range<u64> =
            8710..8710 + crate::stranded::PERCHES as u64;
        /// Elevated timber launch trestle, guides, propellant tank, and boards.
        pub(crate) const STRANDED_LAUNCH: Range<u64> = 8720..8732;
        /// Elevated Tier-2 heavy launch trestle, gantry, crawler sled, heavy
        /// booster, heavy tank, foundry, blast canopy, alloy ingots, feedstock
        /// blocks, and orbital recovery capsule.
        pub(crate) const STRANDED_HEAVY_LAUNCH: Range<u64> = 8740..8760;
        /// The chess board, packed or set up.
        pub(crate) const CHESS_BOARD: Range<u64> = 8801..8802;
        /// The duck that carries the chess board in and out, and plays at it.
        pub(crate) const CHESS_DUCK: Range<u64> = 8802..8803;
        /// The crow that flies in to play at the chess board.
        pub(crate) const CHESS_CROW: Range<u64> = 8803..8804;
        /// Fireside Cocoa: the stone hearth, the visiting duck and the visiting crow.
        pub(crate) const COCOA_HEARTH: Range<u64> = 8810..8811;
        pub(crate) const COCOA_DUCK: Range<u64> = 8811..8812;
        pub(crate) const COCOA_CROW: Range<u64> = 8812..8813;
        /// Santa Duck's visit body and persistent wrapped presents.
        pub(crate) const SANTA_DUCK: Range<u64> = 8820..8821;
        pub(crate) const PRESENTS: Range<u64> = 8821..8821 + crate::presents::MAX_PRESENTS as u64;
        /// The temporary fence, followed by one identity per member of the flock.
        pub(crate) const SHEEP_FENCE: Range<u64> = 8830..8831;
        pub(crate) const SHEEP: Range<u64> = 8831..8831 + crate::events::sheep::FLOCK as u64;
        /// Night Sky: molten meteorites, live digit colliders, and interior sky walls.
        pub(crate) const NIGHT_SKY_METEORITES: Range<u64> = 8840..8842;
        pub(crate) const NIGHT_SKY_DIGITS: Range<u64> = 8842..8843;
        pub(crate) const NIGHT_SKY_WALLS: Range<u64> = 8843..8844;
        /// Each tree has a separate range for its soil, root plate and wood.
        pub(crate) const EVERGREEN: Range<u64> =
            10_000..10_000 + crate::evergreen::BUDGET.bodies as u64;
        /// A fixed square for each occupied cell, by digit slot and cell.
        /// Only those with loose wood need one after the pilot leaves.
        pub(crate) const WOOD_LEDGES: Range<u64> =
            EVERGREEN.end..EVERGREEN.end + crate::fonts::MAX_DIGIT_CELLS as u64;
        /// A single batch of snow with a compound of live face cells, plus
        /// an optional deep-storm packed snowbank compound and solid snowman tiers.
        pub(crate) const SNOW: Range<u64> = 11_000..11_000 + crate::events::snow::LIMIT as u64;
        pub(crate) const SNOW_DIGITS: Range<u64> = 11_300..11_301;
        pub(crate) const SNOW_DRIFT: Range<u64> = 11_301..11_302;
        pub(crate) const SNOWMAN: Range<u64> =
            11_302..11_302 + crate::events::snow::SNOWMAN_TIERS as u64;
        /// The duel, its monotonic material allocator and reserved conversion tail.
        pub(crate) const TANKS: Range<u64> = 20_000..60_000;
        /// Retained soil, the one resident today that outlives its admitting
        /// event.
        pub(crate) const SOIL: Range<u64> = 900_001..900_002;
        /// Obstacles unit tests drop into a visit's arena, which belong to no
        /// owner.
        #[cfg(test)]
        pub(crate) const TEST_OBSTACLES: Range<u64> = 9000..9100;

        /// The body of course surface `index`.
        pub(crate) fn course_surface(index: usize) -> PhysicsId {
            debug_assert!(index < MAX_SURFACES, "course surface {index}");
            PhysicsId::new(COURSE.start + index as u64)
        }

        /// The ids of a course's first `count` surfaces, for asking whether a
        /// contact is with the real floor.
        pub(crate) fn course_surfaces(count: usize) -> Range<u64> {
            debug_assert!(count <= MAX_SURFACES, "{count} course surfaces");
            COURSE.start..COURSE.start + count as u64
        }

        /// Which course surface `entity` is, if any. The drain banks read as
        /// surfaces 0 and 1, which is what lets a drain-joined player stand on
        /// them.
        pub(crate) fn course_surface_index(entity: PhysicsId) -> Option<usize> {
            COURSE
                .contains(&entity.value())
                .then(|| (entity.value() - COURSE.start) as usize)
        }
    }

    #[cfg(test)]
    mod tests {
        use std::ops::Range;

        use engine_rapier::world::PhysicsId;

        use super::canonical::*;
        use crate::{
            arena_fixture::MAX_FIXTURE_BALLS,
            digits::{DIGIT_SLOT_COUNT, SegmentId, SegmentKind},
            events::duck::planner::MAX_SURFACES,
        };

        /// Canonical ranges permitted to overlap, each because one owner
        /// deliberately addresses another's bodies.
        const ALIASES: &[(Range<u64>, Range<u64>)] = &[
            (COURSE, DRAIN_BANKS),
            (ENTRANCE_WALL, FALLING_WALLS),
            (FAR_WALL, FALLING_WALLS),
        ];

        /// Every canonical range, named for the assertion message.
        const CANONICAL: &[(&str, Range<u64>)] = &[
            ("DUCK", DUCK),
            ("HURDLES", HURDLES),
            ("ARENA_FLOOR", ARENA_FLOOR),
            ("COURSE", COURSE),
            ("DRAIN_BANKS", DRAIN_BANKS),
            ("RESPONSIVE_PANELS", RESPONSIVE_PANELS),
            ("ENTRANCE_WALL", ENTRANCE_WALL),
            ("FAR_WALL", FAR_WALL),
            ("FALLING_WALLS", FALLING_WALLS),
            ("FALLING_ARENA_WALLS", FALLING_ARENA_WALLS),
            ("FLAPS", FLAPS),
            ("FALLING_SEGMENTS", FALLING_SEGMENTS),
            ("FALLING_LETTERS", FALLING_LETTERS),
            ("MELTDOWN_CELLS", MELTDOWN_CELLS),
            ("EXPLOSION_CELLS", EXPLOSION_CELLS),
            ("COIN_CELLS", COIN_CELLS),
            ("SNOW", SNOW),
            ("SNOW_DIGITS", SNOW_DIGITS),
            ("SNOW_DRIFT", SNOW_DRIFT),
            ("SNOWMAN", SNOWMAN),
            ("TANKS", TANKS),
            ("AQUARIUM_LINER", AQUARIUM_LINER),
            ("AQUARIUM_DIGITS", AQUARIUM_DIGITS),
            ("TANKS_DIGITS", TANKS_DIGITS),
            ("TANKS_CELLS", TANKS_CELLS),
            ("TANKS_PIECES", TANKS_PIECES),
            ("TANKS_SURVIVORS", TANKS_SURVIVORS),
            ("FIXTURE_BALLS", FIXTURE_BALLS),
            ("EVERGREEN", EVERGREEN),
            ("WOOD_LEDGES", WOOD_LEDGES),
            ("SPIDER", SPIDER),
            ("SPIDER_FRAME", SPIDER_FRAME),
            ("SPIDER_SURFACES", SPIDER_SURFACES),
            ("CROW", CROW),
            ("CROW_PERCHES", CROW_PERCHES),
            ("CROW_DIGITS", CROW_DIGITS),
            ("MAGPIE", MAGPIE),
            ("STRANDED", STRANDED),
            ("STRANDED_THRUSTER", STRANDED_THRUSTER),
            ("STRANDED_PERCHES", STRANDED_PERCHES),
            ("STRANDED_LAUNCH", STRANDED_LAUNCH),
            ("STRANDED_HEAVY_LAUNCH", STRANDED_HEAVY_LAUNCH),
            ("CHESS_BOARD", CHESS_BOARD),
            ("CHESS_DUCK", CHESS_DUCK),
            ("CHESS_CROW", CHESS_CROW),
            ("COCOA_HEARTH", COCOA_HEARTH),
            ("COCOA_DUCK", COCOA_DUCK),
            ("COCOA_CROW", COCOA_CROW),
            ("SANTA_DUCK", SANTA_DUCK),
            ("PRESENTS", PRESENTS),
            ("SHEEP_FENCE", SHEEP_FENCE),
            ("SHEEP", SHEEP),
            ("NIGHT_SKY_METEORITES", NIGHT_SKY_METEORITES),
            ("NIGHT_SKY_DIGITS", NIGHT_SKY_DIGITS),
            ("NIGHT_SKY_WALLS", NIGHT_SKY_WALLS),
            ("SOIL", SOIL),
            ("TEST_OBSTACLES", TEST_OBSTACLES),
        ];

        fn overlaps(a: &Range<u64>, b: &Range<u64>) -> bool {
            a.start < b.end && b.start < a.end
        }

        #[test]
        fn canonical_entity_ranges_are_disjoint() {
            for (index, (name, range)) in CANONICAL.iter().enumerate() {
                assert!(range.start < range.end, "{name} is an empty id range");
                for (other_name, other) in &CANONICAL[index + 1..] {
                    let declared = ALIASES
                        .iter()
                        .any(|(a, b)| (a == range && b == other) || (a == other && b == range));
                    assert!(
                        !overlaps(range, other) || declared,
                        "canonical id ranges {name} ({range:?}) and {other_name} \
                         ({other:?}) overlap without a declared alias"
                    );
                }
            }
        }

        #[test]
        fn the_declared_aliases_are_the_ones_that_actually_overlap() {
            // An alias that stopped overlapping is a stale exemption, and would
            // hide a real collision if those ranges ever moved back together.
            for (a, b) in ALIASES {
                assert!(
                    overlaps(a, b),
                    "declared alias {a:?}/{b:?} no longer overlaps"
                );
            }
        }

        #[test]
        fn each_fixture_owner_has_its_own_share_of_the_fixtures_identities() {
            let mut next = FIXTURE_BALLS.start;
            for [share] in &FIXTURE_OWNER_BALLS {
                assert_eq!(share.start, next);
                assert_eq!(share.end - share.start, MAX_FIXTURE_BALLS as u64);
                next = share.end;
            }
            assert_eq!(next, FIXTURE_BALLS.end);
        }

        #[test]
        fn course_surfaces_and_their_bodies_convert_both_ways() {
            // The course producer, both ledge paths, supported_surface and
            // Meltdown's floor test all go through these three functions.
            for index in 0..MAX_SURFACES {
                let id = course_surface(index);
                assert_eq!(course_surface_index(id), Some(index));
                assert!(course_surfaces(index + 1).contains(&id.value()));
                assert!(!course_surfaces(index).contains(&id.value()));
            }
            for bank in DRAIN_BANKS {
                assert!(
                    course_surface_index(PhysicsId::new(bank)).is_some(),
                    "a drain bank must read as a course surface"
                );
            }
            for (name, range) in CANONICAL {
                if *range == COURSE || *range == DRAIN_BANKS {
                    continue;
                }
                for id in range.clone() {
                    assert_eq!(
                        course_surface_index(PhysicsId::new(id)),
                        None,
                        "{name} entity {id} reads as a course surface"
                    );
                }
            }
        }

        #[test]
        fn falling_gives_every_slot_and_segment_its_own_id_inside_its_ranges() {
            let mut seen = std::collections::BTreeSet::new();
            for slot in 0..DIGIT_SLOT_COUNT {
                for kind in SegmentKind::ALL {
                    let digit_slot = slot as u8;
                    let id = crate::physics::body_id(SegmentId { digit_slot, kind }).entity;
                    assert!(
                        FALLING_SEGMENTS.contains(&id.value()),
                        "slot {slot} {kind:?} falls outside the declared range"
                    );
                    assert!(seen.insert(id), "slot {slot} {kind:?} reuses {id:?}");
                }
                let id = crate::physics::letter_body_id(slot).entity;
                assert!(
                    FALLING_LETTERS.contains(&id.value()),
                    "letter {slot} falls outside the declared range"
                );
                assert!(seen.insert(id), "letter {slot} reuses {id:?}");
            }
        }
    }
}
