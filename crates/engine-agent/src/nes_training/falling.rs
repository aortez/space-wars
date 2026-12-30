//! `NesGameAdapter` for the bundled MIT-licensed `falling.nes` homebrew cartridge.
//!
//! RAM layout verified directly against `scenarios/falling/assets/falling.nes`:
//! - `$0000`: game state (`0` title, `1` playing, `2` paused, `3` game over)
//! - `$000b`: selected game mode (`0..=2`), `$000c`: difficulty index (`0..=52`)
//! - `$0012` / `$0013`: player X (`0x0d..=0xf6`) and Y (`0x28..=0xa0`, nominal `0x58`)
//! - `$0019`: player lives (starts at `3`, max `9`), `$001a`: post-hit invulnerability timer
//! - `$001b` (high) / `$001c` (low): big-endian 16-bit collected coin score
//! - `$0022..=$0024`: 3 hazard spawn delays (`0` = active)
//! - `$0025..=$0027`: 3 rising hazard bar left-X positions (`32×8` px)
//! - `$0028..=$002a`: 3 rising hazard bar top-Y positions (`0x14..=0xf7` visible)
//! - `$002f` / `$0030` / `$0031`: heart (+1 life) active flag, X, Y (`8×8` px)
//! - `$0032` / `$0033` / `$0034`: coin (+1 score) active flag, X, Y (`8×8` px)

use super::{
    NesGameAdapter,
    polar::{NES_SENSOR_RANGE_PX, NesObject, NesSelfState, SolidBox, encode_observation},
};
use crate::creature_task::{CreatureAction, CreatureTickSample};
use engine_common::{
    ClockDuckOutcome, NativeVideoCrop, NesFallingCoursePattern, brain_controls::CreatureControls,
};
use engine_core::Vec2;
use engine_nes::{CartridgeImage, ControllerButtons, FRAME_HEIGHT, FrameInput, NesMachine};
use engine_rapier::world::polar::policy::{CreatureObservation, ObjectKind};
use scenario_clock::duck_training::DuckProgress;
use scenario_falling::{FALLING_ROM, FALLING_ROM_IDENTITY, FALLING_VISIBLE_CROP};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, OnceLock};

pub const FALLING_BODY_LENGTH_PX: f32 = 16.0;
const FALLING_STAGE_TICKS: u64 = 300; // 5 seconds per survival milestone.

const ADDR_GAME_STATE: usize = 0x00;
const ADDR_DIFFICULTY: usize = 0x0c;
const ADDR_PLAYER_X: usize = 0x12;
const ADDR_PLAYER_Y: usize = 0x13;
const ADDR_PLAYER_LIVES: usize = 0x19;
const ADDR_INVULN_TIMER: usize = 0x1a;
const ADDR_SCORE_HI: usize = 0x1b;
const ADDR_SCORE_LO: usize = 0x1c;
const ADDR_HAZARD_DELAY: usize = 0x22;
const ADDR_HAZARD_X: usize = 0x25;
const ADDR_HAZARD_Y: usize = 0x28;
const ADDR_HEART_ACTIVE: usize = 0x2f;
const ADDR_HEART_X: usize = 0x30;
const ADDR_HEART_Y: usize = 0x31;
const ADDR_COIN_ACTIVE: usize = 0x32;
const ADDR_COIN_X: usize = 0x33;
const ADDR_COIN_Y: usize = 0x34;

const HAZARD_WIDTH_PX: f32 = 32.0;
const HAZARD_HEIGHT_PX: f32 = 8.0;
const PLAYFIELD_LEFT_PX: f32 = 5.0;
const PLAYFIELD_RIGHT_PX: f32 = 251.0;
const SCREEN_H: f32 = FRAME_HEIGHT as f32;

// Exact 8.8 fixed-point speed tables from `falling.nes` PRG-ROM ($da35..$db72).
const PRG_OFFSET_PLAYER_SPD_HI: usize = 0x5a35;
const PRG_OFFSET_PLAYER_SPD_LO: usize = 0x5a6a;
const PRG_OFFSET_PLAT_SPD_HI: usize = 0x5a9f;
const PRG_OFFSET_PLAT_SPD_LO: usize = 0x5ad4;
const PRG_OFFSET_ITEM_SPD_HI: usize = 0x5b09;
const PRG_OFFSET_ITEM_SPD_LO: usize = 0x5b3e;
const SPEED_TABLE_LEN: usize = 53;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NesFallingCase {
    pub seed: u64,
    pub pattern: NesFallingCoursePattern,
    /// Selects a second independent deterministic RNG phase offset for the
    /// same case seed so paired fitness rewards consistent survival across two
    /// distinct hazard sequences without altering or mirroring NES senses.
    pub entrance_right: bool,
    pub width: u16,
    pub height: u16,
}

impl NesFallingCase {
    pub const fn seeded(seed: u64, pattern: NesFallingCoursePattern, entrance_right: bool) -> Self {
        Self {
            seed,
            pattern,
            entrance_right,
            width: FALLING_VISIBLE_CROP.width as u16,
            height: FALLING_VISIBLE_CROP.height as u16,
        }
    }

    pub const fn visit_ticks(self) -> u64 {
        self.pattern.visit_ticks()
    }
}

/// Returns the verified embedded `falling.nes` cartridge image.
pub fn cartridge_image() -> Result<Arc<CartridgeImage>, &'static str> {
    static IMAGE: OnceLock<Result<Arc<CartridgeImage>, &'static str>> = OnceLock::new();
    IMAGE
        .get_or_init(|| {
            let image = CartridgeImage::parse(FALLING_ROM)
                .map_err(|_| "embedded falling.nes failed iNES parse")?;
            if image.identity() != FALLING_ROM_IDENTITY {
                return Err("embedded falling.nes identity mismatch");
            }
            Ok(Arc::new(image))
        })
        .clone()
}

fn rom_speed_px_per_sec(hi_off: usize, lo_off: usize, difficulty: u8) -> f32 {
    let idx = usize::from(difficulty).min(SPEED_TABLE_LEN - 1);
    let prg = &FALLING_ROM[16..16 + 32_768];
    let hi = f32::from(prg[hi_off + idx]);
    let lo = f32::from(prg[lo_off + idx]) / 256.0;
    (hi + lo) * 60.0
}

#[inline]
fn screen_to_world_y(screen_y: f32) -> f32 {
    SCREEN_H - screen_y
}

#[derive(Debug, Clone)]
pub struct FallingAdapter {
    pattern: NesFallingCoursePattern,
    prev_pos: Option<Vec2>,
    velocity: Vec2,
}

impl FallingAdapter {
    pub fn new(pattern: NesFallingCoursePattern) -> Self {
        Self {
            pattern,
            prev_pos: None,
            velocity: Vec2::ZERO,
        }
    }

    /// Falling only reads horizontal movement during gameplay (NES A/B are
    /// unused by the cartridge), so `move_milli` drives Left/Right while `jump`
    /// remains a declared compatibility slot for `BrainBinding::creature()`.
    pub fn controls_to_nes_buttons(controls: CreatureControls) -> ControllerButtons {
        let mut buttons = ControllerButtons::NONE;
        if controls.move_milli < -250 {
            buttons |= ControllerButtons::LEFT;
        } else if controls.move_milli > 250 {
            buttons |= ControllerButtons::RIGHT;
        }
        buttons
    }

    fn player_pos(ram: &[u8]) -> Vec2 {
        let px = f32::from(ram[ADDR_PLAYER_X]);
        // Player sprite spans [py - 32, py]; feet/collision center sits near py - 8.
        let py = screen_to_world_y(f32::from(ram[ADDR_PLAYER_Y]) - 8.0);
        Vec2::new(px, py)
    }

    fn player_score(ram: &[u8]) -> u16 {
        u16::from_be_bytes([ram[ADDR_SCORE_HI], ram[ADDR_SCORE_LO]])
    }

    fn collect_world(
        ram: &[u8],
        player_pos: Vec2,
    ) -> (Vec<SolidBox>, Vec<NesObject>, Vec2, Vec2, f32) {
        let diff = ram[ADDR_DIFFICULTY];
        let player_top_speed =
            rom_speed_px_per_sec(PRG_OFFSET_PLAYER_SPD_HI, PRG_OFFSET_PLAYER_SPD_LO, diff);
        let plat_speed = rom_speed_px_per_sec(PRG_OFFSET_PLAT_SPD_HI, PRG_OFFSET_PLAT_SPD_LO, diff);
        let item_speed = rom_speed_px_per_sec(PRG_OFFSET_ITEM_SPD_HI, PRG_OFFSET_ITEM_SPD_LO, diff);

        let mut solids = Vec::with_capacity(5);
        // Enclosing shaft walls so polar rays/cells report exact wall proximity.
        solids.push(SolidBox {
            min_x: -16.0,
            min_y: 0.0,
            max_x: PLAYFIELD_LEFT_PX,
            max_y: SCREEN_H,
            vx: 0.0,
            vy: 0.0,
        });
        solids.push(SolidBox {
            min_x: PLAYFIELD_RIGHT_PX,
            min_y: 0.0,
            max_x: 272.0,
            max_y: SCREEN_H,
            vx: 0.0,
            vy: 0.0,
        });

        let mut objects = Vec::with_capacity(6);
        for i in 0..3 {
            let delay = ram[ADDR_HAZARD_DELAY + i];
            let hy = ram[ADDR_HAZARD_Y + i];
            if delay != 0 || !(0x14..0xf8).contains(&hy) {
                continue;
            }
            let hx = f32::from(ram[ADDR_HAZARD_X + i]);
            let hy_f = f32::from(hy);
            let min_y = screen_to_world_y(hy_f + HAZARD_HEIGHT_PX);
            let max_y = screen_to_world_y(hy_f);
            solids.push(SolidBox {
                min_x: hx,
                min_y,
                max_x: hx + HAZARD_WIDTH_PX,
                max_y,
                vx: 0.0,
                vy: plat_speed,
            });
            objects.push(NesObject {
                kind: ObjectKind::OtherSolid,
                position: Vec2::new(hx + HAZARD_WIDTH_PX * 0.5, (min_y + max_y) * 0.5),
                velocity: Vec2::new(0.0, plat_speed),
                radius: 16.0,
                hazard_radius: 20.0,
                hazard_enabled: true,
                active_frame: false,
            });
        }

        let mut goal = Vec2::new(128.0, player_pos.y);
        let mut goal_velocity = Vec2::ZERO;
        let mut has_coin_goal = false;

        if ram[ADDR_COIN_ACTIVE] != 0 && (0x14..0xf0).contains(&ram[ADDR_COIN_Y]) {
            let pos = Vec2::new(
                f32::from(ram[ADDR_COIN_X]) + 4.0,
                screen_to_world_y(f32::from(ram[ADDR_COIN_Y]) + 4.0),
            );
            let vel = Vec2::new(0.0, item_speed);
            objects.push(NesObject {
                kind: ObjectKind::ClockExit,
                position: pos,
                velocity: vel,
                radius: 8.0,
                hazard_radius: 0.0,
                hazard_enabled: false,
                active_frame: false,
            });
            if pos.y <= player_pos.y + 24.0 {
                goal = pos;
                goal_velocity = vel;
                has_coin_goal = true;
            }
        }

        if ram[ADDR_HEART_ACTIVE] != 0 && (0x14..0xf0).contains(&ram[ADDR_HEART_Y]) {
            let pos = Vec2::new(
                f32::from(ram[ADDR_HEART_X]) + 4.0,
                screen_to_world_y(f32::from(ram[ADDR_HEART_Y]) + 4.0),
            );
            let vel = Vec2::new(0.0, item_speed);
            objects.push(NesObject {
                kind: ObjectKind::ClockEntrance,
                position: pos,
                velocity: vel,
                radius: 8.0,
                hazard_radius: 0.0,
                hazard_enabled: false,
                active_frame: false,
            });
            if !has_coin_goal && ram[ADDR_PLAYER_LIVES] < 3 && pos.y <= player_pos.y + 24.0 {
                goal = pos;
                goal_velocity = vel;
            }
        }

        (solids, objects, goal, goal_velocity, player_top_speed)
    }

    pub fn observe_machine_into(
        &self,
        machine: &NesMachine,
        tick: u64,
        prev_controls: CreatureControls,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        let ram = machine.bus().ram();
        let player_pos = Self::player_pos(ram);
        let (solids, objects, goal, goal_velocity, top_speed) =
            Self::collect_world(ram, player_pos);
        let max_ticks = self.pattern.visit_ticks();
        let remaining_seconds = max_ticks.saturating_sub(tick) as f32 / 60.0;
        let lives = ram[ADDR_PLAYER_LIVES];
        let invuln = ram[ADDR_INVULN_TIMER];
        let state = NesSelfState {
            origin: player_pos,
            velocity: self.velocity,
            goal,
            goal_velocity,
            gravity: Vec2::new(0.0, -18.0 * FALLING_BODY_LENGTH_PX),
            remaining_seconds,
            health_fraction: (f32::from(lives) / 3.0).clamp(0.0, 1.0),
            grounded: false,
            energy_fraction: if invuln > 0 { 0.0 } else { 1.0 },
            body_length: FALLING_BODY_LENGTH_PX,
            sensor_range: NES_SENSOR_RANGE_PX,
            width: 16.0,
            height: 24.0,
            top_speed,
            jump_height: 0.0,
            can_run: false,
            can_dive: false,
            prev_controls,
        };
        encode_observation(&state, &solids, &objects, out)
    }
}

impl NesGameAdapter for FallingAdapter {
    fn name(&self) -> &'static str {
        "nes-falling"
    }

    fn body_length_px(&self) -> f32 {
        FALLING_BODY_LENGTH_PX
    }

    fn visible_crop(&self) -> NativeVideoCrop {
        FALLING_VISIBLE_CROP
    }

    fn max_ticks(&self) -> u64 {
        self.pattern.visit_ticks()
    }

    fn boot_cache_key(&self, seed: u64, variant: u8) -> u64 {
        // RNG phase depends only on wait_frames (0..97) and game_mode (0..=2).
        let wait = title_wait_frames(seed, variant) as u64;
        (u64::from(self.pattern.game_mode()) << 16) | wait
    }

    fn controls_to_buttons(&self, action: CreatureAction) -> ControllerButtons {
        Self::controls_to_nes_buttons(action.as_telemetry_controls())
    }

    fn boot_to_gameplay(
        &self,
        machine: &mut NesMachine,
        seed: u64,
        variant: u8,
    ) -> Result<(), String> {
        let mut seq = machine.last_applied_input().sequence_id.wrapping_add(1);
        fn step_frames(
            machine: &mut NesMachine,
            seq: &mut u64,
            buttons: ControllerButtons,
            frames: usize,
        ) -> Result<(), String> {
            for _ in 0..frames {
                machine
                    .run_frame_with_input(FrameInput::new(*seq, [buttons, ControllerButtons::NONE]))
                    .map_err(|e| e.to_string())?;
                *seq = seq.wrapping_add(1);
            }
            Ok(())
        }

        // Let the cartridge finish power-on initialization and enter title screen.
        step_frames(machine, &mut seq, ControllerButtons::NONE, 14)?;
        for _ in 0..self.pattern.game_mode() {
            step_frames(machine, &mut seq, ControllerButtons::DOWN, 2)?;
            step_frames(machine, &mut seq, ControllerButtons::NONE, 3)?;
        }
        // Advance the game's per-NMI 16-bit LFSR RNG to a seed-specific phase.
        step_frames(
            machine,
            &mut seq,
            ControllerButtons::NONE,
            title_wait_frames(seed, variant),
        )?;
        step_frames(machine, &mut seq, ControllerButtons::START, 2)?;
        for _ in 0..30 {
            if machine.bus().ram()[ADDR_GAME_STATE] == 1 {
                return Ok(());
            }
            step_frames(machine, &mut seq, ControllerButtons::NONE, 1)?;
        }
        if machine.bus().ram()[ADDR_GAME_STATE] == 1 {
            Ok(())
        } else {
            Err("falling.nes did not enter active gameplay after pressing Start".into())
        }
    }

    fn is_gameplay_active(&self, machine: &NesMachine) -> bool {
        let ram = machine.bus().ram();
        ram[ADDR_GAME_STATE] == 1 && ram[ADDR_PLAYER_LIVES] > 0
    }

    fn reset_episode_tracker(&mut self, machine: &NesMachine) {
        self.prev_pos = Some(Self::player_pos(machine.bus().ram()));
        self.velocity = Vec2::ZERO;
    }

    fn update_after_step(
        &mut self,
        machine: &NesMachine,
        tick: u64,
        _action: CreatureAction,
    ) -> DuckProgress {
        let ram = machine.bus().ram();
        let pos = Self::player_pos(ram);
        if let Some(prev) = self.prev_pos {
            self.velocity = (pos - prev) * 60.0;
        }
        self.prev_pos = Some(pos);

        let lives = ram[ADDR_PLAYER_LIVES];
        let score = Self::player_score(ram);
        let dead = ram[ADDR_GAME_STATE] == 3 || lives == 0;
        let max_ticks = self.pattern.visit_ticks();
        let survived = !dead && tick >= max_ticks;
        let outcome = if dead {
            Some(ClockDuckOutcome::Fell)
        } else if survived {
            Some(ClockDuckOutcome::Exited)
        } else {
            None
        };
        let stages = (tick / FALLING_STAGE_TICKS) as u32;
        let stage_milli = if survived {
            1000
        } else {
            (((tick % FALLING_STAGE_TICKS) * 1000) / FALLING_STAGE_TICKS) as u32
        };
        DuckProgress {
            tick,
            crossings: stages,
            crossing_milli: stage_milli,
            cleared: u32::from(score),
            crossing_cleared: u32::from(score),
            gap_reached: lives >= 3,
            landings: u32::from(lives),
            outcome,
            portal_course: false,
        }
    }

    fn observe_into(
        &self,
        machine: &NesMachine,
        tick: u64,
        prev_action: CreatureAction,
        out: &mut CreatureObservation,
    ) -> Result<(), &'static str> {
        let prev_controls = match prev_action {
            CreatureAction::Creature(c) => c,
            other => other.as_telemetry_controls(),
        };
        self.observe_machine_into(machine, tick, prev_controls, out)
    }

    fn secondary_posture(&self, machine: &NesMachine) -> bool {
        machine.bus().ram()[ADDR_INVULN_TIMER] > 0
    }

    fn tick_sample(&self, machine: &NesMachine) -> Option<CreatureTickSample> {
        let ram = machine.bus().ram();
        let pos = Self::player_pos(ram);
        let (_, _, goal, _, _) = Self::collect_world(ram, pos);
        Some(CreatureTickSample {
            position: pos,
            velocity: self.velocity,
            goal,
            radius: FALLING_BODY_LENGTH_PX * 0.5,
            grounded: false,
            ledge_attached: false,
            wall_jumps: 0,
            wall_slide_ticks: 0,
            wall_sliding: false,
            blast_knocks: 0,
        })
    }

    fn scripted_controls(&self, machine: &NesMachine) -> CreatureAction {
        let ram = machine.bus().ram();
        let px = f32::from(ram[ADDR_PLAYER_X]);
        let py = f32::from(ram[ADDR_PLAYER_Y]);
        let diff = ram[ADDR_DIFFICULTY];
        let player_speed_frame =
            rom_speed_px_per_sec(PRG_OFFSET_PLAYER_SPD_HI, PRG_OFFSET_PLAYER_SPD_LO, diff) / 60.0;
        let plat_speed_frame =
            rom_speed_px_per_sec(PRG_OFFSET_PLAT_SPD_HI, PRG_OFFSET_PLAT_SPD_LO, diff) / 60.0;

        // Collect all upcoming hazard bars below the player with their exact
        // collision horizontal span `[hx - 8, hx + 40]` plus a safety buffer.
        let mut bars: Vec<(f32, f32, f32)> = Vec::with_capacity(3);
        for i in 0..3 {
            let delay = ram[ADDR_HAZARD_DELAY + i];
            let hy = ram[ADDR_HAZARD_Y + i];
            if delay != 0 || !(0x14..0xf8).contains(&hy) {
                continue;
            }
            let dy = f32::from(hy) - py;
            if dy < -10.0 {
                continue;
            }
            let hx = f32::from(ram[ADDR_HAZARD_X + i]);
            let t_impact = (dy.max(0.0) / plat_speed_frame.max(0.5)).max(1.0);
            bars.push((t_impact, hx - 12.0, hx + HAZARD_WIDTH_PX + 12.0));
        }
        bars.sort_by(|a, b| a.0.total_cmp(&b.0));

        // Optional coin/heart attraction point when safe.
        let attract_x = if ram[ADDR_COIN_ACTIVE] != 0
            && (0x14..0xf0).contains(&ram[ADDR_COIN_Y])
            && f32::from(ram[ADDR_COIN_Y]) >= py - 8.0
        {
            f32::from(ram[ADDR_COIN_X]) + 4.0
        } else if ram[ADDR_HEART_ACTIVE] != 0
            && ram[ADDR_PLAYER_LIVES] < 3
            && (0x14..0xf0).contains(&ram[ADDR_HEART_Y])
            && f32::from(ram[ADDR_HEART_Y]) >= py - 8.0
        {
            f32::from(ram[ADDR_HEART_X]) + 4.0
        } else {
            128.0
        };

        // Score candidate X positions across the shaft by survival safety across
        // all approaching bars (requiring reachability before the nearest bar
        // arrives), then proximity to the coin/center and current X.
        let mut best_x = px;
        let mut best_score = f32::NEG_INFINITY;
        for step in 0..=55 {
            let x = 16.0 + step as f32 * 4.0;
            let travel_frames = (x - px).abs() / player_speed_frame.max(0.5);
            let mut score = 0.0_f32;
            for &(t_impact, left, right) in &bars {
                let inside = x >= left && x <= right;
                let clearance = if inside {
                    -((x - left).min(right - x) + 1.0)
                } else {
                    (left - x).max(x - right)
                };
                if inside {
                    score -= 10_000.0 / t_impact;
                } else {
                    score += clearance.min(36.0) / (t_impact * 0.25 + 1.0);
                }
                // Strongly prefer targets reachable before this bar arrives.
                if travel_frames > t_impact * 0.9 {
                    score -= 2_000.0 / t_impact;
                }
            }
            // Prefer central positions (avoid getting pinned against walls) and
            // gentle attraction toward coins/hearts when safe.
            score -= (x - 128.0).abs() * 0.08;
            score -= (x - attract_x).abs() * 0.12;
            score -= (x - px).abs() * 0.05;
            if score > best_score {
                best_score = score;
                best_x = x;
            }
        }

        let dx = best_x - px;
        let move_milli = if dx < -2.0 {
            -1000
        } else if dx > 2.0 {
            1000
        } else {
            0
        };
        CreatureAction::Creature(CreatureControls {
            move_milli,
            jump: false,
            run: false,
            dive: false,
        })
    }
}

fn title_wait_frames(seed: u64, variant: u8) -> usize {
    let mixed = seed
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(u64::from(variant).wrapping_mul(1_442_695_040_888_963_407))
        .wrapping_add(1);
    4 + ((mixed >> 32) % 97) as usize
}
