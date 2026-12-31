pub(crate) mod aquarium;
pub(crate) mod cell_swap;
pub(crate) mod cocoa;
mod color_cycle;
pub(crate) mod digit_slide;
pub(crate) mod duck;
pub(crate) mod explosion;
pub(crate) mod falling;
pub(crate) mod life;
pub(crate) mod marquee;
pub(crate) mod meltdown;
pub(crate) mod month;
pub(crate) mod new_year;
pub(crate) mod night_sky;
pub(crate) mod santa;
pub(crate) mod sheep;
pub(crate) mod slot_machine;
pub(crate) mod snow;
pub(crate) mod tanks;
#[cfg(test)]
mod tests;

use engine_common::{
    ClockEventKind, ClockEventProfile, ClockEventTrigger, ClockEvents, ClockLifePreset,
};
use rand::{Rng, SeedableRng, rngs::StdRng};

use crate::{ClockReading, DisplaySnapshot, SegmentState, arena::ClockArena, layout::Layout};
use color_cycle::ColorCycle;
pub use color_cycle::{COLOR_CYCLE_TICKS, DigitPalette};
use digit_slide::{DIGIT_SLIDE_TICKS, DigitSlideEvent};
use duck::DUCK_TICKS;
use explosion::ExplosionEvent;
use falling::FallingEvent;
pub use falling::{FALLING_TICKS, REFORMING_TICKS};
use marquee::{MARQUEE_TICKS, MarqueeEvent};
use meltdown::{DRAINING_TICKS, MELTING_TICKS, MeltdownEvent, REFILLING_TICKS};
use slot_machine::{SLOT_MACHINE_TICKS, SlotMachineEvent};

pub const FIXED_HZ: u32 = 60;
pub const COOLDOWN_TICKS: u64 = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventLifecycle {
    Idle,
    Active,
    Cooldown,
}

impl EventLifecycle {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Active => "active",
            Self::Cooldown => "cooldown",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventPhase {
    Falling,
    Reforming,
    Cycling,
    Melting,
    Draining,
    Opening,
    Evolving,
    Rewinding,
    Running,
    Exiting,
    Resetting,
    Presenting,
    Sliding,
    Spinning,
    Swapping,
    Reconciling,
    Raining,
    Growing,
    Snowing,
    Clearing,
    Warning,
    Exploding,
    Filling,
    Swimming,
    Minting,
    Cascading,
    Gathering,
    Raising,
    BeamDown,
    Settling,
    Fighting,
    FinishingShots,
    BlowingUp,
    Aftermath,
    BeamUp,
    Withdrawing,
    // A visit to the chess board's, besides Opening and Clearing.
    Arriving,
    Placing,
    Playing,
    Closing,
    Leaving,
}

impl From<engine_common::ClockChessPhase> for EventPhase {
    fn from(phase: engine_common::ClockChessPhase) -> Self {
        use engine_common::ClockChessPhase as Chess;
        match phase {
            Chess::Arriving => Self::Arriving,
            Chess::Opening => Self::Opening,
            Chess::Placing => Self::Placing,
            Chess::Playing => Self::Playing,
            Chess::Clearing => Self::Clearing,
            Chess::Closing => Self::Closing,
            Chess::Leaving => Self::Leaving,
        }
    }
}

impl EventPhase {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Falling => "falling",
            Self::Reforming => "reforming",
            Self::Cycling => "cycling",
            Self::Melting => "melting",
            Self::Draining => "draining",
            Self::Opening => "opening",
            Self::Evolving => "evolving",
            Self::Rewinding => "rewinding",
            Self::Running => "running",
            Self::Exiting => "exiting",
            Self::Resetting => "resetting",
            Self::Presenting => "presenting",
            Self::Sliding => "sliding",
            Self::Spinning => "spinning",
            Self::Swapping => "swapping",
            Self::Reconciling => "reconciling",
            Self::Raining => "raining",
            Self::Growing => "growing",
            Self::Snowing => "snowing",
            Self::Clearing => "clearing",
            Self::Warning => "warning",
            Self::Exploding => "exploding",
            Self::Filling => "filling",
            Self::Swimming => "swimming",
            Self::Minting => "minting",
            Self::Cascading => "cascading",
            Self::Gathering => "gathering",
            Self::Raising => "raising",
            Self::BeamDown => "beam-down",
            Self::Settling => "settling",
            Self::Fighting => "fighting",
            Self::FinishingShots => "finishing-shots",
            Self::BlowingUp => "blowing-up",
            Self::Aftermath => "aftermath",
            Self::BeamUp => "beam-up",
            Self::Withdrawing => "withdrawing",
            Self::Arriving => "arriving",
            Self::Placing => "placing",
            Self::Playing => "playing",
            Self::Closing => "closing",
            Self::Leaving => "leaving",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventEffect {
    DigitGeometry,
    Appearance,
    Arena,
    Content,
}

impl EventEffect {
    /// Whether the event moves, reshapes or replaces what the digits show.
    /// Such an event waits while the time is unknown (#257), since it would
    /// only play over `--:--`. The rest of the scene carries on.
    pub const fn waits_for_the_time(self) -> bool {
        matches!(self, Self::DigitGeometry | Self::Content)
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DigitGeometry => "digit-geometry",
            Self::Appearance => "appearance",
            Self::Arena => "arena",
            Self::Content => "content",
        }
    }
}

pub struct EventDefinition {
    pub kind: ClockEventKind,
    pub trigger: ClockEventTrigger,
    pub effect: EventEffect,
    /// How long it lasts on the cabinet. `duration_ticks` gives it on another
    /// display, where what was made for the room's old pull takes the room's
    /// pace.
    pub duration_ticks: u64,
    /// Automatic reuse delay measured from completion or cancellation.
    pub cooldown_ticks: u64,
}

impl EventDefinition {
    /// These events claim physical floor geometry, either privately or shared
    /// with a duck visit. Face-only animations do not claim the arena.
    pub const fn uses_floor(&self) -> bool {
        matches!(
            self.kind,
            ClockEventKind::Falling
                | ClockEventKind::Meltdown
                | ClockEventKind::Duck
                | ClockEventKind::Snow
                | ClockEventKind::Evergreen
                | ClockEventKind::Rain
                | ClockEventKind::Explosion
                | ClockEventKind::Aquarium
                | ClockEventKind::Coins
                | ClockEventKind::Tanks
                | ClockEventKind::Cocoa
                | ClockEventKind::Santa
                | ClockEventKind::CountingSheep
                | ClockEventKind::NightSky
        )
    }
}

/// How long `kind` lasts at `layout`: its catalog length, with what was made
/// for the room's old pull at the room's pace there.
pub(crate) fn duration_ticks(kind: ClockEventKind, layout: Layout) -> u64 {
    match kind {
        ClockEventKind::Falling => {
            layout.room_ticks(FALLING_TICKS) + layout.room_ticks(REFORMING_TICKS)
        }
        ClockEventKind::Meltdown => meltdown::Lengths::at(layout).total(),
        ClockEventKind::DigitSlide => layout.room_ticks(DIGIT_SLIDE_TICKS),
        ClockEventKind::Rain => crate::rain::rain_ticks(layout),
        ClockEventKind::Aquarium => aquarium::aquarium_ticks(layout),
        ClockEventKind::Spider => layout.room_ticks(crate::spider::visit::SPIDER_TICKS),
        _ => EVENT_CATALOG[kind as usize].duration_ticks,
    }
}

pub const EVENT_CATALOG: [EventDefinition; ClockEventKind::ALL.len()] = [
    EventDefinition {
        kind: ClockEventKind::Falling,
        trigger: ClockEventTrigger::Periodic,
        effect: EventEffect::DigitGeometry,
        duration_ticks: FALLING_TICKS + REFORMING_TICKS,
        cooldown_ticks: 30 * 60,
    },
    EventDefinition {
        kind: ClockEventKind::ColorCycle,
        trigger: ClockEventTrigger::Periodic,
        effect: EventEffect::Appearance,
        duration_ticks: COLOR_CYCLE_TICKS,
        cooldown_ticks: 15 * 60,
    },
    EventDefinition {
        kind: ClockEventKind::Meltdown,
        trigger: ClockEventTrigger::Periodic,
        effect: EventEffect::DigitGeometry,
        duration_ticks: MELTING_TICKS + DRAINING_TICKS + REFILLING_TICKS,
        cooldown_ticks: 40 * 60,
    },
    EventDefinition {
        kind: ClockEventKind::Duck,
        trigger: ClockEventTrigger::Periodic,
        effect: EventEffect::Arena,
        duration_ticks: DUCK_TICKS,
        cooldown_ticks: 30 * 60,
    },
    EventDefinition {
        kind: ClockEventKind::Marquee,
        trigger: ClockEventTrigger::Periodic,
        effect: EventEffect::Content,
        duration_ticks: MARQUEE_TICKS,
        cooldown_ticks: 20 * 60,
    },
    EventDefinition {
        kind: ClockEventKind::DigitSlide,
        trigger: ClockEventTrigger::TimeChange,
        effect: EventEffect::DigitGeometry,
        duration_ticks: DIGIT_SLIDE_TICKS,
        cooldown_ticks: COOLDOWN_TICKS,
    },
    EventDefinition {
        kind: ClockEventKind::Rain,
        trigger: ClockEventTrigger::Periodic,
        effect: EventEffect::Arena,
        duration_ticks: crate::rain::RAIN_TICKS,
        cooldown_ticks: 45 * 60,
    },
    EventDefinition {
        kind: ClockEventKind::Crow,
        trigger: ClockEventTrigger::Periodic,
        effect: EventEffect::Appearance,
        duration_ticks: crate::crow::CROW_TICKS,
        cooldown_ticks: 30 * 60,
    },
    EventDefinition {
        kind: ClockEventKind::Explosion,
        trigger: ClockEventTrigger::Periodic,
        effect: EventEffect::DigitGeometry,
        duration_ticks: explosion::EXPLOSION_TICKS,
        cooldown_ticks: 45 * 60,
    },
    EventDefinition {
        kind: ClockEventKind::Aquarium,
        trigger: ClockEventTrigger::Periodic,
        effect: EventEffect::Arena,
        duration_ticks: aquarium::AQUARIUM_TICKS,
        cooldown_ticks: 45 * 60,
    },
    EventDefinition {
        kind: ClockEventKind::CellSwap,
        trigger: ClockEventTrigger::Periodic,
        effect: EventEffect::DigitGeometry,
        duration_ticks: cell_swap::CELL_SWAP_MAX_TICKS,
        cooldown_ticks: 20 * 60,
    },
    EventDefinition {
        kind: ClockEventKind::Grass,
        trigger: ClockEventTrigger::Periodic,
        effect: EventEffect::Arena,
        duration_ticks: crate::grass::INTRODUCTION_TICKS,
        cooldown_ticks: crate::grass::SEED_COOLDOWN_TICKS,
    },
    EventDefinition {
        kind: ClockEventKind::SlotMachine,
        trigger: ClockEventTrigger::Periodic,
        effect: EventEffect::DigitGeometry,
        duration_ticks: SLOT_MACHINE_TICKS,
        cooldown_ticks: 30 * 60,
    },
    EventDefinition {
        kind: ClockEventKind::Spider,
        trigger: ClockEventTrigger::Periodic,
        effect: EventEffect::Arena,
        duration_ticks: crate::spider::visit::SPIDER_TICKS,
        cooldown_ticks: 30 * 60,
    },
    EventDefinition {
        kind: ClockEventKind::Coins,
        trigger: ClockEventTrigger::Periodic,
        effect: EventEffect::DigitGeometry,
        duration_ticks: explosion::COINS_TICKS,
        cooldown_ticks: 45 * 60,
    },
    EventDefinition {
        kind: ClockEventKind::Tanks,
        trigger: ClockEventTrigger::Periodic,
        effect: EventEffect::Arena,
        duration_ticks: tanks::MAX_TICKS,
        cooldown_ticks: tanks::REUSE_TICKS,
    },
    EventDefinition {
        kind: ClockEventKind::Chess,
        trigger: ClockEventTrigger::Periodic,
        effect: EventEffect::Arena,
        duration_ticks: crate::chess::VISIT_TICKS,
        cooldown_ticks: crate::chess::REUSE_TICKS,
    },
    EventDefinition {
        kind: ClockEventKind::Snow,
        trigger: ClockEventTrigger::Periodic,
        effect: EventEffect::Arena,
        duration_ticks: snow::DEEP_TICKS,
        cooldown_ticks: 45 * 60,
    },
    EventDefinition {
        kind: ClockEventKind::Evergreen,
        trigger: ClockEventTrigger::Periodic,
        effect: EventEffect::Arena,
        duration_ticks: crate::evergreen::GROW_TICKS + snow::TICKS,
        cooldown_ticks: 45 * 60,
    },
    EventDefinition {
        kind: ClockEventKind::Cocoa,
        trigger: ClockEventTrigger::Periodic,
        effect: EventEffect::Arena,
        duration_ticks: cocoa::VISIT_TICKS,
        cooldown_ticks: cocoa::REUSE_TICKS,
    },
    EventDefinition {
        kind: ClockEventKind::Life,
        trigger: ClockEventTrigger::Periodic,
        effect: EventEffect::DigitGeometry,
        duration_ticks: life::MAX_TICKS,
        cooldown_ticks: 120 * FIXED_HZ as u64,
    },
    EventDefinition {
        kind: ClockEventKind::Santa,
        trigger: ClockEventTrigger::Calendar,
        effect: EventEffect::Arena,
        duration_ticks: santa::VISIT_TICKS,
        cooldown_ticks: santa::REUSE_TICKS,
    },
    EventDefinition {
        kind: ClockEventKind::NewYear,
        trigger: ClockEventTrigger::Calendar,
        effect: EventEffect::DigitGeometry,
        duration_ticks: new_year::TOTAL_TICKS,
        cooldown_ticks: new_year::REUSE_TICKS,
    },
    EventDefinition {
        kind: ClockEventKind::CountingSheep,
        trigger: ClockEventTrigger::Periodic,
        effect: EventEffect::Arena,
        duration_ticks: sheep::VISIT_TICKS,
        cooldown_ticks: 120 * FIXED_HZ as u64,
    },
    EventDefinition {
        kind: ClockEventKind::Calendar,
        trigger: ClockEventTrigger::Periodic,
        effect: EventEffect::Content,
        duration_ticks: month::TOTAL_TICKS,
        cooldown_ticks: 60 * FIXED_HZ as u64,
    },
    EventDefinition {
        kind: ClockEventKind::NightSky,
        trigger: ClockEventTrigger::Periodic,
        effect: EventEffect::Arena,
        duration_ticks: night_sky::NIGHT_SKY_TICKS,
        cooldown_ticks: night_sky::REUSE_TICKS,
    },
];

pub(super) struct EventContext<'a> {
    pub segments: &'a mut [SegmentState],
    pub surfaces: &'a mut crate::digit_surfaces::SurfaceLedger,
    pub display: DisplaySnapshot,
    pub layout: Layout,
    pub floor: crate::floor::FloorGeometry,
}

/// An event owns its local phase and temporary resources. Dropping the variant
/// releases them; ClockState restores the face on every completion/cancellation.
pub(super) enum ActiveEvent {
    Falling(FallingEvent),
    ColorCycle(ColorCycle),
    Meltdown(Box<MeltdownEvent>),
    Marquee(Box<MarqueeEvent>),
    DigitSlide(DigitSlideEvent),
    SlotMachine(Box<SlotMachineEvent>),
    CellSwap(Box<cell_swap::CellSwapEvent>),
    Rain(Box<crate::rain::RainEvent>),
    Snow(Box<snow::Snow>),
    Cocoa(Box<cocoa::CocoaVisit>),
    Santa(Box<santa::SantaVisit>),
    NewYear(Box<new_year::NewYearEvent>),
    Life(Box<life::LifeEvent>),
    CountingSheep(Box<sheep::Visit>),
    Calendar(Box<month::Calendar>),
    NightSky(Box<night_sky::NightSkyEvent>),
    Explosion(ExplosionEvent),
    /// Explosion's batch as round pieces that drop; see `explosion::Debris`.
    Coins(ExplosionEvent),
    Aquarium(Box<aquarium::AquariumEvent>),
    Grass(crate::grass::Introduction),
    Tanks(Box<tanks::TanksEvent>),
}

// Use the admission seed locally so recipe selection cannot advance the scheduler RNG.
fn resolve_marquee_preset(
    preset: engine_common::ClockMarqueePreset,
    seed: u64,
) -> engine_common::ClockMarqueePreset {
    use engine_common::ClockMarqueePreset;
    if preset == ClockMarqueePreset::Random {
        let mut rng = StdRng::seed_from_u64(seed);
        ClockMarqueePreset::CONCRETE[rng.random_range(0..ClockMarqueePreset::CONCRETE.len())]
    } else {
        preset
    }
}

impl ActiveEvent {
    pub fn new(
        kind: ClockEventKind,
        context: EventContext<'_>,
        seed: u64,
        config: super::ClockConfig,
        previous_display: Option<DisplaySnapshot>,
        preview: bool,
    ) -> Self {
        match kind {
            ClockEventKind::Snow | ClockEventKind::Evergreen => {
                unreachable!("Snow always leases the arena")
            }
            ClockEventKind::Tanks => {
                unreachable!("Tanks attaches to the canonical arena at admission")
            }
            ClockEventKind::Life => unreachable!("Life samples the retained scene at admission"),
            ClockEventKind::Cocoa | ClockEventKind::CountingSheep => {
                unreachable!("the visit attaches to the canonical arena at admission")
            }
            ClockEventKind::Santa => {
                unreachable!("Santa attaches to the canonical arena at admission")
            }
            ClockEventKind::Calendar => {
                unreachable!("Calendar captures a dated reading at admission")
            }
            ClockEventKind::NewYear => {
                unreachable!("NewYear captures the live clock reading at admission")
            }
            ClockEventKind::Grass => Self::Grass(crate::grass::Introduction::default()),
            ClockEventKind::Aquarium => {
                Self::Aquarium(Box::new(aquarium::AquariumEvent::new(context, seed)))
            }
            ClockEventKind::Falling => Self::Falling(FallingEvent::new(context, seed)),
            ClockEventKind::Explosion => Self::Explosion(ExplosionEvent::new(context, seed)),
            ClockEventKind::Coins => Self::Coins(ExplosionEvent::coins(context, seed)),
            ClockEventKind::ColorCycle => Self::ColorCycle(ColorCycle::default()),
            ClockEventKind::NightSky => {
                unreachable!("NightSky attaches to the canonical arena at admission")
            }
            ClockEventKind::Meltdown => Self::Meltdown(Box::new(MeltdownEvent::new(
                context,
                seed,
                config.water_lab,
            ))),
            ClockEventKind::Duck => unreachable!("a duck admission creates an independent visit"),
            ClockEventKind::Crow => unreachable!("a crow admission creates an independent visit"),
            ClockEventKind::Spider => {
                unreachable!("a spider admission creates an independent visit")
            }
            ClockEventKind::Chess => unreachable!("a chess admission creates its own visit"),
            ClockEventKind::Marquee => Self::Marquee(Box::new(MarqueeEvent::new(
                resolve_marquee_preset(config.marquee_preset, seed),
                config.marquee_message,
                context.display,
            ))),
            ClockEventKind::DigitSlide => Self::DigitSlide(DigitSlideEvent::new(
                context.layout,
                previous_display,
                context.display,
                context.surfaces,
            )),
            // A periodic event has no previous reading either, so the
            // admission has to say whether a person asked for this one.
            ClockEventKind::SlotMachine => Self::SlotMachine(Box::new(
                SlotMachineEvent::new(context.display, preview).hold(context.surfaces),
            )),
            ClockEventKind::CellSwap => Self::CellSwap(Box::new(cell_swap::CellSwapEvent::new(
                context.display,
                seed,
                context.surfaces,
            ))),
            ClockEventKind::Rain => {
                let rain = crate::rain::RainEvent::new(
                    context.layout,
                    seed,
                    config.rain_amount,
                    context.display,
                );
                Self::Rain(Box::new(if config.lightning {
                    rain
                } else {
                    rain.without_lightning()
                }))
            }
        }
    }

    pub fn kind(&self) -> ClockEventKind {
        match self {
            Self::Aquarium(_) => ClockEventKind::Aquarium,
            Self::Grass(_) => ClockEventKind::Grass,
            Self::Snow(event) => event.kind,
            Self::Cocoa(_) => ClockEventKind::Cocoa,
            Self::Santa(_) => ClockEventKind::Santa,
            Self::NewYear(_) => ClockEventKind::NewYear,
            Self::CountingSheep(_) => ClockEventKind::CountingSheep,
            Self::Calendar(_) => ClockEventKind::Calendar,
            Self::NightSky(_) => ClockEventKind::NightSky,
            Self::Life(_) => ClockEventKind::Life,
            Self::Tanks(_) => ClockEventKind::Tanks,
            Self::Falling(_) => ClockEventKind::Falling,
            Self::Explosion(_) => ClockEventKind::Explosion,
            Self::Coins(_) => ClockEventKind::Coins,
            Self::ColorCycle(_) => ClockEventKind::ColorCycle,
            Self::Meltdown(_) => ClockEventKind::Meltdown,
            Self::Marquee(_) => ClockEventKind::Marquee,
            Self::DigitSlide(_) => ClockEventKind::DigitSlide,
            Self::SlotMachine(_) => ClockEventKind::SlotMachine,
            Self::CellSwap(_) => ClockEventKind::CellSwap,
            Self::Rain(_) => ClockEventKind::Rain,
        }
    }

    pub fn shares_visit_arena(&self) -> bool {
        match self {
            Self::Tanks(_)
            | Self::Snow(_)
            | Self::Cocoa(_)
            | Self::Santa(_)
            | Self::CountingSheep(_)
            | Self::NightSky(_) => true,
            Self::Aquarium(event) => event.shares_visit_arena(),
            Self::Falling(event) => event.shares_visit_arena(),
            Self::Explosion(event) | Self::Coins(event) => event.shares_visit_arena(),
            Self::Meltdown(event) => event.shares_visit_arena(),
            _ => false,
        }
    }

    /// Whether this event leases a visiting duck's arena terrain, so a
    /// departing duck leaves its terrain in `arena.vacant` for the event to
    /// hold until it finishes.
    ///
    /// `NightSky` shares `ClockArena` without leasing a visit's terrain:
    /// `Owner::rests()` gives it the arena floor automatically whenever no
    /// visit holds the floor, so an existing duck can depart cleanly and a
    /// player duck can join beside it (deliberate Duck previews still replace
    /// the active event under Clock's normal preview rule).
    pub fn leases_visit_arena(&self) -> bool {
        match self {
            Self::NightSky(_) => false,
            Self::Tanks(event) => !event.has_own_terrain(),
            _ => self.shares_visit_arena(),
        }
    }

    /// Whether a player who joins this event brings it into the arena, so
    /// the arena takes the event's claim with the visit's. Joining a
    /// standalone Falling, Explosion, Coins, Meltdown or Aquarium does, except
    /// Meltdown's water lab, which a player never joins.
    pub fn joins_into_arena(&self) -> bool {
        match self {
            Self::Meltdown(event) if event.lab => false,
            Self::Aquarium(_)
            | Self::Falling(_)
            | Self::Explosion(_)
            | Self::Coins(_)
            | Self::Meltdown(_) => !self.shares_visit_arena(),
            _ => false,
        }
    }

    /// How opaque this event shows the arena once its character has left. A
    /// player who rejoins sees the arena fade in from here.
    pub fn arena_opacity(&self) -> f32 {
        match self {
            Self::Falling(event) => event.arena_opacity(),
            Self::Explosion(event) | Self::Coins(event) => event.arena_opacity(),
            Self::Meltdown(event) => event.arena_opacity(),
            _ => 1.0,
        }
    }

    /// Whether the rigid world the run is simulating is this event's own
    /// rather than the arena. A shared-arena event's never is, and Rain's
    /// floats stop being canonical as soon as a visit exists, before its first
    /// step has built the arena.
    pub fn simulates_apart(&self, visit: bool) -> bool {
        match self {
            Self::Falling(_)
            | Self::Explosion(_)
            | Self::Coins(_)
            | Self::Meltdown(_)
            | Self::Aquarium(_) => !self.shares_visit_arena(),
            Self::Rain(_) => !visit,
            _ => false,
        }
    }

    /// The rigid world this event owns apart from the arena, if it has one.
    pub fn own_world(&self) -> Option<&engine_rapier::world::PhysicsWorld> {
        match self {
            Self::Falling(event) => event.own_world(),
            Self::Explosion(event) | Self::Coins(event) => event.own_world(),
            Self::Meltdown(event) => event.own_world(),
            Self::Rain(event) => event.own_world(),
            _ => None,
        }
    }

    /// A player's character in this event's arena: a new one on the terrain a
    /// departed character left, or the first, which the event's own world
    /// becomes the arena for.
    pub fn join_arena(
        &mut self,
        arena: &mut ClockArena,
        layout: Layout,
        seed: u64,
        session: u64,
        seat: u8,
    ) -> Option<Box<duck::DuckEvent>> {
        if let Some(duck) =
            duck::DuckEvent::rejoin_arena(arena, self.arena_opacity(), session, seat)
        {
            return Some(Box::new(duck));
        }
        match self {
            Self::Aquarium(event) => event.join_player(arena, seed, session, seat),
            Self::Falling(event) => event.join_player(arena, seed, session, seat),
            Self::Explosion(event) | Self::Coins(event) => {
                event.join_player(arena, seed, session, seat)
            }
            Self::Meltdown(event) => event.join_player(arena, layout, seed, session, seat),
            Self::Tanks(event) => event.join_player(arena, layout, seed, session, seat),
            _ => None,
        }
    }

    pub fn release_arena(&mut self, player: Option<&mut duck::DuckEvent>, arena: &mut ClockArena) {
        match self {
            Self::Snow(event) => event.release(player, arena),
            Self::Cocoa(event) => event.release(arena),
            Self::Santa(event) => event.release(arena),
            Self::CountingSheep(event) => event.release(arena),
            Self::NightSky(event) => event.release(arena),
            Self::Tanks(event) => event.release(player, arena),
            Self::Aquarium(event) => event.release(player, arena),
            Self::Falling(event) => event.release(player, arena),
            Self::Explosion(event) | Self::Coins(event) => event.release(player, arena),
            Self::Meltdown(event) => event.release(player, arena),
            _ => (),
        }
    }

    /// The event's tick up to the arena's one step. A standalone event steps its
    /// own world here and finishes its tick; one sharing the arena reads it
    /// back in `observe` after the step. Returns true when the event has
    /// finished.
    pub fn step(
        &mut self,
        context: EventContext<'_>,
        visit: Option<&mut duck::DuckEvent>,
        arena: &mut ClockArena,
    ) -> bool {
        match self {
            Self::Snow(event) => event.step(visit, arena),
            Self::Cocoa(event) => event.step(arena),
            Self::Santa(_) => unreachable!("Santa advances with persistent presents"),
            Self::NewYear(event) => {
                let finished = event.step();
                if !event.owns_face() {
                    for slot in 0..crate::DIGIT_SLOT_COUNT {
                        if context.surfaces.held(slot) {
                            context.surfaces.release(slot);
                        }
                    }
                }
                finished
            }
            Self::Calendar(event) => event.step(),
            Self::NightSky(event) => event.step(context, arena),
            Self::CountingSheep(event) => {
                event.drive(arena);
                false
            }
            Self::Life(_) => unreachable!("Life advances with the arena suspended"),
            Self::Grass(event) => event.step(),
            Self::Tanks(event) => {
                event.step(arena, context.display, context.segments, context.surfaces)
            }
            Self::Aquarium(event) => event.step(context, visit, arena),
            Self::Falling(event) => event.step(context),
            Self::Explosion(event) | Self::Coins(event) => {
                event.step(context, visit.as_deref(), arena)
            }
            Self::ColorCycle(event) => event.step(),
            Self::Meltdown(event) => event.step_with_visit(context, visit, arena),
            Self::Marquee(event) => event.step(),
            Self::DigitSlide(event) => event.step(context.surfaces),
            Self::SlotMachine(event) => {
                let finished = event.step();
                event.carry_surfaces(context.surfaces);
                finished
            }
            Self::CellSwap(event) => event.step(context.surfaces),
            Self::Rain(event) => {
                event.synchronize(context.display, context.segments);
                event.step()
            }
        }
    }

    /// What an event sharing the arena reads back after the arena's step.
    /// Returns true when the event has finished.
    pub fn observe(
        &mut self,
        context: EventContext<'_>,
        visit: Option<&duck::DuckEvent>,
        arena: &mut ClockArena,
    ) -> bool {
        debug_assert!(self.shares_visit_arena());
        match self {
            Self::Aquarium(event) => event.observe(visit, arena),
            Self::Snow(event) => event.observe(arena),
            Self::Cocoa(event) => event.observe(arena),
            Self::Santa(event) => event.observe(arena),
            Self::CountingSheep(event) => event.observe(arena),
            Self::NightSky(event) => event.observe(context, arena),
            Self::Tanks(event) => event.observe(context, arena),
            Self::Falling(event) => event.observe(context, arena),
            Self::Explosion(event) | Self::Coins(event) => {
                event.observe(context, arena);
                false
            }
            Self::Meltdown(event) => event.observe(context, arena),
            _ => unreachable!("only the shared events read the arena back"),
        }
    }

    pub fn phase(&self) -> EventPhase {
        match self {
            Self::Grass(_) => EventPhase::Presenting,
            Self::Tanks(event) => event.phase,
            Self::Aquarium(event) => event.phase(),
            Self::Falling(event) => event.phase(),
            Self::Explosion(event) | Self::Coins(event) => event.phase(),
            Self::ColorCycle(_) => EventPhase::Cycling,
            Self::Meltdown(event) => event.phase(),
            Self::Marquee(_) => EventPhase::Presenting,
            Self::DigitSlide(_) => EventPhase::Sliding,
            Self::SlotMachine(_) => EventPhase::Spinning,
            Self::CellSwap(event) => {
                if event.tick < cell_swap::CELL_SWAP_TICKS {
                    EventPhase::Swapping
                } else {
                    EventPhase::Reconciling
                }
            }
            Self::Snow(event) => event.phase().0,
            Self::Cocoa(event) => event.phase(),
            Self::Santa(event) => event.phase(),
            Self::NewYear(event) => event.phase(),
            Self::Calendar(event) => event.phase(),
            Self::NightSky(event) => event.phase(),
            Self::CountingSheep(event) => event.phase(),
            Self::Life(event) => event.phase,
            Self::Rain(event) => event.phase(),
        }
    }

    pub fn phase_tick(&self) -> u64 {
        match self {
            Self::Grass(event) => event.tick,
            Self::Tanks(event) => event.phase_tick,
            Self::Aquarium(event) => event.phase_tick(),
            Self::Falling(event) => event.phase_tick(),
            Self::Explosion(event) | Self::Coins(event) => event.phase_tick(),
            Self::ColorCycle(event) => event.tick,
            Self::Meltdown(event) => event.phase_tick(),
            Self::Marquee(event) => event.tick,
            Self::DigitSlide(event) => event.tick,
            Self::SlotMachine(event) => event.phase_tick(),
            Self::CellSwap(event) => {
                event
                    .tick
                    .saturating_sub(if event.tick < cell_swap::CELL_SWAP_TICKS {
                        0
                    } else {
                        cell_swap::CELL_SWAP_TICKS
                    })
            }
            Self::Snow(event) => event.phase().1,
            Self::Cocoa(event) => event.phase_tick(),
            Self::Santa(event) => event.phase_tick(),
            Self::NewYear(event) => event.phase_tick(),
            Self::Calendar(event) => event.phase_tick(),
            Self::NightSky(event) => event.phase_tick(),
            Self::CountingSheep(event) => event.phase_tick(),
            Self::Life(event) => event.phase_tick,
            Self::Rain(event) => event.phase_tick(),
        }
    }

    /// Only an event's own world. The arena is counted once by `ClockState`,
    /// whoever is using it, and a standalone Aquarium has no rigid world.
    pub fn physics_counts(&self) -> (usize, usize) {
        match self {
            Self::Snow(_)
            | Self::Cocoa(_)
            | Self::Santa(_)
            | Self::NewYear(_)
            | Self::Calendar(_)
            | Self::CountingSheep(_)
            | Self::NightSky(_)
            | Self::Life(_)
            | Self::Grass(_)
            | Self::Aquarium(_)
            | Self::Tanks(_) => (0, 0),
            Self::Falling(event) => event.physics_counts(),
            Self::Explosion(event) | Self::Coins(event) => event.physics_counts(),
            Self::Meltdown(event) => event.physics_counts(),
            Self::ColorCycle(_)
            | Self::Marquee(_)
            | Self::DigitSlide(_)
            | Self::SlotMachine(_)
            | Self::CellSwap(_) => (0, 0),
            Self::Rain(event) => event.physics_counts(),
        }
    }

    /// The digits' colors while this event runs, from the look's `base`
    /// (#457). Only Color Cycle changes them, and it starts and ends on the
    /// base.
    pub fn palette(&self, base: DigitPalette) -> DigitPalette {
        match self {
            Self::ColorCycle(event) => event.palette(base),
            _ => base,
        }
    }

    /// Where the face's own surface at `cell` of `slot` is, in a slot this
    /// event does not hold. Only a takeover moves the face without holding it.
    pub fn face_pose(
        &self,
        layout: Layout,
        slot: usize,
        cell: crate::GridCell,
    ) -> crate::digit_surfaces::SurfacePose {
        match self {
            Self::Marquee(event) => event.face_pose(layout, slot, cell),
            _ => crate::digit_surfaces::SurfacePose::anchored(layout, slot, cell),
        }
    }

    /// What moves the face's own surfaces while this event runs.
    pub fn face_source(&self) -> crate::digit_surfaces::SurfaceSource {
        match self {
            Self::Marquee(_) => crate::digit_surfaces::SurfaceSource::Marquee,
            _ => crate::digit_surfaces::SurfaceSource::Anchored,
        }
    }

    /// The surfaces of the slots this event holds, in its own order.
    pub fn surfaces(
        &self,
        layout: Layout,
        segments: &[SegmentState],
        out: &mut Vec<(crate::SurfaceId, crate::digit_surfaces::SurfacePose)>,
    ) {
        match self {
            Self::CellSwap(event) => event.surfaces(layout, out),
            Self::DigitSlide(event) => event.surfaces(layout, out),
            Self::Explosion(event) | Self::Coins(event) => event.surfaces(layout, out),
            Self::Falling(event) => event.surfaces(layout, segments, out),
            Self::Meltdown(event) => event.surfaces(layout, out),
            Self::SlotMachine(event) => event.surfaces(layout, out),
            Self::Tanks(event) => event.surfaces(layout, out),
            _ => (),
        }
    }

    /// Gives the slots this event holds back to the face, with whatever it
    /// settled there, and retires the rest of its pieces.
    pub fn release_surfaces(
        &mut self,
        segments: &[SegmentState],
        surfaces: &mut crate::digit_surfaces::SurfaceLedger,
    ) {
        match self {
            Self::CellSwap(event) => event.release_surfaces(surfaces),
            Self::DigitSlide(event) => event.release_surfaces(surfaces),
            Self::Explosion(event) | Self::Coins(event) => {
                event.release_surfaces(segments, surfaces)
            }
            Self::Falling(event) => event.release_surfaces(segments, surfaces),
            Self::Marquee(event) => event.release_surfaces(surfaces),
            Self::Meltdown(event) => event.release_surfaces(segments, surfaces),
            Self::SlotMachine(event) => event.release_surfaces(surfaces),
            Self::Tanks(event) => event.release_surfaces(surfaces),
            _ => (),
        }
    }

    pub fn holds_lit_segments(&self) -> bool {
        if matches!(self, Self::NewYear(_)) {
            return false;
        }
        matches!(
            self,
            Self::Life(_) | Self::Snow(_) | Self::Rain(_) | Self::Aquarium(_)
        ) || matches!(
            self.phase(),
            EventPhase::Falling
                | EventPhase::Melting
                | EventPhase::Draining
                | EventPhase::Warning
                | EventPhase::Exploding
                | EventPhase::Minting
                | EventPhase::Cascading
                | EventPhase::Gathering
        )
    }
}

/// One global cadence, not a probability per event. All timing uses simulation
/// ticks, and animation randomness never consumes the scheduler's RNG stream.
pub(super) struct EventSchedule {
    pub lifecycle: EventLifecycle,
    pub lifecycle_tick: u64,
    pub tick: u64,
    pub event_id: u64,
    /// How many events have started, visitors aside, so one that starts is
    /// told from the last even when it is of the same kind.
    pub events_started: u64,
    pub next_event_tick: Option<u64>,
    pub ready_at: [u64; ClockEventKind::ALL.len()],
    last_kind: Option<ClockEventKind>,
    rng: StdRng,
    seed: u64,
    profile: ClockEventProfile,
    enabled: ClockEvents,
    /// Time-change events share the lifecycle, but must not repeatedly reset
    /// the periodic deadline (and thus starve longer Calm waits).
    preserve_periodic_deadline: bool,
}

impl EventSchedule {
    pub fn new(profile: ClockEventProfile, enabled: ClockEvents, seed: u64) -> Self {
        let mut result = Self {
            lifecycle: EventLifecycle::Idle,
            lifecycle_tick: 0,
            tick: 0,
            event_id: 0,
            events_started: 0,
            next_event_tick: None,
            ready_at: [0; ClockEventKind::ALL.len()],
            last_kind: None,
            rng: StdRng::seed_from_u64(seed),
            seed,
            profile,
            enabled,
            preserve_periodic_deadline: false,
        };
        result.schedule_next();
        result
    }

    pub fn next_seed(&self, kind: ClockEventKind) -> u64 {
        self.seed
            .wrapping_add(self.event_id)
            .wrapping_add((kind as u64) << 32)
    }

    pub fn start(&mut self, kind: ClockEventKind) -> u64 {
        self.event_id += 1;
        self.events_started += 1;
        self.preserve_periodic_deadline =
            EVENT_CATALOG[kind as usize].trigger == ClockEventTrigger::TimeChange;
        if self.preserve_periodic_deadline {
            // A replacing preview may have interrupted a periodic event, which
            // had already consumed its deadline. Arrange its next wait once.
            if self.next_event_tick.is_none() {
                self.schedule_next();
            }
        } else {
            self.last_kind = Some(kind);
            self.next_event_tick = None;
        }
        self.enter(EventLifecycle::Active);
        self.seed
            .wrapping_add(self.event_id - 1)
            .wrapping_add((kind as u64) << 32)
    }

    pub fn configure(&mut self, profile: ClockEventProfile, enabled: ClockEvents) {
        if self.profile == profile && self.enabled == enabled {
            return;
        }
        // Being able to display a month can change with the date source,
        // viewport or a passing visit. Keep an existing shared deadline
        // whenever another periodic choice remains available.
        let keep_deadline = self.next_event_tick.is_some()
            && EVENT_CATALOG.iter().any(|event| {
                event.kind != ClockEventKind::Calendar
                    && event.trigger == ClockEventTrigger::Periodic
                    && enabled.enabled(event.kind)
            });
        let periodic_changed = self.profile != profile
            || EVENT_CATALOG.iter().any(|event| {
                if event.kind == ClockEventKind::Calendar && keep_deadline {
                    return false;
                }
                event.trigger == ClockEventTrigger::Periodic
                    && self.enabled.enabled(event.kind) != enabled.enabled(event.kind)
            });
        self.profile = profile;
        self.enabled = enabled;
        // Do not interrupt an event or reset its cooldown. While idle, start
        // a fresh wait so switching from Off never fires a stale deadline.
        if periodic_changed
            && (self.lifecycle == EventLifecycle::Idle || self.preserve_periodic_deadline)
        {
            self.schedule_next();
        }
    }

    /// Admit a resident without replacing a currently running timed animation.
    /// The global ID counts admissions; each resident keeps its own ID and age.
    pub fn admit_resident(&mut self, kind: ClockEventKind) -> u64 {
        if self.lifecycle == EventLifecycle::Active {
            self.event_id += 1;
            self.retire(kind);
            self.seed
                .wrapping_add(self.event_id - 1)
                .wrapping_add((kind as u64) << 32)
        } else {
            let seed = self.start(kind);
            self.finish(kind);
            seed
        }
    }

    pub fn finish(&mut self, kind: ClockEventKind) {
        self.retire(kind);
        self.enter(EventLifecycle::Cooldown);
    }

    /// A resident actor's departure must not interrupt a concurrent event or
    /// reset its cadence, but still starts that actor's per-kind reuse delay.
    pub fn retire(&mut self, kind: ClockEventKind) {
        self.ready_at[kind as usize] = self.tick + EVENT_CATALOG[kind as usize].cooldown_ticks;
    }

    fn enter(&mut self, lifecycle: EventLifecycle) {
        self.lifecycle = lifecycle;
        self.lifecycle_tick = 0;
    }

    pub fn advance_tick(&mut self) {
        self.tick += 1;
        self.lifecycle_tick += 1;
        if self.lifecycle == EventLifecycle::Cooldown && self.lifecycle_tick >= COOLDOWN_TICKS {
            self.enter(EventLifecycle::Idle);
            if !self.preserve_periodic_deadline {
                self.schedule_next();
            }
            self.preserve_periodic_deadline = false;
        }
    }

    #[cfg(test)]
    pub fn due_event(&mut self, synchronized: bool) -> Option<ClockEventKind> {
        self.due_event_at(synchronized, None, ClockLifePreset::Random, false)
    }

    pub fn due_event_at(
        &mut self,
        synchronized: bool,
        reading: Option<ClockReading>,
        life_preset: ClockLifePreset,
        quiet_night: bool,
    ) -> Option<ClockEventKind> {
        if !synchronized
            || self.lifecycle != EventLifecycle::Idle
            || self.next_event_tick.is_none_or(|at| self.tick < at)
        {
            return None;
        }
        let mut eligible: Vec<_> = ClockEventKind::ALL
            .into_iter()
            .filter(|kind| {
                (!quiet_night || *kind == ClockEventKind::NightSky)
                    && self.periodic_enabled(*kind)
                    && self.ready_at[*kind as usize] <= self.tick
            })
            .collect();
        if eligible.is_empty() {
            if quiet_night {
                // Keep the periodic schedule alive across quiet nights so daytime
                // events resume naturally at morning wake (even if Night Sky is off).
                self.schedule_next();
            } else {
                self.next_event_tick = ClockEventKind::ALL
                    .into_iter()
                    .filter(|kind| self.periodic_enabled(*kind))
                    .map(|kind| self.ready_at[kind as usize])
                    .min();
            }
            return None;
        }
        if eligible.len() > 1 {
            eligible.retain(|kind| Some(*kind) != self.last_kind);
        }
        let december = reading
            .and_then(ClockReading::date)
            .is_some_and(|d| d.month() == 12);
        // A minute change near the turn lets the cells wind back to one
        // reading and settle on another. Only weight a visit already eligible
        // at this deadline, after the repeat and cooldown checks.
        let rollover = eligible.contains(&ClockEventKind::Life)
            && reading.is_some_and(|r| {
                life::rewind_near_minute(
                    life_preset,
                    self.next_seed(ClockEventKind::Life),
                    r.second(),
                )
            });
        let night = eligible.contains(&ClockEventKind::NightSky)
            && reading.is_some_and(night_sky::is_night_hour);
        if !december && !rollover && !night {
            return Some(eligible[self.rng.random_range(0..eligible.len())]);
        }
        // On December dates, weight winter Snow and Fireside Cocoa higher so
        // holiday scenes appear regularly alongside the rest of the catalog.
        // During night hours (22:00–07:00), weight Night Sky higher too.
        let weight = |kind: ClockEventKind| match kind {
            ClockEventKind::Snow | ClockEventKind::Cocoa if december => 3usize,
            ClockEventKind::Life if rollover => 3,
            ClockEventKind::NightSky if night => 3,
            _ => 1usize,
        };
        let total: usize = eligible.iter().map(|&kind| weight(kind)).sum();
        let mut draw = self.rng.random_range(0..total);
        for kind in eligible {
            let w = weight(kind);
            if draw < w {
                return Some(kind);
            }
            draw -= w;
        }
        None
    }

    fn schedule_next(&mut self) {
        if !ClockEventKind::ALL
            .into_iter()
            .any(|kind| self.periodic_enabled(kind))
        {
            self.next_event_tick = None;
            return;
        }
        let seconds = match self.profile {
            ClockEventProfile::Off => None,
            ClockEventProfile::Calm => Some(self.rng.random_range(45..=75)),
            ClockEventProfile::Demo => Some(self.rng.random_range(6..=10)),
        };
        self.next_event_tick = seconds.map(|seconds| self.tick + seconds * u64::from(FIXED_HZ));
    }

    fn periodic_enabled(&self, kind: ClockEventKind) -> bool {
        EVENT_CATALOG[kind as usize].trigger == ClockEventTrigger::Periodic
            && self.enabled.enabled(kind)
    }

    pub fn time_change_event(&self) -> Option<ClockEventKind> {
        (self.profile != ClockEventProfile::Off && self.lifecycle == EventLifecycle::Idle)
            .then(|| {
                EVENT_CATALOG.iter().find(|event| {
                    event.trigger == ClockEventTrigger::TimeChange
                        && self.enabled.enabled(event.kind)
                        && self.ready_at[event.kind as usize] <= self.tick
                })
            })
            .flatten()
            .map(|event| event.kind)
    }

    /// Clears a reuse cooldown when an automatic countdown is aborted before
    /// its celebration actually began (e.g. lost time or clock correction).
    pub fn clear_cooldown(&mut self, kind: ClockEventKind) {
        self.ready_at[kind as usize] = self.tick;
    }
}
