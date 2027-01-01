//! The gym harness: a start state, an objective, a frame budget and a verdict.
//!
//! This is an instrument and not a rung. The mission's L6 is the route, and no route
//! exists yet; what lives here is the thing that will measure one when it does, which
//! is why it was built first and why it knows nothing about skills.
//!
//! The harness exists before the skills do, because it is the instrument and
//! instruments are built before the things they measure. Without it every question
//! about one pipe costs a whole level run; with one, a question about a pipe costs
//! the frames between the tape and the pipe.
//!
//! A committed gym stores a **tape**, not a savestate: the cartridge's identity, the
//! buttons that were actually pressed from power-on, and the frame the gym starts
//! on. The state is re-derived by replaying it. A savestate silently mismatches
//! exactly when the core changes, which is precisely when a gym is worth having; a
//! tape fails loudly instead, and [`GymError::Drifted`] names the two hashes that
//! disagree.
//!
//! Phase 1 split "start state" into two things, and both are pinned here. The tape
//! pins the machine's frame. [`LedgerSeed`] pins what the model remembers of having
//! been refused, which is host-side state no checkpoint can hold: restoring a frame
//! and handing over a cold ledger is a different gym from restoring the same frame
//! with the lessons an earlier run learned, and the difference between the two is
//! the experiment.
//!
//! Budgets are in frames, never in wall clock. This machine is usually loaded, and a
//! verdict that depends on how loaded it was is not a verdict.
//!
//! A tape also names **which image** its frames run on: the pinned cartridge, or that
//! cartridge with one byte of program data changed. Phase 6's fabricated obstacle needs
//! the second, and a patched image fails [`cartridge::machine`]'s gate by definition, so
//! the gate is not skipped — [`Image::machine`] asserts the *base* image is the pinned one
//! and then names the byte it changed. The identity a fabricated tape carries is the
//! patched image's, so the patch is pinned twice over: once as the offset and value that
//! made it and once as the hash of what the machine actually booted.

use std::{borrow::Cow, error::Error, fmt};

use engine_nes::{
    CartridgeIdentity, ControllerButtons, CpuBus, MachineConfig, MachineError, NesMachine,
    StateError, StateHash,
};
use smb_model::cartridge::{self, Unusable};
use smb_model::profile::{
    self, LEVEL, MODE_END_GAME, SETUP_PATCH_FRAME, SmbState, WORLD, read_state, setup_buttons,
    wait_for_handover,
};
use smb_model::resistance::Motion;

use crate::policy::{BaseBot, Bot};

/// Which of the two start states a gym carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LedgerSeed {
    /// Nothing has been refused yet. The model meets the obstacle for the first
    /// time, which is the only way to find out whether it can be met.
    Cold,
    /// Every refusal the tape's own run made, rebuilt by watching the replay. The
    /// model arrives having already been told, which is what a bot with a memory of
    /// its own actually looks like.
    Warm,
}

/// Who plays a gym, given the model memory the tape brought.
///
/// A named function pointer rather than a trait object in the `Gym`, because a gym is a
/// `const` that a table of gyms holds and a test iterates, and because a verdict printed
/// beside no name is a number nobody can re-run. The seed still arrives through the
/// argument: the tape decides what the model remembers, and this decides what the player
/// does about it. Phase 3's script and Phase 5's search are two of these beside each
/// other on the same tape, which is the comparison the mission asks for.
#[derive(Clone, Copy, Debug)]
pub struct Driver {
    /// What a transcript calls this player.
    pub name: &'static str,
    pub player: fn(BaseBot) -> Box<dyn Bot>,
}

/// The reflex, for a gym that is measuring the reflex.
pub fn reflex(bot: BaseBot) -> Box<dyn Bot> {
    Box::new(bot)
}

/// [`reflex`] with a name attached, which is what a gym holds.
pub const REFLEX: Driver = Driver {
    name: "reflex",
    player: reflex,
};

/// Every player a command line can put in a gym or a level start, in the order a message
/// should list them.
///
/// This lives beside [`Driver`] rather than in the example that first wanted it because three
/// commands take a player — `levels drive`, `levels drive-all` and `gym` — and a fourth,
/// `film`, takes this set plus two choices of its own. A table each example copies is a table
/// that falls behind by one entry, and the entry it falls behind on is always the newest one:
/// `film`'s flag message had never heard of the planner, and said so in a run of spaces where
/// a name had been edited out.
///
/// The search is deliberately absent. It is not a player that drives a run; it solves a gym
/// once and hands back a program, which is a different kind of argument and is why `film`
/// keeps its own list beside this one.
pub const PLAYERS: [Driver; 11] = [
    crate::skills::SCRIPTED,
    REFLEX,
    crate::planner::PLANNED,
    crate::planner::PLANNED_FAR,
    crate::planner::PLANNED_WIDE,
    crate::planner::PLANNED_LIFT,
    crate::planner::PLANNED_BAND,
    crate::planner::PLANNED_BAND_LIFT,
    crate::planner::PLANNED_SETTLE,
    crate::planner::PLANNED_COAST,
    crate::planner::PLANNED_FALL,
];

/// The names [`PLAYERS`] takes, for a message that lists the choices.
pub fn player_names() -> String {
    PLAYERS
        .iter()
        .map(|player| player.name)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The player `--player NAME` names.
///
/// An unrecognised name is an error rather than a default, because a run attributed to the
/// wrong player is a measurement that reads as a measurement.
pub fn player_by_name(name: &str) -> Result<Driver, String> {
    PLAYERS
        .iter()
        .find(|player| player.name == name)
        .copied()
        .ok_or_else(|| format!("no player named {name}: try {}", player_names()))
}

/// Which image a tape's frames run on.
///
/// Every start this harness had until Phase 6 was [`Image::Cartridge`], and one name for
/// both is what the pinned gate in [`cartridge::machine`] is for: it refuses an image whose
/// length and FNV-1a are not the pair the profile was verified against, so a reader never
/// decodes a revision it was not written for. A fabricated level is an image that fails
/// that gate *by definition* — one byte of level data moves the hash as surely as the wrong
/// game does — so the seam has to be here rather than in the gate. [`Image::Fabricated`]
/// keeps the gate where it still means something (the base image is checked before a byte
/// of it is touched) and names the one difference, which is the only honest way to say
/// "this gym is 1-1 with a wall in it" rather than "this gym is some cartridge".
///
/// The alternative that looks shorter is loosening the gate to accept a patched image. That
/// would spend the whole reason it exists to buy one line, and a gym whose cartridge is
/// "whatever this is" cannot be re-run by anyone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Image {
    /// The pinned cartridge, unchanged. Every committed tape until Phase 6 and every
    /// verdict in the gym table.
    Cartridge,
    /// The pinned cartridge with one byte of it written before power-on.
    ///
    /// `offset` is a byte offset into the image file, so `0x1348` is where the header ends
    /// and PRG ROM begins plus `0x1338` — the same address [`crate`]`s `fabricate` example
    /// scans and prints, and deliberately not a CPU address, because the offset a person
    /// pokes is the offset a person reads back.
    Fabricated {
        /// Offset into the image file of the byte to change.
        offset: usize,
        /// What to change it to.
        value: u8,
    },
}

impl Image {
    /// Power on the image this tape runs on.
    ///
    /// The pinned path is [`cartridge::machine`] unchanged. The fabricated path runs the
    /// same identity check against the *base* image first, so a tape that names a patch
    /// cannot be run over a different cartridge and still print a verdict, and then builds
    /// the machine by hand because the gate would refuse what it is about to boot.
    pub fn machine(&self, rom: &[u8]) -> Result<NesMachine, GymError> {
        let Self::Fabricated { offset, value } = self else {
            return Ok(cartridge::machine(rom)?);
        };
        let base = cartridge::identity(rom).map_err(Unusable::Malformed)?;
        if base != cartridge::SMB_IDENTITY {
            return Err(Unusable::Wrong {
                expected: cartridge::SMB_IDENTITY,
                actual: base,
            }
            .into());
        }
        if *offset >= rom.len() {
            return Err(GymError::PatchPastEnd {
                offset: *offset,
                byte_len: rom.len(),
            });
        }
        if rom[*offset] == *value {
            return Err(GymError::PatchChangesNothing {
                offset: *offset,
                value: *value,
            });
        }
        let mut patched = rom.to_vec();
        patched[*offset] = *value;
        Ok(NesMachine::from_ines(&patched, MachineConfig::default())
            .map_err(Unusable::Malformed)?)
    }
}

impl fmt::Display for Image {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cartridge => write!(f, "the cartridge as it is"),
            Self::Fabricated { offset, value } => {
                write!(f, "the cartridge with {offset:#06x} written {value:#04x}")
            }
        }
    }
}

/// A recorded run-up: the buttons that get a gym to where it starts.
///
/// The recording is of *buttons*, not of a policy, so a gym keeps meaning the same
/// run even after the policy that produced it changes. It is stored as run-length
/// pairs because a held button is the unit: a bot holds right for hundreds of frames
/// at a time, and a tape of one entry per frame would be a list of numbers nobody
/// can read.
#[derive(Clone, Debug)]
pub struct Tape {
    /// Which image the recording was made on: the cartridge, or the cartridge with a byte
    /// of it changed. This is how a tape says *which* level it is a run-up through.
    pub image: Image,
    /// The identity of that image. The same buttons on a different
    /// cartridge are a different game's run.
    pub cartridge: CartridgeIdentity,
    /// Button latch value held for this many frames, from power-on.
    ///
    /// Borrowed for a committed tape, owned for one that [`Gym::record`] has only
    /// just made, so the recorder can replay and verify the tape it is about to
    /// print rather than printing something nothing has run.
    pub runs: Cow<'static, [(u8, u32)]>,
    /// The two bytes written at [`SETUP_PATCH_FRAME`], one frame before the Start
    /// press, or `None` for the game's own opening.
    ///
    /// Buttons alone cannot name a level: from power-on the game is always in world 1, so
    /// a gym about a pipe in world six has to write the start the way
    /// [`smb_model::profile::boot_to_level`] does. This is that write, kept as the two
    /// bytes it puts in RAM — the world byte, where `0` is world 1, and the [`LEVEL`] slot
    /// rather than the number the status bar prints. A tape records bytes and not
    /// intentions, and the mapping from a level number to a slot is a second thing that
    /// could move underneath a committed verdict.
    pub start: Option<(u8, u8)>,
    /// The frame id the gym starts on. Recorded rather than derived so that a tape
    /// truncated by a careless edit fails as [`GymError::ShortTape`] instead of
    /// quietly starting somewhere else.
    pub frame: u64,
    /// The machine state at [`Tape::frame`], so a core change that moves the game is
    /// caught here rather than becoming a mysterious failure two hundred frames on.
    pub golden_hash: StateHash,
}

impl Tape {
    /// Frames the recording covers.
    pub fn played(&self) -> u64 {
        self.runs.iter().map(|(_, count)| u64::from(*count)).sum()
    }

    /// Replay the recording and hand back the machine as it stood at the end of it,
    /// with a bot seeded as the gym asked.
    pub fn replay(&self, rom: &[u8], seed: LedgerSeed) -> Result<Start, GymError> {
        let played = self.played();
        if played != self.frame {
            return Err(GymError::ShortTape {
                played,
                frame: self.frame,
            });
        }
        let mut machine = self.image.machine(rom)?;
        let actual = machine.cartridge_identity();
        if actual != self.cartridge {
            return Err(GymError::WrongCartridge {
                expected: self.cartridge,
                actual,
            });
        }
        if self.start.is_some() && self.frame <= SETUP_PATCH_FRAME {
            return Err(GymError::Setup(
                "a tape that names a level has to run past the frame it writes it on".to_owned(),
            ));
        }
        let mut bot = BaseBot::default();
        let mut frame = 0u64;
        for &(mask, count) in self.runs.iter() {
            let buttons = ControllerButtons::from_bits(mask);
            for _ in 0..count {
                // The level start goes in on the frame the profile writes it on, so a
                // replayed tape and a boot_to_level call reach the same bits. `frame`
                // counts frames already run, so the one about to run is frame + 1.
                if let Some((world, slot)) = self.start
                    && frame + 1 == SETUP_PATCH_FRAME
                {
                    machine.bus_mut().write(WORLD, world);
                    machine.bus_mut().write(LEVEL, slot);
                }
                // A warm replay has to watch the game refuse things as they happen,
                // which means knowing what each frame's buttons were asking for. A
                // cold one does not, and skipping the read keeps the replay cheap.
                let asked = (seed == LedgerSeed::Warm)
                    .then(|| Motion::asked(&read_state(&machine), buttons));
                let at_frame = machine.ppu().frame_id();
                machine.run_frame([buttons, ControllerButtons::NONE])?;
                frame += 1;
                if let Some(asked) = asked {
                    let produced = read_state(&machine);
                    bot.learn(asked, &produced, &machine, at_frame);
                }
            }
        }
        let actual = machine.state_hash();
        if actual != self.golden_hash {
            return Err(GymError::Drifted {
                expected: self.golden_hash,
                actual,
            });
        }
        Ok(Start {
            machine,
            bot,
            frame,
        })
    }
}

/// Where a gym begins: the machine at the end of the tape, and the model memory it
/// is handed.
#[derive(Debug)]
pub struct Start {
    pub machine: NesMachine,
    pub bot: BaseBot,
    /// The frame id the tape ended on, for a transcript that wants real frame ids.
    pub frame: u64,
}

/// What a gym's run has to achieve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Objective {
    /// Get his absolute X to at least this far.
    ReachX { at_least: u16 },
    /// Stand on the ground at least this far along, with the controller in his hands.
    ///
    /// This is [`Objective::ReachX`] plus the ground, and the two come apart on a lip: a
    /// body that has walked off one is still in control and still moving right, and the
    /// pixels it drifts over on the way down are not pixels it stood on.
    StandOn { at_least: u16 },
    /// Finish the level, which the game says by moving on from the world and level
    /// the gym started on.
    ClearLevel,
}

impl Objective {
    /// Whether this state satisfies the objective, with the game having handed the
    /// controller over.
    ///
    /// `started_at` is the `(world, level)` the run began in. Only [`Objective::ClearLevel`]
    /// reads it, and it needs it because "finished" is a change of place rather than a
    /// position.
    ///
    /// [`Objective::ReachX`] asks for [`SmbState::is_in_control`] beside the pixel, because a
    /// pixel the game moves a body to is not a pixel the body got to. SMB-040 measured the
    /// frame that says so: at the 1-2 exit pipe the body is at absolute X 2 650 with
    /// `player_state` `0x02` on one frame and at 2 872 on the next, and a predicate that
    /// reads only the number called that a wall climbed. It is a third of one fix; the
    /// predicate cannot see that the *level* moved him, only that this frame is not his, and
    /// `wall-2674` carries what that leaves open. [`Objective::StandOn`] asks for
    /// [`SmbState::is_grounded`] beside both, for the reason written on the variant.
    pub fn held(&self, state: &SmbState, started_at: (u8, u8)) -> bool {
        match self {
            Self::ReachX { at_least } => state.is_in_control() && state.absolute_x >= *at_least,
            Self::StandOn { at_least } => {
                state.is_in_control() && state.is_grounded() && state.absolute_x >= *at_least
            }
            Self::ClearLevel => (state.world, state.level) != started_at,
        }
    }
}

impl fmt::Display for Objective {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ReachX { at_least } => write!(f, "reach absolute X {at_least}"),
            Self::StandOn { at_least } => {
                write!(f, "stand on the ground at or past absolute X {at_least}")
            }
            Self::ClearLevel => write!(f, "finish the level"),
        }
    }
}

/// How a gym's run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The objective held.
    Met,
    /// The budget ran out with the objective unmet and nothing else decided.
    TimedOut,
    /// The game took a life.
    Died,
    /// The game took the last one and took the controller back.
    GameOver,
    /// He was still in play and absolute X had stopped moving. The camera limit
    /// reads as this, which is the whole reason the variant exists: a stop the model
    /// cannot attribute to a cell is a result, not an absence of one.
    Stuck,
}

/// What one gym run did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Verdict {
    pub outcome: Outcome,
    /// Frames run after the tape, which is the only part of the cost a gym should be
    /// measured in.
    pub frames: u64,
    pub furthest_x: u16,
    /// Refusals the game made during the gym, not counting what the tape brought.
    pub refusals: usize,
}

/// A start state, an objective, a budget and the last measured verdict.
#[derive(Clone, Debug)]
pub struct Gym {
    pub name: &'static str,
    pub objective: Objective,
    pub seed: LedgerSeed,
    pub tape: Tape,
    /// The player this gym measures. Two gyms that differ only here are the same start
    /// state asked of two players, which is the only comparison that says a library is
    /// worth anything.
    pub driver: Driver,
    /// Frames after the tape.
    pub frame_budget: u64,
    /// Frames without a new furthest absolute X before the run is called
    /// [`Outcome::Stuck`]. Short enough to catch a stop, long enough that a jump, a
    /// koomba walking into him and a ledge he reads as a hole each cost a few frames
    /// and prove nothing on their own.
    pub stall_frames: u64,
    /// The same run's result the last time it was measured. A gym without this drifts:
    /// the verdict becomes a number nobody compares, and the only way to notice a
    /// regression is to remember what it used to say.
    pub recorded: Verdict,
}

impl Gym {
    /// Replay the tape and run the base policy against the objective.
    pub fn run(&self, rom: &[u8]) -> Result<Verdict, GymError> {
        self.run_with(&self.tape, rom)
    }

    /// The same run from a tape other than the committed one, which is how
    /// [`Gym::record`] proves a freshly cut tape before anything commits it.
    pub fn run_with(&self, tape: &Tape, rom: &[u8]) -> Result<Verdict, GymError> {
        let driver = self.driver;
        self.run_playered(tape, rom, |bot| (driver.player)(bot))
    }

    /// The same run for a player that is not one of the named [`Driver`]s.
    ///
    /// The seam exists because a `Driver`'s player is a function pointer and cannot carry
    /// data, which is the same limit `tests/skills.rs` records for its ablations. That is
    /// fine for the two players a `const` table holds and not fine for a player that *is*
    /// data: the program a search hands back is a list of macro-actions chosen at run time,
    /// so it can only reach the harness through something that takes the player as an
    /// argument. Scoring one anywhere else would mean re-implementing the verdict loop, and
    /// a verdict a second loop printed is a second measurement wearing the same name —
    /// which is exactly the disagreement SMB-029 found and pinned from the other side.
    pub fn run_playered(
        &self,
        tape: &Tape,
        rom: &[u8],
        player: impl FnOnce(BaseBot) -> Box<dyn Bot>,
    ) -> Result<Verdict, GymError> {
        let Start {
            mut machine,
            bot,
            frame: _,
        } = tape.replay(rom, self.seed)?;
        let mut player = player(bot);
        let opened = read_state(&machine);
        let started_at = (opened.world, opened.level);
        let lives = opened.lives;
        let mut furthest_x = opened.absolute_x;
        let mut no_progress_for = 0u64;
        let mut refusals = 0usize;
        let mut outcome = Outcome::TimedOut;
        let mut frames = 0u64;
        for elapsed in 1..=self.frame_budget {
            frames = elapsed;
            let at_frame = machine.ppu().frame_id();
            let state = read_state(&machine);
            if self.objective.held(&state, started_at) {
                // The meeting frame's own pixel belongs in the report. Read in this order —
                // objective first, position second — a `Met` row used to print a furthest X
                // *below* the threshold it had just met, which is a verdict that argues with
                // itself: `wall-2674` printed `Met` at furthest 2 656 against an objective of
                // 2 720, and the only reason the two numbers differed is the frame the loop
                // threw away.
                furthest_x = furthest_x.max(state.absolute_x);
                outcome = Outcome::Met;
                break;
            }
            if state.game_mode == MODE_END_GAME {
                outcome = Outcome::GameOver;
                break;
            }
            if state.lives < lives {
                outcome = Outcome::Died;
                break;
            }
            if state.absolute_x > furthest_x {
                furthest_x = state.absolute_x;
                no_progress_for = 0;
            } else {
                no_progress_for += 1;
                if no_progress_for >= self.stall_frames {
                    outcome = Outcome::Stuck;
                    break;
                }
            }
            let buttons = player.buttons(&machine);
            machine.run_frame([buttons, ControllerButtons::NONE])?;
            let produced = read_state(&machine);
            if player.observe(&produced, &machine, at_frame).is_some() {
                refusals += 1;
            }
        }
        Ok(Verdict {
            outcome,
            frames,
            furthest_x,
            refusals,
        })
    }

    /// Cut a new tape for this gym by running [`Gym::driver`] from power-on to
    /// `until`, and measure the verdict that start state produces.
    ///
    /// The run-up begins with the setup script the profile already defines, because a
    /// tape that started at the handover would be a tape whose first three hundred
    /// frames nobody recorded: replaying it from power-on would press the policy's
    /// buttons where the game was still expecting a Start press and land somewhere
    /// else entirely.
    ///
    /// After the handover the run-up belongs to the player this gym names, which is
    /// what makes a gym downstream of another player's work cuttable at all. Every
    /// committed tape is still reflex-cut and that is right: each of them sits exactly
    /// where the reflex stops, so the reflex can make the approach and the frames the
    /// driver is asked about are still ahead of it. The level's exit is the opposite
    /// case — the reflex dies at the pit, four hundred pixels short of it — and a tape
    /// the driver cannot run itself describes a start state its own driver will never
    /// be handed. What decides a cut is still Phase 2's rule and not this one: a gym is
    /// cut upstream of the failure it is about, never at it.
    ///
    /// The tape is replayed once before it is handed back. That costs a second
    /// run-up and buys the only check that matters at this moment: the bytes that
    /// are about to be committed are the bytes that produced the verdict printed
    /// beside them.
    pub fn record(&self, rom: &[u8], until: u64) -> Result<Recording, GymError> {
        let booted = profile::run_setup(self.tape.image.machine(rom)?, self.tape.start)
            .map_err(|e| GymError::Setup(e.to_string()));
        let (mut machine, gameplay_frame) = booted?;
        let handover =
            wait_for_handover(&mut machine).map_err(|e| GymError::Setup(e.to_string()))?;
        if until <= handover {
            return Err(GymError::BeforeHandover { until, handover });
        }
        let mut player = (self.driver.player)(BaseBot::default());
        let mut runs: Vec<(u8, u32)> = Vec::new();
        for frame in 1..=handover {
            push(&mut runs, setup_buttons(frame));
        }
        let mut refusals = 0usize;
        let mut furthest_x = read_state(&machine).absolute_x;
        let mut frame = machine.ppu().frame_id();
        while frame < until {
            let buttons = player.buttons(&machine);
            push(&mut runs, buttons);
            machine.run_frame([buttons, ControllerButtons::NONE])?;
            let produced = read_state(&machine);
            if player.observe(&produced, &machine, frame).is_some() {
                refusals += 1;
            }
            furthest_x = furthest_x.max(produced.absolute_x);
            frame = machine.ppu().frame_id();
        }
        let tape = Tape {
            image: self.tape.image,
            cartridge: machine.cartridge_identity(),
            runs: Cow::Owned(runs),
            start: self.tape.start,
            frame: until,
            golden_hash: machine.state_hash(),
        };
        let verdict = self.run_with(&tape, rom)?;
        Ok(Recording {
            tape,
            verdict,
            gameplay_frame,
            handover_frame: handover,
            refusals_before: refusals,
            furthest_x_before: furthest_x,
        })
    }
}

/// What [`Gym::record`] cut: a tape, the verdict measured from it, and the two
/// frame ids that say when the run-up was actually the game's and not the bot's.
#[derive(Debug)]
pub struct Recording {
    pub tape: Tape,
    /// Measured by replaying [`Recording::tape`], not by watching the run-up, so it
    /// is the same measurement [`Gym::run`] will make once the tape is committed.
    pub verdict: Verdict,
    /// Frame the mode byte said play.
    pub gameplay_frame: u64,
    /// Frame the game handed the player over; the policy starts on the one after it.
    pub handover_frame: u64,
    /// Refusals during the run-up, which is what a [`LedgerSeed::Warm`] gym arrives
    /// already knowing.
    pub refusals_before: usize,
    pub furthest_x_before: u16,
}

/// Append one frame's latch value, extending the run it belongs to.
fn push(runs: &mut Vec<(u8, u32)>, buttons: ControllerButtons) {
    let mask = buttons.bits();
    match runs.last_mut() {
        Some((last, count)) if *last == mask => *count += 1,
        _ => runs.push((mask, 1)),
    }
}

/// A latch value as the buttons it is, so a committed tape reads as a run-up and
/// not as a column of numbers.
pub fn button_names(mask: u8) -> String {
    let buttons = ControllerButtons::from_bits(mask);
    let mut named = Vec::new();
    for (name, button) in [
        ("A", ControllerButtons::A),
        ("B", ControllerButtons::B),
        ("SELECT", ControllerButtons::SELECT),
        ("START", ControllerButtons::START),
        ("UP", ControllerButtons::UP),
        ("DOWN", ControllerButtons::DOWN),
        ("LEFT", ControllerButtons::LEFT),
        ("RIGHT", ControllerButtons::RIGHT),
    ] {
        if buttons.contains(button) {
            named.push(name);
        }
    }
    if named.is_empty() {
        "NONE".to_owned()
    } else {
        named.join("|")
    }
}

/// Why a gym could not be run.
#[derive(Debug)]
pub enum GymError {
    /// The tape was recorded on a different image than the one loaded.
    WrongCartridge {
        expected: CartridgeIdentity,
        actual: CartridgeIdentity,
    },
    /// The recording does not cover the frame it claims to start on.
    ShortTape { played: u64, frame: u64 },
    /// Replaying the tape landed on a different machine state than the one recorded.
    /// The gym is not wrong and neither is the bot: the core moved.
    Drifted {
        expected: StateHash,
        actual: StateHash,
    },
    /// The run-up never reached the state a tape can start from.
    Setup(String),
    /// Asked to cut a tape that ends before the game has handed the player over,
    /// where there is no policy run to record yet.
    BeforeHandover { until: u64, handover: u64 },
    /// A [`Image::Fabricated`] tape names an offset past the end of the image, so there is
    /// no byte there to change and the level it describes cannot be booted at all.
    PatchPastEnd { offset: usize, byte_len: usize },
    /// A [`Image::Fabricated`] tape names a byte that already holds the value it would
    /// write. That is not a fabricated level, it is the cartridge, and a tape that claims
    /// otherwise would print a verdict for a level nobody patched.
    PatchChangesNothing { offset: usize, value: u8 },
    /// The tape could not be put under the profile at all.
    Cartridge(Unusable),
    /// The core failed mid-run.
    Machine(MachineError),
    /// A checkpoint made by this machine would not go back on it. Only reachable through
    /// [`crate::search`], which is the only caller that rewinds, and the only real cause is
    /// a checkpoint carried over from a different cartridge.
    State(StateError),
}

impl fmt::Display for GymError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongCartridge { expected, actual } => write!(
                f,
                "tape was recorded on {expected:?} and the loaded cartridge is {actual:?}",
            ),
            Self::ShortTape { played, frame } => write!(
                f,
                "tape covers {played} frames but claims to start on frame {frame}",
            ),
            Self::Drifted { expected, actual } => write!(
                f,
                "tape replayed to {actual} where it was recorded at {expected}: the core moved, \
                 not the bot",
            ),
            Self::Setup(reason) => write!(f, "the run-up never produced a start state: {reason}"),
            Self::BeforeHandover { until, handover } => write!(
                f,
                "a tape ending on frame {until} ends before the handover on frame {handover}",
            ),
            Self::PatchPastEnd { offset, byte_len } => write!(
                f,
                "the tape patches {offset:#06x} of an image {byte_len} bytes long, which is \
                 past the end of it",
            ),
            Self::PatchChangesNothing { offset, value } => write!(
                f,
                "the tape patches {offset:#06x} to {value:#04x}, which is what that byte \
                 already holds: the image is the cartridge and not a fabricated level",
            ),
            Self::Cartridge(error) => write!(f, "{error}"),
            Self::Machine(error) => write!(f, "the core stopped: {error}"),
            Self::State(error) => write!(f, "a checkpoint would not go back: {error}"),
        }
    }
}

impl Error for GymError {}

impl From<Unusable> for GymError {
    fn from(error: Unusable) -> Self {
        Self::Cartridge(error)
    }
}

impl From<MachineError> for GymError {
    fn from(error: MachineError) -> Self {
        Self::Machine(error)
    }
}

impl From<StateError> for GymError {
    fn from(error: StateError) -> Self {
        Self::State(error)
    }
}
