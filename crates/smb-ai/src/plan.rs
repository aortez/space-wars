//! A route found by searching the cheap world, and the button tape that route leaves behind.
//!
//! `docs/smb-mission.md` step 8 asks for "a route found only in the simulator, then played
//! unchanged by the cartridge", and for six days that sentence had no referent: the live
//! planner rolls a second *emulator* (`planner.rs` runs a frame and branches it with a
//! `restore`), so a route it finds has been played by the cartridge before it is played
//! again. [`crate::sketch::Sketch`] is the one world in this tree that is not an emulator,
//! and until this module nothing had ever chosen anything by stepping it: `Sketch::step`
//! had callers in tests and in one rollout that was handed its buttons, and a rollout with
//! borrowed buttons cannot disagree about a *plan*, only about a physics law.
//!
//! # What is being claimed, and by whom
//!
//! The search here touches no emulator and no RAM. It reads one seeded `Sketch` and one
//! [`Ground`], and the only thing it emits is a sequence of frames of button state. That is
//! what makes the test in `examples/replay.rs` mean anything: the route was chosen by a
//! model that had never seen the machine, so where the machine parts company with it the
//! fault is in the model, and a divergence names a law rather than a coincidence.
//!
//! The seed is a different matter, and the honest description is that the *start* comes
//! from the cartridge and the *route* does not. A rollout needs a frame to start on, and a
//! start invented here would be a second thing being modelled. `replay` seeds from its own
//! handover frame, prints every byte it seeded, and then never asks the machine again until
//! it plays the tape back.
//!
//! # Why the objective is a pixel and not a situation
//!
//! `Sketch::look` answers with the same `Situation` the emulator side answers with, and a
//! goal written over situations would be a goal written over the model's own affordances:
//! it could be satisfied by a route whose every affordance was wrong in the same direction.
//! Absolute X is the one thing the sketch is not entitled to make up, so the objective is
//! "be standing at or past this X", and the diff later compares affordances as a *witness*,
//! not as the thing being chased.
//!
//! # What the search refuses
//!
//! A candidate dies on a frame the sketch calls [`Contact::Harm`], and on a frame whose top
//! has fallen further below the seed than [`Spec::fall_limit_pixels`]. That second rule is
//! this module's own and is not a claim about the game: the sketch has no death, and a body
//! that has fallen four rows out of a hole is in a place no plan should be paid for. The
//! limit is printed, so a reader can see what a found route was allowed to risk.
//! [`Spec::fall_law`] decides which anchor that second rule has, and it exists because the
//! seed anchor is the wrong one and was measured as if it were a law of the level.
//! [`FallLaw::Seed`] is the paragraph above, unchanged, and is still the default;
//! [`FallLaw::Map`] measures no distance from where the body started, drops a candidate for
//! depth only when its feet reach [`smb_model::frame::BELOW_THE_FIELD_ROW`], and adds one
//! clause to the win test: a route has to win on ground the picture confirmed. FALL-LAW-00
//! read every compare against the player's Y byte `$00CE` in the 32 KiB PRG and none of them
//! writes a death state, so the cartridge's own bound is a place and not a distance from a
//! seed, and this module was the last one still stating it as a distance. The row is counted
//! as `below` and never as `dead`: nothing here has acquired a death to claim.
//!
//! A *route* additionally has to be standing somewhere the cartridge can put him. `$DD47`
//! masks a landing's Y with `#$f0` and 40 124 of 40 124 ring-standing frames have
//! `feet_y mod 16 == 0` (SMB-140), but the cheap world rests a body on the top pixel of
//! whatever carrying row its feet are inside, and that pixel is on the band only for an odd
//! row -- so a route can end on a ledge no level can draw, and SMB-236 watched a search
//! climb an 88 px wall by exactly that route. [`Trace::off_band_frames`] counts the standing
//! frames off the band and a non-zero count makes [`Route::found`] false (SMB-237). The
//! candidate carries the same fact frame by frame, so a body standing at the goal having been
//! off the band anywhere is passed over and the search keeps looking, rather than ending the
//! frame loop and reporting the whole question answered. That is the difference between "the
//! first route here is illegal" and "no legal route was found in `horizon` frames", and the
//! price of the second sentence is measurable: on a plateau whose top row is off the band the
//! search ran all **240** frames and gave back a body at X 882, where the same plateau one row
//! higher finished in **127**.
//!
//! Two more refusals belong to the search, and the reason they are written down is older
//! than the reason they are still paid for. A held `A` used to have no descent at all: the
//! arc's only clock for coming down was `hold_frames`, which grew while `A` was down, so the
//! apex was forever one frame away and a search left alone crossed any hole, however wide,
//! by refusing to land and reported the far side as a found route. SMB-151's recurrence
//! ended that without meaning to — the gravity latch at `$B37A` fires the frame the force's
//! whole-pixel part reaches zero, `if !rising`, whether or not `A` is still down — so a hold
//! now buys a taller ascent and nothing on the way down. SMB-152's own fixture is the
//! measurement of that sentence: the pad down from f13 to f200, and the world leaves him
//! standing (`a_held_pad_buys_one_flight_and_the_next_flight_costs_a_release`).
//!
//! So what these two guard now is extrapolation rather than levitation.
//! [`Spec::max_hold_frames`] ends a flight at the last hold the published table carries,
//! which is the longest flight anyone has measured, and [`Spec::rise_limit_pixels`] is the
//! backstop for a candidate that has used it. Both are printed as `dropped_float`, and that
//! number is still a measurement — of how often the search reaches for an arc nobody has
//! recorded, and no run has printed it since the arc changed.
//!
//! West is not in the alphabet by default. That is a limit of the search and not of the world,
//! and it is here rather than in the caller so that "no route" means "no eastward route" --
//! which is the sentence a refusal has always owed its reader. [`Spec::press_west`] adds ONE west
//! word (WEST-00, at the leader's ask: `leader598/headroom00` showed a pixel where a west velocity
//! has a route and zero and east have none), and a leg that asks for it must be read as searching a
//! different alphabet: under it "no route" means "no route that presses `B`+left on the ground", and
//! still no route presses `A`+left, because that word does not exist either way.
//!
//! [`Ground`]: crate::sketch::Ground
use std::collections::HashSet;

use engine_nes::ControllerButtons;

use crate::sketch::{Contact, Ground, HOLDS, Press, Sketch, Support};

/// The button sets a candidate may press on a frame, in the order they are expanded.
///
/// Five, and ordered with `A` first so that on a tie — and early in a run almost every
/// frame is a tie, because a jump costs no sideways pixels — the airborne candidate is kept
/// before the grounded one by the stable sort. A search that prunes its own jumps before it
/// reaches a hole reports "no route" and means its own beam.
pub const ALPHABET: [Press; 5] = [
    Press::JUMP_EAST,
    Press {
        down: false,
        jump: true,
        direction: 1,
        run: false,
    },
    Press::RUN_EAST,
    Press {
        down: false,
        jump: false,
        direction: 1,
        run: false,
    },
    Press::REST,
];

/// The one west word `--press west` adds to [`ALPHABET`] (WEST-00).
///
/// `B` + left, the mirror of [`Press::RUN_EAST`], chosen for one reason that is a number rather
/// than a taste: [`Sketch`] offers the run gear (`RUN_WORD`, ceiling [`crate::sketch::MAX_SPEED`]
/// = 40) only to a frame holding `B`, and the walk gear's ceiling is
/// [`crate::sketch::WALK_MAX_SPEED`] = 24, so the `B` word is the only single word that can reach
/// every west velocity the leader's HEADROOM-00 grid found a route at (-8, -16, -24, **-32**).
///
/// What it deliberately is not: there is no `jump + left` word, so a westward TAKE-OFF stays out of
/// reach (an `A` onset while moving west is `JUMP_EAST`, which steers him east in the air), and
/// there is no west word without `B`. Both are reported as limits of the instrument in WEST-00's
/// report rather than folded into it -- the brief is one word.
pub const PRESS_WEST: Press = Press {
    down: false,
    jump: false,
    direction: -1,
    run: true,
};

/// The published five plus [`PRESS_WEST`]: the alphabet of a `--press west` leg.
///
/// Spelled out so a reader sees the order with their eyes, and paired with the test
/// `the_west_alphabet_is_the_published_five_plus_one`, which refuses the moment these two arrays
/// drift apart -- the drift risk is the whole cost of writing the five twice, and a test is what
/// pays it. The new word is APPENDED after [`Press::REST`] on purpose: [`rank`] breaks no ties and
/// leaves them to the sort's stability, so a sixth word placed before `REST` would re-order the
/// published five's tie breaks, and every published number in this tree was searched under those
/// tie breaks. Appended, the west child can never win a tie; it lives on spare beam room or not at
/// all, which is the honest shape of what WEST-00 buys.
pub const ALPHABET_WEST: [Press; 6] = [
    Press::JUMP_EAST,
    Press {
        down: false,
        jump: true,
        direction: 1,
        run: false,
    },
    Press::RUN_EAST,
    Press {
        down: false,
        jump: false,
        direction: 1,
        run: false,
    },
    Press::REST,
    PRESS_WEST,
];

/// Append posture-changing presses without reordering the existing alphabet.
pub fn search_alphabet(spec: &Spec) -> Vec<Press> {
    let mut words = alphabet(spec.press_west).to_vec();
    if spec.press_neutral_jump {
        words.push(Press {
            down: false,
            jump: true,
            run: true,
            direction: 0,
        });
    }
    if spec.press_down {
        words.extend([
            Press {
                down: true,
                ..Press::REST
            },
            Press {
                down: true,
                jump: true,
                run: true,
                direction: 0,
            },
        ]);
    }
    words
}

/// Optional input-history fields used when deduplicating candidate states.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InputKey {
    /// Preserve the existing coupling: posture and latch only with Down words.
    #[default]
    Auto,
    Off,
    Posture,
    Latch,
    Full,
    /// Preserve the jump/fall mode and whether releasing A changed gravity.
    JumpPhase,
    /// Budget position/velocity/posture groups, retaining both A-latch variants.
    Paired,
}

impl InputKey {
    fn parts(self, down_words: bool) -> (bool, bool) {
        match self {
            Self::Auto => (down_words, down_words),
            Self::Off => (false, false),
            Self::Posture => (true, false),
            Self::Latch => (false, true),
            Self::Full => (true, true),
            Self::JumpPhase => (false, false),
            Self::Paired => (true, true),
        }
    }
}

/// The words a search expands, from the caller's `--press` ask.
///
/// `false` is [`ALPHABET`] -- the five, and what every published number was searched with. Both
/// arms hand back a `'static` slice so a caller that wants to report ITS OWN alphabet (`cadence`'s
/// root replication, and its `nodes == words * frames` reader) reads the same array the search did
/// instead of recomputing a count that could be wrong by one.
pub fn alphabet(press_west: bool) -> &'static [Press] {
    if press_west {
        &ALPHABET_WEST
    } else {
        &ALPHABET
    }
}

/// Which anchor the depth rule uses, and therefore what the search is entitled to refuse.
///
/// Two words because the tree had two incompatible answers to "how far below himself may a
/// candidate go", and the gap between them is not a constant to be tuned: it decides whether a
/// seed that started high can be planned at all.
///
/// [`FallLaw::Seed`] is the rule this module shipped with — `seed.y + fall_limit_pixels`, 32 px
/// below wherever the seed happened to stand. It stays the default because several hundred
/// published logs were searched under it and every number in them is stated from it.
///
/// [`FallLaw::Map`] is the row instead of the distance. FALL-LAW-00 scanned all sixteen
/// compares against the player's Y byte `$00CE` in the 32 KiB PRG
/// (`~/.local/state/smb/PF201/falllaw00/out/ce-table.txt`) and not one writes a death state;
/// what ends a descent is `$DC91`'s `CMP #$CF`, which stops the landing check at Y 207 — a
/// place on the screen, with no reference to where the body began. A distance from the seed has
/// no counterpart in the cartridge, and the corpus shows what that costs: the 90 fall-line
/// retirements of SMB-373 are seeds the seed anchor refused at frame one, and SMB-378's X 1874
/// pin flips at a limit of exactly `176 - 124`, which is the seed's own height above the floor
/// under it and nothing else about the level.
///
/// Under `Map` a candidate is dropped for depth only when its feet reach
/// [`smb_model::frame::BELOW_THE_FIELD_ROW`] — row 28, the row [`crate::sketch::Sketch`] itself
/// writes `in_control = false` on — and the counter is [`Route::dropped_below`] rather than
/// [`Route::dropped_dead`], because a row is not a death: SMB-352 watched a body sink through
/// 1-1's pit for 274 frames with the state byte unchanged. [`Spec::fall_limit_pixels`] is not
/// read at all under this law, which a driver has to say out loud rather than print a number
/// that is doing nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FallLaw {
    /// 32 px below the seed's own top. The published behaviour, and the control.
    Seed,
    /// The field's own bottom row, plus a win that has to stand on confirmed ground.
    /// FALL-LAW-01's FL-0, FL-1 and FL-2.
    Map,
}

impl FallLaw {
    /// The word a driver's flag takes, and the word it prints back.
    pub fn word(self) -> &'static str {
        match self {
            Self::Seed => "seed",
            Self::Map => "map",
        }
    }
}

/// What the caller asked the cheap world to find.
#[derive(Clone, Copy, Debug)]
pub struct Spec {
    /// Frames the search may simulate in total. This is a budget of cheap steps, not of
    /// emulator frames: a step here is arithmetic, which is the whole reason to search.
    ///
    /// It is also one of the two ceilings on what a goal can mean, and the cheaper ceiling
    /// decides -- see [`Spec::goal_x`] for the arithmetic and for the run that proved it.
    pub horizon: u64,
    /// Absolute X the route must have him standing at or beyond.
    ///
    /// Reach belongs to this sum and not to the ground. Asked for X 700 on 4-2 the search
    /// answered `found 0` with its best route ending at X 634 on a page of 377 drawn cells,
    /// and at X 634 again on a page of 3 716 -- same level, same beam, same horizon of 260
    /// frames (SMB-155). 594 px in 260 frames is 2.28 px a frame, which gives the rule to
    /// check before choosing a goal: about `40 + 2.3 x horizon`, and always inside the page's
    /// own drawn edge. That constant came off a binary older than SMB-151 and SMB-152, so
    /// read the number as due for re-measurement and the shape of the rule as settled: a
    /// route's reach is bought with frames, and a page cannot lend it any. Past either
    /// ceiling, `found 0` is a fact about this line and not about the
    /// level -- and the second half of the same trap is [`Ground::support`] answering
    /// [`Support::Unknown`] past the last column, which is a refusal to guess and not a hole.
    pub goal_x: u16,
    /// Optional standing height required by a local navigation objective.
    pub goal_y: Option<i16>,
    /// Require a downward pipe entry within the target mouth.
    pub goal_pipe: bool,
    /// Stop at a modeled rewind and let the live runner provide the new map.
    pub allow_rewind: bool,
    /// Candidates carried from one frame to the next.
    pub beam: usize,
    /// How far below the seed's own top a candidate may fall before it is dropped.
    ///
    /// **Read only under [`FallLaw::Seed`]**. Under [`FallLaw::Map`] the depth bound is the
    /// field's own bottom row and this number changes nothing, so a driver that offers the
    /// map law has to say that out loud instead of printing an idle number beside a verdict.
    pub fall_limit_pixels: i16,
    /// Which anchor the depth rule uses, and which clauses the win test has.
    ///
    /// See [`FallLaw`]. [`Spec::new`] sets [`FallLaw::Seed`], the rule every published number
    /// was searched under; a driver that offers `--fall-law map` sets this field and nothing
    /// else, so the two arms of a comparison differ only in the rule being tested.
    pub fall_law: FallLaw,
    /// How far above the seed's own top a candidate may rise before it is dropped.
    ///
    /// A backstop and not a rule about jumping: the tallest published flight is 66 px, so a
    /// ceiling of twice that catches only a body leaving the world through its top. Before
    /// SMB-151 that is literally what a held `A` did; the latch at `$B37A` closed it (see
    /// [`Spec::max_hold_frames`], and the module doc for when that changed).
    pub rise_limit_pixels: i16,
    /// The longest `A` the search will carry, in frames.
    ///
    /// The last entry of [`crate::sketch::HOLDS`], which is the longest hold anyone has
    /// measured — 40 frames — and the point past which the arc is extrapolation. It used to
    /// be the difference between a route and a wish, because a held `A` never came down;
    /// SMB-151's latch took that away, and what is left is a guard against pricing a flight
    /// no cartridge has ever been recorded making.
    pub max_hold_frames: u64,
    /// `--plan-end shadow`: watch the search choose, and file the choice it did not make.
    ///
    /// One bool, and it opens exactly one code path: the goal test's own branch, where a
    /// candidate standing at or past the ask has its ending asked of the picture
    /// ([`Sketch::stands_on`] and [`Sketch::riding`]) and the answer is filed beside the answers
    /// of the other candidates that reached the same test. Nothing reads the answer to decide
    /// anything: no press, no rank key, no seed and no default moves, and a search run with this
    /// flag on has to hand back the same tape, the same `found` and the same refusal counters as
    /// with it off. That is a gate on the leg AND a test here
    /// (`the_shadow_moves_no_clause_of_the_search`), because an instrument that moves the thing
    /// it is measuring is not an instrument.
    ///
    /// Why the shadow has to do its own asking, rather than report what is already on the
    /// [`Route`]: [`Trace::end_support`] is written only inside the [`FallLaw::Map`] arm of
    /// [`trace_with`], and the win test's `stand_confirmed` opens with
    /// `law == FallLaw::Seed || …`, so at the shipped default the whole question short-circuits
    /// before either call. Under Seed nothing in this tree ever asks what is under the end of a
    /// route -- facts 2512, sharpened from \"not printed\" to \"not computed\" -- so a shadow that
    /// only echoed the existing field would print an idle flag on every line that matters.
    /// PLAN-END-SHADOW-00 §FINDING for that, and its ADDENDUM's self-correction for where the
    /// rival has to live (the final beam is drained at a `found`, so the tracker is a running
    /// best kept during the search and not a scan afterwards).
    pub plan_end_shadow: bool,
    /// `--press west`: add [`PRESS_WEST`] to the alphabet the search expands.
    ///
    /// `false`, the default, is [`ALPHABET`] and is every published number. `true` is NOT a print:
    /// it gives every parent frame one more child, so it can change what the beam keeps, what the
    /// search returns, what the pilot presses and where a leg ends. It is the first word this tree
    /// has added to the alphabet, and it is the reason a `node(s)` count is only readable together
    /// with the width it was divided by: `expanded` is `words * (sum of parents per frame)`, so an
    /// ON decision prints a multiple of 6 and an OFF decision a multiple of 5 (WEST-00 P2, tested).
    ///
    /// Nothing about the new word is privileged. It is not in [`rank`], no refusal clause is named
    /// for it, and no clause refuses a route because of it: it is one more way of spending a frame.
    pub press_west: bool,
    /// Add Down and Down+A+B; requires a seed with `down_input` enabled.
    pub press_down: bool,
    /// Add A+B without directional steering.
    pub press_neutral_jump: bool,
    /// Separate input-history deduplication from the available buttons.
    pub input_key: InputKey,
    /// Return the farthest retained candidate when no complete route is found.
    ///
    /// The default preserves the historical selection of each beam's worst-ranked member.
    /// Correcting that order can recover discarded progress, but changes the partial tapes
    /// played by the pilot and loses its 1-1 clear on the standard 32-start K=50 comparison.
    pub farthest_partial: bool,
    /// Start the jump-cost latch from `seed.last_jump`, so continuing a held
    /// button does not pay for another onset. The seed must carry the actual
    /// preceding press. Off preserves the historical ranking for comparisons.
    pub seed_jump_cost: bool,
    /// Leave underwater A onsets unpriced; repeated strokes can sustain a swim.
    /// Land jumps retain their usual onset cost. Off preserves the reference ranking.
    pub free_swim_strokes: bool,
    /// Keep compression choices and the pending launch distinct during deduplication.
    pub spring_key: bool,
    /// Admit the native spring ascent without relaxing unrelated candidates.
    pub spring_envelope: bool,
}

impl Spec {
    /// The defaults this module's own tests use, and the ones `replay` starts from.
    ///
    /// A beam of 192 against an alphabet of 5 is 960 children a frame. The published A/B on
    /// the emulator's cost (`evidence/SMB-135/bench-rollout.txt`) is 1 252 us a frame
    /// against 1.0 us for a rewind, so a search that costs a millisecond a frame is already
    /// three orders of magnitude cheaper than the tree it replaces, and a wider beam is not
    /// what this needs to stay cheap.
    ///
    /// **Why 192 and not the 96 this shipped with.** BEAM-02 swept ten widths over 28
    /// cells (`~/.local/state/smb/PF178/beam01/BEAM-02.md`, run6 and run12) and the old
    /// default was strictly dominated on the family that matters: from 2-1's stall pixel,
    /// 96 spent 111 245 expansions to answer `found 0` and 128 spent 146 995 to answer the
    /// same, while 192 answered `found 1` at frame 84, X 604, for 69 325 expansions — less
    /// work for a better answer, because a found route leaves the frame loop and a refusal
    /// never does. The knee is 192 on the two families that have one (a step face, and
    /// 2-1's stall) and 96 everywhere else, so nothing is bought on the easy families and
    /// the search that used to refuse now answers. In the release build the driver uses,
    /// the stall cost 24.51 ms refusing at 96 and 16.62 ms answering at 192; the worst cell
    /// at 192 anywhere in the sweep, a refusal that runs the whole horizon, was 34.35 ms.
    /// Width is not free below the knee — refusal at 96 to 256 is 2.71x the time for 2.60x
    /// the work — and it is past saturation, which is why this is 192 and not 1024.
    ///
    /// The same sweep found the rank's *order* is a null: swapping the two leading keys
    /// changed the verdict on 0 of 28 cells at 96 and at 128. What caps a flight at a narrow
    /// beam is the one-charge price on `A` (BEAM-02 item 4), and taking that charge off buys
    /// 8 cells, 6 of which SMB-237's band clause then refuses — leaving exactly the two that
    /// this width now buys without touching the rank.
    pub fn new(goal_x: u16) -> Self {
        Spec {
            horizon: 240,
            goal_x,
            goal_y: None,
            goal_pipe: false,
            allow_rewind: false,
            beam: 192,
            fall_limit_pixels: 32,
            fall_law: FallLaw::Seed,
            rise_limit_pixels: 128,
            max_hold_frames: HOLDS[HOLDS.len() - 1],
            plan_end_shadow: false,
            press_west: false,
            press_down: false,
            press_neutral_jump: false,
            input_key: InputKey::Auto,
            farthest_partial: false,
            seed_jump_cost: false,
            free_swim_strokes: false,
            spring_key: false,
            spring_envelope: false,
        }
    }
}

/// One candidate mid-search: a world, the buttons that got it there, and the farthest east
/// it has ever been while alive.
struct Candidate<G: Ground> {
    /// The world as of this candidate's last frame.
    sketch: Sketch<G>,
    /// The buttons, one entry per frame stepped, oldest first.
    tape: Vec<ControllerButtons>,
    /// The widest X any frame of this candidate has reached. Kept apart from the current X
    /// because a route that overshoots and comes back is a worse route, and the two are
    /// only tellable apart by the history.
    reached: u16,
    /// The frame `reached` was set on, so a failure can be reported as "the cheap world ran
    /// out of road at X on frame N" rather than as a bare no.
    reached_at: u64,
    /// `A` onsets in this candidate's tape: frames where `A` came on that were not already on.
    ///
    /// The last term of the ranking, and it is there because without it the first route the
    /// search returns is one that hops for no reason at all: `A` costs the sketch nothing
    /// sideways, so a hopping candidate ties with a running one and the alphabet's order —
    /// which deliberately puts presses first, so that a route that has to jump is not
    /// pruned before it reaches the hole — then wins it by accident. Distance is what the
    /// objective is about; a press is what a route should be made to pay for only when it
    /// buys distance.
    ///
    /// It counts onsets and not frames, which is SMB-238's finding and SMB-241's change. The
    /// cartridge takes a jump from the *edge* (`$000A` set and `$000D` clear, SMB-144), so one
    /// press is one flight however long the finger stays down, and pricing frames priced the
    /// height a hold buys rather than the flight: a body climbing anything above 29 px was
    /// never even expanded, which is exactly why 2-1's 8-row step at X 544 stopped the
    /// planner (SMB-238 §onsets, SMB-240 on the real page). An onset is the machine's own unit
    /// of jump, and it leaves the hold free — correctly, because a longer hold is a *taller*
    /// jump and not a second one.
    cost: u64,
    /// Whether the last frame of this candidate's tape had `A` on it.
    ///
    /// Only there so the next frame can tell an onset from a continuation, which is the
    /// question [`Candidate::cost`] now asks. It mirrors the rule inside the sketch
    /// (`press.jump && !a_prev`, SMB-152) one level out: the sketch uses the previous frame's
    /// `A` to decide whether to fire, and the search uses it to decide what to charge.
    a_down: bool,
    /// Whether any frame of this candidate has stood with his feet off the 16 px landing
    /// band, which is a state the cartridge has never been watched in — `$DD47` masks a
    /// landing, and SMB-140 counted 40 124 of 40 124 ring-standing frames on the band.
    ///
    /// Sticky, because a route that passes through an impossible state is an impossible route
    /// even where it finishes legally. Carried here rather than discovered at the end for one
    /// reason: the search stops the frame anything stands at the goal, so a candidate declined
    /// only by the final clause would end the search and be reported as "no route" — a claim
    /// about every route drawn from a claim about one. Tainted candidates are still expanded.
    /// The frame that sets it is a `grounded` frame off the band whose feet no live [`Floor`]
    /// holds, which is [`Trace::off_band_frames`]'s rule read one frame at a time; the seed
    /// frame is not asked, exactly as [`trace`] does not ask it.
    off_band: bool,
    /// A launch can establish a higher reachable point than the generic safety cap.
    spring_ceiling: Option<i16>,
}

impl<G: Ground + Clone> Candidate<G> {
    /// A candidate at the seed, before any button has been pressed.
    fn at_seed(seed: &Sketch<G>, seed_jump_cost: bool) -> Self {
        Candidate {
            sketch: seed.clone(),
            tape: Vec::new(),
            reached: seed.x,
            reached_at: 0,
            cost: 0,
            a_down: seed_jump_cost && seed.last_jump,
            off_band: false,
            spring_ceiling: None,
        }
    }

    /// This candidate one button later, with the tape extended and the history updated.
    fn stepped(&self, press: Press, sketch: Sketch<G>, free_swim_strokes: bool) -> Self {
        let mut tape = self.tape.clone();
        tape.push(buttons_of(press));
        // Read before the move into the new candidate: this says whether *this* frame is the
        // one that set the record, which is a question about the old history and the new
        // pixel and can only be asked while both are in hand.
        let further = sketch.x > self.reached;
        let off_band =
            self.off_band || (sketch.grounded && !sketch.on_landing_band() && !sketch.riding());
        Candidate {
            spring_ceiling: self.spring_ceiling,
            off_band,
            reached: if further { sketch.x } else { self.reached },
            reached_at: if further {
                tape.len() as u64
            } else {
                self.reached_at
            },
            // An onset, not a frame: the machine reads `A` on the edge (SMB-144), so a hold
            // buys height and not a second flight, and charging it per frame is what made
            // every tall jump unaffordable (SMB-238). Read against the parent's `A`, which is
            // the previous frame, exactly as the sketch reads its own `a_prev`.
            cost: self.cost
                + u64::from(
                    press.jump
                        && !self.a_down
                        && !(free_swim_strokes
                            && self.sketch.swimming.is_some_and(|s| s.underwater)),
                ),
            a_down: press.jump,
            sketch,
            tape,
        }
    }
}

/// The Y below which a standing frame is counted as low, by [`Trace::low_ground_frames`].
///
/// Two ring rows, and the arithmetic is the tree's own: [`smb_model::frame::feet_row_at`] is
/// `(y + 32 - 8) / 8`, and [`crate::ring_ground::ring_row_for_row`] maps feet rows 3 and 4 to
/// ring row 0 and feet rows 5 and 6 to ring row 1, so Y 0..31 is the top two rows of the record
/// and a Y below 0 is no row at all — where a frame that says `grounded` can only mean a rider.
/// SMB-385's ceiling walk stood at exactly Y 0, with its lowest point at -16.
///
/// A threshold for a print, chosen to be the number the finding was measured with. It is not a
/// rule of the cartridge and no candidate is dropped for it: this module declines to decide which
/// rows a level can carry a body on while row 0 is the dispute (SMB-385, and
/// [`crate::sketch::Blind::HeadBonk`] when head contact has not been seeded).
pub const LOW_GROUND_Y_PIXELS: i16 = 32;

/// What one frame of a finished route says about the ground under him.
#[derive(Clone, Copy, Debug, Default)]
pub struct Trace {
    /// Where the replay left him, and whether the ground answered under him there.
    pub end_x: u16,
    pub end_y: i16,
    pub end_grounded: bool,
    /// The replay reached a modeled horizontal pipe entry and must hand off to native play.
    pub end_side_pipe: bool,
    pub end_vertical_pipe: bool,
    pub end_rewind: bool,
    pub maze_misses: u8,
    /// Frames on which he was in the air and the last thing asked of the ground answered
    /// `Support::Unknown`.
    ///
    /// Counted and not hidden, because falling through ground nobody drew is a route across a
    /// map that does not exist yet, and it should cost the reader a look at the number rather
    /// than a surprise later.
    ///
    /// The words "in the air" carry the whole precision of this number. `Sketch` refreshes
    /// `last_support` only when something answers him on the way down — a body that merely
    /// stands is held by what answered last, which is the rule that keeps a search off
    /// unpainted cells — so a standing frame's `last_support` is a memory and not an answer,
    /// and the frame before anything was ever asked reads `Unknown` with the ground under
    /// him. Counting those frames would blame a route for a seed. What is worth counting is
    /// the frame where he was falling and nothing said either way, which is the frame a lift
    /// would be seen through.
    pub unknown_air_frames: u64,
    /// The first such frame, so the reader knows where to look first.
    pub first_unknown: Option<u64>,
    /// Frames the replay spent below the fall limit, if it ever went there.
    pub fell_at: Option<u64>,
    /// Frames the replay spent at or below [`smb_model::frame::BELOW_THE_FIELD_ROW`], under
    /// [`FallLaw::Map`] only.
    ///
    /// Not folded into [`Trace::fell_at`], because the two are different claims and only one of
    /// them is a distance from a seed: `fell_at` says the tape went further below where he
    /// started than the caller allowed, `below_at` says his feet reached the row this model
    /// calls outside the field. `None` under [`FallLaw::Seed`], which never asks.
    pub below_at: Option<u64>,
    /// What the standing question answered on the frame the replay ended, and whether a live
    /// surface rather than a cell was what held him there.
    ///
    /// [`FallLaw::Map`] makes "the picture confirmed the ground he won on" part of the win test,
    /// so the answer travels back with the route instead of being inferred from `end_grounded`
    /// — which is true of a body resting on a cell nobody ever drew exactly as it is true of a
    /// body resting on a pipe. `None` means the law in force did not ask.
    pub end_support: Option<Support>,
    pub end_riding: Option<bool>,
    /// The lowest and highest Y the replay visited, in the sketch's carried units, so a
    /// negative number is above the top of the screen.
    ///
    /// SMB-385 is why a route carries its own Y range. An arm of the map law was about to be
    /// published as "the depth rule freed this leg" and had in fact risen to Y -16 and spent 247
    /// frames `gr` at Y 0: 1-2 paints row 0 with `$52`, `$DF96` reads `$52 < $6D` feet-solid, and
    /// the ceiling band answers `Solid` to a feet probe. The rise is legal here for the reason
    /// SMB-156/157 gave in reverse — nothing asks whether anything is above him — and the stand is
    /// legal because nothing asks whether a row can carry him either.
    ///
    /// Measured under BOTH laws, because the map law did not make it possible: a seed at Y 123
    /// with a rise limit of 128 px reaches negative Y under the published rule too, and a roof is
    /// inside that reach.
    pub min_y: i16,
    pub max_y: i16,
    /// Frames on which he was grounded with his Y below [`LOW_GROUND_Y_PIXELS`], and the first.
    ///
    /// Min Y is not the flag on its own — a tall jump's apex is low, so every leg with a jump in
    /// it would be suspected — and it is printed beside this because the signature of the escape
    /// is a frame that is grounded AND low, not a frame that is merely low. A rider is included: a
    /// body carrying him out of the level is the same escape, and [`Trace::end_riding`] says what
    /// a win was taken on. Printed and not forbidden, on the leader's ruling: the ceiling law has
    /// not been read out of the ROM, and a refusal built on an unread law is worse than a number.
    pub low_ground_frames: u64,
    pub first_low_ground: Option<u64>,
    /// Frames the replay was told he was harmed on, if it ever was.
    pub harmed_at: Option<u64>,
    /// Frames on which he stood with his feet OFF the 16 px landing band.
    ///
    /// Every landing the cartridge makes masks his Y with `$F0` (`$DD47`), and 40 124 of
    /// 40 124 ring-standing frames agree, so a standing frame off the band is a state the
    /// machine has never been seen in. The cheap world can put him there: it rests a body on
    /// the top pixel of whatever carrying row his feet are standing in, and that pixel is on
    /// the band only when the row is odd. SMB-236 found a search climbing an 88 px wall — a
    /// height no level can build, being 8 px off the band — by exactly that route, which is
    /// why `found` now refuses it instead of printing it. A rider is exempt, because `$DC21`
    /// sets a rider down unmasked (SMB-140), so the count asks [`Sketch::riding`] first.
    pub off_band_frames: u64,
    /// The first such frame, so a reader knows where to look.
    pub first_off_band: Option<u64>,
    /// Frames on which `A` was pressed afresh while he was already in the air.
    ///
    /// The cartridge cannot honour one: a jump needs `A` set in `$000A` and clear in the
    /// copy at `$000D` (SMB-144, three emulator arms — 239 frames held for exactly one
    /// jump), and `$001D` takes a jump only from `0`. The sketch has no such rule, so a
    /// press in the air buys it more height, and a search with no rule of its own will spend
    /// presses the machine is going to ignore. Counted here and printed rather than
    /// forbidden, because the number is the finding and a search that hides it is measuring
    /// a world that does not exist.
    pub mid_air_presses: u64,
}

/// The search's answer, found or not.
#[derive(Clone, Debug)]
pub struct Route {
    /// What was asked.
    pub spec: Spec,
    /// Whether a candidate reached the X goal or a modeled pipe handoff, alive,
    /// having replayed identically, and
    /// with every standing frame on the 16 px landing band.
    ///
    /// The last term is SMB-237's, and it is the only one that can be added without knowing
    /// anything new about the level: the cheap world rests a body on the top pixel of whatever
    /// carrying row its feet are inside, and that pixel is on the band only when the row is
    /// odd, so a route can be standing on a ledge no level can draw. Two things enforce it: a
    /// candidate tainted while expanding is never accepted as a winner at all (see
    /// [`Candidate::off_band`] for why it is not merely declined here), and the tape that comes
    /// back is replayed and counted again in [`Trace::off_band_frames`], with the frame named
    /// in [`Trace::first_off_band`] and both printed by [`Route::summary`] when not zero.
    pub found: bool,
    /// The complete route, or a partial tape selected by [`Spec::farthest_partial`].
    pub tape: Vec<ControllerButtons>,
    /// Frames the returned tape spans.
    pub frames: u64,
    /// Where the returned route ends.
    pub end_x: u16,
    /// The farthest east the returned candidate ever got, found or not. This is the number that
    /// says how far the cheap world believes it can see when it cannot reach the goal.
    pub reached_x: u16,
    /// The frame the returned candidate reached that X.
    pub reached_at: u64,
    /// `A` onsets in the tape, and frames on which `A` was held past its onset.
    ///
    /// Printed together because the cartridge is edge-triggered on `A` (SMB-144: three
    /// emulator arms, 239 frames held for one jump), and the sketch was not: until SMB-152 it
    /// re-jumped on the frame it arrived, so a held `A` bought flights the machine would not
    /// grant. It honours the edge now (`press.jump && !a_prev`, measured — a tape holding `A`
    /// from f13 to f200 leaves the ground once), which means the pair no longer reports a
    /// defect. Keep printing it: a tape whose `A` runs long past its onsets is a tape spending
    /// frames on a bit the machine read once, and the two numbers say by how much.
    pub a_presses: u64,
    pub a_held_frames: u64,
    /// What replaying the returned tape against the same seed says.
    pub trace: Trace,
    /// Whether that replay landed where the search left him. Cheap, and it is the only
    /// defence against a search that reads state it also writes.
    pub replayed_identical: bool,
    /// Candidates expanded, dropped for dying, dropped for want of beam room, and dropped
    /// for refusing to come down.
    pub expanded: u64,
    /// [`Route::dropped_harm`] plus [`Route::dropped_deep`], kept because several hundred
    /// published footers say `dead` and nothing downstream should have to learn the split to
    /// keep reading them. It is DERIVED at the end of [`search`] rather than incremented
    /// alongside the two halves, so `dead == harm + deep` cannot drift from the counters it is
    /// made of -- which is what lets [`Route::refusals_split`] treat a violation as a bug in
    /// this file instead of a fact about the run.
    pub dropped_dead: u64,
    /// Candidates dropped because `step` answered [`Contact::Harm`] -- a body in the kill box,
    /// the only thing that can produce it (`sketch::contact`, called only from the body loop).
    ///
    /// Under [`FallLaw::Seed`] this number used to be unreadable: `dead` was harm and the seed
    /// anchor's depth rule sharing one counter, so `5 node(s), dead 5` was read as "five deaths"
    /// when it can be five sinks. Printing the split is the whole point of the field.
    pub dropped_harm: u64,
    /// Candidates that failed an armed checkpoint in this rollout.
    pub dropped_maze: u64,
    /// Candidates dropped by the SEED anchor for falling past `seed.y + fall_limit_pixels`
    /// (plan.rs's `death_y`), and nothing else.
    ///
    /// Under [`FallLaw::Map`], `dropped_deep` is 0 by construction: that law sends depth to
    /// [`Route::dropped_below`] instead and never reads `death_y`. `deep 0` under the map law
    /// therefore does NOT mean "nobody sank" -- read `below` for that, which is why `below` is
    /// not folded into these four and stays its own term in [`Route::refusals`].
    pub dropped_deep: u64,
    /// [`Route::dropped_dup_key`] plus [`Route::dropped_beam_full`], for the same reason
    /// `dropped_dead` is kept: the published line says `room`.
    pub dropped_room: u64,
    /// Candidates the beam already held this frame in another form -- the dedup key
    /// `(x, y, grounded, h_speed, v_speed)` was already inserted for this frame.
    ///
    /// This is bookkeeping, not a verdict about the level: it says two presses arrived at one
    /// state. Planck's thread predicate (`F = nodes/5`, `room = 4*(F-1)`) and ALPHABET-00's
    /// "the alphabet is inert" both rest on `room` being ONLY this, which is an inference from a
    /// folded counter until this field is printed.
    pub dropped_dup_key: u64,
    /// Candidates cut because the beam was already full at 192 (or whatever `--beam` said).
    ///
    /// Precedence, because the two tests are adjacent and only one of them can bill a child:
    /// the beam-full test at the head of the loop runs BEFORE the dedup test, so a duplicate
    /// child arriving to a full beam is counted here, not as a duplicate.
    pub dropped_beam_full: u64,
    /// Candidates cut for holding `A` past [`Spec::max_hold_frames`] or rising past
    /// [`Spec::rise_limit_pixels`].
    ///
    /// This is not a pruning statistic like `dropped_room`, which says something about the
    /// beam. It says something about the model: every one of those candidates was a body
    /// still climbing 40 frames into a jump, which is a thing the cartridge has never been
    /// seen to do (SMB-144: 239 frames held for 66 px and a landing). Zero here would be the
    /// interesting number, and it is not zero.
    pub dropped_float: u64,
    /// Candidates the depth rule dropped for reaching the field's bottom row, under
    /// [`FallLaw::Map`] only, and always *instead of* [`Route::dropped_dead`] rather than as
    /// well.
    ///
    /// The map law cannot do without this line. Under it `dropped_dead` means
    /// [`Contact::Harm`] and nothing else, so a search that emptied its beam by sinking would
    /// print `dead 0` and read as an untroubled run — which is the same defect FALL-LAW-00
    /// §1 named in the seed law (one counter for a body that hurt him and a rule about depth),
    /// fixed for the law that is allowed to say which is which. Zero under [`FallLaw::Seed`],
    /// where the depth rule still reports through `dropped_dead`.
    pub dropped_below: u64,
    /// Candidate wins the win test declined because the picture could not confirm the ground
    /// under them: grounded, at or past the goal, on the band, standing on a cell that answered
    /// `Unknown`, with nothing riding him.
    ///
    /// Declined and not dropped, which is how it matches the `off_band` taint it sits beside in
    /// the win test: a candidate that reaches the goal on an unconfirmed cell goes back in the
    /// beam, and ending the frame loop on it would report "no route in `horizon` frames" — a
    /// claim about the level — on the evidence of one candidate's last frame, which is a claim
    /// about the picture. Non-zero here means the search found a place to stand and declined to
    /// swear to the floor, which is a fact a reader should see separately.
    pub declined_unconfirmed_stand: u64,
    /// What this decision's search would have preferred had plan-END existed, or `None`.
    ///
    /// `None` carries two cases and only the driver knows which: the flag was off, or this
    /// decision earned no row at all (a `NOT found` whose search never crossed its own ask --
    /// the design's CROSSED predicate). This field can print nothing, so the driver counts the
    /// three populations in its own footer instead of leaving a reader to infer a denominator
    /// from an absence. That is PRINTS-01's marker rule, applied to a struct field.
    ///
    /// See [`PlanEndShadow`] for the columns and [`ShadowWiring`] for the two row shapes.
    pub plan_end_shadow: Option<PlanEndShadow>,
}

impl Route {
    /// The tape's own summary, for a footer.
    pub fn summary(&self) -> String {
        // The off-band count is printed only when it is not zero, so a footer for a route the
        // clause left alone stays byte-for-byte the footer this tree already has 300-odd of on
        // disk. Where it is not zero, that clause is the difference between the `found 0` on
        // this line and a route, and a reader should be able to see so much from the line.
        let off_band = if self.trace.off_band_frames == 0 {
            String::new()
        } else {
            format!(
                " off-band standing {} first {}",
                self.trace.off_band_frames,
                self.trace
                    .first_off_band
                    .map_or_else(|| "-".to_string(), |f| f.to_string()),
            )
        };
        format!(
            "goal {} found {} frames {} end {} reached {} A onsets {} held {} unknown {}{}",
            self.spec.goal_x,
            u8::from(self.found),
            self.frames,
            self.end_x,
            self.reached_x,
            self.a_presses,
            self.a_held_frames,
            self.trace.unknown_air_frames,
            off_band,
        ) + &format!(" in-air presses {}", self.trace.mid_air_presses)
    }

    /// The refusal counts in one line, for a footer that has to fit.
    ///
    /// The two map-law counters are printed only when they are not zero, which is the
    /// `summary()` convention for a clause that did not fire and it is also what keeps every
    /// published footer byte-identical: under [`FallLaw::Seed`] both are zero by construction,
    /// and under the map law a refusal that happened has to be in the line or the line is
    /// reporting a verdict it did not earn.
    ///
    /// The four-way split in [`Route::refusals_split`] is NOT appended here, and the reason is a
    /// measurement rather than a preference. Printed lines of this exact shape on disk
    /// (`expanded N dead N room N float N`, from `pageplan` and `replay`, which are this
    /// function's only callers today) number 1 794 across 754 files, and 1 785 of them carry a
    /// non-zero `dead` or `room`. Zero-suppression preserves a line only where the counter is
    /// zero, so appending the split in here would move 1 785 published lines, not none. The
    /// driver that wants the split asks for it by name; this line stays the line the corpus
    /// quotes.
    /// The split of the two folded counters, as one tail: `dup`/`beam` are the halves of `room`,
    /// `harm`/`deep` are the halves of `dead`.
    ///
    /// One formatter on purpose. `cadence` prints this text under `--refusals-split` and has no
    /// spelling of its own, so there cannot be two vocabularies for one counter and no reader
    /// left to reconcile them.
    ///
    /// The marker rule, and it is the reason this is not simply zero-suppressed all the way
    /// down: individual terms are suppressed when they are zero -- `room 32` with all of it
    /// dedup prints `refus dup 32` -- but when all four are zero the tail prints `refus none`.
    /// Absence then means the flag was off, and never "four zeroes I was expected to infer".
    ///
    /// The guard is unreachable by construction, since both totals are derived from their halves
    /// at the end of [`search`]. It is here so that the day someone increments `dropped_room`
    /// again, this prints the raw six rather than a tidy split whose parts do not add up to the
    /// number sitting beside it on the same line. A mismatch is a bug in this file, and the
    /// report says so in those words.
    ///
    /// Not included, deliberately: [`Route::dropped_below`] and
    /// [`Route::declined_unconfirmed_stand`]. Those are the map law's own refusals and FL-2's
    /// refusal respectively, and folding a fifth clause into these four would put a win-test
    /// decline inside a counter that means "candidates that died".
    pub fn refusals_split(&self) -> String {
        if self.dropped_dup_key + self.dropped_beam_full != self.dropped_room
            || self.dropped_harm + self.dropped_deep != self.dropped_dead
        {
            return format!(
                "refus MISMATCH room {} != dup {} + beam {}, dead {} != harm {} + deep {}",
                self.dropped_room,
                self.dropped_dup_key,
                self.dropped_beam_full,
                self.dropped_dead,
                self.dropped_harm,
                self.dropped_deep,
            );
        }
        let mut terms: Vec<String> = Vec::with_capacity(4);
        if self.dropped_dup_key > 0 {
            terms.push(format!("dup {}", self.dropped_dup_key));
        }
        if self.dropped_beam_full > 0 {
            terms.push(format!("beam {}", self.dropped_beam_full));
        }
        if self.dropped_maze > 0 {
            terms.push(format!("maze {}", self.dropped_maze));
        }
        if self.dropped_harm > 0 {
            terms.push(format!("harm {}", self.dropped_harm));
        }
        if self.dropped_deep > 0 {
            terms.push(format!("deep {}", self.dropped_deep));
        }
        if terms.is_empty() {
            return "refus none".to_string();
        }
        format!("refus {}", terms.join(" "))
    }

    pub fn refusals(&self) -> String {
        let mut extra = String::new();
        if self.dropped_below > 0 {
            extra.push_str(&format!(" below {}", self.dropped_below));
        }
        if self.declined_unconfirmed_stand > 0 {
            extra.push_str(&format!(
                " declined-stand {}",
                self.declined_unconfirmed_stand
            ));
        }
        format!(
            "expanded {} dead {} room {} float {}{}",
            self.expanded, self.dropped_dead, self.dropped_room, self.dropped_float, extra
        )
    }
}

/// The button state the emulator should see for one frame of a [`Press`].
///
/// The inverse of the `press_of` in `examples/replay.rs`, and deliberately not shared with
/// it: that one reads a tape and this one writes one, and a bug that cancels between them
/// would be invisible if they were the same function.
pub fn buttons_of(press: Press) -> ControllerButtons {
    let mut buttons = ControllerButtons::NONE;
    if press.jump {
        buttons |= ControllerButtons::A;
    }
    if press.run {
        buttons |= ControllerButtons::B;
    }
    if press.down {
        buttons |= ControllerButtons::DOWN;
    }
    match press.direction {
        1 => buttons |= ControllerButtons::RIGHT,
        -1 => buttons |= ControllerButtons::LEFT,
        _ => {}
    }
    buttons
}

/// `A` onsets and `A` frames past an onset, in one pass.
pub fn press_counts(tape: &[ControllerButtons]) -> (u64, u64) {
    press_counts_after(tape, false)
}

fn press_counts_after(tape: &[ControllerButtons], mut last: bool) -> (u64, u64) {
    let mut onsets = 0;
    let mut held = 0;
    for buttons in tape {
        let down = buttons.contains(ControllerButtons::A);
        if down && !last {
            onsets += 1;
        } else if down {
            held += 1;
        }
        last = down;
    }
    (onsets, held)
}

/// The same route with every `A` cut down to its first frame.
///
/// A one-tape-per-jump version, so that a route can be re-measured on the shortest tape
/// that still plays it. It was written against a defect the sketch no longer has: before
/// SMB-152 a held `A` re-fired at a landing, so held and pulsed tapes were two different
/// numbers of flights, and their first divergences priced that defect. They agree on the
/// count now, and what the pair measures is the hold itself — releasing `A` early cuts the
/// rise, one frame buys 24 px where a full hold buys 66 to 83 — so a route that survives the
/// pulsed tape is a route that does not lean on a long hold, and one that does not has found
/// a law about holds that nobody has written down yet.
///
/// Returns the new tape and the number of frames whose `A` was removed. It changes nothing
/// else, least of all the direction or `B`: this is a claim about one bit.
pub fn pulse_a(tape: &[ControllerButtons]) -> (Vec<ControllerButtons>, u64) {
    let mut out = Vec::with_capacity(tape.len());
    let mut removed = 0;
    let mut last = false;
    for buttons in tape {
        let down = buttons.contains(ControllerButtons::A);
        let keep = down && !last;
        if down && !keep {
            removed += 1;
        }
        // Rebuilt from the raw byte rather than masked in place: `ControllerButtons`
        // implements `BitOr` and `BitOrAssign` and no complement, and clearing a bit here
        // wants the byte rather than a new operator on somebody else's type.
        let mut next = ControllerButtons::from_bits(buttons.bits() & !ControllerButtons::A.bits());
        if keep {
            next |= ControllerButtons::A;
        }
        out.push(next);
        last = down;
    }
    (out, removed)
}

/// Step the cheap world through a tape from a seed, and report what it says about the route.
///
/// This is the check that the search is a search and not a story: the same seed and the
/// same tape must land the same place twice. It is also where the `Unknown`-ground frames
/// are counted, since the search keeps only the end of a candidate and a route's honesty is
/// a property of all of it.
pub fn trace<G: Ground + Clone>(
    seed: &Sketch<G>,
    tape: &[ControllerButtons],
    fall_limit: i16,
) -> Trace {
    trace_with(seed, tape, fall_limit, FallLaw::Seed)
}

/// [`trace`] with the depth rule chosen rather than fixed, which is the only difference
/// between the two laws: under [`FallLaw::Seed`] the tape is measured against the seed and
/// `fell_at` is the frame it crossed `seed.y + fall_limit`; under [`FallLaw::Map`] the seed
/// is not a ruler, so `below_at` is the frame his feet reached the field's bottom row and
/// `fell_at` is never written. `end_support` and `end_riding` are the last frame's answer to
/// the standing question, which is what the map law's win clause has to have in writing.
pub fn trace_with<G: Ground + Clone>(
    seed: &Sketch<G>,
    tape: &[ControllerButtons],
    fall_limit: i16,
    law: FallLaw,
) -> Trace {
    let mut sk = seed.clone();
    let death_y = seed.y.saturating_add(fall_limit);
    let mut out = Trace {
        end_x: sk.x,
        end_y: sk.y,
        end_grounded: sk.grounded,
        min_y: sk.y,
        max_y: sk.y,
        ..Trace::default()
    };
    let mut last_a = false;
    for (frame, buttons) in tape.iter().enumerate() {
        let press = buttons_to_press(*buttons);
        let onset = press.jump && !last_a;
        last_a = press.jump;
        let airborne = !sk.grounded;
        let contact = sk.step(press);
        if onset && airborne {
            out.mid_air_presses += 1;
        }
        if sk.last_support == Support::Unknown && !sk.grounded {
            out.unknown_air_frames += 1;
            if out.first_unknown.is_none() {
                out.first_unknown = Some(frame as u64);
            }
        }
        if out.harmed_at.is_none() && contact == Contact::Harm {
            out.harmed_at = Some(frame as u64);
        }
        match law {
            FallLaw::Seed => {
                if out.fell_at.is_none() && sk.y > death_y {
                    out.fell_at = Some(frame as u64);
                }
            }
            FallLaw::Map => {
                if out.below_at.is_none() && sk.feet_below_the_field() {
                    out.below_at = Some(frame as u64);
                }
            }
        }
        if sk.grounded && !sk.on_landing_band() && !sk.riding() {
            out.off_band_frames += 1;
            if out.first_off_band.is_none() {
                out.first_off_band = Some(frame as u64);
            }
        }
        if sk.y < out.min_y {
            out.min_y = sk.y;
        }
        if sk.y > out.max_y {
            out.max_y = sk.y;
        }
        if sk.grounded && sk.y < LOW_GROUND_Y_PIXELS {
            out.low_ground_frames += 1;
            if out.first_low_ground.is_none() {
                out.first_low_ground = Some(frame as u64);
            }
        }
    }
    if law == FallLaw::Map {
        // Asked once, at the end, because it is the win's own footing that is in question.
        out.end_support = Some(sk.stands_on());
        out.end_riding = Some(sk.riding());
    }
    out.end_x = sk.x;
    out.end_y = sk.y;
    out.end_grounded = sk.grounded;
    out.end_side_pipe = sk.entered_side_pipe;
    out.end_vertical_pipe = sk.entered_vertical_pipe;
    out.end_rewind = sk.maze.is_some_and(|m| m.rewound);
    out.maze_misses = sk.maze.map_or(0, |m| m.missed);
    out
}

/// The tape's bits back to the sketch's own button record.
fn buttons_to_press(buttons: ControllerButtons) -> Press {
    Press {
        down: buttons.contains(ControllerButtons::DOWN),
        jump: buttons.contains(ControllerButtons::A),
        direction: if buttons.contains(ControllerButtons::RIGHT) {
            1
        } else if buttons.contains(ControllerButtons::LEFT) {
            -1
        } else {
            0
        },
        run: buttons.contains(ControllerButtons::B),
    }
}

/// One candidate's rank: farther east wins, at an equal best X farther east *now*, and at an
/// equal position the tape that fired `A` fewer times wins.
///
/// The third key is the price of a jump and nothing else (SMB-241). It used to count frames
/// with `A` on it, which the machine does not charge for: it takes one flight per edge
/// (SMB-144), so the old term was a tax on height, and it silently capped the search at
/// roughly 29 px of rise — every body on a taller flight cost more than its neighbour on the
/// ground, and the beam cut it before it could land anywhere useful.
///
/// Ties are left to the sort's stability rather than broken here, which is what makes the
/// whole search reproducible from the same seed: `sort_by` is stable, `ALPHABET` has a fixed
/// order, and nothing here reads a clock or a hash iterator.
fn rank_goal<G: Ground>(
    a: &Candidate<G>,
    b: &Candidate<G>,
    field: Option<&crate::navigation::Field>,
) -> std::cmp::Ordering {
    if let Some(field) = field {
        field
            .distance(a.sketch.x, a.sketch.y)
            .cmp(&field.distance(b.sketch.x, b.sketch.y))
            .then_with(|| rank(a, b))
    } else {
        rank(a, b)
    }
}

fn rank(a: &Candidate<impl Ground>, b: &Candidate<impl Ground>) -> std::cmp::Ordering {
    b.reached
        .cmp(&a.reached)
        .then_with(|| b.sketch.x.cmp(&a.sketch.x))
        .then_with(|| a.cost.cmp(&b.cost))
}

/// Which of the two shapes a `--plan-end shadow` row has.
///
/// Named for the two wirings PLAN-END-SHADOW-00 §2 drew, and they are kept apart because the
/// design scores them apart: a `NOT found` decision whose search never crossed its own ask
/// prints no row at all, which is a third state and not a zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShadowWiring {
    /// Wiring A: the search returned a plan, and that tape is the one about to be played.
    Returned,
    /// Wiring B: nothing was returned, but the best route ended at or past `ask`.
    Crossed,
}

impl ShadowWiring {
    /// Printed on every row, as `wiring=A` / `wiring=B`.
    ///
    /// Not in PLAN-END-SHADOW-00 §2's column list, and put in anyway: the row's shape already
    /// distinguishes the two (`chose=none` only on a B row) but a shape has to be DERIVED, and
    /// acceptance part 3 splits its whole result by wiring. A row whose class is inferred is a
    /// row a later reader can classify wrong, which is the defect class this tree keeps writing
    /// up. Leader endorsed the extra word at 10:26.
    fn word(self) -> &'static str {
        match self {
            Self::Returned => "A",
            Self::Crossed => "B",
        }
    }
}

/// What the picture answered under one candidate's last frame.
///
/// Two probes and a handful of integers, taken off the sketch at the moment the goal test
/// accepted it. `frame` is the search's own frame index, and it is what makes the ADDENDUM's
/// distinction computable without holding a second container across frames: a rival filed on the
/// winning frame *competed and lost to rank*; a rival filed earlier never reached the choosing
/// frame at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShadowEnding {
    /// The sketch's X on that frame -- the `end_x` the row prints.
    pub end_x: u16,
    /// The sketch's own top Y. Printed for the first time by this instrument: the decision line
    /// carries no Y of its own, so the row this names is checkable only on a leg that left a
    /// joined `--per-frame` trace (design §2, and A2 for how many legs now do).
    pub end_y: i16,
    pub end_grounded: bool,
    /// What the standing question answered under him.
    pub support: Support,
    /// Whether a live surface, and not a painted cell, is what carries him.
    pub riding: bool,
    /// The search frame this ending was filed on.
    pub frame: u64,
}

impl ShadowEnding {
    /// Ask the two questions. Every computed ending pays exactly these two probes, and the
    /// tracker counts them, because the design's whole cost claim is a probe count and a probe
    /// count nobody prints is not a cost (A4).
    fn probe<G: Ground>(sketch: &Sketch<G>, frame: u64) -> Self {
        Self {
            end_x: sketch.x,
            end_y: sketch.y,
            end_grounded: sketch.grounded,
            support: sketch.stands_on(),
            riding: sketch.riding(),
            frame,
        }
    }

    /// The conjunction plan-END would prefer: the picture confirmed the ground, or a live
    /// surface holds him. [`Support::Unknown`] is NOT confirmed, which is the whole content of
    /// FL-2's win test read here as a preference instead of a refusal.
    fn confirmed(&self) -> bool {
        self.support == Support::Solid || self.riding
    }

    /// The word the row prints, spelled exactly as the map law spells its own `end support`
    /// (the lowercased `Support` debug word), because acceptance part 2a compares the two words
    /// line by line and two spellings for one byte is the defect this tree keeps writing up.
    ///
    /// Read what has NO spelling here: the design's fourth word, `not-computed`, is falsifier
    /// F-2 -- a build that printed the *flag* instead of the *byte* by re-using the map arm's
    /// [`Trace::end_support`] -- and this file cannot produce it, because `support` is only ever
    /// written by [`ShadowEnding::probe`], which asks. "No line says not-computed" is therefore
    /// a statement about this code and not a measurement, and the report has to say so rather
    /// than bank it as a pass (SMB-476's lesson: a class with no specimens is not a green test).
    fn support_word(&self) -> &'static str {
        match self.support {
            Support::Solid => "solid",
            Support::Air => "air",
            Support::Unknown => "unknown",
        }
    }
}

/// The one word a shadow row ends with: the whole of plan-END's claim, in three values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShadowVerdict {
    /// The chosen ending is itself confirmed, so plan-END would have played the same plan and
    /// there is no choice to price. It is printed BEFORE `prefer-rival` deliberately: with the
    /// chosen ending confirmed, a rival at an equal `end_x` is a tie and not a preference. The
    /// rival's own columns still print, so the tie is on the line for a reader who wants it.
    PreferChosen,
    /// A confirmed candidate that is not the chosen plan reaches at least as far.
    PreferRival,
    /// Nothing else that reaches as far was confirmed. A datum, printed and never omitted.
    NoRival,
}

impl ShadowVerdict {
    fn word(self) -> &'static str {
        match self {
            Self::PreferChosen => "prefer-chosen",
            Self::PreferRival => "prefer-rival",
            Self::NoRival => "no-rival",
        }
    }
}

/// One decision's shadow: what was chosen, what the goal test left unconfirmed, and what would
/// have been preferred -- the choice plan-END would make, priced without making it.
///
/// Built only under [`Spec::plan_end_shadow`], and only for a decision that earns a row; see
/// [`Route::plan_end_shadow`] for what a `None` can mean. Nothing here acts on anything: the
/// tape that gets played is the tape the search already chose, and a row that changed a press
/// would be falsifier F-3.
#[derive(Clone, Debug, PartialEq)]
pub struct PlanEndShadow {
    /// Which of the two row shapes this is.
    pub wiring: ShadowWiring,
    /// The law the search ran under, because "confirmed" is a clause of the map law and the
    /// shadow is the first thing to have asked it under the seed law (facts 2512).
    pub law: FallLaw,
    /// The ask the search was given, which is the driver's CAPPED goal and not the level's end.
    pub ask: u16,
    /// The plan the search returned, with its ending asked of the picture. `None` on a wiring-B
    /// row, where the design prints `chose=none`.
    pub chose: Option<ShadowEnding>,
    /// The best goal-test candidate by the search's own rank whose ending came back NOT
    /// confirmed. Wiring B's `declined`; on a wiring-A row it is filed too, and it is what
    /// makes "there was something to choose" separable from "everything was confirmed".
    pub declined: Option<ShadowEnding>,
    /// The best confirmed candidate that is not the chosen plan and reaches at least as far.
    pub rival: Option<ShadowEnding>,
    /// Whether the rival was filed on the winning frame (`same-frame`: it competed and lost to
    /// rank) or earlier (`earlier`: it never reached the choosing frame). `None` when either
    /// frame is unknown, which prints as nothing rather than as a guess.
    pub rival_same_frame: Option<bool>,
    /// The frame that set `found`, or `None` for a search that never won.
    pub win_frame: Option<u64>,
    /// Goal-test-class candidates in the winning frame.
    pub winframe_class: u32,
    /// How many of those compute confirmed. Together with the field above this is what makes a
    /// null say which null it is: F-1a nothing-to-choose (the test never fired) versus F-1b
    /// nothing-confirmed (it fired and nothing it accepted was confirmed).
    pub winframe_confirmed: u32,
    /// Goal-test-class candidates over the whole decision, confirmed or not. Printed in the
    /// driver's footer, not on the row: it is the denominator the row's own numbers lack.
    pub class_total: u64,
    /// Confirmed goal-test candidates over the whole decision.
    pub confirmed_total: u64,
    /// Confirmed candidates the tracker evicted for want of room. Expected always 0 -- the
    /// confirmed population is a handful, because a confirmed goal-test hit ends the frame loop
    /// -- and printed whenever it is not, because an evicted candidate could have been a rival.
    pub pool_dropped: u64,
    /// Probes this decision paid: two for every filed ending plus the chosen plan's own pair.
    pub probes: u64,
}

impl PlanEndShadow {
    /// The verdict, from the endings and nothing else.
    pub fn verdict(&self) -> ShadowVerdict {
        if self.chose.is_some_and(|c| c.confirmed()) {
            ShadowVerdict::PreferChosen
        } else if self.rival.is_some() {
            ShadowVerdict::PreferRival
        } else {
            ShadowVerdict::NoRival
        }
    }

    /// `rival.end_x - reference.end_x`, where the reference is the chosen plan on a wiring-A row
    /// and the declined candidate on a wiring-B row: the design gives a B row `chose=none`, so
    /// there is no chosen ending to subtract and the subtraction has to name what it did use.
    /// `None` prints as `delta_px=none`, never as `delta_px=0`.
    pub fn delta_px(&self) -> Option<i32> {
        let reference = match self.wiring {
            ShadowWiring::Returned => self.chose,
            ShadowWiring::Crossed => self.declined,
        }?;
        Some(i32::from(self.rival?.end_x) - i32::from(reference.end_x))
    }

    /// The row itself, as one line. `idx` and `frame` come from the driver -- the search knows
    /// neither -- and `front_px` is the map's drawn front, which falsifier F-4 needs in order to
    /// say whether a preference sits inside the map or past an edge nobody has seen.
    ///
    /// Columns in PLAN-END-SHADOW-00 §2's order, with the ADDENDUM's two integers and the probe
    /// count filed before the verdict so the line ends on its own conclusion.
    pub fn line(&self, idx: u64, frame: u64, front_px: u32) -> String {
        let law_word = match self.law {
            FallLaw::Seed => "seed",
            FallLaw::Map => "map",
        };
        let mut out = format!(
            "plan-end shadow | s{idx:>3} f{frame:>4} | wiring={} law={law_word} | ask={} \
             front={front_px} | ",
            self.wiring.word(),
            self.ask,
        );
        match self.chose {
            Some(chose) => out.push_str(&format!("chose {} | ", Self::clause(&chose))),
            None => out.push_str("chose=none | "),
        }
        match self.declined {
            Some(declined) => {
                out.push_str(&format!(
                    "declined {} frame={} | ",
                    Self::clause(&declined),
                    declined.frame
                ));
            }
            None if self.wiring == ShadowWiring::Crossed => out.push_str("declined=none | "),
            None => {}
        }
        match self.rival {
            Some(rival) => {
                let when = match self.rival_same_frame {
                    Some(true) => " same-frame",
                    Some(false) => " earlier",
                    None => "",
                };
                out.push_str(&format!(
                    "rival {} frame={}{when} | ",
                    Self::clause(&rival),
                    rival.frame
                ));
            }
            None => out.push_str("rival none | "),
        }
        out.push_str(&match self.delta_px() {
            Some(delta) => format!("delta_px={delta} | "),
            None => "delta_px=none | ".to_string(),
        });
        out.push_str(&match self.win_frame {
            Some(win) => format!(
                "winframe class={} confirmed={} frame={} | ",
                self.winframe_class, self.winframe_confirmed, win,
            ),
            None => "winframe=none | ".to_string(),
        });
        out.push_str(&format!(
            "probes={} | verdict={}",
            self.probes,
            self.verdict().word()
        ));
        out
    }

    /// The three columns every ending carries, spelled the same in all three clauses.
    fn clause(ending: &ShadowEnding) -> String {
        format!(
            "end_x={} y={} gr={} support={} riding={}",
            ending.end_x,
            ending.end_y,
            ending.end_grounded,
            ending.support_word(),
            if ending.riding { "t" } else { "f" },
        )
    }
}

/// How many confirmed candidates the tracker keeps.
///
/// Bounded rather than exhaustive, and bounded honestly: the population is NOT a handful. A
/// `found` breaks the frame LOOP, but the frame is expanded to its last child first (the design's
/// "the whole frame is expanded and the farthest standing winner taken"), so one winning frame can
/// hold dozens of candidates standing past the ask -- the first run of
/// `the_shadow_asks_the_winner_and_names_the_frame_that_won` filled this pool and dropped 3 on a
/// fixture as small as a 48 px hole. That is the same fact the ADDENDUM priced as "one probe per
/// goal-test-class candidate", and the legs measure it.
///
/// Eviction drops the SHORTEST ending, which is the entry least able to be a rival: a rival has
/// to reach at least as far as the chosen plan, and the chosen plan is the farthest winner of that
/// same frame, so no dropped entry can be the one the row is looking for. That argument is why the
/// verdict survives eviction; it is not why the count is printed. [`PlanEndShadow::pool_dropped`]
/// goes on every leg footer so the argument can be checked rather than trusted.
const RIVAL_POOL: usize = 32;

/// One filed candidate: the ending, the three keys the search ranks by, and the tape that says
/// which candidate it was.
struct Tracked {
    ending: ShadowEnding,
    reached: u16,
    cost: u64,
    /// Two distinct candidates always have distinct tapes -- a tape determines the sketch, step
    /// by step, from one seed -- so this is the exact identity test the ADDENDUM needs to keep
    /// the chosen plan from being reported as its own rival.
    tape: Vec<ControllerButtons>,
}

/// The same three keys as [`rank`], over the filed entries instead of over candidates.
///
/// Kept as a mirror of `rank` rather than a reuse of it: `rank` reads a `Candidate`'s live
/// sketch, and the tracker holds the ending by value so it does not have to keep a world alive
/// per entry. If the rank ever gains or reorders a key, this is the line that has to be told.
fn rank_tracked(a: &Tracked, b: &Tracked) -> std::cmp::Ordering {
    b.reached
        .cmp(&a.reached)
        .then_with(|| b.ending.end_x.cmp(&a.ending.end_x))
        .then_with(|| a.cost.cmp(&b.cost))
}

/// The running tracker behind [`Spec::plan_end_shadow`].
///
/// It is a running best kept DURING the search, and that is the load-bearing part of the design.
/// At a `found` the frame loop has already drained the beam (`for parent in beam.drain(..)`) and
/// the winning frame's children are on the floor, `beam = kept` never having run -- so a rival
/// read off the final beam would print `rival=none` on every single line and falsifier F-1 would
/// fire as a 100 % artefact of the implementation. PLAN-END-SHADOW-00's own self-correction, and
/// the reason the unit test files candidates directly rather than running a search.
#[derive(Default)]
struct ShadowTracker {
    /// Confirmed goal-test candidates, capped at [`RIVAL_POOL`].
    confirmed: Vec<Tracked>,
    /// The best unconfirmed goal-test candidate by [`rank_tracked`], which is wiring B's
    /// `declined` and wiring A's "there was something else to choose".
    unconfirmed: Option<Tracked>,
    pool_dropped: u64,
    probes: u64,
    class_total: u64,
    confirmed_total: u64,
    /// Goal-test-class counts for the frame currently being expanded.
    frame_class: u32,
    frame_confirmed: u32,
    win_frame: Option<u64>,
    winframe_class: u32,
    winframe_confirmed: u32,
}

impl ShadowTracker {
    /// A new frame: the two per-frame counts start again, and only the winning frame's snapshot
    /// survives into the row.
    fn start_frame(&mut self) {
        self.frame_class = 0;
        self.frame_confirmed = 0;
    }

    /// File one candidate that satisfied the goal test's cheap precondition
    /// (`grounded && x >= ask && !off_band`). That integer compare is the gate the ADDENDUM
    /// priced the tracker at, and it is why this is not a per-expansion cost: the map law
    /// already pays a probe on every expansion through `stand_confirmed`, and pretending
    /// otherwise would have made the cost number meaningless before it was measured.
    fn note<G: Ground>(&mut self, child: &Candidate<G>, frame: u64) {
        self.probes += 2;
        let ending = ShadowEnding::probe(&child.sketch, frame);
        self.class_total += 1;
        self.frame_class += 1;
        let entry = Tracked {
            ending,
            reached: child.reached,
            cost: child.cost,
            tape: child.tape.clone(),
        };
        if !ending.confirmed() {
            if self
                .unconfirmed
                .as_ref()
                .is_none_or(|kept| rank_tracked(kept, &entry) != std::cmp::Ordering::Less)
            {
                self.unconfirmed = Some(entry);
            }
            return;
        }
        self.confirmed_total += 1;
        self.frame_confirmed += 1;
        self.confirmed.push(entry);
        while self.confirmed.len() > RIVAL_POOL {
            let Some(worst) = self
                .confirmed
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| {
                    a.ending.end_x.cmp(&b.ending.end_x).then_with(|| {
                        // Equal ending: drop the worse-ranked of the two, so what leaves the
                        // pool is the entry least able to win the rival comparison.
                        rank_tracked(b, a)
                    })
                })
                .map(|(at, _)| at)
            else {
                break;
            };
            self.confirmed.swap_remove(worst);
            self.pool_dropped += 1;
        }
    }

    /// The frame that set `found`, and its two counts, snapshotted before the loop leaves.
    fn win(&mut self, frame: u64) {
        self.win_frame = Some(frame);
        self.winframe_class = self.frame_class;
        self.winframe_confirmed = self.frame_confirmed;
    }

    /// Turn the tracker into a row, or into no row at all.
    ///
    /// The row exists for a decision that returned a plan (wiring A) or for a `NOT found` whose
    /// replayed route ended at or past the ask (wiring B, the design's CROSSED, measured on
    /// `end_x` because that is the number the published line prints). Every other decision
    /// returns `None` and prints nothing -- so the driver has to count the three populations,
    /// which is what its footer does.
    fn finish(
        self,
        law: FallLaw,
        ask: u16,
        route_found: bool,
        end_x: u16,
        chose: Option<ShadowEnding>,
        played: &[ControllerButtons],
    ) -> Option<PlanEndShadow> {
        let wiring = if route_found {
            ShadowWiring::Returned
        } else if end_x >= ask {
            ShadowWiring::Crossed
        } else {
            return None;
        };
        let declined = self.unconfirmed.as_ref().map(|t| t.ending);
        let reference = match wiring {
            ShadowWiring::Returned => chose,
            ShadowWiring::Crossed => declined,
        };
        let rival = reference
            .and_then(|reference| {
                self.confirmed
                    .iter()
                    .filter(|t| t.tape.as_slice() != played)
                    .filter(|t| t.ending.end_x >= reference.end_x)
                    .min_by(|a, b| rank_tracked(a, b))
            })
            .map(|t| t.ending);
        let rival_same_frame = match (rival, self.win_frame) {
            (Some(rival), Some(win)) => Some(rival.frame == win),
            _ => None,
        };
        Some(PlanEndShadow {
            wiring,
            law,
            ask,
            chose,
            declined,
            rival,
            rival_same_frame,
            win_frame: self.win_frame,
            winframe_class: self.winframe_class,
            winframe_confirmed: self.winframe_confirmed,
            class_total: self.class_total,
            confirmed_total: self.confirmed_total,
            pool_dropped: self.pool_dropped,
            probes: self.probes,
        })
    }
}

/// Search the cheap world for the X goal or an enabled native pipe handoff.
///
/// A beam over whole states, not over macro-actions: the sketch's only interface is one
/// frame at a time, and a macro-action set chosen here would be a second model of the
/// buttons smuggled in beside the one being tested.
/// Follow a specified input prefix through the real expansion and pruning passes.
/// Events are diagnostic only; the watched prefix gets no retention preference.
pub struct SearchWatch {
    pub tape: Vec<ControllerButtons>,
    pub events: Vec<String>,
}

/// Optional visualization data collected alongside a beam search for live
/// trajectory overlays. Enabling collection never alters search pruning,
/// ranking, or the returned [`Route`].
#[derive(Clone, Debug)]
pub struct SearchVisuals {
    /// Distinct runner-up candidate button tapes from the active beam.
    pub alternative_tapes: Vec<Vec<ControllerButtons>>,
    /// Deduplicated `(world_x, field_y)` coordinates where a candidate hit
    /// lethal [`Contact::Harm`].
    pub harm_points: Vec<(u16, i16)>,
    /// Maximum number of alternative candidate tapes to keep.
    pub max_alternatives: usize,
    /// Maximum number of deduplicated harm markers to keep.
    pub max_harm_points: usize,
}

impl Default for SearchVisuals {
    fn default() -> Self {
        Self {
            alternative_tapes: Vec::new(),
            harm_points: Vec::new(),
            max_alternatives: 5,
            max_harm_points: 64,
        }
    }
}

pub fn search_with_watch<G: Ground + Clone>(
    seed: &Sketch<G>,
    spec: &Spec,
    watch: &mut SearchWatch,
) -> Route {
    search_inner(seed, spec, Some(watch), None, None).expect("uncanceled search returns route")
}

pub fn search_with_visuals<G: Ground + Clone>(
    seed: &Sketch<G>,
    spec: &Spec,
    visuals: &mut SearchVisuals,
) -> Route {
    visuals.alternative_tapes.clear();
    visuals.harm_points.clear();
    search_inner(seed, spec, None, Some(visuals), None).expect("uncanceled search returns route")
}

/// Like [`search_with_visuals`], but polls `should_cancel` at each search depth
/// boundary so shutdown or superseded planning epochs abort promptly without
/// altering expansion order when uncanceled.
pub fn search_with_visuals_cancelable<G: Ground + Clone>(
    seed: &Sketch<G>,
    spec: &Spec,
    visuals: &mut SearchVisuals,
    should_cancel: impl Fn() -> bool,
) -> Option<Route> {
    visuals.alternative_tapes.clear();
    visuals.harm_points.clear();
    search_inner(seed, spec, None, Some(visuals), Some(&should_cancel))
}

/// Like [`search`], with cooperative depth-boundary cancellation.
pub fn search_cancelable<G: Ground + Clone>(
    seed: &Sketch<G>,
    spec: &Spec,
    should_cancel: impl Fn() -> bool,
) -> Option<Route> {
    search_inner(seed, spec, None, None, Some(&should_cancel))
}

pub fn search<G: Ground + Clone>(seed: &Sketch<G>, spec: &Spec) -> Route {
    search_inner(seed, spec, None, None, None).expect("uncanceled search returns route")
}

fn collect_alternative_tapes<G: Ground>(
    candidates: &[Candidate<G>],
    winner: Option<&Candidate<G>>,
    navigation: Option<&crate::navigation::Field>,
    visuals: &mut SearchVisuals,
) {
    if visuals.max_alternatives == 0 || candidates.is_empty() {
        return;
    }
    let mut order: Vec<usize> = (0..candidates.len()).collect();
    order.sort_by(|&a, &b| rank_goal(&candidates[a], &candidates[b], navigation));
    let mut endpoints: Vec<(u16, i16)> = Vec::with_capacity(visuals.max_alternatives + 1);
    if let Some(win) = winner {
        endpoints.push((win.sketch.x, win.sketch.y));
    }
    for idx in order {
        if visuals.alternative_tapes.len() >= visuals.max_alternatives {
            break;
        }
        let cand = &candidates[idx];
        if cand.tape.is_empty() {
            continue;
        }
        if let Some(win) = winner
            && cand.tape == win.tape
        {
            continue;
        }
        let end = (cand.sketch.x, cand.sketch.y);
        if endpoints
            .iter()
            .any(|&(ex, ey)| ex.abs_diff(end.0) < 8 && ey.abs_diff(end.1) < 8)
        {
            continue;
        }
        endpoints.push(end);
        visuals.alternative_tapes.push(cand.tape.clone());
    }
}

fn describe_candidate<G: Ground>(candidate: &Candidate<G>) -> String {
    let sk = &candidate.sketch;
    format!(
        "x={} y={} h={} v={} force={} sub_x={} hold={} release={} last_a={} cost={} tape={:?}",
        sk.x,
        sk.y,
        sk.h_speed,
        sk.v_speed,
        sk.v_force,
        sk.sub_x,
        sk.hold_gravity,
        sk.release_gravity,
        sk.last_jump,
        candidate.cost,
        candidate.tape.iter().map(|b| b.bits()).collect::<Vec<_>>()
    )
}

fn search_inner<G: Ground + Clone>(
    seed: &Sketch<G>,
    spec: &Spec,
    mut watch: Option<&mut SearchWatch>,
    mut visuals: Option<&mut SearchVisuals>,
    cancel: Option<&dyn Fn() -> bool>,
) -> Option<Route> {
    let law = spec.fall_law;
    let navigation = spec
        .goal_y
        .map(|y| crate::navigation::Field::new(seed, spec.goal_x, y));
    // The seed anchor's line. Under FallLaw::Map the seed is not a ruler and this value is
    // never read, which is the point of the flag.
    let death_y = seed.y.saturating_add(spec.fall_limit_pixels);
    let mut beam: Vec<Candidate<G>> = vec![Candidate::at_seed(seed, spec.seed_jump_cost)];
    let mut best = Candidate::at_seed(seed, spec.seed_jump_cost);
    if spec.spring_envelope {
        let ceiling = seed.spring_ascent_ceiling();
        beam[0].spring_ceiling = ceiling;
        best.spring_ceiling = ceiling;
    }
    let mut found: Option<Candidate<G>> = None;
    let mut handoff: Option<(u32, Candidate<G>)> = None;
    // The four halves, counted apart; the two folded totals the published line prints are
    // derived from them at the end of this function rather than incremented here, which is what
    // makes `room == dup + beam` and `dead == harm + deep` identities rather than hopes.
    let mut dropped_maze = 0;
    let (mut expanded, mut dropped_harm, mut dropped_deep, mut dropped_float) =
        (0u64, 0u64, 0u64, 0u64);
    let (mut dropped_dup_key, mut dropped_beam_full) = (0u64, 0u64);
    let (mut dropped_below, mut declined_stand) = (0u64, 0u64);
    let ceiling = seed.y.saturating_sub(spec.rise_limit_pixels);
    // The leg's OWN alphabet, read once. Every place in this function that counted five now counts
    // this slice: the capacity below and the expansion loop. It cannot be derived from a counter
    // afterwards -- `expanded / words` is only meaningful if the words are the ones that ran -- and
    // a caller that wants to report the width (cadence's root replication, its `nodes == 5` reader)
    // is pointed at [`alphabet`] rather than at [`ALPHABET::len`], which is how a six-word leg used
    // to be able to print a five-word arithmetic.
    let words = search_alphabet(spec);
    let (posture_key, latch_key) = spec.input_key.parts(spec.press_down);
    if spec.press_down {
        assert!(seed.down_input, "Down search requires modeled posture");
    }
    let alphabet = words.as_slice();
    // `--plan-end shadow`. Every write to this tracker is behind `spec.plan_end_shadow`, and
    // with the flag off it stays `None` so the search runs the instructions it always ran. It is
    // a running best kept DURING the search, not a read of the final beam, because at a `found`
    // the beam has already been drained -- see [`ShadowTracker`].
    let mut shadow = spec.plan_end_shadow.then(ShadowTracker::default);
    let mut harm_cells: Option<HashSet<(u16, i16)>> = visuals
        .as_ref()
        .map(|v| HashSet::with_capacity(v.max_harm_points));

    'frames: for frame in 0..spec.horizon {
        if cancel.is_some_and(|check| check()) {
            return None;
        }
        let watched_prefix = watch
            .as_ref()
            .and_then(|w| w.tape.get(..=frame as usize))
            .map(<[_]>::to_vec);
        if let Some(tracker) = shadow.as_mut() {
            tracker.start_frame();
        }
        let mut next: Vec<Candidate<G>> =
            Vec::with_capacity(beam.len().saturating_mul(alphabet.len()));
        for parent in beam.drain(..) {
            for &press in alphabet {
                let watched = watched_prefix.as_ref().is_some_and(|prefix| {
                    prefix.last() == Some(&buttons_of(press))
                        && parent.tape == prefix[..prefix.len() - 1]
                });
                expanded += 1;
                let mut sketch = parent.sketch.clone();
                let harmed = sketch.step(press) == Contact::Harm;
                // The seed law's published single counter is now a SUM of these two arms, and
                // the set of candidates dropped here is exactly what it always was: the test is
                // the same `harmed || depth` disjunction, written so each half can say what it
                // refused. Precedence where both are true -- a body contact on a frame that also
                // put him past the anchor -- bills HARM, because harm is the rarer and more
                // specific claim and a sink that was also a goomba is not a pure sink. Under the
                // map law the second arm never runs and `deep` stays 0 (depth is `below`).
                if harmed {
                    if watched {
                        watch
                            .as_mut()
                            .unwrap()
                            .events
                            .push(format!("depth={} harm", frame + 1));
                    }
                    if let (Some(vis), Some(cells)) = (visuals.as_deref_mut(), harm_cells.as_mut())
                        && vis.harm_points.len() < vis.max_harm_points
                    {
                        let cell = (sketch.x & !3, sketch.y & !3);
                        if cells.insert(cell) {
                            vis.harm_points.push((sketch.x, sketch.y));
                        }
                    }
                    dropped_harm += 1;
                    continue;
                }
                if !spec.allow_rewind && sketch.maze.is_some_and(|m| m.missed > 0) {
                    dropped_maze += 1;
                    continue;
                }
                if law == FallLaw::Seed && sketch.y > death_y {
                    if watched {
                        watch
                            .as_mut()
                            .unwrap()
                            .events
                            .push(format!("depth={} seed-depth", frame + 1));
                    }
                    dropped_deep += 1;
                    continue;
                }
                if law == FallLaw::Map && sketch.feet_below_the_field() {
                    if watched {
                        watch
                            .as_mut()
                            .unwrap()
                            .events
                            .push(format!("depth={} below-map", frame + 1));
                    }
                    dropped_below += 1;
                    continue;
                }
                let spring_ceiling = if spec.spring_envelope {
                    match (parent.spring_ceiling, sketch.spring_ascent_ceiling()) {
                        (Some(a), Some(b)) => Some(a.min(b)),
                        (a, b) => a.or(b),
                    }
                } else {
                    None
                };
                let allowed_ceiling = spring_ceiling.map_or(ceiling, |y| ceiling.min(y));
                if sketch.hold_frames > spec.max_hold_frames || sketch.y < allowed_ceiling {
                    if watched {
                        watch
                            .as_mut()
                            .unwrap()
                            .events
                            .push(format!("depth={} envelope", frame + 1));
                    }
                    dropped_float += 1;
                    continue;
                }
                let mut child = parent.stepped(press, sketch, spec.free_swim_strokes);
                child.spring_ceiling = spring_ceiling;
                // FL-2. Under the map law a win is a claim about the ground, so the ground has
                // to have answered it. `support_under` lets a STANDING body rest on `Unknown`
                // (the asymmetry that keeps an unfinished map from dropping him through its own
                // edge) while `land_or_fall` refuses to land a FALLING body on one; a route's
                // last frame is the one place the search should collect the strict half and not
                // the generous one, because that frame is what the whole route is being paid
                // for. A rider is exempt for the reason `on_landing_band` already gives: `$DC21`
                // sets a rider down unmasked and a lift's top is its own Y byte, not a cell.
                let rewind = spec.allow_rewind && child.sketch.maze.is_some_and(|m| m.rewound);
                if rewind && !child.off_band {
                    // Search can resume only after the native map is observed. Compare
                    // this handoff with safe partials in the pre-rewind coordinate frame.
                    let distance = navigation.as_ref().map_or(0, |field| {
                        field.distance(
                            child.sketch.x.wrapping_add(smb_model::maze::REWIND_PIXELS),
                            child.sketch.y,
                        )
                    });
                    if handoff
                        .as_ref()
                        .is_none_or(|(previous, _)| distance < *previous)
                    {
                        handoff = Some((distance, child));
                    }
                    continue;
                }
                let stand_confirmed = law == FallLaw::Seed
                    || child.sketch.stands_on() == Support::Solid
                    || child.sketch.riding();
                if child.sketch.grounded
                    && if spec.goal_pipe {
                        child.sketch.entered_vertical_pipe
                            && child.sketch.x.abs_diff(spec.goal_x) <= 8
                    } else {
                        child.sketch.x >= spec.goal_x || child.sketch.entered_side_pipe
                    }
                    && !child.off_band
                    && spec
                        .goal_y
                        .is_none_or(|y| child.sketch.y == y || child.sketch.entered_side_pipe)
                {
                    // A candidate standing at the goal having been off the band anywhere is
                    // NOT a winner, and it is not thrown away either: it goes back in the beam
                    // and the search keeps looking. Declining it only at the end would break
                    // the frame loop and be printed as "no route", which is a claim about every
                    // route resting on a claim about one (SMB-237).
                    // The first frame on which anything stands at the goal is the shortest
                    // route to it, so the whole frame is expanded and the farthest standing
                    // winner taken, rather than the first child that happens to qualify.
                    // The shadow's one ask, and the position matters: it runs on every
                    // candidate that passed the goal test's cheap precondition, BEFORE the map
                    // law's decline can move the child into `next`, so a declined stand is filed
                    // as unconfirmed rather than vanishing -- that filing is what wiring B's
                    // `declined` column is made of. Two probes, counted, and no read of
                    // `stand_confirmed`: the shadow asks its own question so that part 2a of the
                    // acceptance is a comparison of two computations and not a copy of one.
                    if let Some(tracker) = shadow.as_mut() {
                        tracker.note(&child, frame);
                    }
                    if !stand_confirmed {
                        // Back in the beam with it, exactly as an off-band candidate goes back:
                        // the search must keep looking for a stand the map confirms rather than
                        // either claim a win or declare the question answered.
                        declined_stand += 1;
                        next.push(child);
                        continue;
                    }
                    found = Some(match found {
                        Some(previous) if previous.sketch.x >= child.sketch.x => previous,
                        _ => child,
                    });
                    continue;
                }
                next.push(child);
            }
        }
        if found.is_some() {
            if let Some(vis) = visuals.as_deref_mut() {
                collect_alternative_tapes(&next, found.as_ref(), navigation.as_ref(), vis);
            }
            if let Some(tracker) = shadow.as_mut() {
                tracker.win(frame);
            }
            break 'frames;
        }
        if next.is_empty() {
            break;
        }
        next.sort_by(|a, b| rank_goal(a, b, navigation.as_ref()));
        let mut seen = HashSet::with_capacity(spec.beam);
        let mut kept: Vec<Candidate<G>> = Vec::with_capacity(spec.beam);
        let mut watched_keys = Vec::new();
        let mut paired_groups =
            (spec.input_key == InputKey::Paired).then(|| HashSet::with_capacity(spec.beam));
        for child in next {
            let watched = watched_prefix
                .as_ref()
                .is_some_and(|prefix| child.tape == *prefix);
            if paired_groups.is_none() && kept.len() == spec.beam {
                if watched {
                    watch.as_mut().unwrap().events.push(format!(
                        "depth={} beam-full {}",
                        frame + 1,
                        describe_candidate(&child)
                    ));
                }
                dropped_beam_full += 1;
                continue;
            }
            let key = (
                child.sketch.x,
                child.sketch.y,
                child.sketch.grounded,
                child.sketch.h_speed,
                child.sketch.v_speed,
                child.spring_ceiling,
                (
                    posture_key.then(|| {
                        child
                            .sketch
                            .head_contact
                            .as_ref()
                            .map(|h| (h.blocks.form.small, h.blocks.form.ducking))
                    }),
                    latch_key.then_some(child.sketch.last_jump),
                    (spec.input_key == InputKey::JumpPhase).then_some((
                        child.sketch.float_state,
                        child.sketch.float_state == 1
                            && child.sketch.hold_gravity != child.sketch.release_gravity,
                    )),
                ),
                // Equal positions during compression can carry different future
                // launches. The first airborne frame can also retain the same Y.
                child
                    .sketch
                    .springboards
                    .filter(|s| {
                        spec.spring_key
                            && (s.animation != 0
                                || child.sketch.float_state != 1 && child.sketch.v_force < 0)
                    })
                    .map(|s| {
                        (
                            s.animation,
                            s.timer,
                            s.launch_speed,
                            child.sketch.last_jump,
                            child.sketch.v_force,
                        )
                    }),
                child.sketch.maze.map(|m| {
                    let o = child.sketch.objects.as_ref().expect("maze needs loader");
                    (
                        m.armed,
                        m.round.visits,
                        m.round.passes,
                        m.passed,
                        o.layout,
                        o.paint,
                        o.camera_key(),
                    )
                }),
                child.sketch.swimming.filter(|s| s.underwater).map(|s| {
                    (
                        s.timer,
                        child.sketch.float_state,
                        child.sketch.currents.is_some() && s.boosted,
                    )
                }),
            );
            let mut group = key;
            group.6.1 = None;
            if let Some(groups) = paired_groups.as_ref()
                && !groups.contains(&group)
                && groups.len() == spec.beam
            {
                if watched {
                    watch.as_mut().unwrap().events.push(format!(
                        "depth={} group-budget {} kept_best=[{}] kept_last=[{}]",
                        frame + 1,
                        describe_candidate(&child),
                        describe_candidate(kept.first().unwrap()),
                        describe_candidate(kept.last().unwrap())
                    ));
                }
                dropped_beam_full += 1;
                continue;
            }
            if seen.insert(key) {
                if let Some(groups) = paired_groups.as_mut() {
                    groups.insert(group);
                }
                if watch.is_some() {
                    watched_keys.push(key);
                }
                if watched {
                    watch.as_mut().unwrap().events.push(format!(
                        "depth={} retained index={} {}",
                        frame + 1,
                        kept.len(),
                        describe_candidate(&child)
                    ));
                }
                kept.push(child);
            } else {
                if watched {
                    let other = watched_keys.iter().position(|k| *k == key).unwrap();
                    watch.as_mut().unwrap().events.push(format!(
                        "depth={} duplicate dropped=[{}] retained=[{}]",
                        frame + 1,
                        describe_candidate(&child),
                        describe_candidate(&kept[other])
                    ));
                }
                dropped_dup_key += 1;
            }
        }
        let partial = if spec.goal_y.is_some() {
            kept.iter()
                .min_by(|a, b| rank_goal(a, b, navigation.as_ref()))
        } else if spec.farthest_partial {
            kept.first()
        } else {
            kept.iter().max_by(|a, b| rank(a, b))
        };
        if let Some(farthest) = partial
            && if spec.goal_y.is_some() {
                // An incomplete pipe approach must retain a surviving continuation.
                // The closest earlier pose can already be committed to a plant hit.
                spec.goal_pipe || rank_goal(farthest, &best, navigation.as_ref()).is_lt()
            } else {
                farthest.reached > best.reached
            }
        {
            best = Candidate {
                sketch: farthest.sketch.clone(),
                tape: farthest.tape.clone(),
                reached: farthest.reached,
                reached_at: farthest.reached_at,
                cost: farthest.cost,
                a_down: farthest.a_down,
                off_band: farthest.off_band,
                spring_ceiling: farthest.spring_ceiling,
            };
        }
        beam = kept;
        if beam.is_empty() {
            break;
        }
    }

    if found.is_none()
        && let Some((distance, candidate)) = handoff
        && (!spec.goal_pipe
            || navigation
                .as_ref()
                .is_none_or(|field| distance < field.distance(best.sketch.x, best.sketch.y)))
    {
        found = Some(candidate);
    }
    let search_found = found.is_some();
    let chosen = found.unwrap_or(best);
    if let Some(vis) = visuals.as_deref_mut()
        && vis.alternative_tapes.is_empty()
    {
        collect_alternative_tapes(&beam, Some(&chosen), navigation.as_ref(), vis);
    }
    let search_end = (chosen.sketch.x, chosen.sketch.y, chosen.sketch.grounded);
    // The chosen plan's own ending, asked here because this is the last line the winner's live
    // sketch exists for. Two more probes on a decision that won -- the same question the
    // tracker already asked at the goal test, asked of the winner itself rather than of whichever
    // candidate the tracker happened to keep -- and the count is printed, not hidden.
    let mut chosen_ending = None;
    if let Some(tracker) = shadow.as_mut()
        && search_found
    {
        tracker.probes += 2;
        chosen_ending = Some(ShadowEnding::probe(
            &chosen.sketch,
            tracker.win_frame.unwrap_or(u64::MAX),
        ));
    }
    let tape = chosen.tape;
    let reached = chosen.reached;
    let reached_at = chosen.reached_at;
    // Re-run the route against the same seed rather than trusting the state the search
    // happened to be holding. Two things are proved by doing it in this order: the search is
    // reproducible (the two must agree, or something in the sketch reads state it also
    // writes), and the reported honesty of the route is a fact about every frame of the tape
    // instead of a fact about the last one.
    let trace_out = trace_with(seed, &tape, spec.fall_limit_pixels, spec.fall_law);
    let replayed_identical =
        (trace_out.end_x, trace_out.end_y, trace_out.end_grounded) == search_end;
    let (a_presses, a_held_frames) =
        press_counts_after(&tape, spec.seed_jump_cost && seed.last_jump);
    let frames = tape.len() as u64;
    // Moved out of the [`Route`] literal unchanged, because the shadow has to be told whether
    // this decision returned a plan (wiring A) or only crossed its own ask (wiring B) and the
    // answer is this expression. Nothing about it reads the shadow.
    let rewind = spec.allow_rewind && trace_out.end_rewind;
    let route_found = replayed_identical
            && frames > 0
            && (rewind || if spec.goal_pipe { trace_out.end_vertical_pipe && trace_out.end_x.abs_diff(spec.goal_x) <= 8 } else { trace_out.end_x >= spec.goal_x || trace_out.end_side_pipe })
            && (trace_out.end_grounded || rewind)
            && spec.goal_y.is_none_or(|y| rewind || trace_out.end_y == y || trace_out.end_side_pipe)
            && trace_out.fell_at.is_none()
            && trace_out.harmed_at.is_none()
            && (trace_out.maze_misses == 0 || rewind)
            // The independent check on the frame-level taint in `Candidate::stepped`: the tape
            // is replayed against the seed and counted again, so a candidate that mis-tracked
            // its own history is not the reason a route gets printed. This is the clause
            // SMB-236 paid for; without either one the search hands back a climb up a ledge no
            // level can build and everything downstream calls it a plan.
            && trace_out.off_band_frames == 0
            // The map law's two clauses, re-checked against the replay rather than trusted from
            // the beam: `fell_at` is not counted under that law at all, and the stand a win
            // claims is the one the replay says he ended on, which is the frame the route is
            // being paid for. Under the seed law this arm is `true` and adds nothing, so the
            // published test stays exactly the test it was.
            && match spec.fall_law {
                FallLaw::Seed => true,
                FallLaw::Map => {
                    trace_out.below_at.is_none()
                        && (rewind || trace_out.end_support == Some(Support::Solid)
                            || trace_out.end_riding == Some(true))
                }
            };
    // Built after the replay, and it reads nothing the search wrote: the endings were filed
    // during the expansion, `route_found` is the decision's published answer and `trace_out.end_x`
    // is the number the decision line prints as `end_x`, which is the ask the CROSSED test asks.
    let plan_end_shadow = shadow.and_then(|tracker| {
        tracker.finish(
            law,
            spec.goal_x,
            route_found,
            trace_out.end_x,
            chosen_ending,
            &tape,
        )
    });
    Some(Route {
        spec: *spec,
        found: route_found,
        plan_end_shadow,
        tape,
        frames,
        end_x: trace_out.end_x,
        reached_x: reached,
        reached_at,
        a_presses,
        a_held_frames,
        trace: trace_out,
        replayed_identical,
        expanded,
        dropped_dead: dropped_harm + dropped_deep,
        dropped_harm,
        dropped_maze,
        dropped_deep,
        dropped_room: dropped_dup_key + dropped_beam_full,
        dropped_dup_key,
        dropped_beam_full,
        dropped_float,
        dropped_below,
        declined_unconfirmed_stand: declined_stand,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The row a body seeded at y 176 is carried on.
    ///
    /// Pinned here rather than assumed: `carry_row` is `(feet_y - 8) / 8` and
    /// `rest_feet_at_row` is `row * 8 + 8`, so a body whose feet rest on row 25 stands with
    /// its top at 176 — which is the recorded handover Y of 1-1 and 4-3. A test that seeded
    /// some other row would be searching a world nobody stands in.
    const FEET_ROW: i16 = 25;

    /// Flat ground on the feet row with air in `west`..`east`, and nothing to say anywhere
    /// else — the smallest picture that can force a jump.
    ///
    /// Off the feet row the answer is `Unknown` and not `Air`, which is what a stitched page
    /// does for a cell it never drew, and what keeps a side test from blocking on it.
    fn floor_with_hole(west: i16, east: i16) -> impl Fn(i16, i16) -> Support + Clone {
        move |column: i16, row: i16| {
            if row != FEET_ROW {
                return Support::Unknown;
            }
            if column >= west && column < east {
                Support::Air
            } else {
                Support::Solid
            }
        }
    }

    /// The search's own starting body: standing, at rest, in control, on the seed frame.
    fn seeded<G: Ground>(ground: G) -> Sketch<G> {
        let mut sk = Sketch::new(ground);
        sk.x = 40;
        sk.y = 176;
        sk.prev_y = 176;
        sk.take_off_y = 176;
        sk.grounded = true;
        sk.in_control = true;
        sk
    }

    #[test]
    fn a_body_dropped_on_the_page_rests_on_the_seed_row() {
        // The seed's own convention, pinned by a fall rather than by a standing frame.
        // `carry_row` is `(feet_y - 8) / 8` and `rest_feet_at_row` is its inverse, and the
        // pair is only the same fact if a body let go eight pixels above row 25 comes to rest
        // with its top at 176 — the recorded handover Y of 1-1 and 4-3 — and says a cell
        // caught it. A search that seeded a row off by one would run in a world nobody
        // stands in, and would report the difference as a physics law.
        let mut sk = seeded(floor_with_hole(i16::MAX, i16::MAX));
        sk.y = 168;
        sk.prev_y = 168;
        sk.take_off_y = 168;
        sk.grounded = false;
        // Twenty frames and not eight, since SMB-246. A body released from rest carries the
        // boot `$28` and no residue, so the first whole pixel arrives on frame five and eight
        // pixels of fall take eleven frames to spend. What this test pins is the REST pixel
        // and the row convention, not the timing, so the budget is stated as a budget: if it
        // ever runs out, the fall stopped rather than slowed.
        for _ in 0..20 {
            sk.step(Press::REST);
        }
        assert!(
            sk.grounded,
            "a body dropped above row {FEET_ROW} was not caught inside 20 frames"
        );
        assert_eq!(
            (sk.y, sk.last_support),
            (176, Support::Solid),
            "the rest pixel and the answer must agree, or the seed row is a guess"
        );
    }

    /// The tie-break, on the plainest ground there is.
    ///
    /// A goal reachable by running east must come back as a route that runs east. Without
    /// the cost term this returned a route that pressed A four times on the way to a pixel it
    /// could have walked to, which was not wrong about the model and was useless as a plan:
    /// the cartridge is edge-triggered on A, so four presses the model spent for nothing are
    /// four chances for the two machines to part about something other than the route.
    #[test]
    fn a_goal_that_can_be_walked_to_is_not_walked_to_by_hopping() {
        let ground = floor_with_hole(i16::MAX, i16::MAX);
        let route = search(&seeded(ground), &Spec::new(200));
        assert!(route.found, "flat ground to x 200: {}", route.summary());
        assert_eq!(
            route.a_presses,
            0,
            "a route to a goal it could walk to spent A anyway: {}",
            route.summary()
        );
        assert_eq!(route.a_held_frames, 0);
    }

    #[test]
    fn a_short_search_returns_the_progress_it_can_make() {
        let seed = seeded(floor_with_hole(i16::MAX, i16::MAX));
        let mut spec = Spec::new(200);
        spec.horizon = 8;

        let mut running = seed.clone();
        for _ in 0..spec.horizon {
            running.step(Press::RUN_EAST);
        }
        assert!(running.x > seed.x && running.x < spec.goal_x);

        let legacy = search(&seed, &spec);
        assert!(
            legacy.tape.is_empty(),
            "the control must reproduce the false stop"
        );
        spec.farthest_partial = true;
        let route = search(&seed, &spec);
        assert!(!route.found);
        assert!(
            route.end_x >= running.x,
            "an unfinished search discarded a legal run to x {}: {}",
            running.x,
            route.summary()
        );
        assert_eq!(route.a_presses, 0, "flat-ground progress needs no jump");
        assert_eq!(
            route.expanded, legacy.expanded,
            "selection must not alter the beam"
        );
    }

    #[test]
    fn a_hole_that_must_be_jumped_is_jumped() {
        // Columns 40 to 45 are air: 48 px of nothing, starting 280 px east of the seed. A
        // body on foot reaches the edge and falls in, so the only route to 400 presses A.
        let ground = floor_with_hole(40, 46);
        let seed = seeded(ground);
        let route = search(&seed, &Spec::new(400));
        assert!(route.replayed_identical, "the route must replay to itself");
        assert!(
            route.found,
            "no route across a 48 px hole: {}",
            route.summary()
        );
        assert!(
            route.a_presses >= 1,
            "a route over a hole that never pressed A is a route that walked on air: {}",
            route.summary()
        );
        assert!(route.trace.end_grounded, "the route must end standing");
        assert!(route.trace.fell_at.is_none(), "the route must not fall out");
        assert!(
            route.end_x >= 400,
            "the route must reach the goal it was asked for: {}",
            route.summary()
        );
    }

    #[test]
    fn a_hole_too_wide_for_any_jump_is_reported_as_no_route() {
        // 400 px of air. The cheap world is not owed a route, and what it owes the reader
        // instead is the farthest it believed it could get: a search that answers "yes" to
        // an impossible goal is worse than one that says no.
        let ground = floor_with_hole(40, 90);
        let seed = seeded(ground);
        let mut spec = Spec::new(800);
        spec.horizon = 200;
        let route = search(&seed, &spec);
        assert!(
            !route.found,
            "a 400 px gap cannot be jumped: {}",
            route.summary()
        );
        // What a refusal has to come with is the farthest the cheap world believed it could
        // get, and the honesty of that number: a body carries on east while it falls, so
        // "reached 474" is a body inside the hole rather than across it, and the report says
        // so by carrying the fall through to the end of the tape it is holding.
        assert!(
            route.reached_x < spec.goal_x,
            "a route that reports reaching its goal has contradicted `found`",
        );
        assert!(
            route.dropped_dead > 0,
            "something must have died in the hole"
        );
        // The number that makes this a refusal instead of a shrug. With the float cut in
        // place, the farthest anything got was a little past the lip of a hole 400 px wide,
        // and every candidate that tried to answer the hole by staying up was cut for it.
        assert!(
            route.reached_x < 90 * 8,
            "the report says it got to {}, which is past the far side of the hole at {}",
            route.reached_x,
            90 * 8
        );
        // What the refusal actually looks like: the farthest anything got was a body
        // still climbing out of the lip of the hole when the horizon ran out, so the report
        // is honest in the one way that matters — it did not call him a route. `found` asks
        // for the ground under him, and a plan that is still in the air at the deadline is a
        // question, not an answer.
        assert!(
            !route.trace.end_grounded,
            "the best candidate claims to be standing at {} over a 400 px hole",
            route.end_x
        );
    }

    #[test]
    fn the_same_seed_gives_the_same_tape() {
        // The whole method rests on this: a divergence found later is a divergence between
        // two machines and not between two runs of the searcher. Nothing here may read a
        // clock, and the beam's ties are settled by a stable sort in a fixed alphabet order.
        let ground = floor_with_hole(40, 46);
        let first = search(&seeded(ground.clone()), &Spec::new(400));
        let second = search(&seeded(ground), &Spec::new(400));
        assert_eq!(first.tape, second.tape, "the search is not reproducible");
        assert_eq!(first.expanded, second.expanded);
    }

    /// A held `A` rises to the machine's own ceiling and comes back down -- SMB-144's
    /// measurement, and since SMB-151 the model's behaviour rather than its defect.
    ///
    /// Step one of this module is a search, and a search finds whatever the world allows.
    /// What the sketch used to allow on a held `A` was no descent at all: `hold_frames` was
    /// the only clock the arc had for when to come down, it grew while `A` was down, and so
    /// the apex was forever one frame away. A route searched in a world with no descent
    /// crosses a hole that has no far side, and the search finds such a route every time and
    /// never once suspects it, which is why this stayed a test instead of a paragraph.
    ///
    /// SMB-144 held `A` for 239 frames from a standstill in the emulator, and Mario rose 66
    /// px and came down. The reason is at `$B376`: gravity is state, and the hold stops
    /// mattering on the frame the whole-pixel part of the force reaches zero, whether or not
    /// the pad still says A (`$B376 ldy $9f / bpl`, ahead of both other arms). The sketch runs
    /// that adder now, so the 66 below is not a constant anywhere in it -- it is the height
    /// the sum happens to reach, which is the kind of number worth asserting.
    #[test]
    fn a_held_a_rises_to_the_machines_own_ceiling_and_comes_down() {
        let ground = floor_with_hole(i16::MAX, i16::MAX);
        let mut sk = seeded(ground);
        let hold = Press {
            down: false,
            jump: true,
            direction: 1,
            run: true,
        };
        let mut highest = sk.y;
        let mut came_down = false;
        for _ in 0..240 {
            sk.step(hold);
            highest = highest.min(sk.y);
            if sk.y > highest + 8 {
                came_down = true;
            }
            // Stop at the arrival. Since SMB-152 a held `A` cannot start a second flight at
            // all -- the take-off is an edge (`$B479`) -- but the assertion is about the first
            // flight's ceiling, and counting frames after he is standing again only invites a
            // reader to think the loop measured something about the pad. The pin this replaced
            // never needed the break: it hovered, and so it never arrived.
            if sk.grounded {
                break;
            }
        }
        let rise = 176 - highest;
        assert_eq!(
            rise, 66,
            "the model's own ceiling is {rise} px; SMB-144 measured 66 px in the emulator, and \
             no constant for 66 exists in the code under test"
        );
        assert!(came_down, "a held A comes down, as it did in the emulator");
        assert!(sk.grounded, "and stays down on the floor it left");
    }

    /// The mirror of the pin above: release the same press and the flight does end.
    #[test]
    fn the_same_flight_ends_when_a_is_released() {
        let ground = floor_with_hole(i16::MAX, i16::MAX);
        let mut sk = seeded(ground);
        let pressed = Press {
            down: false,
            jump: true,
            direction: 1,
            run: true,
        };
        let released = Press {
            down: false,
            jump: false,
            direction: 1,
            run: true,
        };
        for _ in 0..24 {
            sk.step(pressed);
        }
        for _ in 0..120 {
            sk.step(released);
        }
        assert!(
            sk.grounded,
            "a 24-frame hold must land, or the arc has no descent at all"
        );
        assert_eq!(sk.hold_frames, 0, "a landed flight holds nothing");
    }

    /// The second face of the same rule, and the one a search can put to work: a press in
    /// mid air buys nothing, here or in the machine.
    ///
    /// The sketch used to read `press.jump` on every frame of a flight and climb to whatever
    /// height the published table carried for the frame count of the hold, with no test of
    /// whether he left the ground on this press or forty frames ago: `hold_frames` counted
    /// the whole flight, so a fresh press raised the target again and the body climbed back
    /// up. The cartridge reads the press at `$B484 and $0d` against last frame's copy of the
    /// pad, `$001D` takes a jump only from `0`, and `$B37A` wants A down THIS frame and LAST
    /// frame to keep the lighter gravity. SMB-144's three arms closed that question
    /// experimentally and SMB-149 paid 266 px of searched route for the model's version of it.
    ///
    /// It stays a test because a beam search finds the pump on its own: the widest hole this
    /// module will ever report as crossable was a function of how many times it thought it
    /// could press `A`, and that is a fact about the model, not about the game.
    #[test]
    fn a_press_in_mid_air_buys_nothing_in_either_machine() {
        let ground = floor_with_hole(i16::MAX, i16::MAX);
        let held = Press {
            down: false,
            jump: true,
            direction: 1,
            run: true,
        };
        let coast = Press {
            down: false,
            jump: false,
            direction: 1,
            run: true,
        };
        let mut once = seeded(ground.clone());
        let mut pumped = seeded(ground);
        let mut high_once = once.y;
        let mut high_pumped = pumped.y;
        for frame in 0..140 {
            if frame < 6 {
                once.step(held);
                pumped.step(held);
            } else if frame == 14 {
                // One frame of A, eight frames into the fall, with nobody on the ground.
                once.step(coast);
                pumped.step(held);
            } else {
                once.step(coast);
                pumped.step(coast);
            }
            if !once.grounded {
                high_once = high_once.min(once.y);
            }
            if !pumped.grounded {
                high_pumped = high_pumped.min(pumped.y);
            }
        }
        assert!(once.grounded, "the single press must land on its own");
        assert!(
            pumped.grounded,
            "and so must the pumped one, or this pins the hover"
        );
        let rose_once = 176 - high_once;
        let rose_pumped = 176 - high_pumped;
        assert_eq!(
            rose_pumped,
            rose_once,
            "one frame of A, spent 14 frames after the ground let go, bought {} px here and \
             nothing at all in the machine: {} px against {} px",
            rose_pumped - rose_once,
            rose_once,
            rose_pumped
        );
    }

    #[test]
    fn pulsing_a_leaves_exactly_one_frame_per_press() {
        let held = [
            ControllerButtons::RIGHT | ControllerButtons::B | ControllerButtons::A,
            ControllerButtons::RIGHT | ControllerButtons::B | ControllerButtons::A,
            ControllerButtons::RIGHT | ControllerButtons::B | ControllerButtons::A,
            ControllerButtons::RIGHT | ControllerButtons::B,
            ControllerButtons::RIGHT | ControllerButtons::B,
            ControllerButtons::RIGHT | ControllerButtons::B | ControllerButtons::A,
            ControllerButtons::RIGHT | ControllerButtons::B | ControllerButtons::A,
        ];
        let (pulsed, removed) = pulse_a(&held);
        assert_eq!(
            removed, 3,
            "two frames of a three-frame press, one of a two-frame"
        );
        assert_eq!(
            press_counts(&pulsed),
            (2, 0),
            "a pulsed tape holds A for no frame past its onset"
        );
        for (before, after) in held.iter().zip(pulsed.iter()) {
            let bits = before.bits() & !ControllerButtons::A.bits();
            assert_eq!(
                after.bits() & !ControllerButtons::A.bits(),
                bits,
                "a bit other than A moved while pulsing"
            );
        }
    }

    #[test]
    fn a_tape_written_as_buttons_reads_back_as_the_same_presses() {
        // `buttons_of` and `trace`'s private inverse have to agree, or the tape handed to the
        // emulator is not the tape the cheap world searched over.
        let round_trip: Vec<Press> = vec![
            Press::JUMP_EAST,
            Press::RUN_EAST,
            Press::REST,
            Press {
                down: false,
                jump: true,
                direction: -1,
                run: false,
            },
        ];
        let tape: Vec<ControllerButtons> = round_trip.iter().copied().map(buttons_of).collect();
        let back: Vec<Press> = tape.iter().copied().map(buttons_to_press).collect();
        assert_eq!(round_trip, back);
    }

    /// The 16 px landing band, pinned at the two feet pixels this module's own rigs use.
    ///
    /// `$DD47` masks a landing's Y with `#$f0`, and SMB-140 counted `feet_y mod 16 == 0` on
    /// 40 124 of 40 124 ring-standing frames, so a standing frame off that band is a state
    /// the cartridge has never been observed in. The cheap world can produce one, because
    /// `rest_feet_at_row(r) = 8r + 8` is on the band only for ODD `r`: row 25 is feet 208
    /// (this module's seed row, the recorded handover Y of 1-1 and 4-3) and row 24 is feet
    /// 200, which is 8 px off true and is not a ledge any level can draw.
    #[test]
    fn the_landing_band_is_16_px_apart_and_the_seed_row_sits_on_it() {
        let sk = seeded(floor_with_hole(i16::MAX, i16::MAX));
        assert_eq!(sk.feet_y(), 208, "the seed stands on row 25's rest pixel");
        assert!(
            sk.on_landing_band(),
            "a seed the tests hand to the search must itself be legal, or every assertion \
             below is measuring an illegal world"
        );

        let mut off = sk.clone();
        off.y = 88;
        assert_eq!(
            off.feet_y(),
            120,
            "row 14's rest pixel, which is 8 px off true"
        );
        assert!(
            !off.on_landing_band(),
            "feet 120 is 8 mod 16, so no landing can leave him there: this is SMB-236's 88 px              wall top"
        );

        // The band's own spacing, so a reader can see the period rather than trust the word.
        let on_band: Vec<i16> = (0..40i16)
            .filter(|y| (y + 32).rem_euclid(16) == 0)
            .collect();
        assert_eq!(
            (on_band[1] - on_band[0], on_band.len()),
            (16, 3),
            "the band repeats every 16 px, and 16 px is two carrying rows -- which is              SMB-140's fact restated as a stride"
        );
    }

    /// A wall `rows` tall at columns 68 and 69 on the seed's own floor row, air everywhere
    /// else.
    ///
    /// The rig from `tests/wall_face_apex.rs` at the same column, width, run-up and goal, so
    /// the two files argue about the same wall. It answers `Air` off the wall rather than
    /// `Unknown` for the same reason that file does: a refusal has to mean the model said no,
    /// not that the map declined to answer.
    fn wall(rows: i16) -> impl Fn(i16, i16) -> Support + Clone {
        move |column: i16, row: i16| {
            if row >= FEET_ROW {
                return Support::Solid;
            }
            let in_wall = (68..70).contains(&column);
            if in_wall && row >= FEET_ROW - rows {
                Support::Solid
            } else {
                Support::Air
            }
        }
    }

    /// A plateau `rows` tall, 40 columns wide from column 68, on the seed's floor row.
    ///
    /// The goal goes ON the plateau, which is what makes this the rig that can referee the
    /// clause and the wall cannot: the only way to finish standing at the goal is to finish
    /// standing on the plateau's top row, so a found route is a route that was caught on that
    /// row, and the row's parity decides whether the catch was one the engine can build.
    /// A wall of the same height puts the goal past it, which asks a second question at once
    /// -- he has to come back down -- and a search that cannot get on top of it answers no for
    /// the wrong reason. See SMB-238 for how narrow that second question turned out to be.
    fn plateau(rows: i16) -> impl Fn(i16, i16) -> Support + Clone {
        move |column: i16, row: i16| {
            if row >= FEET_ROW {
                return Support::Solid;
            }
            if (68..108).contains(&column) && row >= FEET_ROW - rows {
                Support::Solid
            } else {
                Support::Air
            }
        }
    }

    /// SMB-236's route as a tape rather than as a story: east and `B` from frame 1, `A` down
    /// at `a_on` and never released, for `frames` frames.
    fn climb_script(a_on: u64, frames: u64) -> Vec<ControllerButtons> {
        (1..=frames)
            .map(|frame| {
                buttons_of(Press {
                    down: false,
                    jump: frame >= a_on,
                    direction: 1,
                    run: true,
                })
            })
            .collect()
    }

    /// SMB-236's 88 px climb, replayed, counted by the clause rather than by a rig.
    ///
    /// The rig recorded 10 frames standing at feet 120 after a landing lifted him 6 px onto
    /// row 14's rest pixel. This pins that the count agrees, and names the frame, so the
    /// number the gate reads is tied to the measurement the gate was written from.
    #[test]
    fn smb_236s_wall_climb_counts_ten_frames_off_the_band_from_the_frame_it_landed() {
        let mut seed = seeded(wall(11));
        seed.x = 340;
        let replay = trace(&seed, &climb_script(65, 260), 32);
        println!(
            "11 rows, east+B always, `A` down at f65 and held: end {} grounded {}, off-band \
             standing {} frames, first at index {}.",
            replay.end_x,
            replay.end_grounded,
            replay.off_band_frames,
            replay
                .first_off_band
                .map_or_else(|| "-".to_string(), |f| f.to_string()),
        );
        // The rig stopped the frame it passed X 600 (f136, X 624); a tape runs to its own
        // length and nothing east of the wall stops him, so the same buttons end further east.
        assert!(
            replay.end_grounded && replay.end_x > 600,
            "this has to stay the same climb the rig recorded: end {} grounded {}",
            replay.end_x,
            replay.end_grounded,
        );
        assert_eq!(
            replay.off_band_frames, 10,
            "the rig counted 10 frames standing at feet 120 on an even carrying row"
        );
        assert_eq!(
            replay.first_off_band,
            Some(98),
            "frames count from 0 here, so this is the rig's f99 -- the frame the landing \
             lifted him onto row 14"
        );
    }

    /// The clause SMB-236 paid for, on a height the search can actually reach.
    ///
    /// Same plateau, same seed, same goal; the only difference is one row of height, and that
    /// row's parity says whether the engine could have drawn it. 8 px puts the top on row 24,
    /// whose rest pixel is feet 200 -- 8 mod 16, a ledge no level can build. 16 px puts it on
    /// row 23 and feet 192, which is on the band. If the clause refuses both, it is refusing
    /// the jump and not the illegal height; if it refuses neither, it is not reading the band.
    #[test]
    fn a_route_standing_on_an_unbuildable_row_is_refused_and_the_row_next_to_it_is_not() {
        let mut off_band = seeded(plateau(1));
        off_band.x = 340;
        let illegal = search(&off_band, &Spec::new(600));
        println!(
            "8 px plateau (top row 24, rest feet 200, OFF the band), goal 600: found {} frames \
             {} end {} off-band {} first {}.",
            u8::from(illegal.found),
            illegal.frames,
            illegal.end_x,
            illegal.trace.off_band_frames,
            illegal
                .trace
                .first_off_band
                .map_or_else(|| "-".to_string(), |f| f.to_string()),
        );
        // Two halves of one claim, and the second is what stops the first from being about
        // the beam: the search got a body east of the goal, and it got there by standing on
        // the row the clause reads. Where it ended (airborne, off the east edge of a plateau
        // it was never allowed to finish on) belongs to the best-candidate bookkeeping and
        // says nothing either way about the band.
        assert!(
            illegal.reached_x >= 600,
            "the beam has to have passed the goal, so the refusal below is the band and not \
             the search running out: reached {} after {} frames",
            illegal.reached_x,
            illegal.frames,
        );
        assert!(
            illegal.trace.off_band_frames > 0,
            "and the way it got there has to be the plateau's own top row, which is the state \
             the clause reads: {} off-band frames, first at {:?}",
            illegal.trace.off_band_frames,
            illegal.trace.first_off_band,
        );
        assert!(
            !illegal.found,
            "the only way to stand at X 600 here is to stand on feet 200, which SMB-140's \
             census says the machine has never been seen to do, and the search spent all {} \
             frames looking for another way: found {} at end {}",
            illegal.spec.horizon,
            u8::from(illegal.found),
            illegal.end_x,
        );

        let mut on_band = seeded(plateau(2));
        on_band.x = 340;
        let legal = search(&on_band, &Spec::new(600));
        println!(
            "16 px plateau (top row 23, rest feet 192, on the band), goal 600: found {} frames \
             {} end {} off-band {}.",
            u8::from(legal.found),
            legal.frames,
            legal.end_x,
            legal.trace.off_band_frames,
        );
        assert!(
            legal.found && legal.trace.off_band_frames == 0,
            "the same buttons over one more row end on the band, so the clause costs the \
             unbuildable height and nothing else: found {} with {} off-band frames",
            u8::from(legal.found),
            legal.trace.off_band_frames,
        );
    }

    /// SMB-385's escape, as an instrument invariant rather than a law.
    ///
    /// Two things have to hold of the Y reading and neither is about which depth rule ran: the
    /// tape fixes the Y range, so the same tape under the other law reports the same numbers; and
    /// a route that reaches its goal by descending to the floor reports no low stand at all, so
    /// the counter is not simply firing on every leg.
    #[test]
    fn the_y_range_is_read_off_the_tape_and_not_off_the_law() {
        let mut seed = seeded(floor_with_hole(i16::MAX, i16::MAX));
        seed.y = 112;
        seed.prev_y = 112;
        seed.take_off_y = 112;
        seed.grounded = false;

        let mut ask = Spec::new(140);
        ask.fall_law = FallLaw::Map;
        let freed = search(&seed, &ask);
        assert!(
            freed.found,
            "the fixture is the map law's freed case: {}",
            freed.summary()
        );

        let under_seed = trace_with(&seed, &freed.tape, 32, FallLaw::Seed);
        let under_map = trace_with(&seed, &freed.tape, 32, FallLaw::Map);
        assert_eq!(
            (under_seed.min_y, under_seed.max_y),
            (under_map.min_y, under_map.max_y),
            "the tape decides the Y range, not the law that priced the fall"
        );
        assert_eq!(
            (under_seed.low_ground_frames, under_seed.first_low_ground),
            (under_map.low_ground_frames, under_map.first_low_ground),
            "and it decides the low stands the same way under both"
        );
        assert!(
            under_map.min_y <= 112 && under_map.max_y >= 176,
            "this route goes down from 112 to the floor, so the range has to cover both: min {} \
             max {}",
            under_map.min_y,
            under_map.max_y
        );
        assert_eq!(
            under_map.low_ground_frames, 0,
            "a leg that lands on the floor is not a leg standing on the roof, and the counter has \
             to be able to say that"
        );
    }

    /// FALL-LAW-01's FL-0: the plainest pair of cases the two anchors can be given.
    ///
    /// A body let go 64 px above the floor is the case the seed anchor cannot answer at all.
    /// 32 px below *himself* is Y 144 and the floor is at 176, so every candidate dies on the
    /// way down and the search refuses a descent the cartridge performs constantly — which is
    /// why a third of the retirement census reads as "the map killed him" and is arithmetic
    /// about where the seed happened to be (SMB-373, SMB-378).
    #[test]
    fn a_high_seed_is_refused_by_the_seed_anchor_and_freed_by_the_field_anchor() {
        let mut seed = seeded(floor_with_hole(i16::MAX, i16::MAX));
        seed.y = 112;
        seed.prev_y = 112;
        seed.take_off_y = 112;
        seed.grounded = false;

        let mut ask = Spec::new(140);
        ask.fall_law = FallLaw::Seed;
        let from_the_seed = search(&seed, &ask);
        assert!(
            !from_the_seed.found,
            "the published rule reads a 64 px descent as death: {}",
            from_the_seed.summary()
        );
        assert!(
            from_the_seed.dropped_dead > 0,
            "and it reports that descent through the one counter it shares with harm: {}",
            from_the_seed.refusals()
        );
        assert_eq!(
            from_the_seed.dropped_below, 0,
            "the seed law has no second counter"
        );

        ask.fall_law = FallLaw::Map;
        let from_the_field = search(&seed, &ask);
        assert!(
            from_the_field.found,
            "same buttons, same floor, same goal, and the only thing that moved is where the \
             depth rule puts its zero: {} | {}",
            from_the_field.summary(),
            from_the_field.refusals()
        );
        assert_eq!(
            from_the_field.trace.end_y, 176,
            "he has to arrive on the row, not merely somewhere lower"
        );
        assert_eq!(
            from_the_field.trace.end_support,
            Some(Support::Solid),
            "a map-law win names the ground it won on"
        );
        assert_eq!(
            from_the_field.dropped_below, 0,
            "a descent that ends on the floor is not a body below the field"
        );
    }

    /// The same sink, counted as two different things by the two anchors.
    #[test]
    fn a_body_that_leaves_the_field_is_below_under_one_law_and_dead_under_the_other() {
        // A 400 px hole — columns 40 to 89, px 320 to 719 — with the seed put at its west lip,
        // because the first run of this test seeded it at x 40 where nobody arrives inside 120
        // frames and `dead 0` was simply true. Nothing crosses a 400 px hole either way; what
        // the test is about is the WORD each law refuses with.
        let mut seed = seeded(floor_with_hole(40, 90));
        seed.x = 288;
        let mut ask = Spec::new(800);
        ask.horizon = 120;

        ask.fall_law = FallLaw::Seed;
        let from_the_seed = search(&seed, &ask);
        assert!(
            !from_the_seed.found,
            "400 px of hole has no route in it: {}",
            from_the_seed.summary()
        );
        assert!(
            from_the_seed.dropped_dead > 0,
            "the published law spends its harm counter on a depth rule: {}",
            from_the_seed.refusals()
        );

        ask.fall_law = FallLaw::Map;
        let from_the_field = search(&seed, &ask);
        assert!(!from_the_field.found, "and the map law still refuses it");
        assert!(
            from_the_field.dropped_below > 0,
            "the map law must say the body left the field: {}",
            from_the_field.refusals()
        );
        assert_eq!(
            from_the_field.dropped_dead,
            0,
            "and must not call that harm: this ground has no bodies in it, so {}",
            from_the_field.refusals()
        );
    }

    /// PRINTS-01 C3 (i): under the seed anchor a SINK is `deep`, and the harm half stays empty.
    ///
    /// The specimen is the 64 px drop of the FL-0 test above it: the seed law has always spent
    /// its one counter on that descent, and the claim being tested is not that it drops
    /// candidates -- `a_high_seed_...` already proves that -- but that the new field names the
    /// half it belongs to. `harm` has one producer, a body in the kill box, and this world has
    /// no bodies in it at all, so a non-zero harm here would mean the split was wired to the
    /// wrong arm.
    #[test]
    fn a_sink_is_counted_deep_and_cannot_be_counted_harm() {
        let mut seed = seeded(floor_with_hole(i16::MAX, i16::MAX));
        seed.y = 112;
        seed.prev_y = 112;
        seed.take_off_y = 112;
        seed.grounded = false;

        let mut ask = Spec::new(140);
        ask.fall_law = FallLaw::Seed;
        let route = search(&seed, &ask);

        assert!(
            route.dropped_dead > 0,
            "the fixture must still sink: {}",
            route.refusals()
        );
        assert_eq!(
            route.dropped_harm,
            0,
            "nothing in this world can produce Contact::Harm, so the harm half has to be able to say zero: {}",
            route.refusals_split()
        );
        assert_eq!(
            route.dropped_deep,
            route.dropped_dead,
            "and every refusal is the anchor's depth rule: {}",
            route.refusals_split()
        );
        let tail = route.refusals_split();
        assert!(tail.contains("deep"), "the split has to NAME it: {tail}");
        assert!(
            !tail.contains("harm"),
            "and not name what did not happen: {tail}"
        );
    }

    /// PRINTS-01 C3 (ii): the map law's `deep` is 0 **by construction**, with `below` non-zero
    /// beside it, and `harm` still equals the whole of `dead`.
    ///
    /// The sentence in `dropped_deep`'s own doc comment is the thing under test. A reader of
    /// `deep 0` under the map law must not conclude nobody sank; this ground has a 400 px hole in
    /// it, so the same search says `below` while it says no `deep`.
    #[test]
    fn the_map_law_reports_no_deep_because_depth_is_elsewhere() {
        let mut seed = seeded(floor_with_hole(40, 90));
        seed.x = 288;
        let mut ask = Spec::new(800);
        ask.horizon = 120;
        ask.fall_law = FallLaw::Map;
        let route = search(&seed, &ask);

        assert!(
            route.dropped_below > 0,
            "the hole must still be reported: {}",
            route.refusals()
        );
        assert_eq!(
            route.dropped_deep,
            0,
            "`deep 0` here is the LAW of the map arm, not a measurement of the level: {}",
            route.refusals_split()
        );
        assert_eq!(
            route.dropped_harm,
            route.dropped_dead,
            "and under this law every remaining `dead` really is a contact: {}",
            route.refusals_split()
        );
        assert!(
            !route.refusals_split().contains("deep"),
            "so the tail must not offer it"
        );
    }

    /// PRINTS-01 C3 (iii): the two identities, on a real search, both ways round, at two beam
    /// widths -- including one narrow enough that the beam-full arm is actually asked.
    ///
    /// `--beam 4` is not a typo and is the point: at the published 192 no search small enough to
    /// run in a test fills the beam, so a test of `beam` at 192 would pass on an arm that never
    /// ran (SMB-476's class, in my own instrument). The last assert names the specimen rather
    /// than trusting the loop to have produced one.
    #[test]
    fn room_and_dead_are_the_sums_of_their_halves() {
        let mut saw_beam_full = false;
        for law in [FallLaw::Seed, FallLaw::Map] {
            for beam in [192usize, 4] {
                let mut seed = seeded(floor_with_hole(40, 90));
                seed.x = 288;
                let mut ask = Spec::new(800);
                ask.horizon = 40;
                ask.beam = beam;
                ask.fall_law = law;
                let route = search(&seed, &ask);
                assert_eq!(
                    route.dropped_dup_key + route.dropped_beam_full,
                    route.dropped_room,
                    "{law:?} beam {beam}: room {} is not the sum of its halves ({})",
                    route.dropped_room,
                    route.refusals_split(),
                );
                assert_eq!(
                    route.dropped_harm + route.dropped_deep,
                    route.dropped_dead,
                    "{law:?} beam {beam}: dead {} is not the sum of its halves ({})",
                    route.dropped_dead,
                    route.refusals_split(),
                );
                assert!(
                    !route.refusals_split().contains("MISMATCH"),
                    "{law:?} beam {beam}: the guard fired, which is a bug in this file: {}",
                    route.refusals_split(),
                );
                saw_beam_full |= route.dropped_beam_full > 0;
            }
        }
        assert!(
            saw_beam_full,
            "no search at `beam 4` filled its beam, so the `beam` term was never exercised and these tests would certify a field nobody writes",
        );
    }

    /// PRINTS-01 C3 (iv), and the marker rule: `refus none` is a tail that means four zeroes,
    /// which is a different claim from a flag that was off.
    ///
    /// A `horizon` of zero is the smallest Route there is -- the frame loop never runs, so all
    /// six counters are zero by definition and no fixture has to be arranged to make that true.
    #[test]
    fn a_search_that_refused_nothing_prints_the_marker_and_not_an_empty_tail() {
        let seed = seeded(floor_with_hole(i16::MAX, i16::MAX));
        let mut ask = Spec::new(140);
        ask.horizon = 0;
        let route = search(&seed, &ask);
        assert_eq!(route.expanded, 0, "the fixture: nothing was asked");
        assert_eq!(route.dropped_room, 0);
        assert_eq!(route.dropped_dead, 0);
        assert_eq!(route.refusals_split(), "refus none");
    }

    /// FL-2, and why it declines a win rather than dropping a candidate.
    #[test]
    fn the_map_law_declines_a_win_standing_on_ground_the_picture_never_answered() {
        let unseen = |_column: i16, _row: i16| Support::Unknown;
        let seed = seeded(unseen);

        let mut ask = Spec::new(100);
        ask.horizon = 60;
        ask.fall_law = FallLaw::Seed;
        let from_the_seed = search(&seed, &ask);
        assert!(
            from_the_seed.found,
            "the published behaviour is the generous half of the asymmetry: a standing body is \
             held by whatever has not said no. {}",
            from_the_seed.summary()
        );
        assert_eq!(from_the_seed.declined_unconfirmed_stand, 0);

        ask.fall_law = FallLaw::Map;
        let from_the_field = search(&seed, &ask);
        assert!(
            !from_the_field.found,
            "the same walk, and the last frame is a cell nobody drew: {}",
            from_the_field.summary()
        );
        assert!(
            from_the_field.declined_unconfirmed_stand > 0,
            "the refusal has to be countable or the line reads as an empty search: {}",
            from_the_field.refusals()
        );
        // Not "the same end X", which the first run of this test asserted and the tree refused.
        // A win the published law ACCEPTS breaks the frame loop; a win this law declines goes
        // back in the beam and the loop runs on to the horizon — the same treatment the off-band
        // clause gives, for the same reason. So the two arms span different numbers of frames by
        // design, and what they have to agree on is that the map law walked at least as far and
        // then refused to swear to the floor it was standing on.
        assert!(
            from_the_field.end_x >= from_the_seed.end_x,
            "the map arm must not plan a shorter walk than the published one: seed arm ended at \
             {}, map arm at {}",
            from_the_seed.end_x,
            from_the_field.end_x
        );
        assert!(
            from_the_field.frames > from_the_seed.frames,
            "and it must have kept looking after the frame the published law stopped on: {} \
             frame(s) against {}",
            from_the_field.frames,
            from_the_seed.frames
        );
    }

    /// The control the three above need: where the seed is on the ground, the anchors search
    /// the same world and return the same route.
    ///
    /// Deliberately flat ground, with nothing to fall into. Over a hole the two laws are
    /// allowed to spend different numbers in `dropped_dead` versus `dropped_below` — that is
    /// the whole change — and a test that demanded equal counters there would be asserting the
    /// defect back again.
    #[test]
    fn the_two_anchors_agree_where_there_is_nothing_to_fall_into() {
        let seed = seeded(floor_with_hole(i16::MAX, i16::MAX));
        let from_the_seed = search(&seed, &Spec::new(200));
        let from_the_field = search(
            &seed,
            &Spec {
                fall_law: FallLaw::Map,
                ..Spec::new(200)
            },
        );
        assert!(
            from_the_seed.found && from_the_field.found,
            "both must still route a walk"
        );
        assert_eq!(from_the_seed.frames, from_the_field.frames);
        assert_eq!(from_the_seed.end_x, from_the_field.end_x);
        assert_eq!(
            from_the_seed.expanded, from_the_field.expanded,
            "nothing here reaches either depth rule, so even the work has to match"
        );
        assert_eq!(from_the_field.dropped_below, 0);
        assert_eq!(from_the_field.declined_unconfirmed_stand, 0);
    }

    /// The default law must not start making the claims the new one was written to make.
    #[test]
    fn the_seed_anchor_prints_none_of_the_map_laws_fields() {
        let ask = Spec::new(200);
        assert_eq!(
            ask.fall_law,
            FallLaw::Seed,
            "the default is the published rule, so an omitted flag is the control"
        );
        let route = search(&seeded(floor_with_hole(i16::MAX, i16::MAX)), &ask);
        assert!(
            route.found,
            "a walk to x 200 still routes: {}",
            route.summary()
        );
        assert_eq!(route.dropped_below, 0);
        assert_eq!(route.declined_unconfirmed_stand, 0);
        assert_eq!(route.trace.below_at, None);
        assert_eq!(
            route.trace.end_support, None,
            "the seed law never asked what held him at the end; the trace must not invent one"
        );
        assert_eq!(route.trace.end_riding, None);
        assert!(
            !route.refusals().contains("below") && !route.refusals().contains("declined"),
            "a footer for the published law keeps its published words: {}",
            route.refusals()
        );
    }

    // ---------------------------------------------------------------------------------------
    // PLAN-END-SHADOW-01 -- `--plan-end shadow`: price the choice plan-END would make, and
    // make no press. Three claims are tested here and nowhere else: the shadow moves no clause
    // of the search it observes; it ASKS the ground instead of reporting a flag; and the rival
    // is a running best kept during the search, not a read of a beam that is drained by then.
    // ---------------------------------------------------------------------------------------
    /// One ending, for the tests that exercise the tracker without running a search.
    fn ending_at(end_x: u16, support: Support, riding: bool, frame: u64) -> ShadowEnding {
        ShadowEnding {
            end_x,
            end_y: 176,
            end_grounded: true,
            support,
            riding,
            frame,
        }
    }

    /// One filed candidate with the given tape, ranked as if it had walked straight there.
    fn filed(ending: ShadowEnding, tape: &[ControllerButtons]) -> Tracked {
        Tracked {
            ending,
            reached: ending.end_x,
            cost: 0,
            tape: tape.to_vec(),
        }
    }

    /// Flag-off is not a law with a name: nothing is asked, so nothing can be printed.
    #[test]
    fn flag_off_leaves_the_shadow_unbuilt() {
        let route = search(&seeded(floor_with_hole(40, 46)), &Spec::new(400));
        assert!(
            route.found,
            "the fixture must still route: {}",
            route.summary()
        );
        assert!(
            route.plan_end_shadow.is_none(),
            "the published `Spec` must build no shadow at all -- a field that exists but is \
             empty is how an instrument starts costing a run nobody asked it to pay for"
        );
        assert!(
            !Spec::new(400).plan_end_shadow,
            "and the default is off, not unset"
        );
    }

    /// The search-identical half of falsifier F-3, and the strongest thing this flag has to
    /// satisfy: an observation that moves a counter has stopped observing.
    ///
    /// Run under BOTH laws, because they take different arms through the goal test. The map law
    /// is the one that matters most: it already calls `stands_on()` on every expansion, so a
    /// shadow that reordered or memoised those calls would show up here as a moved `below` or
    /// `declined-stand` rather than as a philosophical worry.
    #[test]
    fn the_shadow_moves_no_clause_of_the_search() {
        for law in [FallLaw::Seed, FallLaw::Map] {
            let ground = floor_with_hole(40, 46);
            let mut off = Spec::new(400);
            off.fall_law = law;
            off.horizon = 120;
            let mut on = off;
            on.plan_end_shadow = true;
            let quiet = search(&seeded(ground.clone()), &off);
            let watched = search(&seeded(ground), &on);
            let named = format!("{law:?}");
            assert_eq!(quiet.found, watched.found, "{named}: the verdict moved");
            assert_eq!(quiet.tape, watched.tape, "{named}: the tape moved");
            assert_eq!(quiet.end_x, watched.end_x, "{named}: the end moved");
            // The four counters acceptance part 1 names, plus their halves.
            assert_eq!(
                quiet.expanded, watched.expanded,
                "{named}: nodes moved ({} against {})",
                quiet.expanded, watched.expanded
            );
            assert_eq!(quiet.dropped_room, watched.dropped_room, "{named}: room");
            assert_eq!(quiet.dropped_dead, watched.dropped_dead, "{named}: dead");
            assert_eq!(quiet.dropped_float, watched.dropped_float, "{named}: float");
            assert_eq!(quiet.dropped_harm, watched.dropped_harm, "{named}: harm");
            assert_eq!(quiet.dropped_deep, watched.dropped_deep, "{named}: deep");
            assert_eq!(
                quiet.dropped_dup_key, watched.dropped_dup_key,
                "{named}: dup"
            );
            assert_eq!(
                quiet.dropped_beam_full, watched.dropped_beam_full,
                "{named}: beam"
            );
            assert_eq!(quiet.dropped_below, watched.dropped_below, "{named}: below");
            assert_eq!(
                quiet.declined_unconfirmed_stand, watched.declined_unconfirmed_stand,
                "{named}: declined-stand"
            );
            assert_eq!(
                quiet.summary(),
                watched.summary(),
                "{named}: the published line changed shape"
            );
        }
    }

    /// The shadow asks, and the winner's own ending is the first answer.
    ///
    /// The ground under the winner is `Solid` here because the fixture draws a real floor, and
    /// the point is not the word -- it is that a word exists at all. Under the shipped law
    /// [`Trace::end_support`] is `None` on the same route, which is the asymmetry this
    /// instrument was written to close (facts 2512).
    #[test]
    fn the_shadow_asks_the_winner_and_names_the_frame_that_won() {
        let mut ask = Spec::new(400);
        ask.plan_end_shadow = true;
        let route = search(&seeded(floor_with_hole(40, 46)), &ask);
        let shadow = route
            .plan_end_shadow
            .clone()
            .expect("a returned plan earns a row");
        assert_eq!(
            route.trace.end_support, None,
            "the law asked nothing on its own"
        );
        assert_eq!(shadow.wiring, ShadowWiring::Returned);
        assert_eq!(shadow.law, FallLaw::Seed);
        assert_eq!(shadow.ask, 400);
        let chose = shadow.chose.expect("wiring A names the plan it played");
        assert!(chose.end_grounded, "a win stands, or it is not a win");
        assert_eq!(
            chose.support,
            Support::Solid,
            "the shadow's own probe on a drawn floor must answer Solid; `unknown` here would \
             mean it asked the wrong body"
        );
        assert!(!chose.riding, "nothing in this fixture carries him");
        let win = shadow
            .win_frame
            .expect("the frame that set `found` is known");
        assert!(
            shadow.winframe_class >= 1,
            "the winner is itself a goal-test candidate, so its own frame cannot score zero: \
             class {} (that shape is F-1a and it is a finding, not a default)",
            shadow.winframe_class
        );
        assert!(
            shadow.winframe_confirmed >= 1,
            "and at least the winner computes confirmed"
        );
        assert_eq!(
            shadow.verdict(),
            ShadowVerdict::PreferChosen,
            "a confirmed chosen ending leaves nothing to prefer"
        );
        // The pool fills on this fixture (see [`RIVAL_POOL`]), and filling it is not a defect --
        // the frame that finds expands all of its children, so dozens stand past the ask. What has
        // to hold is that eviction only happens when the pool genuinely overflowed, and that a
        // rival never falls short of the plan it is being compared with.
        assert!(
            shadow.pool_dropped == 0 || shadow.confirmed_total as usize > RIVAL_POOL,
            "{} confirmed candidate(s) and {} dropped: something left a pool that was not full, \
             which is a bug in `note` and not a fact about the frame",
            shadow.confirmed_total,
            shadow.pool_dropped
        );
        assert!(
            shadow.rival.is_none_or(|r| r.end_x >= chose.end_x),
            "a rival that reaches less far than the chosen plan is not a rival"
        );
        assert!(
            shadow.probes >= 4,
            "two probes for the filed winner and two for the winner itself: {}",
            shadow.probes
        );
        // Measured, not assumed: this fixture wins on frame 166, which is deep in the horizon
        // and nowhere near the "handful of frames" this assert first demanded. What the frame
        // owes the reader is only that it sits inside the budget the spec asked for -- a win
        // frame past the horizon would mean the tracker labels frames it never ran.
        assert!(
            win < ask.horizon,
            "the fixture finds inside its horizon: frame {win} of {}",
            ask.horizon
        );
    }

    /// The ADDENDUM's price, measured rather than assumed: the tracker is gated on the goal
    /// test's cheap precondition, so the probes a decision pays are a handful and the expansions
    /// it pays are thousands. A ratio here near 1:1 would mean a per-expansion tracker, which is
    /// the budget the design refused.
    #[test]
    fn probes_are_paid_per_goal_test_candidate_and_not_per_expansion() {
        let mut ask = Spec::new(400);
        ask.plan_end_shadow = true;
        let route = search(&seeded(floor_with_hole(40, 46)), &ask);
        let shadow = route.plan_end_shadow.clone().expect("fixture");
        assert!(
            route.expanded > shadow.probes.saturating_mul(10),
            "{} probe(s) against {} expansion(s): the shadow is not gated on the goal test's \
             integer compare, and every number this flag prints is now also a cost claim",
            shadow.probes,
            route.expanded
        );
    }

    /// The line, as a line: the marker, the class, the geometry, and a verdict it ends on.
    #[test]
    fn the_row_carries_its_own_class_and_never_a_flag_for_a_byte() {
        let mut ask = Spec::new(400);
        ask.plan_end_shadow = true;
        let route = search(&seeded(floor_with_hole(40, 46)), &ask);
        let shadow = route.plan_end_shadow.clone().expect("fixture");
        let line = shadow.line(3, 41, 1607);
        assert!(
            line.starts_with("plan-end shadow | s  3 f  41 | wiring=A "),
            "{line}"
        );
        assert!(line.contains("law=seed"), "{line}");
        assert!(line.contains("ask=400 front=1607"), "{line}");
        assert!(line.contains("support=solid"), "{line}");
        assert!(line.contains("rival "), "{line}");
        assert!(
            line.ends_with("verdict=prefer-chosen"),
            "the verdict is the last thing on the row: {line}"
        );
        assert!(
            !line.contains("not-computed"),
            "F-2 is unreachable by construction in this build -- `support` is only ever written \
             by a probe -- so this assertion is about the code, and the report must not bank it \
             as a measurement: {line}"
        );
    }

    /// F-3's other half: the same binary and the same ask print the same row twice.
    #[test]
    fn two_runs_print_the_same_shadow_row() {
        let mut ask = Spec::new(400);
        ask.plan_end_shadow = true;
        let first = search(&seeded(floor_with_hole(40, 46)), &ask)
            .plan_end_shadow
            .expect("fixture");
        let second = search(&seeded(floor_with_hole(40, 46)), &ask)
            .plan_end_shadow
            .expect("fixture");
        assert_eq!(first.line(1, 1, 999), second.line(1, 1, 999));
        assert_eq!(first, second, "and not only in the words it prints");
    }

    /// The rival test PLAN-END-SHADOW-00's self-correction demands, run on the tracker rather
    /// than through a search -- deliberately, and it is the reason the test is worth its lines.
    /// Neither entry is in any beam: a build that went looking for the rival in the final beam
    /// finds an empty `Vec` there (the frame loop drains it before a `found` returns) and so
    /// returns `rival=none`, which fails THIS. A test written through `search` could not tell
    /// those two builds apart, and F-1 would fire as an implementation artefact.
    #[test]
    fn a_rival_from_an_earlier_frame_survives_the_drained_beam() {
        let early = filed(
            ending_at(300, Support::Solid, false, 7),
            &[ControllerButtons::A],
        );
        let later = filed(
            ending_at(280, Support::Solid, false, 30),
            &[ControllerButtons::NONE],
        );
        let tracker = ShadowTracker {
            confirmed: vec![early, later],
            confirmed_total: 2,
            class_total: 2,
            win_frame: Some(30),
            winframe_class: 1,
            winframe_confirmed: 1,
            ..Default::default()
        };
        let chose = ending_at(260, Support::Unknown, false, 30);
        let row = tracker
            .finish(
                FallLaw::Seed,
                250,
                true,
                260,
                Some(chose),
                &[ControllerButtons::NONE],
            )
            .expect("a returned plan earns a row");
        let rival = row
            .rival
            .expect("the earlier frame's confirmed candidate is still filed");
        assert_eq!(rival.end_x, 300, "and it is the one that reaches farthest");
        assert_eq!(
            row.rival_same_frame,
            Some(false),
            "filed on frame 7 against a win on frame 30: it never reached the choosing frame"
        );
        assert_eq!(
            row.verdict(),
            ShadowVerdict::PreferRival,
            "the chosen ending rests on `Unknown`, which is exactly what plan-END refuses to \
             prefer"
        );
        assert_eq!(row.delta_px(), Some(40));
        assert!(
            row.line(2, 30, 900).contains("earlier"),
            "and the row says so"
        );
    }

    /// Two distinct candidates always have distinct tapes, so tape equality is the exact way to
    /// keep a plan from being reported against itself. Without it every confirmed winner would
    /// "prefer" a rival that is the same candidate wearing a rival's column.
    #[test]
    fn the_chosen_plan_is_never_its_own_rival() {
        let tape = vec![ControllerButtons::RIGHT];
        let same = filed(ending_at(300, Support::Solid, false, 9), tape.as_slice());
        let tracker = ShadowTracker {
            confirmed: vec![same],
            confirmed_total: 1,
            class_total: 1,
            win_frame: Some(9),
            ..Default::default()
        };
        let row = tracker
            .finish(FallLaw::Seed, 250, true, 300, None, tape.as_slice())
            .expect("wiring A");
        assert_eq!(
            row.rival, None,
            "the only confirmed candidate IS the chosen plan"
        );
        assert_eq!(row.verdict(), ShadowVerdict::NoRival);
        assert!(row.line(4, 9, 900).contains("rival none"));
        assert!(
            row.line(4, 9, 900).contains("delta_px=none"),
            "no rival means no number, never a zero a reader has to distrust"
        );
    }

    /// R3, the third state: a `NOT found` whose route never reached its ask standing earns no row
    /// at all. Absence is not a zero, which is why the driver counts the populations.
    #[test]
    fn a_decision_that_never_crossed_its_ask_earns_no_row() {
        let row = ShadowTracker::default().finish(FallLaw::Seed, 250, false, 249, None, &[]);
        assert!(
            row.is_none(),
            "end_x 249 against an ask of 250 is not CROSSED"
        );
    }

    /// Wiring B's shape, including the one reading the design leaves open: with `chose=none`
    /// there is nothing to subtract, so `delta_px` is measured against `declined`. Spelled here
    /// so the row cannot quietly mean two different subtractions in two different files.
    #[test]
    fn a_crossed_decision_prints_declined_and_measures_the_rival_against_it() {
        let declined = filed(
            ending_at(300, Support::Air, false, 12),
            &[ControllerButtons::NONE],
        );
        let rival = filed(
            ending_at(310, Support::Solid, false, 14),
            &[ControllerButtons::A],
        );
        let tracker = ShadowTracker {
            confirmed: vec![rival],
            unconfirmed: Some(declined),
            confirmed_total: 1,
            class_total: 2,
            ..Default::default()
        };
        let row = tracker
            .finish(
                FallLaw::Seed,
                250,
                false,
                300,
                None,
                &[ControllerButtons::NONE],
            )
            .expect("the route crossed its ask, so the row is earned");
        assert_eq!(row.wiring, ShadowWiring::Crossed);
        assert_eq!(row.chose, None, "nothing was returned");
        assert_eq!(
            row.declined.map(|d| (d.end_x, d.support)),
            Some((300, Support::Air)),
            "the goal test's unconfirmed candidate is what wiring B names"
        );
        assert_eq!(row.win_frame, None, "no `found` ever fired");
        assert_eq!(row.delta_px(), Some(10), "310 against the DECLINED 300");
        assert_eq!(row.verdict(), ShadowVerdict::PreferRival);
        let line = row.line(5, 40, 900);
        assert!(line.contains("chose=none"), "{line}");
        assert!(line.contains("winframe=none"), "{line}");
        assert!(
            line.contains("declined end_x=300"),
            "and the declined candidate is printed with its own geometry: {line}"
        );
    }

    /// The one place a search writes `declined` for real: FL-2 declines a win standing on a cell
    /// the picture never answered, and the shadow is the first thing in the tree to say what
    /// that cell answered. Under the seed law the same walk prints `support=unknown` on its OWN
    /// row while the law's own field stays `None` -- which is the whole asymmetry, on two lines.
    #[test]
    fn the_shadow_prints_what_the_map_laws_decline_stood_on() {
        let unseen = |_column: i16, _row: i16| Support::Unknown;
        let mut ask = Spec::new(100);
        ask.horizon = 60;
        ask.plan_end_shadow = true;

        ask.fall_law = FallLaw::Seed;
        let from_the_seed = search(&seeded(unseen), &ask);
        let seed_row = from_the_seed
            .plan_end_shadow
            .clone()
            .expect("the published law returns a plan here");
        assert_eq!(seed_row.wiring, ShadowWiring::Returned);
        assert_eq!(
            seed_row.chose.map(|c| c.support),
            Some(Support::Unknown),
            "the shadow asked, and the honest answer under an unseen map is `unknown`"
        );
        assert_eq!(
            from_the_seed.trace.end_support, None,
            "and the shipped law still asked nothing, which is the gap this row exists to fill"
        );
        assert_eq!(seed_row.confirmed_total, 0, "nothing here is confirmed");
        assert_eq!(
            seed_row.verdict(),
            ShadowVerdict::NoRival,
            "so plan-END has nothing to prefer -- this is F-1b: the test fired and nothing it \
             accepted was confirmed"
        );

        ask.fall_law = FallLaw::Map;
        let from_the_field = search(&seeded(unseen), &ask);
        assert!(
            from_the_field.declined_unconfirmed_stand > 0,
            "the fixture: the map law declines stands, which is what wiring B feeds on ({} \
             decline(s))",
            from_the_field.declined_unconfirmed_stand
        );
        let field_row = from_the_field
            .plan_end_shadow
            .clone()
            .expect("a map arm that crossed its ask earns a row");
        assert_eq!(
            field_row.wiring,
            ShadowWiring::Crossed,
            "it returns nothing: every win it found was declined"
        );
        assert_eq!(
            field_row.declined.map(|d| d.support),
            Some(Support::Unknown),
            "the candidate FL-2 refused is the one the shadow now prints a footing for"
        );
        assert_eq!(field_row.chose, None);
        // The two claims the row must never be allowed to blur: `declined` under SEED means "the
        // shadow computed an unconfirmed ending", and under MAP it means "the shipped law
        // refused it". The word is the same; the clause behind it is not.
        assert_eq!(
            from_the_seed.declined_unconfirmed_stand, 0,
            "the seed arm declined nothing, so its row's `declined` column is a shadow reading \
             and must be reported as one"
        );
    }

    // ---- WEST-00: a sixth word, and the four things it must not quietly do ----

    /// The six-word array is the five published words plus one, in the published order.
    ///
    /// This test is the price of writing the five twice. `ALPHABET` keeps its `[Press; 5]` type
    /// because four test files and two examples iterate it, so the six-word arm is a separate
    /// literal, and a separate literal that drifts by one field would move every `--press west`
    /// number while looking like the same five. The order assertion is the half that matters most:
    /// `rank` leaves ties to the sort's stability, so a word inserted in the middle would re-order
    /// the published five's tie breaks, and the flag would then not be one word added -- it would
    /// be six words re-ordered.
    #[test]
    fn the_west_alphabet_is_the_published_five_plus_one() {
        assert_eq!(ALPHABET.len(), 5, "the published alphabet is five words");
        assert_eq!(ALPHABET_WEST.len(), 6);
        assert_eq!(
            &ALPHABET_WEST[..5],
            &ALPHABET[..],
            "a --press west leg must expand the published five, in the published order, and then              one more word -- anything else is a re-ordered alphabet"
        );
        assert_eq!(
            ALPHABET_WEST[5], PRESS_WEST,
            "the sixth word is the west word"
        );
        assert_eq!(
            PRESS_WEST,
            Press {
                down: false,
                jump: false,
                direction: -1,
                run: true,
            },
            "B + left: the mirror of RUN_EAST, so the run gear's 40 ceiling is reachable -- the              walk gear's is 24 and could not reach the grid's -32"
        );
        // The selector, because a caller reports ITS OWN alphabet through it.
        assert_eq!(alphabet(false), &ALPHABET[..]);
        assert_eq!(alphabet(true), &ALPHABET_WEST[..]);
        // Nothing west in the default five, which is what "no route means no eastward route" rests on.
        assert!(
            ALPHABET.iter().all(|p| p.direction >= 0),
            "flag OFF must contain no word that points the pad west"
        );
    }

    /// The state key a stopped frame reaches under WEST, against the key the same frame reaches
    /// under REST.
    ///
    /// WEST-00 P3, and the load-bearing one: the beam dedups on
    /// `(x, y, grounded, h_speed, v_speed)` and a pad byte is NOT in that key. The worry was that
    /// the first west frame buys nothing but a sub-pixel fraction and so arrives at REST's exact
    /// key, gets dropped as `dup-key`, and the word is then invisible at precisely the pixel it was
    /// asked for -- a pinned face, where `$DF4B` has zeroed the byte and "stopped" is the state the
    /// pilot is in. It does not: steering against the motion at a byte at or under `FLIP_BYTE` takes
    /// the Pivot branch, which ASSIGNS `want * WALK_WORD` instead of decrementing, and `byte_of` is
    /// an arithmetic shift, so 152 under a minus sign reads as a byte of -1. The face itself is
    /// irrelevant to that arithmetic, which is why this fixture has no wall in it.
    #[test]
    fn the_west_word_gives_a_stopped_frame_a_west_byte_rest_does_not() {
        use crate::sketch::Move;

        // Both states a pinned pilot can actually be in, because they reach the byte differently
        // and the leg's reader has to know which one it searched.
        for facing in [0i8, 1] {
            let solid = floor_with_hole(i16::MAX, i16::MAX);
            let key = |sk: &Sketch<_>| (sk.x, sk.y, sk.grounded, sk.h_speed, sk.v_speed);

            let mut rest = seeded(solid.clone());
            rest.sideways.facing = facing;
            assert_eq!(rest.h_speed, 0, "the fixture starts stopped");
            rest.step(Press::REST);

            let mut west = seeded(solid);
            west.sideways.facing = facing;
            west.step(PRESS_WEST);

            // MEASURED on this tree: a body with a facing takes the Pivot branch (assigned
            // `WALK_WORD`, byte -1); a body with NO facing is the ROM's cold frame and takes
            // `WALK_WORD << 1` = $0130 regardless of B (byte -2), which is the `rw-cold` witness
            // `sketch.rs` cites. Neither is REST's 0, which is the only thing the beam can see.
            let want: i8 = if facing == 0 { -2 } else { -1 };
            assert_eq!(
                west.h_speed, want,
                "frame one of the west word from facing {facing}"
            );
            assert_eq!(
                west.last_move,
                if facing == 0 { Move::Walk } else { Move::Pivot }
            );
            assert_eq!(rest.h_speed, 0, "REST keeps him stopped");
            // MEASURED, and it surprised me: he also MOVES. The residue law is Euclid's
            // (`Sketch::step_inner`, SMB-119's leg), so a byte of -1 with `sub_x` 0 spends
            // `-1.div_euclid(16) == -1` -- one whole pixel west on the frame the byte is born. So
            // the west child differs from REST's in TWO keys, not one, and the fear that it would
            // collapse onto REST's state is refuted twice over.
            assert_eq!(
                west.x,
                rest.x - 1,
                "one frame of the west word pays one pixel west"
            );
            assert_ne!(
                key(&west),
                key(&rest),
                "if these keys were equal the beam would drop the west child as a duplicate of                  REST and `--press west` would measure nothing at a pinned-and-stopped pixel"
            );
        }
    }

    /// What holding the west word buys, on the model's own ruler, and where it stops.
    ///
    /// The leader's HEADROOM-00 grid swept h_speed in {-8, -16, -24, -32} and reported which found a
    /// route. A word that cannot reach a magnitude cannot produce that state, so the ceiling is
    /// tested, not assumed, and so is the cost of the run-up: the frame counts are printed by the
    /// assertions themselves (each threshold is asserted at its measured frame, so a change in the
    /// sideways law fails here rather than silently lengthening a pilot's route).
    #[test]
    fn holding_the_west_word_reaches_every_velocity_the_grid_swept() {
        // The pinned specimen's own state: byte zero, facing east, on the ground.
        let mut sk = seeded(floor_with_hole(i16::MAX, i16::MAX));
        sk.sideways.facing = 1;
        let mut frames = Vec::new();
        for frame in 1..=120 {
            sk.step(PRESS_WEST);
            frames.push((frame, sk.h_speed));
        }
        let first = |want: i8| {
            frames
                .iter()
                .find(|(_, byte)| *byte == want)
                .map(|(frame, _)| *frame)
        };
        // MEASURED, frame by frame, on the tree as it stands: the pivot frame, then the run gear at
        // roughly one byte a frame, then the clamp. Pinned as exact frame numbers on purpose -- a
        // sideways-law change that slows the turn-around should fail here rather than quietly
        // lengthen every pilot's run-up, and the frame counts are what tell the leader how many of
        // the 240 frames a "west velocity" state costs to make.
        assert_eq!(
            first(-1),
            Some(1),
            "the pivot frame: -1 px-in-sixteenths, from nothing"
        );
        assert_eq!(first(-8), Some(9), "0.5 px/frame west");
        assert_eq!(
            first(-16),
            Some(18),
            "1 px/frame west -- HEADROOM-00's winner at W1L2"
        );
        assert_eq!(
            first(-24),
            Some(27),
            "1.5 px/frame: past the WALK ceiling, so only B reaches it"
        );
        assert_eq!(first(-32), Some(36), "2 px/frame west");
        assert_eq!(
            first(-40),
            Some(45),
            "the ceiling, and the frame it starts being clamped"
        );
        assert_eq!(
            frames.last().expect("120 frames were stepped").1,
            -crate::sketch::MAX_SPEED,
            "the ceiling is the RUN ceiling (40), never the walk ceiling (24): that is the whole              argument for adding B+left rather than left, since HEADROOM-00 swept as far as -32"
        );
    }

    /// A decision's `expanded` is its own word count times its parent frames -- so the flag is
    /// readable in the counters, and a six-word leg cannot be read with a five-word division.
    #[test]
    fn a_legs_expanded_count_is_a_multiple_of_its_own_alphabet() {
        // Flat ground with a hole and a goal past it: enough search to run several frames in both
        // arms, so this is not a one-frame tautology.
        let ask_goal = 260;
        let mut ask = Spec::new(ask_goal);
        ask.horizon = 40;
        let seed = seeded(floor_with_hole(20, 24));

        ask.press_west = false;
        let off = search(&seed, &ask);
        ask.press_west = true;
        let on = search(&seed, &ask);

        assert_eq!(
            off.expanded % 5,
            0,
            "a flag-off decision expands 5 words a parent"
        );
        assert_eq!(on.expanded % 6, 0, "a --press west decision expands 6");
        assert!(
            on.expanded >= off.expanded,
            "the same world, horizon and beam with one more word cannot expand FEWER children:              {} vs {}",
            on.expanded,
            off.expanded
        );
        // And the flag is not a print. Whether it CHANGES this fixture's answer is a measurement,
        // not a promise, so nothing here asserts a difference -- only that the word count moved,
        // which is what makes a `node(s)` number readable at all.
        println!(
            "WEST-00 fixture: off expanded {} found {} | on expanded {} found {}",
            off.expanded, off.found, on.expanded, on.found
        );
    }
}
