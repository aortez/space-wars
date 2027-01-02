//! The map a planner may be handed *this frame*, and the front that says where it stops.
//!
//! [`Ledger`](smb_model::terrain::Ledger) is the storage: the collision array at
//! `$0500`-`$069F`, emptied into cells keyed by place in the level. [`RingGround`] is the
//! question the cheap world asks those cells. This file is the third thing neither of them
//! can be, which is the frame-by-frame *habit* of reading one: observe, plan, play, observe
//! again.
//!
//! ## Why the front is read and not set
//!
//! [`Ledger::look`] takes a column count and refuses more than
//! [`MAX_AHEAD`](smb_model::terrain::MAX_AHEAD) -- six columns, `camera + 351` px -- because
//! that is the widest window the loader can be *promised* to have painted when the caller
//! knows nothing else (SMB-223). A live caller is not in that position. SMB-226 read the
//! loader's paint head out of `$0725:$0726` and SMB-229 settled what it is worth: reading the
//! head's own column came back wrong on 9.86 % of the reads east of the screen and it is the
//! first dishonest column on 82 % of the frames that can tell, while the column one behind it
//! was wrong 0 times in 1 157 832. So the front is the head's left edge, which is what
//! [`loader_front_px`] returns, and [`Ledger::look_front`] takes a front for exactly this
//! caller.
//!
//! The difference is not decoration. A fixed six-column window is safe and blunt: over the
//! 76 273 frames SMB-229 could score it threw away 1 356 672 px of map the frames themselves
//! proved honest, against 265 040 px for the head rule. A planner that plays 30 frames
//! between decisions is living inside that difference, because 14 px a frame of refused map
//! is 14 px a frame less of ground its route may stand on.
//!
//! ## What this is not
//!
//! Not a simulator and not a plan. It reads bytes; it decides nothing about them except how
//! far east they may be believed. A lift is still invisible here, because a lift lives in the
//! enemy slots and is drawn as a sprite, so it is in neither the array nor the picture --
//! [`RingGround`] says the same thing about the same cells, and the honest word for it is
//! air.

use engine_nes::NesMachine;
use smb_model::frame::{scroll_y, snapshot};
use smb_model::profile::{
    CAMERA_HIGH, CAMERA_LOW, LOADER_COLUMN, LOADER_MAX_LEAD_PX, LOADER_PAGE, loader_front_px,
    loader_head_column, read_state,
};
use smb_model::ring::Ring;
use smb_model::terrain::{Ledger, MAX_AHEAD, MAX_AHEAD_LIVE, columns_up_to};

use crate::ring_ground::{ClauseCounters, ClauseFlags, RingGround};
use std::sync::Arc;

/// The collision array's first address, for the RAM image [`Ring::capture`] wants.
const RING_BASE: usize = 0x0500;
/// And its length: two blocks of 16 columns x 13 rows.
const RING_BYTES: usize = 0x01A0;

/// What one frame's observation saw, so a caller can print it without reading RAM again.
#[derive(Clone, Copy, Debug)]
pub struct Observed {
    /// `$071A:$071C`, the whole camera and not the PPU's byte.
    pub camera: u16,
    /// `16 * $0725 + $0726`: the column the loader is painting.
    pub head_column: u32,
    /// The front this frame bought, in absolute level px.
    pub front_px: u32,
    /// Columns past the screen's right edge that the front let through.
    pub ahead_columns: u32,
    /// Whether the front is the head or the clamp at `camera + 384`.
    pub clamped: bool,
    /// Cells in the ledger after this look, terrain and claims together.
    pub cells: usize,
}

/// A ledger plus the frame it was last read on, which is the pair a planner needs.
///
/// Clone is deliberately absent: a plan takes a [`snapshot`](Self::snapshot) of the map, and
/// a snapshot is a frozen world. A search hands a clone of the ground to every candidate it
/// considers, and a candidate that could grow the map mid-search would be planning a world
/// that changes while it is being thought about.
#[derive(Debug)]
pub struct LiveMap {
    /// Invalidate the terrain epoch on a native screen-sized backward jump.
    pub reset_on_rewind: bool,
    pub rewinds: u64,
    previous_x: Option<u16>,
    ledger: Ledger,
    label: String,
    /// Frames observed, whether or not the look was refused.
    pub frames: u64,
    /// Frames whose 416 bytes all read `$00`: a death or a level change, and the ledger
    /// cleared itself. Counted, because a map that silently restarts is SMB-219's trap.
    pub clears: usize,
    /// Frames whose front the clamp set rather than the head.
    pub clamped_frames: u64,
    /// Frames the ledger refused a look on, and why the last one was refused.
    pub refusals: u64,
    pub last_refusal: Option<String>,
    /// Frames whose head was further east than the widest honest head, before the clamp.
    pub past_ceiling: u64,
    /// `ahead_columns` summed, minimum and maximum, in columns.
    pub sum_ahead: u64,
    pub min_ahead: Option<u32>,
    pub max_ahead: u32,
    /// Frames where the head rule was narrower than the six-column constant, and the px a
    /// frame it bought wider than it on the frames where it was wider.
    pub narrower_than_constant: u64,
    pub px_bought_over_constant: u64,
    /// The furthest front any frame claimed.
    pub max_front_px: u32,
    /// The newest reading of the two bytes that place the map: the camera and the front.
    pub last_camera: u16,
    pub last_front_px: u32,
    /// The newest reading of the paint head, as an absolute 16 px column.
    pub last_head_column: u32,
    /// Which clauses every [`snapshot`](Self::snapshot) of this map answers under. Default is
    /// all-off, which is the world every published number was searched against.
    clauses: ClauseFlags,
    /// The tally those clauses report into -- one per leg, shared by every snapshot, because a
    /// search clones its ground for every candidate and a counter on a clone measures nothing.
    counters: Arc<ClauseCounters>,
}

impl LiveMap {
    /// An empty map that calls itself `label`. The label is a claim about which level the
    /// cells belong to, and a footer should print it as one: SMB-219's rule.
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            ledger: Ledger::new(),
            reset_on_rewind: false,
            rewinds: 0,
            previous_x: None,
            label: label.into(),
            clauses: ClauseFlags::default(),
            counters: Arc::new(ClauseCounters::default()),
            frames: 0,
            clears: 0,
            clamped_frames: 0,
            refusals: 0,
            last_refusal: None,
            past_ceiling: 0,
            sum_ahead: 0,
            min_ahead: None,
            max_ahead: 0,
            narrower_than_constant: 0,
            px_bought_over_constant: 0,
            max_front_px: 0,
            last_camera: 0,
            last_front_px: 0,
            last_head_column: 0,
        }
    }

    /// Read this frame's array, camera and paint head, and grow the map to the front.
    ///
    /// Call it *after* the frame has been run, on the machine as it stands: the array the
    /// game answered its probes with during frame `t` is the array still sitting at `$0500`
    /// when frame `t` ends. An `Err` means the look was refused and nothing was recorded, so
    /// the map is what it was a frame ago -- stale, which is survivable, and never false.
    pub fn observe(&mut self, machine: &NesMachine) -> Result<Observed, String> {
        let bus = machine.bus();
        let ram: Vec<u8> = (0..(RING_BASE + RING_BYTES) as u32)
            .map(|at| bus.peek(at as u16))
            .collect();
        let state = read_state(machine);
        let picture = snapshot(machine);
        if self.reset_on_rewind
            && self
                .previous_x
                .is_some_and(|x| (state.absolute_x.wrapping_sub(x) as i16) <= -256)
        {
            self.ledger = Ledger::new();
            self.max_front_px = 0;
            self.rewinds += 1;
        }
        self.previous_x = Some(state.absolute_x);
        let camera = u16::from(bus.peek(CAMERA_HIGH)) << 8 | u16::from(bus.peek(CAMERA_LOW));
        let parity = (state.absolute_x >> 8) & 1;
        let Some(ring) = Ring::capture(&ram, parity, state.screen_x, state.screen_y) else {
            self.frames += 1;
            return Err("the machine has no ring at $0500".to_string());
        };
        let page = bus.peek(LOADER_PAGE);
        let column = bus.peek(LOADER_COLUMN);
        let head_column = loader_head_column(page, column);
        let head_px = head_column * 16;
        let front_px = loader_front_px(page, column, camera);
        self.frames += 1;
        if head_px > front_px {
            self.clamped_frames += 1;
        }
        if head_px > u32::from(camera) + LOADER_MAX_LEAD_PX {
            self.past_ceiling += 1;
        }
        // The ledger's own ruler, not a division of the pixel distance: a camera that sits
        // mid-column makes the two disagree by one, and then the printed number stops being
        // the width of what was recorded.
        let wraps_origin = self.reset_on_rewind
            && front_px < u32::from(camera)
            && (front_px as u16).wrapping_sub(camera) <= LOADER_MAX_LEAD_PX as u16;
        let ahead_columns = columns_up_to(front_px + if wraps_origin { 65536 } else { 0 }, camera);
        self.sum_ahead += u64::from(ahead_columns);
        self.min_ahead = Some(
            self.min_ahead
                .map_or(ahead_columns, |m| m.min(ahead_columns)),
        );
        self.max_ahead = self.max_ahead.max(ahead_columns);
        if ahead_columns < u32::from(MAX_AHEAD) {
            self.narrower_than_constant += 1;
        } else {
            self.px_bought_over_constant += u64::from(ahead_columns - u32::from(MAX_AHEAD)) * 16;
        }
        self.max_front_px = self.max_front_px.max(front_px);
        self.last_camera = camera;
        self.last_front_px = front_px;
        self.last_head_column = head_column;
        let looked = if wraps_origin {
            self.ledger
                .look_front_wrapped(&ring, camera, scroll_y(&picture), front_px as u16)
        } else {
            self.ledger
                .look_front(&ring, camera, scroll_y(&picture), front_px)
        };
        match looked {
            Ok(looked) => {
                if looked.cleared {
                    self.clears += 1;
                }
                Ok(Observed {
                    camera,
                    head_column,
                    front_px,
                    ahead_columns,
                    clamped: head_px > front_px,
                    cells: self.ledger.len(),
                })
            }
            Err(why) => {
                self.refusals += 1;
                self.last_refusal = Some(why.clone());
                Err(why)
            }
        }
    }

    /// The world a plan may be searched against: this map, frozen.
    ///
    /// A `Ledger` is a `BTreeMap` of a few hundred cells and one decision expands on the
    /// order of 10^5 nodes (SMB-227), so the clone is noise. It is still done once per
    /// decision and not once per candidate, which is the only rule that matters here.
    pub fn snapshot(&self) -> RingGround {
        RingGround::new(self.ledger.clone(), self.label.clone())
            .with_clauses(self.clauses, Arc::clone(&self.counters))
    }

    /// Answer every future snapshot under `clauses`. A driver calls this once, from a flag, and
    /// says so in its footer: a plan's `impassable` is a statement about the world it was
    /// searched against, and the flags are part of naming that world.
    pub fn set_clauses(&mut self, clauses: ClauseFlags) {
        self.clauses = clauses;
    }

    /// The clauses in force on this map.
    pub fn clauses(&self) -> ClauseFlags {
        self.clauses
    }

    /// What the clauses have been asked to change on this map so far.
    pub fn counters(&self) -> &Arc<ClauseCounters> {
        &self.counters
    }

    /// The ledger itself, for a caller that wants cell counts rather than a world.
    pub fn page(&self) -> &Ledger {
        &self.ledger
    }

    /// The map's cells as a pixel span, east and west inclusive.
    pub fn span_px(&self) -> Option<(u32, u32)> {
        self.ledger
            .span()
            .map(|(first, last)| (first * 16, (last + 1) * 16 - 1))
    }

    /// What the newest frame said the front was, which is what a plan is capped at. Not the
    /// widest the run has ever seen: a level change clears the array and the front with it,
    /// and a plan capped at a stale front is a plan over a map that was just thrown away.
    pub fn front_px(&self) -> u32 {
        self.last_front_px
    }

    /// The camera as of the newest look.
    pub fn camera(&self) -> u16 {
        self.last_camera
    }

    /// The loader's paint head as of the newest look, in absolute 16 px columns. The front
    /// is this minus one column, clamped; printing both is how a reader tells a clamp from
    /// a head.
    pub fn head_column(&self) -> u32 {
        self.last_head_column
    }

    /// One paragraph: what was looked at, and what keeping it honest cost.
    pub fn summary(&self) -> String {
        let mean = if self.frames == 0 {
            0.0
        } else {
            self.sum_ahead as f64 / self.frames as f64
        };
        let (west, east) = self.span_px().unwrap_or((0, 0));
        format!(
            "live map {label}: {frames} frame(s) observed, {refusals} look(s) refused{why}; \
             {west}-{east} px of map, {cells} cells, {claimed} of them claimed from ahead and \
             {conflicts} contradicted on arrival; ahead of the screen {mean:.2} columns a \
             frame (min {min:?}, max {max}) against the {constant}-column constant, so {more} \
             frame(s) were narrower than it and {bought} px were bought wider; the clamp set \
             the front {clamped} time(s), and a head past camera + {ceiling} px appeared on \
             {ceilinged}; scroll Y span {scroll_y:?}",
            label = self.label,
            frames = self.frames,
            refusals = self.refusals,
            why = self
                .last_refusal
                .as_deref()
                .map_or(String::new(), |last| format!(" (last: {last})")),
            cells = self.ledger.len(),
            claimed = self.ledger.cells().filter(|(_, _, t)| !*t).count(),
            conflicts = self.ledger.tally().conflicts,
            min = self.min_ahead,
            max = self.max_ahead,
            constant = MAX_AHEAD,
            more = self.narrower_than_constant,
            bought = self.px_bought_over_constant,
            clamped = self.clamped_frames,
            ceiling = LOADER_MAX_LEAD_PX,
            ceilinged = self.past_ceiling,
            scroll_y = self.ledger.scroll_y_span(),
        )
    }
}

/// The widest window a live front may ask for, named here so a caller need not know it
/// lives in the model crate.
pub const MAX_LIVE_COLUMNS: u32 = MAX_AHEAD_LIVE as u32;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sketch::Ground;

    /// The arithmetic the cadence prints, without a machine: the front is a function of two
    /// bytes and the camera, and the two rules disagree by a predictable amount.
    #[test]
    fn the_front_rule_and_the_constant_differ_by_the_head() {
        for camera in [0u16, 120, 255, 256, 500] {
            for lead in [22u32, 23, 24] {
                let head_column = u32::from(camera) / 16 + lead;
                let page = u8::try_from(head_column / 16).unwrap();
                let column = (head_column % 16) as u8;
                let front = loader_front_px(page, column, camera);
                assert!(front <= u32::from(camera) + LOADER_MAX_LEAD_PX);
                let ahead = columns_up_to(front, camera);
                assert!(
                    (6..=8).contains(&ahead),
                    "camera {camera} lead {lead}: {ahead}"
                );
            }
        }
    }

    /// A fresh map is an empty world, and freezing it before the first look is safe.
    #[test]
    fn a_fresh_map_answers_unknown_everywhere() {
        let map = LiveMap::new("nothing");
        assert_eq!(map.frames, 0);
        assert_eq!(map.span_px(), None);
        let ground = map.snapshot();
        assert_eq!(
            ground.support(0, 0),
            crate::sketch::Support::Unknown,
            "no cell has ever been read, so nothing may be claimed about it"
        );
    }
}
