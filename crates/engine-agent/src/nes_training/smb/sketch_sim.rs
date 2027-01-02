//! Fast standalone `Sketch`-backed episode runner for 1-screen bidirectional
//! SMB1 Gym rooms (`T0 GymBasics`, `T1 GymRooms`, and Small-Mario `T3 Overhang
//! Switchbacks`).
//!
//! Uses `smb_ai::sketch::Sketch` with native ROM terrain order (`SideLaw::RomRow`),
//! exact `$B000..$B037` horizontal screen-edge clamping, head/foot/side coin
//! collection, and `$0723` scroll-lock, while sharing both the simulator-agnostic
//! [`SmbWorldSnapshot`] -> `creature_polar_v2` encoder and the exact production
//! [`BidirGymScorer`] (`RoomGeodesicField` + liveness/waypoint/stall rules) with
//! real-NES [`SmbAdapter`].
//!
//! Cases outside the verified 1-screen dry Small-Mario envelope (scrolling runs,
//! Big Mario starts, active enemies/lifts, or non-gym stages) return `Ok(None)`
//! from [`SmbSketchEpisode::try_new_with_rom`] so callers transparently fall back
//! to real [`crate::nes_training::NesEpisode`].

use super::{
    BidirGymScorer, BidirGymStepInput, NesSmbGymCase, SMB_BODY_LENGTH_PX, SMB_GRID_COLS,
    SMB_GRID_ROWS, SmbAdapter, SmbPlayerForm, SmbPlayerSnapshot, SmbWorldSnapshot,
    encode_world_snapshot_into, gym, screen_to_world_y,
};
use crate::creature_task::{CreatureAction, CreatureTickSample};
use crate::nes_training::cached_boot_slot;
use engine_common::{NesSmbGymCoursePattern, brain_controls::CreatureControls};
use engine_core::Vec2;
use engine_nes::{AudioOutput, CartridgeImage, MachineConfig, NesMachine, VideoOutput};
use engine_rapier::world::polar::policy::CreatureObservation;
use scenario_clock::duck_training::DuckProgress;
use smb_ai::head_contact::HeadContact;
use smb_ai::ring_ground::{DEBD_VETO, ring_column_for_column, ring_row_for_row};
use smb_ai::sketch::{Area, Ground, Press, Prg, SideLaw, SideProbe, Sketch, Spawner, Support};
use smb_model::ir::Snapshot;
use smb_model::profile::{ALLOWED, MOTION_DIRECTION, read_state};
use smb_model::resistance::Side;
use smb_model::ring::feet_solid;
use spacewars_ai::c3::PolarSensor;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};

const MAX_SKETCH_SEED_CACHE: usize = 128;

// SMB1 RAM addresses read once at Frame-0 seed capture.
const ADDR_V_FORCE_LO: u16 = 0x0433;
const ADDR_V_RESIDUE: u16 = 0x0416;
const ADDR_HOLD_GRAVITY: u16 = 0x0709;
const ADDR_RELEASE_GRAVITY: u16 = 0x070A;
const ADDR_RUN_GRACE: u16 = 0x0783;
const ADDR_TIMER_CTRL: u16 = 0x0787;
const ADDR_TAKE_OFF_Y: u16 = 0x0708;
const ADDR_SCROLL_LOCK: u16 = 0x0723;
const ADDR_AREA_TYPE: u16 = 0x074E;
const ADDR_UNDER_WATER: u16 = 0x0704;
const ADDR_PLAYER_STATUS: u16 = 0x0756;
const ADDR_TIMER_HUNDREDS: u16 = 0x07F8;
const ADDR_TIMER_TENS: u16 = 0x07F9;
const ADDR_TIMER_ONES: u16 = 0x07FA;

/// Stack-allocated 16×13 collision-ring metatile grid for 1-screen scroll-locked
/// SMB1 Gym rooms. Zero heap allocations on episode clone/reset.
#[derive(Clone, Debug)]
struct RoomGridGround {
    tiles: [[u8; SMB_GRID_ROWS]; SMB_GRID_COLS],
}

impl RoomGridGround {
    fn from_ram(ram: &[u8]) -> Self {
        let mut tiles = [[0u8; SMB_GRID_ROWS]; SMB_GRID_COLS];
        for (c, col) in tiles.iter_mut().enumerate() {
            for (r, cell) in col.iter_mut().enumerate() {
                *cell = ram[0x0500 + r * SMB_GRID_COLS + c];
            }
        }
        Self { tiles }
    }

    #[inline]
    fn playable_tiles(&self) -> [[u8; SMB_GRID_ROWS]; gym::RoomGeodesicField::COLS] {
        std::array::from_fn(|c| self.tiles[c])
    }
}

impl Ground for RoomGridGround {
    const CHANNEL: &'static str = "room-grid";

    #[inline]
    fn support(&self, column: i16, row: i16) -> Support {
        let (Some(c), Some(r)) = (ring_column_for_column(column), ring_row_for_row(row)) else {
            return Support::Unknown;
        };
        let Some(col) = self.tiles.get(c as usize) else {
            return Support::Unknown;
        };
        let id = col[r];
        if id == 0 || DEBD_VETO.contains(&id) {
            Support::Air
        } else if feet_solid(id) {
            Support::Solid
        } else {
            Support::Air
        }
    }

    #[inline]
    fn probe_byte(&self, column: i16, row: i16) -> Option<u8> {
        let (Some(c), Some(r)) = (ring_column_for_column(column), ring_row_for_row(row)) else {
            return None;
        };
        self.tiles.get(c as usize).map(|col| col[r])
    }

    #[inline]
    fn write_probe_byte(&mut self, column: i16, row: i16, byte: u8) -> bool {
        let (Some(c), Some(r)) = (ring_column_for_column(column), ring_row_for_row(row)) else {
            return false;
        };
        if let Some(col) = self.tiles.get_mut(c as usize) {
            col[r] = byte;
            true
        } else {
            false
        }
    }

    #[inline]
    fn blocks_side(&self, column: i16, row: i16) -> bool {
        self.probe_byte(column, row)
            .is_some_and(|id| id != 0 && !DEBD_VETO.contains(&id) && feet_solid(id))
    }

    #[inline]
    fn side_probe(&self, column: i16, row: i16) -> SideProbe {
        let Some(id) = self.probe_byte(column, row) else {
            return SideProbe::Clear;
        };
        if id == 0 {
            SideProbe::Clear
        } else if DEBD_VETO.contains(&id) {
            SideProbe::EndPass
        } else if feet_solid(id) {
            SideProbe::Wall
        } else {
            SideProbe::Clear
        }
    }

    #[inline]
    fn object_solid(&self, column: i16, row: i16) -> bool {
        self.probe_byte(column, row)
            .is_some_and(smb_model::motion::ahead_solid)
    }
}

/// Returns true when a generated SMB Gym plan sits inside the verified 1-screen
/// scroll-locked Small-Mario `Sketch` envelope (`T0`, `T1`, and Small-Mario `T3`
/// Overhang Switchbacks).
#[inline]
pub(crate) fn is_sketch_eligible_gym_plan(plan: &gym::GymPlan) -> bool {
    matches!(
        plan.goal,
        gym::GymGoal::Waypoints {
            bidirectional: true,
            ..
        }
    ) && !plan.start_big
}

struct SketchCaseSeed {
    sketch: Sketch<RoomGridGround>,
    scorer: BidirGymScorer,
    detail_label: String,
    init_timer_ticks: u32,
    init_timer_ctrl: u8,
}

type SeedCacheKey = (u64, u64, NesSmbGymCoursePattern, u64, bool);

#[derive(Default)]
struct SeedCache {
    entries: HashMap<SeedCacheKey, Option<Arc<SketchCaseSeed>>>,
    order: VecDeque<SeedCacheKey>,
}

impl SeedCache {
    fn get(&self, key: &SeedCacheKey) -> Option<Option<Arc<SketchCaseSeed>>> {
        self.entries.get(key).cloned()
    }

    fn insert(&mut self, key: SeedCacheKey, seed: Option<Arc<SketchCaseSeed>>) {
        if let std::collections::hash_map::Entry::Occupied(mut entry) = self.entries.entry(key) {
            entry.insert(seed);
            return;
        }
        while self.entries.len() >= MAX_SKETCH_SEED_CACHE {
            let Some(oldest) = self.order.pop_front() else {
                self.entries.clear();
                break;
            };
            self.entries.remove(&oldest);
        }
        self.order.push_back(key);
        self.entries.insert(key, seed);
    }
}

fn seed_cache() -> &'static Mutex<SeedCache> {
    static CACHE: OnceLock<Mutex<SeedCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(SeedCache::default()))
}

fn empty_prg() -> Prg {
    static EMPTY: OnceLock<Prg> = OnceLock::new();
    Arc::clone(EMPTY.get_or_init(|| Arc::new(|_| 0xFF)))
}

fn build_case_seed(
    source: &Arc<CartridgeImage>,
    case: NesSmbGymCase,
) -> Result<Option<Arc<SketchCaseSeed>>, String> {
    let plan = gym::gym_plan(source, case.pattern, case.seed, case.entrance_right)?;
    if !is_sketch_eligible_gym_plan(&plan) {
        return Ok(None);
    }

    let id = source.identity();
    let key = (
        id.byte_len as u64,
        id.fnv1a64,
        case.pattern,
        case.seed,
        case.entrance_right,
    );
    if let Some(cached) = seed_cache().lock().unwrap().get(&key) {
        return Ok(cached);
    }

    let adapter = SmbAdapter::new_gym(case.pattern, Arc::clone(&plan));
    let boot_slot = cached_boot_slot(
        &plan.image,
        &adapter,
        case.seed,
        u8::from(case.entrance_right),
    )?;
    let mut machine = NesMachine::power_on(
        (*plan.image).clone(),
        MachineConfig {
            video: VideoOutput::Disabled,
            audio: AudioOutput::Disabled,
            ..MachineConfig::default()
        },
    );
    machine
        .restore_rollback(&boot_slot)
        .map_err(|e| format!("failed to restore SMB boot snapshot for Sketch seed: {e}"))?;

    let bus = machine.bus();
    let ram = bus.ram();
    let peek = |addr: u16| bus.peek(addr);

    // Guard every structural assumption explicitly so any unexpected room feature
    // (scrolling, Big Mario, underwater, or active enemy/lift slots) falls back to NES.
    let scroll_locked = peek(ADDR_SCROLL_LOCK) != 0;
    let is_small = peek(ADDR_PLAYER_STATUS) == 0;
    let is_dry = peek(ADDR_UNDER_WATER) == 0;
    let no_active_objects = ram[0x000F..0x0015].iter().all(|&active| active == 0);
    if !(scroll_locked && is_small && is_dry && no_active_objects) {
        seed_cache().lock().unwrap().insert(key, None);
        return Ok(None);
    }

    let Some(mut scorer) = BidirGymScorer::from_goal(case.pattern, plan.goal) else {
        seed_cache().lock().unwrap().insert(key, None);
        return Ok(None);
    };

    let ground = RoomGridGround::from_ram(ram);
    let state = read_state(&machine);
    let seen = Snapshot::observe_on(&machine);

    let mut sk = Sketch::new(ground);
    sk.x = state.absolute_x;
    sk.y = state
        .field_y()
        .clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
    sk.prev_y = sk.y;
    sk.take_off_y = i16::from(peek(ADDR_TAKE_OFF_Y));
    sk.h_speed = state.h_speed;
    sk.v_speed = state.v_speed;
    sk.prev_v_speed = state.v_speed;
    sk.grounded = state.is_grounded();
    sk.in_control = state.is_in_control();
    sk.sub_x = state.sub_x;
    sk.sub_v = state.speed_frac;
    sk.v_force = (i16::from(state.v_speed) << 8) | i16::from(peek(ADDR_V_FORCE_LO));
    sk.v_residue = peek(ADDR_V_RESIDUE);
    sk.hold_gravity = peek(ADDR_HOLD_GRAVITY);
    sk.release_gravity = peek(ADDR_RELEASE_GRAVITY);
    sk.float_state = state.float_state;
    sk.last_jump = peek(0x000D) & 0x80 != 0;

    sk.side_law = SideLaw::RomRow;
    sk.screen_edge_clamp = true;
    sk.down_input = true;
    sk.land_snap = true;
    sk.water_cap = true;
    sk.water_air_row = true;
    sk.area_type = Some(peek(ADDR_AREA_TYPE));
    sk.under_water = Some(peek(ADDR_UNDER_WATER));
    sk.player_box_row = seen.body.box_row;
    sk.frame_counter = Some(seen.world.frame_counter.wrapping_add(1));

    sk.sideways.magnitude = Some(peek(0x0700));
    sk.sideways.running_speed = peek(0x0703) != 0;
    sk.sideways.grace = peek(ADDR_RUN_GRACE);
    sk.sideways.facing = match peek(MOTION_DIRECTION) {
        0x01 => 1,
        0x02 => -1,
        _ => 0,
    };
    sk.sideways.input_direction = match peek(0x0033) {
        0x01 => 1,
        0x02 => -1,
        _ => 0,
    };
    sk.blocked = match peek(ALLOWED) & 3 {
        1 => Some(Side::Left),
        2 => Some(Side::Right),
        _ => None,
    };

    // Attach scroll-locked spawner (`$0723 != 0`) with empty PRG stream so
    // `camera_left` stays anchored at `0` for `screen_edge_clamp` and observations.
    sk.load_area(
        empty_prg(),
        Area {
            base: 0x8000,
            gate: 0,
            flag: 0,
        },
    );
    if let Some(sp) = sk.objects.as_mut() {
        sp.camera_left = 0;
        sp.scroll_lock = true;
        sp.run_mode = Spawner::MODE_PLAY;
    }

    // Seed native head-bonk & block state + foot & side floating-coin collection.
    sk.protection = Some(seen.world.protection);
    sk.head_contact = Some(HeadContact {
        blocks: seen.world.blocks,
        last: smb_model::blocks::Hit::default(),
        feet_coins: true,
        side_coins: true,
    });

    let start_pos = Vec2::new(
        f32::from(sk.x) + 8.0,
        screen_to_world_y(f32::from(sk.y) + 24.0),
    );
    let playable = sk.ground.playable_tiles();
    scorer.reset(&playable, start_pos, f32::from(sk.y), sk.float_state == 0);

    let init_timer_ticks = u32::from(peek(ADDR_TIMER_HUNDREDS)) * 100
        + u32::from(peek(ADDR_TIMER_TENS)) * 10
        + u32::from(peek(ADDR_TIMER_ONES));
    let init_timer_ctrl = peek(ADDR_TIMER_CTRL);

    let built = Arc::new(SketchCaseSeed {
        sketch: sk,
        scorer,
        detail_label: plan.label_detail.clone(),
        init_timer_ticks,
        init_timer_ctrl,
    });
    seed_cache()
        .lock()
        .unwrap()
        .insert(key, Some(Arc::clone(&built)));
    Ok(Some(built))
}

#[inline]
fn controls_to_press(c: CreatureControls) -> Press {
    Press {
        down: c.dive,
        jump: c.jump,
        direction: if c.move_milli < -250 {
            -1
        } else if c.move_milli > 250 {
            1
        } else {
            0
        },
        run: c.run,
    }
}

/// Fast headless SMB1 Gym episode driven by `smb_ai::sketch::Sketch`.
pub struct SmbSketchEpisode {
    seed: Arc<SketchCaseSeed>,
    sketch: Sketch<RoomGridGround>,
    scorer: BidirGymScorer,
    progress: DuckProgress,
    prev_controls: CreatureControls,
    timer_ticks: u32,
    timer_ctrl: u8,
}

impl SmbSketchEpisode {
    /// Attempts to construct a `Sketch`-backed episode for `case`. Returns
    /// `Ok(None)` when `case` falls outside the verified 1-screen dry
    /// Small-Mario envelope, signaling callers to use [`crate::nes_training::NesEpisode`].
    pub fn try_new_with_rom(
        case: NesSmbGymCase,
        source: Arc<CartridgeImage>,
    ) -> Result<Option<Self>, String> {
        let Some(seed) = build_case_seed(&source, case)? else {
            return Ok(None);
        };
        let sketch = seed.sketch.clone();
        let scorer = seed.scorer.clone();
        let init_timer_ticks = seed.init_timer_ticks;
        let init_timer_ctrl = seed.init_timer_ctrl;
        Ok(Some(Self {
            seed,
            sketch,
            scorer,
            progress: DuckProgress::default(),
            prev_controls: CreatureControls::default(),
            timer_ticks: init_timer_ticks,
            timer_ctrl: init_timer_ctrl,
        }))
    }

    pub fn detail_label(&self) -> Option<&str> {
        Some(self.seed.detail_label.as_str())
    }

    pub fn progress(&self) -> DuckProgress {
        self.progress
    }

    pub fn controls_active(&self) -> bool {
        self.progress.outcome.is_none()
    }

    pub fn secondary_posture(&self) -> bool {
        false
    }

    pub fn shared_sensor(&self) -> Result<Arc<PolarSensor>, &'static str> {
        PolarSensor::shared_for_body_length(SMB_BODY_LENGTH_PX)
    }

    #[inline]
    fn player_pos_and_vel(&self) -> (Vec2, Vec2) {
        let pos = Vec2::new(
            f32::from(self.sketch.x) + 8.0,
            screen_to_world_y(f32::from(self.sketch.y) + 24.0),
        );
        let vel = Vec2::new(
            f32::from(self.sketch.h_speed) * (60.0 / 16.0),
            -f32::from((self.sketch.v_force >> 8) as i8) * 60.0,
        );
        (pos, vel)
    }

    pub fn extract_world_snapshot(&self) -> SmbWorldSnapshot {
        let (player_pos, player_vel) = self.player_pos_and_vel();
        let mut snapshot = SmbWorldSnapshot::new(
            SmbPlayerSnapshot {
                position: player_pos,
                velocity: player_vel,
                grounded: self.sketch.float_state == 0,
                form: SmbPlayerForm::Small,
                underwater: false,
                remaining_seconds: self.timer_ticks as f32 * 0.4,
            },
            SMB_GRID_COLS,
        );
        for (row, tile_row) in snapshot.metatiles.iter_mut().enumerate() {
            for (col, cell) in tile_row[..SMB_GRID_COLS].iter_mut().enumerate() {
                *cell = self.sketch.ground.tiles[col][row];
            }
        }
        let wp = self.scorer.active_waypoint();
        snapshot.waypoint = Some(Vec2::new(wp.x, wp.y));
        snapshot
    }

    pub fn observation_into(&self, out: &mut CreatureObservation) -> Result<(), &'static str> {
        let snapshot = self.extract_world_snapshot();
        encode_world_snapshot_into(&snapshot, self.prev_controls, out)
    }

    pub fn step_headless_action(&mut self, action: CreatureAction) -> DuckProgress {
        if self.progress.outcome.is_some() {
            return self.progress;
        }
        let controls = action.as_telemetry_controls();
        let press = controls_to_press(controls);
        // `Sketch::land_or_fall` drops `in_control` once feet pass the lowest
        // metatile row (`y >= 200`) for Cadence search pruning, whereas real
        // SMB1 keeps running player horizontal physics until `$00B5 >= 2`
        // (`y >= 256`). Keep `in_control = true` in dry enemy-free rooms while
        // `y < 256` so falling trajectories match real NES frame-for-frame.
        if self.sketch.y < 256 {
            self.sketch.in_control = true;
        }
        let _ = self.sketch.step(press);
        self.prev_controls = controls;

        // SMB1 NMI `DecTimers` (`$8115`) decrements `$0787` every frame before
        // `GameTimer` (`$B764`) checks `$0787 == 0`, reloads `$18` (24 frames =
        // 0.40 s), and decrements the BCD HUD clock.
        self.timer_ctrl = self.timer_ctrl.saturating_sub(1);
        if self.timer_ctrl == 0 {
            self.timer_ctrl = 0x18;
            self.timer_ticks = self.timer_ticks.saturating_sub(1);
        }

        let next_tick = self.progress.tick.saturating_add(1);
        let (player_pos, _) = self.player_pos_and_vel();
        let top_screen_y = f32::from(self.sketch.y);
        let player_vy = (self.sketch.v_force >> 8) as i8;
        let grounded = self.sketch.float_state == 0;
        // Real SMB1 triggers pit death when `$00B5 >= 2` (`top_screen_y >= 256`),
        // or when the HUD game timer reaches zero.
        let died = self.sketch.y >= 256 || self.timer_ticks == 0;
        let playable = self.sketch.ground.playable_tiles();
        self.progress = self.scorer.step(
            &playable,
            BidirGymStepInput {
                tick: next_tick,
                player_pos,
                top_screen_y,
                player_vy_px_frame: player_vy,
                grounded,
                gameplay_active: true,
                died,
                player_status: 0,
            },
        );
        self.progress
    }

    pub fn tick_sample(&self) -> Option<CreatureTickSample> {
        let (pos, vel) = self.player_pos_and_vel();
        let wp = self.scorer.active_waypoint();
        Some(CreatureTickSample {
            position: pos,
            velocity: vel,
            goal: Vec2::new(wp.x, wp.y),
            radius: SMB_BODY_LENGTH_PX * 0.5,
            grounded: self.sketch.float_state == 0,
            ledge_attached: false,
            wall_jumps: 0,
            wall_slide_ticks: 0,
            wall_sliding: false,
            blast_knocks: 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creature_task::CreatureCase;
    use crate::nes_training::{EpisodeDriver, NesEpisode, smb};
    use spacewars_ai::c3::{C3Genome, C3State};
    use std::path::Path;

    fn load_local_smb_rom() -> Option<Arc<CartridgeImage>> {
        let candidates = [
            std::env::var(smb::ENV_SMB_ROM).ok(),
            std::env::var("SPACEWARS_SMB_ROM").ok(),
            Some("/home/oldman/.config/spacewars/roms/smb.nes".to_string()),
        ];
        for path in candidates.into_iter().flatten() {
            if let Ok(img) = smb::load_rom_path(Path::new(&path)) {
                return Some(img);
            }
        }
        None
    }

    fn max_obs_diff(a: &CreatureObservation, b: &CreatureObservation) -> (f32, &'static str) {
        let mut best = 0.0_f32;
        let mut field = "none";
        let mut check = |d: f32, tag: &'static str| {
            if d > best {
                best = d;
                field = tag;
            }
        };
        for (&x, &y) in a.self_goal.iter().zip(b.self_goal.iter()) {
            check((x - y).abs(), "self_goal");
        }
        for (&x, &y) in a
            .geometry
            .cells
            .as_flattened()
            .iter()
            .zip(b.geometry.cells.as_flattened().iter())
        {
            check((x - y).abs(), "cells");
        }
        for (&x, &y) in a
            .geometry
            .hazard_cells
            .iter()
            .zip(b.geometry.hazard_cells.iter())
        {
            check((x - y).abs(), "hazard_cells");
        }
        for (&x, &y) in a
            .geometry
            .rays
            .as_flattened()
            .iter()
            .zip(b.geometry.rays.as_flattened().iter())
        {
            check((x - y).abs(), "rays");
        }
        for (&x, &y) in a.geometry.nearest.iter().zip(b.geometry.nearest.iter()) {
            check((x - y).abs(), "nearest");
        }
        for (&x, &y) in a
            .objects
            .as_flattened()
            .iter()
            .zip(b.objects.as_flattened().iter())
        {
            check((x - y).abs(), "objects");
        }
        (best, field)
    }

    #[test]
    fn sketch_episode_matches_real_nes_exactly_on_t0_and_t1_closed_loop() {
        let Some(rom) = load_local_smb_rom() else {
            return;
        };
        let body = CreatureCase::NesSmbGym(NesSmbGymCase::seeded(
            0,
            NesSmbGymCoursePattern::GymBasics,
            false,
        ))
        .body_profile();
        let brains: Vec<C3Genome> = (0..4).map(|i| C3Genome::random(77 + i as u64, i)).collect();

        // Test all 4 T0 archetypes and all 4 T1 archetypes in both L->R and R->L directions.
        for pattern in [
            NesSmbGymCoursePattern::GymBasics,
            NesSmbGymCoursePattern::GymRooms,
        ] {
            for seed in 0..4u64 {
                for entrance_right in [false, true] {
                    let case = NesSmbGymCase::seeded(seed, pattern, entrance_right);
                    for (bi, brain) in brains.iter().enumerate() {
                        let mut nes = NesEpisode::new_smb_gym_with_rom(
                            case,
                            EpisodeDriver::External,
                            VideoOutput::Disabled,
                            Arc::clone(&rom),
                        )
                        .unwrap();
                        let mut sk = SmbSketchEpisode::try_new_with_rom(case, Arc::clone(&rom))
                            .unwrap()
                            .expect("T0/T1 rooms must be Sketch-eligible");

                        let mut obs_nes = CreatureObservation::default();
                        let mut obs_sk = CreatureObservation::default();
                        let mut st_nes = C3State::default();
                        let mut st_sk = C3State::default();

                        for tick in 0..600u64 {
                            if nes.progress().outcome.is_some() || sk.progress().outcome.is_some() {
                                break;
                            }
                            nes.observation_into(&mut obs_nes).unwrap();
                            sk.observation_into(&mut obs_sk).unwrap();
                            let (diff, field) = max_obs_diff(&obs_nes, &obs_sk);
                            assert!(
                                diff < 1e-4,
                                "{pattern:?} s={seed} er={entrance_right} b={bi} tick={tick}: \
                                 obs mismatch {diff} in {field} (NES_pos={:?} SK_pos={:?})",
                                nes.tick_sample()
                                    .map(|s| (s.position, s.velocity, s.grounded)),
                                sk.tick_sample()
                                    .map(|s| (s.position, s.velocity, s.grounded)),
                            );

                            let (out_n, cn) = brain.infer_actions(&obs_nes, &mut st_nes).unwrap();
                            let (act_n, _) = CreatureAction::decode(&out_n[..cn], &body);
                            let (out_s, cs) = brain.infer_actions(&obs_sk, &mut st_sk).unwrap();
                            let (act_s, _) = CreatureAction::decode(&out_s[..cs], &body);
                            assert_eq!(
                                act_n.as_telemetry_controls(),
                                act_s.as_telemetry_controls(),
                                "{pattern:?} s={seed} er={entrance_right} b={bi} tick={tick}: action drift"
                            );

                            let pn = nes.step_headless_action(act_n);
                            let ps = sk.step_headless_action(act_s);
                            assert_eq!(
                                pn, ps,
                                "{pattern:?} s={seed} er={entrance_right} b={bi} tick={tick}: DuckProgress drift"
                            );
                        }
                        assert_eq!(
                            nes.progress(),
                            sk.progress(),
                            "{pattern:?} s={seed} er={entrance_right} b={bi}: final progress mismatch"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn sketch_episode_declines_scrolling_tiers_cleanly() {
        let Some(rom) = load_local_smb_rom() else {
            return;
        };
        let t2 = NesSmbGymCase::seeded(1, NesSmbGymCoursePattern::GymScroll, false);
        assert!(
            SmbSketchEpisode::try_new_with_rom(t2, Arc::clone(&rom))
                .unwrap()
                .is_none(),
            "T2 scrolling run must fall back to real NES"
        );
        let t4 = NesSmbGymCase::seeded(1, NesSmbGymCoursePattern::GymRealSlices, false);
        assert!(
            SmbSketchEpisode::try_new_with_rom(t4, Arc::clone(&rom))
                .unwrap()
                .is_none(),
            "T4 real-stage slice must fall back to real NES"
        );
    }

    #[test]
    fn sketch_episode_matches_real_nes_on_t3_overhang_and_positive_clears() {
        let Some(rom) = load_local_smb_rom() else {
            return;
        };

        // 1. Find Small-Mario T3 Overhang Switchback seeds (motif 3, overhang=true, !start_big)
        //    and verify Sketch accepts them while declining Big-Mario & scrolling T3 motifs.
        let mut small_overhang_seeds = Vec::new();
        let mut saw_declined_t3 = false;
        for seed in 0..64u64 {
            let plan = gym::gym_plan(&rom, NesSmbGymCoursePattern::GymCombos, seed, false).unwrap();
            if is_sketch_eligible_gym_plan(&plan) {
                small_overhang_seeds.push(seed);
                if small_overhang_seeds.len() >= 3 {
                    break;
                }
            } else {
                let case = NesSmbGymCase::seeded(seed, NesSmbGymCoursePattern::GymCombos, false);
                assert!(
                    SmbSketchEpisode::try_new_with_rom(case, Arc::clone(&rom))
                        .unwrap()
                        .is_none()
                );
                saw_declined_t3 = true;
            }
        }
        assert!(
            saw_declined_t3,
            "expected non-eligible T3 motifs to fall back"
        );
        assert!(
            !small_overhang_seeds.is_empty(),
            "expected Small-Mario T3 overhang switchback seeds"
        );

        let body = CreatureCase::NesSmbGym(NesSmbGymCase::seeded(
            0,
            NesSmbGymCoursePattern::GymBasics,
            false,
        ))
        .body_profile();
        let mut test_brains: Vec<C3Genome> = (0..3)
            .map(|i| C3Genome::random(303 + i as u64, i))
            .collect();
        // Include a real trained SMB Gym champion if present on this workstation.
        let brain_path = Path::new(
            "/home/oldman/.config/spacewars/training/creature-brains/smb-gym-v3.json.zst",
        );
        if let Ok(compressed) = std::fs::read(brain_path)
            && let Ok(bytes) = zstd::stream::decode_all(compressed.as_slice())
            && let Ok(val) = serde_json::from_slice::<serde_json::Value>(&bytes)
            && let Some(genome_val) = val.get("genome")
            && let Ok(genome_json) = serde_json::to_vec(genome_val)
            && let Ok(champ) = C3Genome::from_json(&genome_json)
        {
            test_brains.push(champ);
        }

        // Verify closed-loop frame-for-frame parity on T3 Small-Mario Overhang Switchbacks
        // (including brick ceiling head-bonks and 2-WP switchback reversals).
        for &seed in &small_overhang_seeds {
            for entrance_right in [false, true] {
                let case =
                    NesSmbGymCase::seeded(seed, NesSmbGymCoursePattern::GymCombos, entrance_right);
                for (bi, brain) in test_brains.iter().enumerate() {
                    let mut nes = NesEpisode::new_smb_gym_with_rom(
                        case,
                        EpisodeDriver::External,
                        VideoOutput::Disabled,
                        Arc::clone(&rom),
                    )
                    .unwrap();
                    let mut sk = SmbSketchEpisode::try_new_with_rom(case, Arc::clone(&rom))
                        .unwrap()
                        .expect("Small-Mario T3 overhang must be Sketch-eligible");
                    let mut obs_nes = CreatureObservation::default();
                    let mut obs_sk = CreatureObservation::default();
                    let mut st_nes = C3State::default();
                    let mut st_sk = C3State::default();
                    for tick in 0..600u64 {
                        if nes.progress().outcome.is_some() || sk.progress().outcome.is_some() {
                            break;
                        }
                        nes.observation_into(&mut obs_nes).unwrap();
                        sk.observation_into(&mut obs_sk).unwrap();
                        let (diff, field) = max_obs_diff(&obs_nes, &obs_sk);
                        assert!(
                            diff < 1e-4,
                            "T3 Overhang s={seed} er={entrance_right} b={bi} tick={tick}: \
                             obs mismatch {diff} in {field} (NES={:?} SK={:?})",
                            nes.tick_sample()
                                .map(|s| (s.position, s.velocity, s.grounded)),
                            sk.tick_sample()
                                .map(|s| (s.position, s.velocity, s.grounded)),
                        );
                        let (out_n, cn) = brain.infer_actions(&obs_nes, &mut st_nes).unwrap();
                        let (act_n, _) = CreatureAction::decode(&out_n[..cn], &body);
                        let (out_s, cs) = brain.infer_actions(&obs_sk, &mut st_sk).unwrap();
                        let (act_s, _) = CreatureAction::decode(&out_s[..cs], &body);
                        assert_eq!(act_n.as_telemetry_controls(), act_s.as_telemetry_controls());
                        let pn = nes.step_headless_action(act_n);
                        let ps = sk.step_headless_action(act_s);
                        assert_eq!(
                            pn, ps,
                            "T3 Overhang s={seed} er={entrance_right} b={bi} tick={tick}: progress drift"
                        );
                    }
                    assert_eq!(nes.progress(), sk.progress());
                }
            }
        }

        // 2. Verify positive clears (ClockDuckOutcome::Exited) on T0 & T1 in both L/R
        //    directions using a goal-directed sprint-and-hop controller driven purely from
        //    observations so Sketch and real NES agree tick-for-tick through the actual clear.
        let mut positive_clears_left = 0usize;
        let mut positive_clears_right = 0usize;
        for pattern in [
            NesSmbGymCoursePattern::GymBasics,
            NesSmbGymCoursePattern::GymRooms,
        ] {
            for seed in 0..8u64 {
                for entrance_right in [false, true] {
                    let case = NesSmbGymCase::seeded(seed, pattern, entrance_right);
                    let mut nes = NesEpisode::new_smb_gym_with_rom(
                        case,
                        EpisodeDriver::External,
                        VideoOutput::Disabled,
                        Arc::clone(&rom),
                    )
                    .unwrap();
                    let mut sk = SmbSketchEpisode::try_new_with_rom(case, Arc::clone(&rom))
                        .unwrap()
                        .unwrap();
                    let mut obs_nes = CreatureObservation::default();
                    let mut obs_sk = CreatureObservation::default();
                    let mut jump_hold = 0u32;
                    for tick in 0..case.visit_ticks() {
                        if nes.progress().outcome.is_some() || sk.progress().outcome.is_some() {
                            break;
                        }
                        nes.observation_into(&mut obs_nes).unwrap();
                        sk.observation_into(&mut obs_sk).unwrap();
                        let (diff, field) = max_obs_diff(&obs_nes, &obs_sk);
                        assert!(
                            diff < 1e-4,
                            "Clear check {pattern:?} s={seed} er={entrance_right} tick={tick}: \
                             obs mismatch {diff} in {field} (NES={:?} SK={:?})",
                            nes.tick_sample()
                                .map(|s| (s.position, s.velocity, s.grounded)),
                            sk.tick_sample()
                                .map(|s| (s.position, s.velocity, s.grounded)),
                        );
                        let dx = obs_nes.self_goal[0];
                        let dy = obs_nes.self_goal[1];
                        let grounded = obs_nes.self_goal[18] > 0.5;
                        let move_milli = if dx > 0.005 {
                            1000
                        } else if dx < -0.005 {
                            -1000
                        } else {
                            0
                        };
                        if grounded
                            && jump_hold == 0
                            && (dy > 0.02 || dx.abs() > 0.04)
                            && tick % 24 == 10
                        {
                            jump_hold = 22;
                        }
                        let jump = if jump_hold > 0 {
                            jump_hold -= 1;
                            true
                        } else {
                            false
                        };
                        let action = CreatureAction::Creature(CreatureControls {
                            move_milli,
                            jump,
                            run: true,
                            dive: false,
                        });
                        let pn = nes.step_headless_action(action);
                        let ps = sk.step_headless_action(action);
                        assert_eq!(
                            pn, ps,
                            "Clear check {pattern:?} s={seed} er={entrance_right} tick={tick}: progress drift"
                        );
                    }
                    assert_eq!(nes.progress(), sk.progress());
                    if nes.progress().outcome == Some(engine_common::ClockDuckOutcome::Exited) {
                        if entrance_right {
                            positive_clears_right += 1;
                        } else {
                            positive_clears_left += 1;
                        }
                    }
                }
            }
        }
        assert!(
            positive_clears_left >= 2 && positive_clears_right >= 2,
            "expected >= 2 verified positive clears in each direction matching real NES tick-for-tick, got L={positive_clears_left} R={positive_clears_right}"
        );
    }
}
