//! The gyms this project has needed, as opposed to the ones it could have written.
//!
//! Every gym here came out of a run that stopped somewhere and could not say why.
//! That is the only source worth committing: a gym invented from imagination is a
//! situation the model may never meet, and Phase 6 of `docs/smb-execution-plan.md`
//! defers invented levels for exactly that reason.
//!
//! A gym is a `const`, its tape is committed as button runs, and `smb-ai`'s `gym`
//! example re-measures every verdict here against the one the gym carries.

use std::borrow::Cow;

use crate::{
    gym::{self, Gym, LedgerSeed, Objective, Outcome, Tape, Verdict},
    skills,
};

/// The run-up both camera-limit gyms start from: the base policy from power-on to
/// frame 1167, which is the frame absolute X has just stopped moving at 1544 while
/// the game still holds the controller.
///
/// Recorded, not authored — `gym --record 1167` cut it and replayed it before
/// printing it. The three setup runs at the front are DirtSim's Start press at
/// frame 120 and the level load after it; the policy's own first frame is 288.
const CAMERA_LIMIT_TAPE: Tape = Tape {
    image: gym::Image::Cartridge,
    cartridge: smb_model::cartridge::SMB_IDENTITY,
    runs: Cow::Borrowed(&[
        (0x00, 119), // NONE
        (0x08, 1),   // START
        (0x00, 167), // NONE: the level is still being placed
        (0x82, 119), // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 10),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 23),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 3),   // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 33),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 68),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 12),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 35),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 9),   // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 74),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 10),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 73),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 38),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 1),   // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 92),  // B|RIGHT
    ]),
    start: None,
    frame: 1167,
    golden_hash: engine_nes::StateHash {
        version: 3,
        value: 0xa73c_ebb1_ed21_4d50,
    },
};

/// The stop that ends every run of 1-1 today, and the first question the harness was
/// built to ask. Absolute X holds at 1544 while the camera is locked, he is falling
/// rather than blocked, no artwork is involved, and the model has nothing to say.
///
/// The objective is 16 pixels past where he stops, so the verdict is about the stop
/// and not about a distance the bot was already at.
pub const CAMERA_LIMIT: Gym = Gym {
    name: "camera-limit",
    objective: Objective::ReachX { at_least: 1600 },
    seed: LedgerSeed::Cold,
    driver: gym::REFLEX,
    tape: CAMERA_LIMIT_TAPE,
    frame_budget: 600,
    stall_frames: 120,
    recorded: Verdict {
        outcome: Outcome::Stuck,
        frames: 120,
        furthest_x: 1544,
        refusals: 0,
    },
};

/// The same frame, the same buttons and the same budget, with the refusals the
/// run-up already earned handed to the model instead of wiped.
///
/// This is the pair the tape exists to make possible: two gyms whose only difference
/// is what the model remembers, run from bits that are identical to each other. What
/// it measures here is that the difference is nothing, because the thing at the
/// camera limit never refused him and so was never available to be remembered.
pub const CAMERA_LIMIT_REMEMBERING: Gym = Gym {
    name: "camera-limit-remembering",
    objective: CAMERA_LIMIT.objective,
    seed: LedgerSeed::Warm,
    tape: CAMERA_LIMIT_TAPE,
    driver: CAMERA_LIMIT.driver,
    frame_budget: CAMERA_LIMIT.frame_budget,
    stall_frames: CAMERA_LIMIT.stall_frames,
    recorded: Verdict {
        outcome: Outcome::Stuck,
        frames: 120,
        furthest_x: 1544,
        refusals: 0,
    },
};

/// The run-up the pit gym starts from: the base policy from power-on to frame 1040,
/// which is absolute X 1226 at full running speed, mid-jump, upstream of the pit.
///
/// He is in the air on that frame rather than on the ground — the base policy jumps on
/// its own way — and comes down on frame 1060 at absolute X 1276, a hundred pixels of
/// level short of the lip he walks off on frame 1100.
///
/// Recorded, not authored — `gym --record 1040 pit-1379` cut it and replayed it
/// before printing it. It is the same run the camera-limit tape is running through,
/// stopped 127 frames earlier, and it is committed separately rather than derived
/// because a tape is the bytes that produced a verdict, not an expression.
const PIT_1379_TAPE: Tape = Tape {
    image: gym::Image::Cartridge,
    cartridge: smb_model::cartridge::SMB_IDENTITY,
    runs: Cow::Borrowed(&[
        (0x00, 119), // NONE
        (0x08, 1),   // START
        (0x00, 167), // NONE: the level is still being placed
        (0x82, 119), // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 10),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 23),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 3),   // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 33),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 68),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 12),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 35),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 9),   // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 74),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 10),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 73),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 38),  // B|RIGHT
        (0x83, 6),   // A|B|RIGHT
    ]),
    start: None,
    frame: 1040,
    golden_hash: engine_nes::StateHash {
        version: 3,
        value: 0x2197_cfcb_e64d_892a,
    },
};

/// The same stop cut upstream of the fall, so that a skill has something to do about
/// it.
///
/// `camera-limit` is cut at frame 1167, which measurement has since put *inside* the
/// fall: he leaves the ground on frame 1100 and that tape starts 67 frames later, so
/// the frame the jump had to start on is already behind the start state and no policy
/// can be measured against it — its verdict can only ever be `Stuck`, however good the
/// bot gets. This tape stops 153 pixels short of the pit's near edge, which makes it
/// the first start state here a bot can win from rather than only fail on.
///
/// The objective stays at 1600 and now discriminates rather than merely sits past the
/// stop: a pit fall ends with absolute X clamped at 1549 by the screen edge, so
/// reaching 1600 means he crossed rather than fell.
///
/// Measured both ways from the same bits: the reflex still loses here — `Stuck` after
/// 248 frames at absolute X 1544, the hole doing what it did to it — and the script of
/// [`skills::SCRIPT`] crosses on frame 151. The two numbers are the same tape with one
/// field changed, which is the only kind of evidence that a library is worth the frames
/// it costs.
///
/// The verdict this gym carries is the script's, because a gym's recorded verdict is
/// what its own driver does; `tests/skills.rs` pins the reflex's alongside it so neither
/// half of the pair can rot on its own.
pub const PIT_1379: Gym = Gym {
    name: "pit-1379",
    objective: CAMERA_LIMIT.objective,
    seed: LedgerSeed::Cold,
    tape: PIT_1379_TAPE,
    driver: skills::SCRIPTED,
    frame_budget: CAMERA_LIMIT.frame_budget,
    stall_frames: CAMERA_LIMIT.stall_frames,
    recorded: Verdict {
        outcome: Outcome::Met,
        frames: 151,
        furthest_x: 1601,
        refusals: 0,
    },
};

/// The run-up the pipe gym starts from: the base policy from power-on to frame 616,
/// which is absolute X 546 on the ground at full running speed, sixty-two pixels short of
/// the second pipe in 1-1 and one refusal short of knowing what that pipe is.
///
/// Recorded, not authored — `gym --record 616 pipe-608` cut it and replayed it before
/// printing it. The run-up holds no refusal at all, so this gym's `Cold` and `Warm` seeds
/// are the same start state; the lesson about the pipe is earned inside the gym, which is
/// the whole point of asking it there.
const PIPE_608_TAPE: Tape = Tape {
    image: gym::Image::Cartridge,
    cartridge: smb_model::cartridge::SMB_IDENTITY,
    runs: Cow::Borrowed(&[
        (0x00, 119), // NONE
        (0x08, 1),   // START
        (0x00, 167), // NONE: the level is still being placed
        (0x82, 119), // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 10),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 23),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 3),   // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 33),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 41),  // B|RIGHT
    ]),
    start: None,
    frame: 616,
    golden_hash: engine_nes::StateHash {
        version: 3,
        value: 0xdcc8_e428_5344_c231,
    },
};

/// A pipe, cut upstream of the contact, for the one skill in the library that acts on a
/// wall.
///
/// The first gym `clear-wall` needed and did not have: Phase 3's exit asks each skill for
/// a situation that fails without it, and the two skills that had one were both about the
/// hole. This is the wall, taken from the run that stopped the reader-only policy at
/// absolute X 899 — the same pipe, one pipe earlier in the level than the one SMB-007
/// named, and the one the reflex is refused at on frame 642.
///
/// The start state is sixty-two pixels short of it at full running speed with a cold
/// ledger, which is what makes the verdict about the library rather than about the
/// memory: the pipe's artwork is not in the load-bearing set, so nothing in the picture
/// says *wall* until the game has refused him, and the run therefore earns its lesson
/// inside itself and then has to use it. `Met` after 108 frames at absolute X 698 with
/// exactly two refusals is the script being told the pipe is solid and jumping it anyway:
/// the first is the pipe body at tile `$68` on frame 642, flush at absolute X 594, and the
/// second is the cell above it at tile `$64` on frame 650, which the jump it had already
/// committed records on its way past. Take `clear-wall` out of the library and the same
/// start state has no answer to a solid column at all, however well the model knows it.
pub const PIPE_608: Gym = Gym {
    name: "pipe-608",
    objective: Objective::ReachX { at_least: 700 },
    seed: LedgerSeed::Cold,
    tape: PIPE_608_TAPE,
    driver: skills::SCRIPTED,
    frame_budget: CAMERA_LIMIT.frame_budget,
    stall_frames: CAMERA_LIMIT.stall_frames,
    recorded: Verdict {
        outcome: Outcome::Met,
        frames: 108,
        furthest_x: 700,
        refusals: 2,
    },
};

/// The run-up the flagpole gym starts from: this gym's own driver — the script — from
/// power-on to frame 1900, which is absolute X 3005 on the ground at full running speed,
/// a hundred and sixty-three pixels short of the flagpole and one pit behind it.
///
/// Recorded, not authored — `gym --record 1900 flagpole-3168` cut it and replayed it
/// before printing it. This is the first tape here the reflex could not have cut: it
/// spends two lives at the hole four hundred pixels back, so every frame between the pit
/// and the level's exit is a run-up only the script can make. That is the whole reason
/// [`Gym::record`] runs the gym's own driver rather than the base policy.
const FLAGPOLE_3168_TAPE: Tape = Tape {
    image: gym::Image::Cartridge,
    cartridge: smb_model::cartridge::SMB_IDENTITY,
    runs: Cow::Borrowed(&[
        (0x00, 119), // NONE
        (0x08, 1),   // START
        (0x00, 167), // NONE
        (0x82, 119), // B|RIGHT
        (0x83, 4),   // A|B|RIGHT
        (0x82, 67),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 72),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 43),  // B|RIGHT
        (0x83, 4),   // A|B|RIGHT
        (0x82, 37),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 86),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 59),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 30),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 40),  // B|RIGHT
        (0x83, 4),   // A|B|RIGHT
        (0x82, 20),  // B|RIGHT
        (0x83, 4),   // A|B|RIGHT
        (0x82, 22),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 47),  // B|RIGHT
        (0x83, 4),   // A|B|RIGHT
        (0x82, 57),  // B|RIGHT
        (0x83, 4),   // A|B|RIGHT
        (0x82, 45),  // B|RIGHT
        (0x83, 4),   // A|B|RIGHT
        (0x82, 60),  // B|RIGHT
        (0x83, 4),   // A|B|RIGHT
        (0x82, 83),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 17),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 33),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 67),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 29),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 61),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 63),  // B|RIGHT
        (0x83, 4),   // A|B|RIGHT
        (0x82, 43),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 34),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 10),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 13),  // B|RIGHT
    ]),
    start: None,
    frame: 1900,
    golden_hash: engine_nes::StateHash {
        version: 3,
        value: 0x97f2_d3ee_150f_8352,
    },
};

/// 1-1's exit, cut upstream of it, for the one column in the level no jump gets over.
///
/// The flagpole is a column the reader reports as solid and twelve rows tall — ninety-six
/// pixels, against [`skills::LONG_JUMP`]'s measured rise of seventy-five — and the skill
/// that owns it is [`skills::REACH_TALL_WALL`], whose postcondition is arrival at the column
/// rather than a landing past it, because this level ends by being touched and not by being
/// passed.
///
/// **The record this gym exists for is the accident that came before it.** While
/// [`smb_model::affordances::MAX_WALL_ROWS`] capped a reported height at eight rows the
/// height gate could not fire, `clear-wall` took the frame, and the level ended by a
/// constant rather than by design. At the honest twelve the same tape is `Met` with the
/// tall-wall skill in the library and `Stuck` after 666 frames at absolute X 3155 with
/// ninety-two refusals without it — and deleting `clear-wall`, which used to be the
/// deletion that stranded the run, now changes nothing. `tests/skills.rs` pins all three
/// verdicts.
///
/// **The verdict below was re-recorded, and what moved it is a coupling rather than this
/// gym.** It read `Met` after 736 frames at absolute X 3267 with one refusal; it measures
/// `Met` after 715 at 3266 with none. The level ending is met twenty-one frames sooner and
/// one pixel shorter, at the pixel the last paragraph of this comment already says the game
/// holds him on. What changed is `LOAD_BEARING_TILES` in `smb_model::frame`, which the
/// 32-start sweep grew from nine ids to twenty-five. Two of the new ones, `$ab` and `$ad`,
/// are the flagpole's own base block: they stand at row 23, his feet are at row 25, so they
/// land at rise 2, inside the two rows `wall_ahead` samples — and `wall_ahead` decides a wall
/// with `is_load_bearing(tile) || resistance.refused(..)`. Every id that set takes widens
/// what counts as a wall in every gym at once, with no skill, envelope or constant touched,
/// and that is the coupling to audit this number against: a verdict here is not only this
/// gym's. The pole now reaches the wall skill off the picture instead of only off a refusal,
/// so the refusal is gone rather than survived, and the deletion that strands the run is
/// still `reach-tall-wall`'s.
///
/// The objective is the level's own ending rather than a pixel, because the pixel is the
/// thing under dispute: absolute X holds at 3161 for sixty-four frames while the game
/// takes the grab, and a `ReachX` past the pole would be met by the walk into the castle
/// whether or not anything understood the pole. `ClearLevel` asks the only question that
/// cannot be answered by drifting past a wall.
///
/// The two budgets are sized by the ending and not by the obstacle, which is worth
/// saying out loud because it is the one place a stall window has to be measured against
/// the game rather than against a bot: after the grab he walks to the castle door, and
/// the game then holds absolute X at 3266 for four hundred and eighty-eight frames while
/// it plays the level out. A stall window of the house's 120 frames calls that `Stuck`
/// two hundred and sixty-eight frames before the level says it is finished.
pub const FLAGPOLE_3168: Gym = Gym {
    name: "flagpole-3168",
    objective: Objective::ClearLevel,
    seed: LedgerSeed::Cold,
    tape: FLAGPOLE_3168_TAPE,
    driver: skills::SCRIPTED,
    frame_budget: 900,
    stall_frames: 600,
    recorded: Verdict {
        outcome: Outcome::Met,
        frames: 715,
        furthest_x: 3266,
        refusals: 0,
    },
};

/// The run-up the plant-wall gym starts from: this gym's own driver — the script — from
/// power-on in 6-2 to frame 390, which is absolute X 240 on the ground at full running
/// speed, upstream of the frame the plant three cells ahead comes inside its trigger.
///
/// Recorded, not authored — `gym --record 390 plant-wall-304` cut it and replayed it
/// before printing it. This is the first tape here that does not start in world 1, which
/// is what [`Tape::start`] is for: the run-up is the script's own approach to the wall,
/// and the level it happens in is a pair of bytes written before the Start press.
const PLANT_WALL_304_TAPE: Tape = Tape {
    image: gym::Image::Cartridge,
    cartridge: smb_model::cartridge::SMB_IDENTITY,
    runs: Cow::Borrowed(&[
        (0x00, 119), // NONE
        (0x08, 1),   // START
        (0x00, 167), // NONE: the level is still being placed
        (0x82, 103), // B|RIGHT
    ]),
    start: Some((5, 0x01)),
    frame: 390,
    golden_hash: engine_nes::StateHash {
        version: 3,
        value: 0xe732_3458_6e15_0259,
    },
};

/// A wall the library is tall enough for, lost to the run-up it spent getting there.
///
/// The column at absolute X 304 is pipe body with a plant on top of it, and the reader
/// reports it as `wall 64 px at 304`: eight cells of drawing, and not a cap. That number
/// is the same under [`smb_model::affordances::MAX_WALL_ROWS`]'s twelve-row ceiling as it
/// was under the eight one — 2-2's column at pixel 176 is the one that moved, from 64 px to
/// 96 px — so the height gate is not what stops the script here, and sixty-four is inside
/// the long jump's measured seventy-five pixels of rise anyway. What the record shows
/// instead is the approach: `hop-obstacle` fires at the plant 48 pixels ahead, its
/// four-frame hold lands him flush
/// at X 290, and `clear-wall` then wins the choice from a pixel with no run-up left and
/// attacks with the twenty-frame hold. It is refused, he lands back on that pixel, and
/// nothing about the failed takeoff is kept: fifteen refusals in a hundred and forty-one
/// frames, all of them against the same cell.
///
/// The reflex is refused once by the same column and is past it, because its
/// [`crate::policy::JUMP_HOLD_FRAMES`] is twenty where the hop's is four: it is airborne
/// before the wall is flush, and a wall is only unjumpable from the pixel you are pressed
/// against. That pair is why this gym exists and why `tests/skills.rs` pins both halves.
/// The library does not need a taller jump here; it needs a skill that does not spend its
/// run-up on the way to the thing it is about to jump, and a takeoff that failed its own
/// postcondition has to leave a trace for that to be learnable at all.
pub const PLANT_WALL_304: Gym = Gym {
    name: "plant-wall-304",
    objective: Objective::ReachX { at_least: 336 },
    seed: LedgerSeed::Cold,
    tape: PLANT_WALL_304_TAPE,
    driver: skills::SCRIPTED,
    frame_budget: 240,
    stall_frames: CAMERA_LIMIT.stall_frames,
    recorded: Verdict {
        outcome: Outcome::Stuck,
        frames: 141,
        furthest_x: 291,
        refusals: 15,
    },
};

/// The run-up this gym starts from: the script's own first frames of 1-1, from power-on to
/// frame 288, on **the cartridge with `0x1348` written `0x8d`**.
///
/// Recorded, not authored — `gym --record 288 fabricated-wall-224` cut it, replayed it and
/// printed it, and the `image:` line it printed is the line committed here. Two things make
/// this tape unlike the other five. It is the first that does not run on the pinned cartridge,
/// so it carries [`gym::Image::Fabricated`] and the identity of the *patched* image rather
/// than [`smb_model::cartridge::SMB_IDENTITY`]; the patch is pinned twice over, once as the
/// offset and value that made the image and once as the hash of what the machine booted. And
/// it needs no `start` pair, because the byte moves a level that 1-1 already is — the level
/// selection is the cartridge's own default and the patch does the rest.
///
/// The four setup runs are the same ones every other tape here carries: DirtSim's Start press
/// at frame 120 and the level load after it. The policy's own first frame is 288.
const FABRICATED_WALL_224_TAPE: Tape = Tape {
    image: gym::Image::Fabricated {
        offset: 0x1348,
        value: 0x8d,
    },
    cartridge: engine_nes::CartridgeIdentity {
        byte_len: 40_976,
        fnv1a64: 0x3ca8_58c0_4e57_3f3e,
    },
    runs: Cow::Borrowed(&[
        (0x00, 119), // NONE
        (0x08, 1),   // START
        (0x00, 167), // NONE: the level is still being placed
        (0x82, 1),   // B|RIGHT: the script's first frame, one past the handover
    ]),
    start: None,
    frame: 288,
    golden_hash: engine_nes::StateHash {
        version: 3,
        value: 0x4d5c_39f6_4f2c_06aa,
    },
};

/// A wall the cartridge has never contained, cleared by the library exactly as written.
///
/// This is the mission's Phase 6 exit sentence with a verdict attached: *a gym for an obstacle
/// the cartridge never contained is cleared by an unchanged library*. The obstacle is a
/// column two cells wide and four tall at columns 28 and 29 of 1-1's first screen, resting on
/// the ground's surface row 25, so it occupies world pixels 224 through 239 and stands
/// thirty-two pixels off the floor. It is not in the cartridge. It is there because one byte
/// of program data was written before power-on, and nothing about it is remembered from a ROM
/// map — SMB-031's scan found the byte by poking it, and `fabricate shape 0x1348` found the
/// object by asking all 256 settings what they draw.
///
/// **The library is untouched, and that is still the whole measurement.** No entry was added,
/// no precondition widened and no envelope retuned for it: the driver is [`skills::SCRIPT`],
/// the same three skills that clear the pipe and the pit, and the column is not in the
/// cartridge. It is `Met` after 112 frames at absolute X 264 with **no** refusal, because
/// `smb_model::affordances::wall_ahead` reads it off the picture before he touches it.
///
/// **The half this gym was built to demonstrate is no longer demonstrated here.** It used to
/// report one refusal, and that refusal was the tree's evidence for SMB-017's rule — that
/// solidity is learned from the game's refusals and keyed on the artwork that refused —
/// applied to artwork nobody here had ever seen. The rule does not fire on this column any
/// more, and the measurement that says so is one line: of the 249 settings of `0x1348` that
/// change the level, 248 walk to absolute X 297 and the single one that stops him is `0x8d`,
/// whose third row is `$6c`/`$6d` — artwork the 32-start sweep found under his feet in 4-3
/// and took into `LOAD_BEARING_TILES`, where `wall_ahead` believes it. So there is no setting
/// of this byte that is solid to the game and unknown to the set, and re-picking a value
/// cannot bring the refusal back. What survives is the weaker sentence this comment opens
/// with, and it is still worth a gym: an obstacle the cartridge never contained, cleared by a
/// library nobody edited for it. **The debt:** a gym that tests transfer needs fabricated
/// artwork the game refuses *and* that the 32-start sweep has never seen at his feet, and
/// `0x1348` has been measured not to contain one. `tests/skills.rs` carried the matching
/// expectation of a single refusal; it was moved with this paragraph rather than after it.
///
/// **The ablation fails, and the stall window is what notices.** Take `clear-wall` out —
/// `gym --without clear-wall fabricated-wall-224` — and the verdict is `Stuck` after 211
/// frames at absolute X 211 with eighteen refusals. The library still holds `hop-obstacle`,
/// and it is nearly good enough: aimed at an enemy forty-eight pixels ahead of the wall, its
/// rise is thirty-nine pixels where the wall is thirty-two, so given six hundred frames of
/// holding its buttons it does eventually get over, to absolute X 436 after fifty-five
/// refusals and two hundred and sixty frames of being told no. A library that clears an
/// obstacle in one jump and one that clears it by accident two hundred and sixty frames later
/// are not the same library, and the harness's stall window is the instrument that tells them
/// apart. Both halves are pinned in `tests/skills.rs`, and `film --without clear-wall` films
/// the second.
///
/// The objective is absolute X 264 — column 33, three columns past the structure's right edge
/// at 240 — so it cannot be satisfied by a body standing on top of it. The budget is the
/// house's 600 frames and the stall window the house's 120, neither of which was sized for
/// this gym: a fabricated level is supposed to be met by rules that already exist, and a
/// budget tuned to make a verdict come out right would have made the verdict mean nothing.
pub const FABRICATED_WALL_224: Gym = Gym {
    name: "fabricated-wall-224",
    objective: Objective::ReachX { at_least: 264 },
    seed: LedgerSeed::Cold,
    tape: FABRICATED_WALL_224_TAPE,
    driver: skills::SCRIPTED,
    frame_budget: 600,
    stall_frames: 120,
    recorded: Verdict {
        outcome: Outcome::Met,
        frames: 112,
        furthest_x: 264,
        refusals: 0,
    },
};

/// The run-up this gym starts from: its own driver — the planner — from power-on in 1-2 to
/// frame 1 500, which is absolute X 2 372 on the ground at running speed.
///
/// Recorded, not authored — `gym --record 1500 wall-2674` cut it and replayed it before
/// printing it, under the name the gym had then. It keeps the one property that made it
/// worth cutting: this is the first tape here that only a searching player can cut. The
/// reflex and the script both stop inside the first thousand pixels of 1-2, so the three
/// hundred and fifty pixels of level between them and this frame exist on no ledger but the
/// planner's, and the mission's comparison — where search beats a script — is printed here
/// as a dependency rather than as a verdict.
const CLEAR_1_2_TAPE: Tape = Tape {
    image: gym::Image::Cartridge,
    cartridge: smb_model::cartridge::SMB_IDENTITY,
    runs: Cow::Borrowed(&[
        (0x00, 119), // NONE
        (0x08, 1),   // START
        (0x00, 217), // NONE
        (0x83, 20),  // A|B|RIGHT
        (0x82, 32),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 32),  // B|RIGHT
        (0x83, 4),   // A|B|RIGHT
        (0x82, 27),  // B|RIGHT
        (0x00, 12),  // NONE
        (0x83, 4),   // A|B|RIGHT
        (0x82, 27),  // B|RIGHT
        (0x83, 4),   // A|B|RIGHT
        (0x82, 27),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 32),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 32),  // B|RIGHT
        (0x83, 4),   // A|B|RIGHT
        (0x82, 27),  // B|RIGHT
        (0x83, 4),   // A|B|RIGHT
        (0x82, 27),  // B|RIGHT
        (0x83, 4),   // A|B|RIGHT
        (0x82, 51),  // B|RIGHT
        (0x83, 4),   // A|B|RIGHT
        (0x82, 27),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 32),  // B|RIGHT
        (0x83, 4),   // A|B|RIGHT
        (0x82, 27),  // B|RIGHT
        (0x83, 4),   // A|B|RIGHT
        (0x82, 27),  // B|RIGHT
        (0x00, 12),  // NONE
        (0x83, 20),  // A|B|RIGHT
        (0x82, 32),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 56),  // B|RIGHT
        (0x00, 12),  // NONE
        (0x83, 20),  // A|B|RIGHT
        (0x82, 32),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 32),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 56),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 32),  // B|RIGHT
        (0x00, 12),  // NONE
        (0x83, 20),  // A|B|RIGHT
        (0x82, 32),  // B|RIGHT
        (0x83, 4),   // A|B|RIGHT
        (0x82, 27),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 32),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 32),  // B|RIGHT
        (0x83, 5),   // A|B|RIGHT
    ]),
    start: Some((0, 0x02)), // world 1, level byte 0x02
    frame: 1500,
    golden_hash: engine_nes::StateHash {
        version: 3,
        value: 0xeccbe7ffb0da171b,
    },
};

/// The way out of 1-2, from a frame neither of the older players can reach.
///
/// This gym was `wall-2674`, and the wall was never the thing. It was cut at the pinch at
/// absolute X 2 674 — the five-wide object of ids `0x86`-`0x94` with a ceiling pipe of
/// `0x68 0x69 0x26 0x6a` down his own row — which is the stop that taught this project its
/// frontier collapses to standing (SMB-037). SMB-040 fixed the rollout's air clock and the
/// pinch stopped happening: from this same tape the planner takes the mouth at 2 656 and
/// never arrives at 2 674, which is why the row's refusals went from three to none. An
/// objective at 2 720 sat *behind* the level's own exit, so the only way to meet it was to
/// be carried past the wall by the pipe, and the row printed that as a climb until
/// [`Objective::ReachX`] learned to ask who holds the controller.
///
/// What the objective asks now is what the level asks: finish 1-2. It comes back `Met` in
/// 1 179 frames at absolute X 3 266, the castle door, with four refusals, inside a budget of
/// 2 400 — the first gym here that finishes an underground level, and the only one whose
/// start state is a frame the level's own exit is downstream of.
///
/// **This verdict was re-recorded on 2026-11-24, and the instrument is named because the
/// number is the argument.** It carried 1 200 frames and six refusals from the commit that
/// cut it, and `cargo run --example gym` now returns 1 179 and four over the same tape.
/// What moved is not this gym: it is SMB-069's settle, which stopped pricing a leaf from a
/// frame in mid-air and reads the price at a footfall instead, so the same search takes the
/// exit twenty-one frames sooner and is refused twice fewer on the way. `frame_budget` here
/// is 2 400 and was 2 400 in the commit that recorded 1 200, so whatever else that number
/// was, it was not this gym running out of budget -- SMB-070 untangles the sentence.
///
/// **What is left to measure is what the two ablations took away, not what they gave.**
/// Both halves of the unlock this comment used to claim were ablated again over all nine
/// gyms. `PINNED` set to zero leaves the nine-row table byte-identical. `ESCAPE` emptied of
/// both leftward entries — the real ablation, and a new one: the sentence this comment
/// carried emptied [`crate::search::RETREATS`], which the planner never reads, because
/// [`crate::search::ESCAPE`] names `BACK` and `RUN_LEFT` directly, so that ablation could
/// not have failed. Emptied for real, the table is identical again. The rule written to
/// unlock this pinch and the move it was written to make room for are therefore unfalsified
/// rather than proven, and each now owes a gym that it fails.
pub const CLEAR_1_2: Gym = Gym {
    name: "clear-1-2",
    objective: Objective::ClearLevel,
    seed: LedgerSeed::Cold,
    tape: CLEAR_1_2_TAPE,
    driver: crate::planner::PLANNED,
    frame_budget: 2400,
    stall_frames: 600,
    recorded: Verdict {
        outcome: Outcome::Met,
        frames: 1179,
        furthest_x: 3266,
        refusals: 4,
    },
};

/// The run-up the mouth gym starts from: this gym's own driver — the planner — from
/// power-on in 1-2 to frame 1 853, which is absolute X 2 549 on the ground, the last
/// frame before its last death that had its feet on something.
///
/// Recorded, not authored — `gym --record 1853 mouth-2656` cut it and replayed it
/// before printing it.
const MOUTH_2656_TAPE: Tape = Tape {
    image: gym::Image::Cartridge,
    cartridge: smb_model::cartridge::SMB_IDENTITY,
    runs: Cow::Borrowed(&[
        (0x00, 119), // NONE
        (0x08, 1),   // START
        (0x00, 217), // NONE
        (0x83, 20),  // A|B|RIGHT
        (0x82, 32),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 32),  // B|RIGHT
        (0x83, 4),   // A|B|RIGHT
        (0x82, 27),  // B|RIGHT
        (0x00, 12),  // NONE
        (0x83, 4),   // A|B|RIGHT
        (0x82, 27),  // B|RIGHT
        (0x83, 4),   // A|B|RIGHT
        (0x82, 27),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 32),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 32),  // B|RIGHT
        (0x83, 4),   // A|B|RIGHT
        (0x82, 27),  // B|RIGHT
        (0x83, 4),   // A|B|RIGHT
        (0x82, 27),  // B|RIGHT
        (0x83, 4),   // A|B|RIGHT
        (0x82, 51),  // B|RIGHT
        (0x83, 4),   // A|B|RIGHT
        (0x82, 27),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 32),  // B|RIGHT
        (0x83, 4),   // A|B|RIGHT
        (0x82, 27),  // B|RIGHT
        (0x83, 4),   // A|B|RIGHT
        (0x82, 27),  // B|RIGHT
        (0x00, 12),  // NONE
        (0x83, 20),  // A|B|RIGHT
        (0x82, 32),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 56),  // B|RIGHT
        (0x00, 12),  // NONE
        (0x83, 20),  // A|B|RIGHT
        (0x82, 32),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 32),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 56),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 32),  // B|RIGHT
        (0x00, 12),  // NONE
        (0x83, 20),  // A|B|RIGHT
        (0x82, 32),  // B|RIGHT
        (0x83, 4),   // A|B|RIGHT
        (0x82, 27),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 32),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 32),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 32),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 32),  // B|RIGHT
        (0x83, 4),   // A|B|RIGHT
        (0x82, 27),  // B|RIGHT
        (0x00, 120), // NONE
        (0x40, 96),  // LEFT
        (0x00, 7),   // NONE
    ]),
    start: Some((0, 0x02)), // world 1, level byte 0x02
    frame: 1853,
    golden_hash: engine_nes::StateHash {
        version: 3,
        value: 0xe102_1044_1dd9_52a9,
    },
};

/// The mouth at absolute X 2 656 in 1-2, which the search had never once entered.
///
/// SMB-038 probed the frame this gym starts on with ten held combinations. Eight of
/// them died inside the window, five of them on frame 293, which is the frame the run's
/// own death lands on. Two survived, and both of those jumped: each left the ground
/// once, reached 2 656, and left the table by entering travel, on frame 170 and 187.
/// Asked the same frame itself the planner long-jumped to 2 585 and then long-jumped
/// again from 2 663 — it jumped clean over the mouth and parked on the wall at 2 785.
///
/// **This gym measures the rollout's air clock, and both halves were run against it.**
/// With the clock ageing on every frame the reader cannot call grounded, this start
/// state came back `Stuck` after 729 frames at absolute X 2 676 with seven refusals.
/// The reason is arithmetic: a pipe travel is at least a hundred and seventy frames in
/// which `is_grounded()` is false because the game rather than the player owns the
/// frame, `LONG_AIR_FRAMES` is fifty-two, and so every leaf that reached the mouth was
/// worth `LOST` before it could reach anything past it. The search did not fail to find
/// the way out of 1-2; it priced the way out of every level as a fall into a pit.
/// Freeze the clock on the frames the game keeps for itself and the same start state
/// comes back `Met` after 316 frames at absolute X 2 900 with one button refused. The
/// row below carried 315 and none, and what moved the two of them is not established
/// here. Nothing in the suite reads `frames` or `refusals`, so the only thing that ever
/// said the row and the machine disagreed was this line printing `DIFFERS` — and an
/// alarm that fires on a gym nobody touched is an alarm that gets ignored on the one
/// that means something. Re-measured on `5c5363d2` by `gym` with no arguments.
///
/// The objective is absolute X 2 900 because that is where the probe left the body:
/// past the mouth, in a room drawn in the overworld's palette, with the level byte
/// still naming 1-2. Reaching it is the claim this gym is allowed to make. What that
/// room *is* is a separate question this gym deliberately does not answer.
pub const MOUTH_2656: Gym = Gym {
    name: "mouth-2656",
    objective: Objective::ReachX { at_least: 2900 },
    seed: LedgerSeed::Cold,
    tape: MOUTH_2656_TAPE,
    driver: crate::planner::PLANNED,
    frame_budget: 900,
    stall_frames: 600,
    recorded: Verdict {
        outcome: Outcome::Met,
        frames: 316,
        furthest_x: 2900,
        refusals: 1,
    },
};

/// The frame 1-3's planner was first asked to decide on, cut by its own hand.
///
/// Recorded, not authored -- `gym --record 490 step-636` cut it and replayed it before
/// printing it, so the run-up is the planner's own buttons rather than a transcription of
/// a tape file that lived in /tmp.
const STEP_636_TAPE: Tape = Tape {
    image: gym::Image::Cartridge,
    cartridge: smb_model::cartridge::SMB_IDENTITY,
    runs: Cow::Borrowed(&[
        (0x00, 119), // NONE
        (0x08, 1),   // START
        (0x00, 167), // NONE
        (0x83, 20),  // A|B|RIGHT
        (0x82, 32),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 32),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 27),  // B|RIGHT
        (0x83, 20),  // A|B|RIGHT
        (0x82, 32),  // B|RIGHT
    ]),
    start: Some((0, 0x03)), // world 1, level byte 0x03
    frame: 490,
    golden_hash: engine_nes::StateHash {
        version: 3,
        value: 0x4899_b39f_55d0_b253,
    },
};

/// The first step of 1-3, handed over on the frame its own run was asked to decide on.
///
/// SMB-066 measured this step from outside the planner: from frame 490 of the 1-3 run a
/// jump taken anywhere in frames 492 to 506 lands him on the step at absolute X 636 with
/// his feet at y 96, and the planner's own program presses A on frame 490 and does not
/// land. No tape committed before this one is placed in 1-3 -- six boot into 1-1 and
/// three are patched, two into 1-2 and one into world 6 -- so a change to what a fall is
/// worth had no start state here to be tried against.
///
/// The objective is [`Objective::StandOn`] and not [`Objective::ReachX`] because this
/// start state reaches absolute X 785 with its feet on nothing near it. Across the one
/// hundred and twenty leaves the candidate table printed for it, the highest `grounded`
/// number any leaf carries is 556, and the twelve that print `outcome died` are all at 785
/// with `own no`: the game holding the body rather than him. A `ReachX 636` gym here would
/// be met by a body drifting past 636 on the way down, which is the exact confusion the
/// gym exists to make impossible -- it would print `Met` over the top of the fall and read
/// as a position that had an answer.
///
/// **The hole changed size on 2026-11-24, and this row is the interesting half of that.**
/// The verdict recorded here was `TimedOut` at its own 300-frame budget, having travelled to
/// 785 with its feet on nothing; `cargo run --example gym` returns `Met` in 104 frames,
/// standing on the step at 636. Same cause as `clear-1-2` and the same instrument re-measured
/// it. Two things survive the change, and both are why the row stays: the objective is still
/// [`Objective::StandOn`], because a body drifting past 636 on the way down meets a
/// `ReachX 636` just as easily now as it did then, and the leaves this comment counts -- 556
/// the highest grounded number any of them carried, twelve printing `outcome died` at 785 --
/// are the thing the gym was cut to notice, so they are left standing as the pre-settle
/// reading of this start state, which is what they are.
pub const STEP_636: Gym = Gym {
    name: "step-636",
    objective: Objective::StandOn { at_least: 636 },
    seed: LedgerSeed::Cold,
    tape: STEP_636_TAPE,
    driver: crate::planner::PLANNED,
    frame_budget: 300,
    stall_frames: crate::planner::PLANNER_STALL_FRAMES,
    recorded: Verdict {
        outcome: Outcome::Met,
        frames: 104,
        furthest_x: 636,
        refusals: 0,
    },
};

/// Every committed gym, in the order a transcript prints them.
pub const ALL: [Gym; 10] = [
    CAMERA_LIMIT,
    CAMERA_LIMIT_REMEMBERING,
    FLAGPOLE_3168,
    PIPE_608,
    PIT_1379,
    PLANT_WALL_304,
    FABRICATED_WALL_224,
    CLEAR_1_2,
    MOUTH_2656,
    STEP_636,
];

/// The gym a command line means, by the name it carries.
///
/// The examples take a gym name from `argv`, so the table lives here beside the gyms
/// rather than in one example's `match`: a name only one of them knows is a name that
/// quietly runs the wrong gym and prints a verdict for it anyway.
pub fn by_name(name: &str) -> Option<Gym> {
    ALL.into_iter().find(|gym| gym.name == name)
}
