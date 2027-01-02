//! The collision ring's own terrain, as a world the cheap world can be asked about.
//!
//! [`Ledger`](smb_model::terrain::Ledger) holds the bytes the cartridge answered its
//! probes with, keyed by place in the level. [`Ground`] is the question the cheap world
//! asks a picture. This file is the wire between them, and it exists because of a
//! specific failure: SMB-217's first searched route got past the 1-1 goomba and then
//! walked through the pipe at px 448, because the only ground a planner had was a
//! nametable page and `blocks_side`'s default is `support == Solid` -- the feet-row set
//! borrowed for a sideways question. The pipe body is ring byte `$14`, feet-solid; the
//! load-bearing id set has never seen it, so the cell that stops him was `Unknown` to
//! the model, and `Unknown` does not refuse anybody sideways. The trait said so itself
//! at the time (`Ground::blocks_side`): "A caller that reads the ring should override
//! this with the byte it read."
//!
//! ## The ruler, and why it costs nothing
//!
//! The cheap world's cell is 8 px; the ring's is 16 px, in bands starting at screen py
//! `$20`. The two line up exactly -- no straddle, no half cell -- because the cheap
//! world's row `r` occupies screen pixels `[8r + $08, 8r + $10)` and a band is two of
//! those. So a column maps by halving ([`ring_column_for_column`]) and a row by
//! [`ring_row_for_row`], and both are tested against the ROM's own probe arithmetic
//! (`probe_row`, `pixel_column`) rather than against a diagram: rows `2k-1` and `2k` are
//! band `k - 2`, which is the same law SMB-140 measured from the other side when it
//! found that a carrying row in a real level is always odd.
//!
//! ## What a byte is worth
//!
//! A cell the camera showed is terrain: the level parser wrote that byte for that place.
//! A cell seen only off screen is a claim, and the two are not the same kind of evidence
//! -- so a claim of `$00` is read as [`Support::Unknown`], never as air. That is not
//! caution for its own sake. RING-LEDGER-01 scored 41 236 one-screen-ahead reads and
//! found the window correct to 352 px east of the camera and 2 667 times wrong past it,
//! and **every one of those wrong reads was `$00` where the truth was solid**. `$00` past
//! the authored front means "nobody has written this column yet", which is exactly what
//! [`Support::Unknown`] is for. A confirmed `$00` is still air, because there the parser
//! did write it.
//!
//! `ClauseFlags::claimed_air` lets a caller use recorded off-screen zeros as air too.
//! `LiveMap` bounds those records behind the parser head; this option changes their
//! support answer without turning an absent cell into air or changing its provenance.
//!
//! ## What this still cannot say
//!
//! * It answers the sideways question with [`feet_solid`], because that is the predicate
//!   with a measurement on it -- SMB-219 scored the ledger's side test at 18 true
//!   refusals, 0 false and 0 missed over 3 308 asked frames. Whether the ring's side test
//!   uses a *different* table for some ids is **WALL-BODIES-01**, still open.
//! * A lift is a wall in the enemy slots and is drawn as nothing, so it is in neither the
//!   page nor the picture. A lift's cells read as air here, exactly as they read as air
//!   in every instrument before this one.
//! * One page is one level and one scroll Y. [`Ledger::read_page`]'s header carries a
//!   label, which [`RingGround::label`] carries onward so a footer can print what it
//!   *claims* to be -- SMB-219's lesson being that a name is a claim and `$075F` is the
//!   answer.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use engine_nes::ControllerButtons;
use smb_model::frame::{TOP_CROP_PIXELS, feet_row_at};
use smb_model::ring::{FEET_X_OFFS, SIDE_BACK_X_OFF, SIDE_X_OFF, feet_solid};
use smb_model::terrain::{Ledger, Place, row_for_py};

use crate::sketch::{self, Ground, Press, SideLaw, SideProbe, Sketch, Support};

/// The side probe's own Y offset at `$E3CC`, which is 8 px above his feet.
///
/// The reason a wall one tile taller than his feet stops him and one that is not does
/// not: the sideways question is not asked at the floor.
pub const SIDE_Y_OFF: u16 = 0x18;

/// The ring row that answers the cheap world's grid `row`.
///
/// The cheap world's row is 8 px tall and starts one [`TOP_CROP_PIXELS`] below the top of
/// the field; a ring row is the 16 px band that starts at screen py `$20`. Taking the
/// row's own top pixel and asking [`row_for_py`] is the whole law, and it is exact
/// because both rulers are 8 px aligned: rows `2k-1` and `2k` share band `k - 2`. Below
/// the field, or above it, is `None` -- which callers must read as "nothing can be said",
/// never as air.
pub fn ring_row_for_row(row: i16) -> Option<usize> {
    let top = i32::from(row)
        .saturating_mul(8)
        .saturating_add(i32::from(TOP_CROP_PIXELS));
    row_for_py(usize::try_from(top).ok()?)
}

/// The level's 16 px column that answers the cheap world's grid `column`.
///
/// Both column laws are floor divisions of the same probe pixel -- the cheap world's is
/// `pixel / 8`, the ring's is `pixel / 16` -- and a floor division composes, so halving a
/// grid column cannot land anywhere the probe would not. The test below checks that
/// against [`smb_model::ring::pixel_column`] for every pixel a `u16` holds.
pub fn ring_column_for_column(column: i16) -> Option<u32> {
    u32::try_from(i32::from(column).div_euclid(2)).ok()
}

/// Where a cell's answer came from, which is more than the byte can carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Known {
    /// The camera showed this column, and this is the byte the game answered with there.
    Terrain(u8),
    /// The window held this byte while the column was off screen. Trustworthy to 352 px
    /// and unchecked beyond, which is why a `$00` claim is not the same as a `$00` fact.
    Claim(u8),
    /// Nobody has ever looked. Not air, and not a wall.
    Unseen,
}

impl Known {
    /// The byte, when there is one.
    pub fn byte(self) -> Option<u8> {
        match self {
            Self::Terrain(id) | Self::Claim(id) => Some(id),
            Self::Unseen => None,
        }
    }

    /// Whether the byte carries him, or `None` where no byte was ever read.
    ///
    /// This is the UNVETOED answer: `$5F`/`$60` come back `Some(true)` here, because `feet_solid`
    /// says they carry. The clause that says otherwise is [`carries_vetoed`], and it is reached
    /// from [`RingGround`] under [`ClauseFlags::land_veto`].
    ///
    /// A claimed `$00` is `None` and not `Some(false)`: past the authored front the
    /// window holds a cleared slot, and the only measurement of that band found nothing
    /// but cleared slots in the wrong answers.
    pub fn carries(self) -> Option<bool> {
        match self {
            Self::Terrain(id) => Some(feet_solid(id)),
            Self::Unseen => None,
            Self::Claim(0) => None,
            Self::Claim(id) => Some(feet_solid(id)),
        }
    }
}

/// The two ids `$DEBD` vetoes: the water of 6-2 and 7-2.
///
/// `$DD2D JSR $DEBD` runs before the landing chooser and its `BEQ $DD5E` skips the landing test
/// outright, and the side pass leaves through the same routine before anything can be blocked
/// (SMB-156 read it, SMB-284 saw it on the side path, SMB-411 item 6 has the witness, SMB-412
/// counted the population: three camera-seen cells on the 221 pages we hold, and **0 machine
/// stands on one in 23 720 grounded frames**). `feet_solid` says `$5F` and `$60` carry him,
/// which is why the cheap world has been standing bodies on them; this is the clause that says
/// they do not, in the one place both questions are answered.
pub const DEBD_VETO: [u8; 2] = [0x5F, 0x60];

/// Whether a byte answers "he stands here" once the `$DEBD` veto is applied.
///
/// One function, because the ROM runs one veto from both loops: the feet ask at `$DD2D` and the
/// side/corner ask at `$DD9C` reach `$DEBD` as the same call. So this is what [`feet_solid`]
/// answers with the two water ids taken back out of it, and `false` is the right strength, not
/// `Unknown`: the cartridge does not decline to answer, it declines to carry him.
fn carries_vetoed(id: u8) -> bool {
    feet_solid(id) && !DEBD_VETO.contains(&id)
}

/// Optional terrain interpretations. Defaults preserve the historical support answers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClauseFlags {
    /// Clause A: `$5F`/`$60` refuse a landing and refuse to be a wall.
    pub land_veto: bool,
    /// Read a recorded off-screen `$00` as air. Cells without a byte stay unknown.
    pub claimed_air: bool,
}

/// What the flags changed, counted apart because the two questions are asked by two loops and a
/// single total would hide which one the clause is acting on.
///
/// Shared behind an `Arc` so one leg's snapshots all report into one tally: a search hands a
/// clone of its ground to every candidate, and a counter that dies with the clone is not a
/// measurement. These are PROBE ASKS, not frames -- the beam asks far more than a leg stands.
#[derive(Debug, Default)]
pub struct ClauseCounters {
    support_air: AtomicU64,
    side_free: AtomicU64,
    support_asks: AtomicU64,
    side_asks: AtomicU64,
}

impl ClauseCounters {
    /// Asks where the veto turned a cell that carried him into one that does not.
    pub fn support_air(&self) -> u64 {
        self.support_air.load(Ordering::Relaxed)
    }

    /// Asks where the veto took a wall away from the side pass.
    pub fn side_free(&self) -> u64 {
        self.side_free.load(Ordering::Relaxed)
    }

    /// The denominators, so a zero can be read as a rate and not as a shrug.
    pub fn support_asks(&self) -> u64 {
        self.support_asks.load(Ordering::Relaxed)
    }

    pub fn side_asks(&self) -> u64 {
        self.side_asks.load(Ordering::Relaxed)
    }

    fn bump(which: &AtomicU64, asks: &AtomicU64, flipped: bool) {
        asks.fetch_add(1, Ordering::Relaxed);
        if flipped {
            which.fetch_add(1, Ordering::Relaxed);
        }
    }
}

impl std::fmt::Display for ClauseCounters {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "clause A ($5F/$60 veto): support flipped to Air on {} of {} ask(s), side wall taken away on {} of {} ask(s)",
            self.support_air(),
            self.support_asks(),
            self.side_free(),
            self.side_asks()
        )
    }
}

/// The terrain the cartridge answers from, ready to be asked [`Ground`]'s questions.
///
/// Cheap to clone: the page is shared, and a search hands a clone to every candidate.
#[derive(Clone, Debug)]
pub struct RingGround {
    page: Arc<Ledger>,
    /// Branch-local tile changes. The observed page remains shared and intact.
    changes: BTreeMap<Place, u8>,
    label: String,
    clauses: ClauseFlags,
    counters: Arc<ClauseCounters>,
}

impl RingGround {
    /// Wrap a page. The label says nothing but where the page came from.
    pub fn new(page: Ledger, label: impl Into<String>) -> Self {
        Self {
            page: Arc::new(page),
            changes: BTreeMap::new(),
            label: label.into(),
            clauses: ClauseFlags::default(),
            counters: Arc::new(ClauseCounters::default()),
        }
    }

    /// Answer under a clause flag, reporting into `counters`. A search clones this ground a
    /// great many times and every clone reports into the same tally.
    #[must_use]
    pub fn with_clauses(self, clauses: ClauseFlags, counters: Arc<ClauseCounters>) -> Self {
        Self {
            clauses,
            counters,
            ..self
        }
    }

    /// The flags this ground answers under, for a footer that has to say which world ran.
    pub fn clauses(&self) -> ClauseFlags {
        self.clauses
    }

    /// The tally this ground reports into. Cloned with the ground, so the leg's own copy is the
    /// leg's total.
    pub fn counters(&self) -> &Arc<ClauseCounters> {
        &self.counters
    }

    /// Read a [`Ledger::read_page`] page, keeping the label from its header.
    pub fn read_page(text: &str) -> Result<Self, String> {
        let page = Ledger::read_page(text)?;
        let label = text
            .lines()
            .find_map(|line| line.strip_prefix("ring-page:"))
            .and_then(|rest| rest.split_whitespace().next())
            .unwrap_or("(unlabelled)")
            .to_string();
        Ok(Self::new(page, label))
    }

    /// The page itself, for a reader that wants cell counts rather than verdicts.
    pub fn page(&self) -> &Ledger {
        &self.page
    }

    /// What the page's header says it is. A claim, and printed as one.
    pub fn label(&self) -> &str {
        &self.label
    }

    /// The strength and the byte of one cheap-world cell.
    pub fn known(&self, column: i16, row: i16) -> Known {
        let Some(place) = self.place(column, row) else {
            return Known::Unseen;
        };
        if let Some(&id) = self.changes.get(&place) {
            return Known::Terrain(id);
        }
        let Some(id) = self.page.byte_at(place) else {
            return Known::Unseen;
        };
        if self.page.is_terrain(place) {
            Known::Terrain(id)
        } else {
            Known::Claim(id)
        }
    }

    /// The place in the level a cheap-world cell names, or `None` off the edge of the
    /// grid in either direction.
    fn place(&self, column: i16, row: i16) -> Option<Place> {
        Some((ring_column_for_column(column)?, ring_row_for_row(row)?))
    }

    /// One line about the page, for a footer that must not let a map be read as the level.
    pub fn summary(&self) -> String {
        let tally = self.page.tally();
        let claimed = self
            .page
            .cells()
            .filter(|(_, _, confirmed)| !*confirmed)
            .count();
        let span = self.page.span().map_or_else(
            || "nothing".to_string(),
            |(first, last)| format!("{} px to {} px", first * 16, (last + 1) * 16 - 1),
        );
        format!(
            "ring page {label}: {span}, {cells} cells, {shown} of them seen by a camera and \
             {claimed} claimed from ahead, {conflicts} ahead-claims contradicted on arrival, \
             {rewrites} cells that changed under the player",
            cells = self.page.len(),
            shown = self
                .page
                .cells()
                .filter(|(_, _, confirmed)| *confirmed)
                .count(),
            claimed = claimed,
            conflicts = tally.conflicts,
            rewrites = tally.rewrites,
            label = self.label,
        )
    }
}

impl Ground for RingGround {
    /// The collision-ring byte the cartridge probes, at `$0500`/`$05D0`. The other alphabet in
    /// the project is [`TileMap`](smb_ai::sketch::TileMap)'s PPU pattern ids; a leg answered by
    /// one is not evidence about the other, which is the gap SMB-499 measured.
    const CHANNEL: &'static str = "ring";

    /// The byte's own answer to "would he stand here", which is [`feet_solid`] and not a
    /// judgement about whether the art draws something.
    ///
    /// `$5F`/`$60`, the water of 6-2 and 7-2, are feet-solid here and hold him nowhere:
    /// a different routine sends them elsewhere. They are the two ids this answer gets
    /// wrong on purpose, and they are the floor of nothing.
    /// With `claimed_air`, a recorded zero also answers air before the camera reaches it.
    fn support(&self, column: i16, row: i16) -> Support {
        let known = self.known(column, row);
        let plain = if self.clauses.claimed_air && known == Known::Claim(0) {
            Some(false)
        } else {
            known.carries()
        };
        if self.clauses.land_veto {
            let vetoed = plain.map(|holds| match known.byte() {
                Some(id) => holds && carries_vetoed(id),
                None => holds,
            });
            ClauseCounters::bump(
                &self.counters.support_air,
                &self.counters.support_asks,
                plain == Some(true) && vetoed == Some(false),
            );
            return match vetoed {
                Some(true) => Support::Solid,
                Some(false) => Support::Air,
                None => Support::Unknown,
            };
        }
        match plain {
            Some(true) => Support::Solid,
            Some(false) => Support::Air,
            None => Support::Unknown,
        }
    }

    /// The byte [`RingGround::support`] just judged, straight off the page.
    ///
    /// Same `known(column, row)` call the answer came from, so a printed byte and a printed
    /// answer cannot be two different readings of one cell. `Known::Unseen` gives `None` and
    /// not `Some(0)` -- an unanswered probe is not an empty one.
    ///
    /// One mismatch a reader has to be told about rather than left to discover: `carries()`
    /// answers `None` for a CLAIMED `$00`, so a row can print byte `00` beside an answer of
    /// `unknown`. That is not the column disagreeing with itself; it is `byte()` reporting
    /// what the slot holds and `carries()` refusing to call a cleared slot a claim of empty
    /// ground. The Terrain-versus-Claim distinction itself is NOT printed, which is a named
    /// limit of `--per-frame-support` and exactly the provisional-column class a reader will
    /// otherwise assume this line settles.
    fn probe_byte(&self, column: i16, row: i16) -> Option<u8> {
        self.known(column, row).byte()
    }

    fn write_probe_byte(&mut self, column: i16, row: i16, byte: u8) -> bool {
        let Some(place) = self.place(column, row) else {
            return false;
        };
        self.changes.insert(place, byte);
        true
    }

    /// The wall-bearing set, which is the reason this type exists.
    ///
    /// Permissive about a cell nobody has looked at, on purpose, and for the same reason
    /// the default is: a route that walks through a picture is a bug a test can see, and
    /// [`RouteAudit`] is the instrument that sees it. A cell whose only evidence is a
    /// claimed `$00` is permissive too, and says so in the same tally.
    fn blocks_side(&self, column: i16, row: i16) -> bool {
        let known = self.known(column, row);
        if self.clauses.land_veto {
            let holds = known.carries() == Some(true);
            let vetoed = known.byte().is_some_and(|id| holds && carries_vetoed(id));
            ClauseCounters::bump(
                &self.counters.side_free,
                &self.counters.side_asks,
                holds && !vetoed,
            );
            return vetoed;
        }
        known.carries() == Some(true)
    }

    fn side_probe(&self, column: i16, row: i16) -> SideProbe {
        if self.blocks_side(column, row) {
            SideProbe::Wall
        } else if self.clauses.land_veto
            && self
                .known(column, row)
                .byte()
                .is_some_and(|byte| DEBD_VETO.contains(&byte))
        {
            // $DD9F returns from the whole side pass through $DE02. Treating
            // this as empty space would incorrectly ask the opposite face.
            SideProbe::EndPass
        } else {
            SideProbe::Clear
        }
    }

    /// The **object's** alphabet, straight off the byte: `$00` and the five names `$E1B5`
    /// gives are nothing, everything else stops a body. This is the one probe of the three
    /// this type answers that can be read from a byte with no judgement in it at all, which
    /// is why it overrides the default instead of leaning on `support`.
    ///
    /// A cell nobody has looked at answers nothing, the same permissive choice `blocks_side`
    /// makes. The one asymmetry worth naming: a *claimed* `$00` past the authored front is
    /// `Unknown` to `support`, which will not call it a floor, and plain air here, which will
    /// not call it a wall. Both instruments stay permissive, in the same direction.
    fn object_solid(&self, column: i16, row: i16) -> bool {
        self.known(column, row)
            .byte()
            .is_some_and(smb_model::motion::ahead_solid)
    }
}

/// What one frame's body box was told about the cells it was standing in and pushing on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Probes {
    /// Feet probes that said he stands.
    pub feet_solid: u8,
    /// Feet probes that nothing can answer for.
    pub feet_unknown: u8,
    /// The leading edge's cell refuses him.
    pub wall: bool,
    /// The leading edge's cell is one nobody has answered for.
    pub side_unknown: bool,
}

/// The four probes the cartridge would ask at this position, as the cheap world reads them.
///
/// `east` picks which edge is the leading one, and the row is the one the side test is
/// asked on -- one grid row above the row that carries him, exactly as the frame does it.
/// The feet are read at the two offsets the ROM reads, `x + $03` and `x + $0C`.
pub fn probes_at<G: Ground>(ground: &G, x: u16, y: i16, east: bool) -> Probes {
    probes_at_law(ground, x, y, east, SideLaw::Legacy)
}

/// [`probes_at`] under a stated sideways law.
///
/// The feet probes are the same in both arms -- `y + $20`, both columns, `$DF96`'s bound -- and
/// only the side row moves, which is the whole content of [`SideLaw`] as far as a *probe* is
/// concerned. The mover adds two more differences (`Sketch::step`'s `SideLaw::RomRow` arm) and a
/// probe site that only asks cannot see them.
pub fn probes_at_law<G: Ground>(ground: &G, x: u16, y: i16, east: bool, law: SideLaw) -> Probes {
    let row = feet_row_at(y);
    let mut out = Probes::default();
    for off in FEET_X_OFFS {
        let support = ground.support(column_at(x, off), row);
        if support == Support::Solid {
            out.feet_solid += 1;
        } else if support == Support::Unknown {
            out.feet_unknown += 1;
        }
    }
    let edge = if east { SIDE_X_OFF } else { SIDE_BACK_X_OFF };
    let side_row = sketch::side_grid_row(y, law);
    out.wall = ground.blocks_side(column_at(x, edge), side_row);
    out.side_unknown = ground.support(column_at(x, edge), side_row) == Support::Unknown;
    out
}

/// The cheap-world column a probe at `x + off` reads.
fn column_at(x: u16, off: u16) -> i16 {
    i16::try_from((u32::from(x) + u32::from(off)) / 8).unwrap_or(i16::MAX)
}

/// What a route's own ground said about the route.
///
/// This is the instrument SMB-217 needed and did not have: the same set of questions
/// asked of a tape, whichever picture answered them. The count that matters is
/// [`RouteAudit::through_wall`] -- frames on which he travelled and the cell in front of
/// him was, by that ground's own answer, a wall. A searched route that crosses the 1-1
/// pipe scores there, and the pipe is invisible to a nametable.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RouteAudit {
    /// Frames stepped.
    pub frames: u64,
    /// Frames where he moved and the cell ahead of him refused to be walked into.
    pub through_wall: u64,
    /// The first of those frames.
    pub first_through: Option<u64>,
    /// Feet-probe reads, and how many of them nothing could answer for.
    pub feet_asks: u64,
    pub feet_unknown: u64,
    /// Side-probe reads, and how many of them nothing could answer for.
    pub side_asks: u64,
    pub side_unknown: u64,
    /// The first frame whose side probe was unanswered.
    pub first_side_unknown: Option<u64>,
    /// Frames on which at least one foot probe said something holds him.
    pub frames_held: u64,
    /// The east-most cheap-world column his body box ever reached.
    pub furthest_column: i16,
}

impl RouteAudit {
    /// One line that says what the route rested on.
    pub fn summary(&self) -> String {
        format!(
            "   audited against its own ground: {} frame(s), {} of them travelled into a cell \
             that ground calls a wall (first at {:?}). {} feet probe(s), {} unanswered; {} \
             side probe(s), {} unanswered (first at {:?}). {} frame(s) with an answering \
             foot, furthest column {}.",
            self.frames,
            self.through_wall,
            self.first_through,
            self.feet_asks,
            self.feet_unknown,
            self.side_asks,
            self.side_unknown,
            self.first_side_unknown,
            self.frames_held,
            self.furthest_column,
        )
    }
}

/// Ask a ground about a trail of positions: where he was, frame by frame.
///
/// The trail comes from wherever the caller got it -- the cheap world stepping a tape, a
/// machine's recording, another ground's answer -- which is the whole point: the question
/// "was this route ever inside something that page calls a wall" only has teeth when the
/// route and the page are not two readers of the same physics. SMB-217's searched route
/// walked through the 1-1 pipe because the ground it was searched against had never heard
/// of it; audited against the ring's page, that trail scores here and the route's own
/// ground says nothing, because the two alphabets disagree.
///
/// Frame `i` is judged on the travel from frame `i-1` to frame `i`, so the first frame of
/// a trail can only report the cell it starts in. The side probe is read at the position
/// and the row the frame *arrived at*, which is what a trail can show; on a frame whose Y
/// moved that is the row he finishes on rather than the one the frame's own test read.
pub fn audit_positions<G: Ground>(ground: &G, trail: &[(u16, i16)]) -> RouteAudit {
    let mut out = RouteAudit {
        furthest_column: -1,
        ..RouteAudit::default()
    };
    let mut last_x: Option<u16> = None;
    for (frame, (x, y)) in trail.iter().enumerate() {
        let east = last_x.is_none_or(|was| *x >= was);
        let now = probes_at(ground, *x, *y, east);
        // Both questions belong to where the frame ended up: `support_under` and the side
        // test are both asked after the step, on the position the frame arrived at.
        out.frames += 1;
        out.feet_asks += u64::from(now.feet_solid) + u64::from(now.feet_unknown);
        out.feet_unknown += u64::from(now.feet_unknown);
        out.side_asks += 1;
        if now.side_unknown {
            out.side_unknown += 1;
            out.first_side_unknown.get_or_insert(frame as u64);
        }
        if now.feet_solid > 0 {
            out.frames_held += 1;
        }
        if let Some(was) = last_x {
            let travelled = i32::from(*x) - i32::from(was);
            if travelled != 0 && now.wall {
                out.through_wall += 1;
                out.first_through.get_or_insert(frame as u64);
            }
        }
        let edge = column_at(*x, SIDE_X_OFF);
        out.furthest_column = out.furthest_column.max(edge);
        last_x = Some(*x);
    }
    out
}

/// Step the cheap world over a tape, and audit the trail it ends up with against its own
/// ground.
///
/// A route and its own ground cannot disagree about a wall -- the side test is what made
/// the trail -- so [`RouteAudit::through_wall`] is zero here by construction, and that is
/// worth having as a run-level fact: it is the cheap world's own promise that a page with
/// a wall in it is a page he stops at. The interesting number is
/// [`RouteAudit::furthest_column`] beside the goal, and [`audit_positions`] on a trail
/// from somewhere else.
pub fn audit_route<G: Ground + Clone>(seed: &Sketch<G>, tape: &[ControllerButtons]) -> RouteAudit {
    audit_positions(&seed.ground, &trail(seed, tape))
}

/// The cheap world's positions over a tape, seeded from `seed`, as `(x, y)` pairs.
pub fn trail<G: Ground + Clone>(seed: &Sketch<G>, tape: &[ControllerButtons]) -> Vec<(u16, i16)> {
    let mut sk = seed.clone();
    let mut out = Vec::with_capacity(tape.len());
    for buttons in tape {
        sk.step(press_of(*buttons));
        out.push((sk.x, sk.y));
    }
    out
}

/// The cheap world's END state over a tape, seeded from `seed`.
///
/// [`trail`] hands back `(x, y)` pairs, which is all a forecast needs and all it can print, and it
/// is not enough for the standing question: [`Sketch::stands_on`] and [`Sketch::riding`] are asked
/// of a world, not of a pixel. This steps the same tape with the same [`press_of`], so the answer
/// comes from the same step path that produced the `(x, y)` trail beside it. The alternative was
/// to step a clone inside `cadence` with `cadence`'s own copy of this mapping -- that file already
/// carries a third hand-rolled button-to-`Press` function in the tree, and a call site added to it
/// would be a fourth way to spell one rule.
///
/// One caller today: `cadence --end-support`, which asks CERTIFY-01's question under
/// `FallLaw::Seed`, where `plan::trace_with` deliberately never asks it (the `law == FallLaw::Map`
/// arm at `plan.rs:902`). It steps a CLONE, so the caller's own sketch is untouched, and nothing
/// in this file reads the answer back.
///
/// Concrete on [`RingGround`] rather than generic like [`trail`], for one reason: the counter
/// detour below needs the ground's own type. `replay`'s `TileMap` legs never ask this question, so
/// generality here would be a promise nothing collects.
pub fn trail_ending(seed: &Sketch<RingGround>, tape: &[ControllerButtons]) -> Sketch<RingGround> {
    // Report into a PRIVATE tally. Stepping a route is a second sweep over ground the leg already
    // swept, and `ClauseCounters` live behind an `Arc` shared by every clone of a ground, so a
    // clone that kept the leg's counters would inflate the very footer a reader uses to judge the
    // clause -- measured on the naive version before this line existed: a 14-decision
    // `--land-veto` leg gained +2 318 `support_asks` and +1 291 `side_asks` from the probe pass
    // alone. `clauses()` is copied, not reset, so the ANSWERS are the leg's answers and only the
    // tally is private: a probe that cannot move what it measures.
    let clauses = seed.ground.clauses();
    let mut sk = seed.clone();
    sk.ground = seed
        .ground
        .clone()
        .with_clauses(clauses, std::sync::Arc::new(ClauseCounters::default()));
    for buttons in tape {
        sk.step(press_of(*buttons));
    }
    sk
}

/// The tape's bits back to the sketch's button record.
///
/// The same mapping `plan::trace` uses, written again rather than imported because that
/// one is private to the search module and this is not the search's business.
fn press_of(buttons: ControllerButtons) -> Press {
    Press {
        down: false,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sketch::TileMap;
    use smb_model::frame::is_load_bearing;
    use smb_model::ring::{FEET_X_OFF, FEET_Y_OFF, pixel_column, probe_row};
    use smb_model::terrain::slot_for_column;

    /// The other half of the token's vocabulary, next to the impl that owns it. Together with
    /// `sketch`'s assertions on `tile` and `unknown`, every value the header token can print on
    /// a real leg is fixed by a test and not by a driver's literal -- which is the only reason a
    /// reader can trust ` ground=ring` in a cadence trace and ` ground=tile` in a head-trace to
    /// be the same sentence about two different alphabets.
    #[test]
    fn the_ring_map_calls_itself_ring() {
        assert_eq!(
            crate::sketch::ground_channel_token::<RingGround>(),
            "ground=ring"
        );
    }

    #[test]
    fn the_row_law_is_the_probe_law() {
        let mut bands = 0;
        for y in 0..224i16 {
            let byte = u8::try_from(y).expect("the sweep stays inside a byte");
            // The feet probe: `$E40D` on `y + $20`.
            let feet = probe_row(byte, FEET_Y_OFF);
            let mine = ring_row_for_row(feet_row_at(y));
            if feet.is_some() || mine.is_some() {
                assert_eq!(mine, feet, "feet probe at screen y {y}");
                bands += 1;
            }
            // The side probe: the same arithmetic 8 px higher, on the row above his feet.
            let side = probe_row(byte, SIDE_Y_OFF);
            let mine = ring_row_for_row(feet_row_at(y) - 1);
            assert_eq!(mine, side, "side probe at screen y {y}");
        }
        assert!(bands > 30, "the sweep should reach real bands, got {bands}");
    }

    /// Clause C's whole content as arithmetic: on a ring page the two side laws ask the SAME
    /// cell at every Y the field can hold, and the row is not where this clause can bite.
    ///
    /// [`SideLaw::RomRow`] moves the row by one GRID row on every Y whose low nibble is 8 or more
    /// (`feet_row` for the upper half of a band, `feet_row - 1` for the lower half, where the
    /// legacy law asks `feet_row - 1` everywhere). A ring band is two grid rows tall -- ring
    /// row `r` answers grid rows `2r + 3` and `2r + 4` -- and `feet_row_at` is 8 px with a 24 px
    /// offset, which is exactly the phase that puts `y & 15 >= 8` on the band's UPPER grid row.
    /// So the move is always from a band's upper row to the row beside it in the same band, and
    /// both names the same ring cell: 112 of the 224 Y values change grid row, and none of them
    /// changes cell.
    ///
    /// That is a claim about the world, not a convenience: the sampler's formula
    /// (`(((y + $18) & $F0) >> 4) - 2`, `probe_row` here) is asserted against BOTH arms on the
    /// same sweep, which is what says neither law is being asked a question the cartridge does
    /// not. What the clause does change -- the one-pixel size of the push and the frames it is
    /// asked on -- is not visible to a probe site at all, and is walked by
    /// `the_rom_side_law_walks_the_same_wall` in `sketch.rs`.
    #[test]
    fn rom_side_row_is_what_the_mover_already_asks() {
        let mut grid_rows_moved = 0usize;
        let mut cells_moved = 0usize;
        let mut answered = 0usize;
        for y in 0..224i16 {
            let byte = u8::try_from(y).expect("the sweep stays inside a byte");
            let asked = probe_row(byte, SIDE_Y_OFF);
            let legacy = sketch::side_grid_row(y, SideLaw::Legacy);
            let rom = sketch::side_grid_row(y, SideLaw::RomRow);
            for law in [SideLaw::Legacy, SideLaw::RomRow] {
                let mine = ring_row_for_row(sketch::side_grid_row(y, law));
                assert_eq!(
                    mine,
                    asked,
                    "side law {law:?} at screen y {y} names a cell the sampler does not: grid \
                     row {} vs the probe's {:?}",
                    sketch::side_grid_row(y, law),
                    asked
                );
                if mine.is_some() {
                    answered += 1;
                }
            }
            if legacy != rom {
                grid_rows_moved += 1;
                assert!(y & 15 >= 8, "the two laws moved off each other at y {y}");
            }
            if ring_row_for_row(legacy) != ring_row_for_row(rom) {
                cells_moved += 1;
            }
        }
        // 14 bands of 16 px, the upper half of each one moves, and not one of them arrives at
        // a different cell. `answered` is both arms over the same sweep.
        assert_eq!(grid_rows_moved, 112, "the upper half of every 16 px band");
        assert_eq!(
            cells_moved, 0,
            "a grid-row move inside a 16 px band cannot change the cell asked"
        );
        assert_eq!(
            answered, 416,
            "208 Y values answer the side probe, both arms"
        );
    }

    /// The column law against the window's own slot arithmetic, everywhere.
    ///
    /// Swept over the body box's `x`, because both laws divide the *probe* pixel and the
    /// offsets run past a `u16` for the last twelve of them.
    #[test]
    fn the_column_law_is_the_window_law() {
        for x in 0..=(u16::MAX - 0x10) {
            for off in [FEET_X_OFF, 0x0C, SIDE_X_OFF, SIDE_BACK_X_OFF] {
                let pixel = x + off;
                let grid = i16::try_from(pixel / 8).unwrap_or(i16::MAX);
                let probe = i16::try_from(pixel / 16).expect("a sixteenth of a u16 fits an i16");
                let absolute = ring_column_for_column(grid).expect("a grid column maps");
                assert_eq!(
                    i16::try_from(absolute).unwrap(),
                    probe,
                    "pixel {pixel}: halving the grid column is not the cell the probe reads"
                );
                assert_eq!(
                    slot_for_column(absolute),
                    pixel_column(pixel),
                    "pixel {pixel} does not land in the slot the ROM would read"
                );
            }
        }
    }

    /// A page with 1-1's pipe in it: floor, air, and the pipe at columns 28-29.
    ///
    /// The bytes are the ones the camera saw (RING-LEDGER-01's page), and the atlas ids
    /// beside them are the ones the stitched page draws there, so the two answers can be
    /// compared in the same test.
    fn page_with_a_pipe() -> Ledger {
        let mut text = String::from("ring-page: test-pipe 0 479 13\n");
        for row in 0..13 {
            text.push_str(&format!("ring-page-row {row}"));
            for column in 0usize..30 {
                let id: u8 = match row {
                    9 if (28..=29).contains(&column) => [0x12, 0x13][column - 28],
                    10 if (28..=29).contains(&column) => [0x14, 0x15][column - 28],
                    11 | 12 => 0x54,
                    _ => 0x00,
                };
                text.push_str(&format!(" {id:02x}"));
            }
            text.push('\n');
        }
        Ledger::read_page(&text).expect("the page reads back")
    }

    /// The SMB-217 defect, kept alive as a test: the ring refuses the pipe and the
    /// nametable does not.
    #[test]
    fn a_pipe_body_is_a_wall_that_the_picture_cannot_see() {
        let ground = RingGround::new(page_with_a_pipe(), "test-pipe");
        // Row 10 is grid rows 23 and 24; column 28 is grid columns 56 and 57.
        for row in [23, 24] {
            for column in [56, 57] {
                assert_eq!(ground.support(column, row), Support::Solid);
                assert!(
                    ground.blocks_side(column, row),
                    "byte $14 at {column},{row}"
                );
            }
        }
        // The atlas answer, which is what a planner had before this existed.
        let picture = TileMap {
            tiles: vec![0x14; 64],
            columns: 32,
            empty: 0x00,
        };
        assert_eq!(picture.support(28, 10), Support::Unknown);
        assert!(
            !picture.blocks_side(28, 10),
            "a pipe body must not refuse him on the picture's answer -- that is SMB-217"
        );
    }

    /// A claimed `$00` is a slot nobody has written, and 2 667 measured wrong reads say
    /// so; a shown `$00` is air.
    #[test]
    fn a_claim_of_air_is_not_an_observation_of_air() {
        // Three cells in each row: one the camera showed, one claimed from ahead, one
        // nobody ever looked at. Ring row 10 is grid rows 23-24; row 11 is 25-26.
        let text = "ring-page: claims 0 47 13\nring-page-row 10 00 !00 ..\nring-page-row 11 \
                    54 !14 ..\n";
        let ground = RingGround::read_page(text).expect("two rows and a header");
        assert_eq!(ground.label(), "claims");
        assert_eq!(ground.known(0, 23), Known::Terrain(0x00), "shown");
        assert_eq!(ground.known(2, 23), Known::Claim(0x00), "claimed");
        assert_eq!(ground.known(4, 23), Known::Unseen, "never looked at");
        assert_eq!(ground.support(0, 23), Support::Air, "a shown $00 is air");
        assert_eq!(
            ground.support(2, 23),
            Support::Unknown,
            "a claimed $00 is the authored front running out"
        );
        assert_eq!(
            ground.support(2, 25),
            Support::Solid,
            "a claimed $14 is a wall"
        );
        assert!(ground.blocks_side(2, 25), "and refuses him sideways");
        assert!(
            !ground.blocks_side(2, 23),
            "claimed air is not a wall either"
        );
        assert!(
            !ground.blocks_side(4, 23),
            "and neither is a cell nobody has seen"
        );
        assert_eq!(ground.support(4, 25), Support::Unknown);
    }

    /// Clause A: `$DEBD`'s two water ids carry nobody, on either question, and the clause says
    /// so with a number rather than a vibe.
    ///
    /// Both halves matter and they are asked by two different loops -- the feet ask at `$DD2D`
    /// and the side/corner ask at `$DD9C` -- so they are counted apart. SMB-412's population:
    /// three camera-seen `$5F`/`$60` cells on the 221 pages we hold and 0 machine stands on one
    /// in 23 720 grounded frames, which is why the flag ships OFF and why the OFF arm of this
    /// test is the published answer, unchanged.
    #[test]
    fn the_debd_veto_takes_the_water_out_of_the_floor_and_the_wall() {
        // Ring row 10 is grid rows 23-24, and each token is one ring column = two grid columns:
        // $5f at 0-1, $60 at 2-3, and $54 (a real floor) at 4-5.
        let text = "ring-page: water 0 47 13\nring-page-row 10 5f 60 54\n";
        let page = Ledger::read_page(text).expect("one row and a header");
        let plain = RingGround::new(page.clone(), "water");
        let vetoed = RingGround::new(page, "water").with_clauses(
            ClauseFlags {
                land_veto: true,
                ..ClauseFlags::default()
            },
            Arc::default(),
        );
        for column in [0, 2] {
            assert_eq!(
                plain.support(column, 23),
                Support::Solid,
                "feet_solid says ${:02x} carries him, and flag-off keeps that answer",
                u8::from_str_radix(if column == 0 { "5f" } else { "60" }, 16).unwrap_or(0)
            );
            assert!(plain.blocks_side(column, 23), "and is a wall sideways");
            assert_eq!(
                vetoed.support(column, 23),
                Support::Air,
                "the veto says he falls"
            );
            assert!(!vetoed.blocks_side(column, 23), "and walks past");
        }
        assert_eq!(
            vetoed.support(4, 23),
            Support::Solid,
            "a real floor does not move"
        );
        assert!(vetoed.blocks_side(4, 23), "in either direction");
        let counts = vetoed.counters();
        assert_eq!(counts.support_asks(), 3, "one ask per cell, flag on");
        assert_eq!(counts.support_air(), 2, "and two of them flipped");
        assert_eq!(counts.side_asks(), 3, "the side loop is asked separately");
        assert_eq!(counts.side_free(), 2, "and the veto took two walls away");
        assert_eq!(
            plain.counters().support_asks(),
            0,
            "the control arm counts nothing, because it asks nothing extra"
        );
    }

    /// The two alphabets, in one run.
    ///
    /// A route searched against a picture that cannot see the pipe walks through it, and
    /// the ring's page says so. The same presses searched against the page stop at it, and
    /// the page agrees. This is SMB-217 in forty lines: the first half is the defect, and
    /// the second half is the reason `RingGround` overriding `blocks_side` is the fix.
    #[test]
    fn a_route_asked_of_a_blind_picture_walks_through_the_pipe_and_the_page_says_so() {
        // 420 frames of RIGHT is a run-up and 350 px of travel, which is past the pipe at 448.
        let tape = vec![ControllerButtons::RIGHT; 420];
        let ring = RingGround::new(page_with_a_pipe(), "test-pipe");

        // The picture's world: a floor and nothing above it, which is what a planner had.
        let picture = TileMap {
            tiles: floor_tiles(),
            columns: 64,
            empty: 0,
        };
        assert!(
            is_load_bearing(0x57),
            "this test's floor has to be a floor the picture can see"
        );
        let blind = audit_positions(&ring, &trail(&standing(Sketch::new(picture)), &tape));
        assert!(
            blind.furthest_column > 56,
            "the picture let him walk to column {}, short of the pipe",
            blind.furthest_column
        );
        assert!(
            blind.through_wall > 0,
            "the page must call the picture's walk a walk through a wall"
        );
        assert!(blind.first_through.is_some());

        // The page's world: the same presses, and he never gets past the pipe.
        let clean = audit_route(&standing(Sketch::new(ring.clone())), &tape);
        assert_eq!(
            clean.through_wall, 0,
            "a page with a wall in it must hold him; first breach at {:?}",
            clean.first_through
        );
        assert!(
            clean.furthest_column < 56,
            "he stopped at the pipe and reached column {}",
            clean.furthest_column
        );
        assert_eq!(clean.feet_asks, 2 * clean.frames, "two foot probes a frame");
        assert_eq!(
            clean.feet_unknown, 0,
            "every cell this page has an answer for"
        );
        assert_eq!(clean.side_unknown, 0);
    }

    /// 64 columns by 32 rows of blank, with rows 25 to 28 drawn as ordinary ground (id
    /// `$57`, which is in the load-bearing set) -- the shape of 1-1's start strip, minus
    /// every wall.
    fn floor_tiles() -> Vec<u8> {
        let mut tiles = vec![0u8; 64 * 32];
        for row in 25..29 {
            for column in 0..64 {
                tiles[column + row * 64] = 0x57;
            }
        }
        tiles
    }

    /// A page that has not seen the pipe does not stop him, and does not pretend to.
    ///
    /// This is the same wall as the test above arriving one screen later: past the
    /// authored front the window holds `$00`, and RING-LEDGER-01 found nothing but `$00`
    /// where the truth was solid in 2 667 wrong ahead-reads. Read as air that is a confident
    /// wrong answer; read as `Unseen` it is the same route, and a tally that says the model
    /// was guessing.
    #[test]
    fn a_wall_nobody_has_seen_does_not_stop_him_and_says_it_is_guessing() {
        let tape = vec![ControllerButtons::RIGHT; 420];
        let dark = RingGround::read_page(&dark_page()).expect("a page whose pipe is unseen");
        let blind = audit_route(&standing(Sketch::new(dark.clone())), &tape);
        assert_eq!(
            blind.through_wall, 0,
            "its own page never called the pipe a wall, so it cannot report a breach"
        );
        assert!(
            blind.furthest_column > 56,
            "the unseen pipe did not stop him and he reached column {}",
            blind.furthest_column
        );
        assert!(
            blind.side_unknown > 0,
            "and the audit has to say the sideways probe was unanswered"
        );
        // He also walks off the end of the page, and past column 29 even the floor is a
        // cell nobody looked at. That is the honest reading of a page's edge: not a pit.
        assert!(blind.feet_unknown > 0, "the page stops at px 479");
        let shown = RingGround::new(page_with_a_pipe(), "test-pipe");
        let crossed = audit_positions(&shown, &trail(&standing(Sketch::new(dark)), &tape));
        assert!(
            crossed.through_wall > 0,
            "the same trail, asked of the page that did see it, is a walk through a wall"
        );
    }

    /// A body standing at the level's start, which is every seed these tests want.
    fn standing<G: Ground + Clone>(mut sk: Sketch<G>) -> Sketch<G> {
        // `y` 176 puts his feet at 208, `carry_row` 25, and ring row 11 carries him.
        sk.x = 40;
        sk.y = 176;
        sk.prev_y = 176;
        sk.take_off_y = 176;
        sk
    }

    /// The same 1-1 as [`page_with_a_pipe`], with the pipe's columns unseen: the byte the
    /// window really holds past its authored front, written as a claim.
    fn dark_page() -> String {
        let mut text = String::from("ring-page: dark-pipe 0 479 13\n");
        for row in 0..13 {
            text.push_str(&format!("ring-page-row {row}"));
            for column in 0usize..30 {
                let cell: &str = match row {
                    9 | 10 if (28..=29).contains(&column) => "!00",
                    11 | 12 => "54",
                    _ => "00",
                };
                text.push(' ');
                text.push_str(cell);
            }
            text.push('\n');
        }
        text
    }
}
