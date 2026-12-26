use super::{
    FallingAdapter, NesEpisode, NesFallingCase, NesSmbCase, SmbAdapter,
    smb::{self, SmbTileKind},
};
use crate::{
    creature_task::{CreatureCase, EpisodeDriver},
    duck_recipe::{self, Reference},
    trainer::{Trainer, TrainerConfig},
};
use engine_common::{
    ClockDuckOutcome, CoursePattern, CreatureTask, NesFallingCoursePattern, NesSmbCoursePattern,
    brain_controls::CreatureControls,
};
use engine_nes::{ControllerButtons, VideoOutput, test_rom::NromBuilder};
use engine_rapier::world::polar::policy::{CreatureObservation, ObjectKind};
use spacewars_ai::c3::{C3Genome, C3State};
use std::sync::Arc;

#[test]
fn falling_episode_boots_deterministically_and_matches_headless_and_video_hashes() {
    let case = NesFallingCase::seeded(42, NesFallingCoursePattern::FallingSurvive, false);
    let mut headless =
        NesEpisode::new_falling(case, EpisodeDriver::External, VideoOutput::Disabled).unwrap();
    let mut video =
        NesEpisode::new_falling(case, EpisodeDriver::External, VideoOutput::Enabled).unwrap();

    assert!(headless.controls_active());
    assert!(video.native_video_frame().is_some());
    assert!(headless.native_video_frame().is_none());
    assert_eq!(
        headless.machine().state_hash(),
        video.machine().state_hash(),
        "cached headless rollback boot and full video boot must match bit-for-bit"
    );

    let mut obs_a = CreatureObservation::default();
    let mut obs_b = CreatureObservation::default();
    for tick in 0..90 {
        let ctrl = CreatureControls {
            move_milli: if (tick / 20) % 2 == 0 { 1000 } else { -1000 },
            jump: false,
            run: false,
            dive: false,
        };
        headless.observation_into(&mut obs_a).unwrap();
        video.observation_into(&mut obs_b).unwrap();
        assert_eq!(obs_a, obs_b);
        let pa = headless.step(ctrl);
        let pb = video.step(ctrl);
        assert_eq!(pa, pb);
    }
    assert_eq!(
        headless.machine().state_hash(),
        video.machine().state_hash()
    );
    assert!(video.native_video_frame().unwrap().has_valid_layout());
}

#[test]
fn falling_polar_observation_populates_walls_hazards_and_c3_inference() {
    let case = NesFallingCase::seeded(7, NesFallingCoursePattern::FallingSurvive, false);
    let mut ep =
        NesEpisode::new_falling(case, EpisodeDriver::Scripted, VideoOutput::Disabled).unwrap();
    let genome = C3Genome::random(11, 0);
    let mut state = C3State::default();
    let mut obs = CreatureObservation::default();

    let mut saw_hazard_object = false;
    let mut saw_ray_hit = false;
    for _ in 0..180 {
        ep.observation_into(&mut obs).unwrap();
        assert_eq!(obs.geometry.cells.len(), 23 * 64);
        assert_eq!(obs.geometry.rays.len(), 128);
        assert!(obs.values().all(f32::is_finite));
        if obs.geometry.rays.iter().any(|r| r[0] > 0.5) {
            saw_ray_hit = true;
        }
        if obs
            .objects
            .iter()
            .any(|row| row[0] > 0.5 && row[ObjectKind::OtherSolid as usize] > 0.5 && row[16] > 0.5)
        {
            saw_hazard_object = true;
        }
        let out = genome.infer(&obs, &mut state).unwrap();
        assert!(out.iter().all(|v| (-1.0..=1.0).contains(v)));
        if ep.step(CreatureControls::default()).outcome.is_some() {
            break;
        }
    }
    assert!(
        saw_ray_hit,
        "shaft walls and bars must register on polar depth rays"
    );
    assert!(
        saw_hazard_object,
        "rising hazard bars must appear as hazard-flagged object slots"
    );
}

#[test]
fn falling_scripted_reference_and_case_serde_roundtrip() {
    let case = CreatureCase::NesFalling(NesFallingCase::seeded(
        3,
        NesFallingCoursePattern::FallingSurvive,
        false,
    ));
    let json = serde_json::to_string(&case).unwrap();
    let decoded: CreatureCase = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded, case);
    assert_eq!(decoded.task(), CreatureTask::NesFalling);

    let scripted = duck_recipe::run_reference(case, Reference::Scripted, false).unwrap();
    assert_eq!(
        scripted.progress.outcome,
        Some(ClockDuckOutcome::Exited),
        "scripted Falling reference should survive the full 30s tier (reached tick {})",
        scripted.progress.tick
    );
    assert_eq!(scripted.progress.tick, 1_800);
    assert_eq!(scripted.score.exits, 1);

    let genome = C3Genome::random(5, 0);
    let visit = duck_recipe::run_model(case, &genome, true).unwrap();
    visit.validate_replay().unwrap();
}

#[test]
fn falling_trainer_runs_generations_and_resumes_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let run_dir = dir.path().join("falling-run");
    let mut cfg = TrainerConfig::nes_falling();
    cfg.population = 4;
    cfg.generations = 2;
    cfg.cases_per_generation = 1;
    cfg.workers = 2;
    cfg.auto_curriculum = false;
    cfg.case_mix = vec![CoursePattern::NesFalling(
        NesFallingCoursePattern::FallingSurvive,
    )];

    let mut trainer = Trainer::new(cfg, run_dir.clone()).unwrap();
    let g1 = trainer.run_generation().unwrap();
    assert_eq!(g1.summary().generation, 1);
    assert_eq!(g1.summary().config.task, CreatureTask::NesFalling);
    assert!(g1.best.case.task() == CreatureTask::NesFalling);
    drop(trainer);

    let mut resumed = Trainer::resume(run_dir).unwrap();
    let g2 = resumed.run_generation().unwrap();
    assert_eq!(g2.summary().generation, 2);
}

#[test]
fn smb_synthetic_ram_encoder_projects_tiles_enemies_powerup_and_flagpole() {
    let mut ram = [0_u8; 0x800];
    // Mario standing at world X = 64 (page 0, x = 64), Y = 176 (row 9), small, grounded.
    ram[0x000e] = 0x08;
    ram[0x001d] = 0x00;
    ram[0x006d] = 0;
    ram[0x0086] = 64;
    ram[0x00b5] = 1;
    ram[0x00ce] = 176;
    ram[0x071a] = 0;
    ram[0x071c] = 0;
    ram[0x075a] = 2;
    ram[0x0770] = 1;
    ram[0x0772] = 3;

    // Solid ground along rows 11 and 12 of screen 0 ($0500 + row * 16 + col), with a pit at cols 7..9.
    for row in [11, 12] {
        for col in 0..16 {
            if !(7..=8).contains(&col) {
                ram[0x0500 + row * 16 + col] = 0x54;
            }
        }
    }
    // Hidden invisible block at row 8, col 5 should NOT leak as solid.
    ram[0x0500 + 8 * 16 + 5] = 0x5f;
    // Floating coin at row 7, col 6.
    ram[0x0500 + 7 * 16 + 6] = 0xc2;
    // Flagpole at row 5, col 14.
    ram[0x0500 + 5 * 16 + 14] = 0x24;

    // Active Goomba enemy ahead at x = 128, y = 176 (y_hi = 1) moving left.
    ram[0x000f] = 1;
    ram[0x0016] = 0x06;
    ram[0x001e] = 0x00;
    ram[0x006e] = 0;
    ram[0x0087] = 128;
    ram[0x00b6] = 1;
    ram[0x00cf] = 176;
    ram[0x0058] = (-8_i8) as u8;

    // Active powerup mushroom at x = 96, y = 144 (y_hi = 1), object ID 0x2e.
    ram[0x0014] = 1;
    ram[0x001b] = 0x2e;
    ram[0x0073] = 0;
    ram[0x008c] = 96;
    ram[0x00bb] = 1;
    ram[0x00d4] = 144;

    let adapter = SmbAdapter::new(NesSmbCoursePattern::Smb1_1);
    let mut obs = CreatureObservation::default();
    adapter
        .encode_ram_into(&ram, 10, CreatureControls::default(), &mut obs)
        .unwrap();

    assert!(obs.values().all(f32::is_finite));
    assert_eq!(obs.geometry.cells.len(), 23 * 64);
    assert_eq!(obs.geometry.rays.len(), 128);
    assert!(
        obs.self_goal[18] > 0.5,
        "Mario should be observed as grounded"
    );
    assert!(
        obs.self_goal[25] > 0.5 && obs.self_goal[26] > 0.5,
        "SMB exposes run and dive"
    );
    assert!(
        obs.geometry.rays.iter().any(|r| r[0] > 0.5),
        "ground floor tiles must be hit by downward polar rays"
    );
    // Small Mario standing on row 11 (ground top = screen Y 208 -> world Y 32)
    // has sprite top `$00CE = 176`, so center is `176 + 24 = 200` (world Y = 40),
    // exactly 8 px (0.5 body lengths) above the ground surface.
    assert!(
        obs.geometry.nearest[0] > 0.5,
        "nearest ground contact must be reported"
    );
    let nearest_bl = obs.geometry.nearest[1] * 37.5;
    assert!(
        (nearest_bl - 0.5).abs() < 0.05,
        "Small Mario center must sit 0.5 bl (8 px) above row-11 ground, got {nearest_bl:.3} bl"
    );

    // High jump above the top of the screen (`$00B5 = 0, $00CE = 248` -> signed screen Y = -8)
    // must keep Mario high above the floor instead of wrapping to the bottom pit.
    ram[0x00b5] = 0;
    ram[0x00ce] = 248;
    let mut high_obs = CreatureObservation::default();
    adapter
        .encode_ram_into(&ram, 11, CreatureControls::default(), &mut high_obs)
        .unwrap();
    // Nearest solid ground (world Y = 32) is far below Mario (world Y = 240 - (-8 + 24) = 224),
    // so nearest relative Y (`nearest[3]`) must be negative (~ -192 / 600 = -0.32).
    assert!(
        high_obs.geometry.nearest[3] < -0.25,
        "off-screen high jump must place ground well below Mario, got rel_y={}",
        high_obs.geometry.nearest[3]
    );
    // Flagpole (ClockExit), coin (ClockEntrance), powerup (Planet), and enemy (OtherSolid hazard)
    // must all appear in the object list.
    assert!(
        obs.objects
            .iter()
            .any(|r| r[0] > 0.5 && r[ObjectKind::ClockExit as usize] > 0.5)
    );
    assert!(
        obs.objects
            .iter()
            .any(|r| r[0] > 0.5 && r[ObjectKind::ClockEntrance as usize] > 0.5)
    );
    assert!(
        obs.objects
            .iter()
            .any(|r| r[0] > 0.5 && r[ObjectKind::Planet as usize] > 0.5)
    );
    assert!(
        obs.objects
            .iter()
            .any(|r| r[0] > 0.5 && r[ObjectKind::OtherSolid as usize] > 0.5 && r[16] > 0.5)
    );

    // Verify hidden block classification stays empty.
    assert_eq!(smb::classify_metatile(0x5f), SmbTileKind::Empty);
    assert_eq!(smb::classify_metatile(0x54), SmbTileKind::Solid);
    assert_eq!(smb::classify_metatile(0xc2), SmbTileKind::Coin);
    assert_eq!(smb::classify_metatile(0x24), SmbTileKind::Flagpole);

    // Verify C3Genome runs cleanly on SMB observation.
    let genome = C3Genome::random(21, 0);
    let mut state = C3State::default();
    let out = genome.infer(&obs, &mut state).unwrap();
    assert!(out.iter().all(|v| (-1.0..=1.0).contains(v)));
}

#[test]
fn smb_progress_tracks_distance_stall_death_and_flagpole_clear() {
    let mut ram = [0_u8; 0x800];
    ram[0x000e] = 0x08;
    ram[0x006d] = 0;
    ram[0x0086] = 40;
    ram[0x00b5] = 1;
    ram[0x075a] = 2;
    ram[0x0770] = 1;
    ram[0x0772] = 3;

    let mut adapter = SmbAdapter::new(NesSmbCoursePattern::Smb1_1);
    let p0 = adapter.update_from_ram(&ram, 1);
    assert_eq!(p0.outcome, None);

    // Advance 600 px -> crosses 1 checkpoint (512 px) + 88 px remainder.
    ram[0x006d] = 2;
    ram[0x0086] = 128; // 640 - 40 = 600 px (Wait: initial start_x=0 unless reset_episode_tracker)
    let p1 = adapter.update_from_ram(&ram, 60);
    assert_eq!(p1.outcome, None);
    assert_eq!(p1.crossings, 1);
    assert!(p1.crossing_milli > 0);

    // Touch flagpole ($001d = 3) -> Exited!
    ram[0x001d] = 3;
    let p_clear = adapter.update_from_ram(&ram, 120);
    assert_eq!(p_clear.outcome, Some(ClockDuckOutcome::Exited));

    // Separate run: fall into pit ($00b5 = 2) -> Fell!
    let mut pit_adapter = SmbAdapter::new(NesSmbCoursePattern::Smb1_1);
    ram[0x001d] = 0;
    ram[0x00b5] = 2;
    let p_dead = pit_adapter.update_from_ram(&ram, 90);
    assert_eq!(p_dead.outcome, Some(ClockDuckOutcome::Fell));

    // Separate run: stall for 240 active gameplay frames with zero movement -> TimedOut!
    let mut stall_adapter = SmbAdapter::new(NesSmbCoursePattern::Smb1_1);
    ram[0x00b5] = 1;
    ram[0x006d] = 0;
    ram[0x0086] = 40;
    let mut p_stall = stall_adapter.update_from_ram(&ram, 1);
    for t in 2..=241 {
        p_stall = stall_adapter.update_from_ram(&ram, t);
        if p_stall.outcome.is_some() {
            break;
        }
    }
    assert_eq!(p_stall.outcome, Some(ClockDuckOutcome::TimedOut));
}

#[test]
fn smb_tier2_survives_level_transition_and_tracks_075c_without_double_offset() {
    let mut ram = [0_u8; 0x800];
    ram[0x000e] = 0x08;
    ram[0x006d] = 0;
    ram[0x0086] = 40;
    ram[0x00b5] = 1;
    ram[0x075a] = 2;
    ram[0x075c] = 0; // LevelNumber = 1-1
    ram[0x075f] = 0; // WorldNumber = 1
    ram[0x0760] = 0; // AreaNumber = 0
    ram[0x0770] = 1;
    ram[0x0772] = 3;

    let mut adapter = SmbAdapter::new(NesSmbCoursePattern::Smb1_2);
    let _ = adapter.update_from_ram(&ram, 1);

    // Reach end of World 1-1 (`x = 3160`).
    ram[0x006d] = (3160 / 256) as u8;
    ram[0x0086] = (3160 % 256) as u8;
    let p_end_1_1 = adapter.update_from_ram(&ram, 100);
    assert_eq!(p_end_1_1.outcome, None);

    // Simulate 400 frames of flagpole slide, castle walk, and World 1-2 title card
    // (exceeding the 240-frame stall threshold while `is_ram_gameplay_active` is false).
    ram[0x000e] = 0x04;
    ram[0x001d] = 3;
    for t in 101..=350 {
        let p = adapter.update_from_ram(&ram, t);
        assert_eq!(
            p.outcome, None,
            "Smb1_2 must not clear or stall during 1-1 flagpole/castle"
        );
    }

    // World 1-2 title card & overworld intro area: `$075C` increments once (0 -> 1),
    // `$0760` changes twice (0 -> 1 overworld intro -> 2 underground).
    ram[0x0772] = 0; // title card loading task
    ram[0x075c] = 1; // LevelNumber = 1-2
    ram[0x0760] = 1; // AreaNumber = 1 (overworld intro)
    ram[0x006d] = 0;
    ram[0x0086] = 0;
    for t in 351..=500 {
        let p = adapter.update_from_ram(&ram, t);
        assert_eq!(
            p.outcome, None,
            "Smb1_2 must not stall during 1-2 title card"
        );
    }

    // Enter underground Area 2 at spawn X = 40 and resume active gameplay.
    ram[0x0760] = 2; // AreaNumber = 2 (underground)
    ram[0x0086] = 40;
    ram[0x0772] = 3;
    ram[0x000e] = 0x08;
    ram[0x001d] = 0;
    let p_spawn_1_2 = adapter.update_from_ram(&ram, 501);
    assert_eq!(p_spawn_1_2.outcome, None);
    // Stage offset was added ONCE (~3200 px => 6 checkpoints), NOT doubled to 6400 (~12 checkpoints).
    assert_eq!(
        p_spawn_1_2.crossings, 6,
        "AreaNumber ($0760) changes must not double-add stage_offset_px"
    );

    // Advance 600 px in 1-2 -> progresses cleanly from checkpoint 6 to checkpoint 7.
    ram[0x006d] = 2;
    ram[0x0086] = 128; // 640 - 40 = 600 px
    let p_in_1_2 = adapter.update_from_ram(&ram, 600);
    assert_eq!(p_in_1_2.outcome, None);
    assert_eq!(p_in_1_2.crossings, 7);

    // Touch World 1-2 flagpole -> Exited!
    ram[0x001d] = 3;
    let p_clear = adapter.update_from_ram(&ram, 700);
    assert_eq!(p_clear.outcome, Some(ClockDuckOutcome::Exited));
}

#[test]
fn smb_controls_and_case_serde_and_rom_detection_work() {
    let buttons = SmbAdapter::controls_to_nes_buttons(CreatureControls {
        move_milli: 800,
        jump: true,
        run: true,
        dive: true,
    });
    assert_eq!(
        buttons,
        ControllerButtons::RIGHT
            | ControllerButtons::A
            | ControllerButtons::B
            | ControllerButtons::DOWN
    );

    let falling_buttons = FallingAdapter::controls_to_nes_buttons(CreatureControls {
        move_milli: -600,
        jump: true,
        run: true,
        dive: true,
    });
    assert_eq!(
        falling_buttons,
        ControllerButtons::LEFT,
        "Falling gameplay only reads horizontal movement and should not press unused A/B"
    );

    let case = CreatureCase::NesSmb(NesSmbCase::seeded(9, NesSmbCoursePattern::Smb1_1, true));
    let json = serde_json::to_string(&case).unwrap();
    let decoded: CreatureCase = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded, case);
    assert_eq!(decoded.task(), CreatureTask::NesSmb);

    // Synthetic 16 KiB test ROM is NOT misidentified as SMB1 (which is 32 KiB PRG),
    // and ROM identity verification detects mismatched revisions cleanly.
    let non_smb = engine_nes::CartridgeImage::parse(&NromBuilder::new_16k().build()).unwrap();
    assert!(!smb::is_smb1_cartridge(&non_smb, Some("smb.nes")));
    let id_str = smb::format_rom_identity(non_smb.identity());
    smb::verify_rom_identity(&non_smb, &id_str).unwrap();
    assert!(
        smb::verify_rom_identity(&non_smb, "40976:0000000000000000")
            .unwrap_err()
            .contains("revision mismatch")
    );

    // Missing ROM returns an actionable error message even when the developer's
    // host `~/.config/spacewars/roms` contains a real cartridge (hermetic test).
    smb::clear_registered_rom();
    let empty_roms = tempfile::tempdir().unwrap();
    let err = smb::resolve_rom_in_dir(Some(empty_roms.path()))
        .expect_err("missing SMB ROM should error cleanly");
    assert!(
        err.contains("Super Mario Bros. ROM not found") || err.contains("SMB"),
        "unexpected error: {err}"
    );
}

#[test]
fn smb_steady_walking_resets_stall_anchor_and_never_falsely_times_out() {
    let mut ram = [0_u8; 0x800];
    ram[0x000e] = 0x08;
    ram[0x00b5] = 1;
    ram[0x075a] = 2;
    ram[0x0770] = 1;
    ram[0x0772] = 3;

    let mut adapter = SmbAdapter::new(NesSmbCoursePattern::Smb1_1);
    let mut x = 40_u32;
    // Steady 2 px/frame forward motion for 600 ticks (2.5x the 240-tick stall limit)
    // must keep resetting the stall anchor rather than timing out at tick 240.
    for tick in 1..=600 {
        x += 2;
        ram[0x006d] = (x / 256) as u8;
        ram[0x0086] = (x % 256) as u8;
        let p = adapter.update_from_ram(&ram, tick);
        assert_eq!(
            p.outcome, None,
            "steady walking must not falsely stall at tick {tick} (x={x})"
        );
    }

    // Now stop moving for 240 ticks -> must cleanly terminate with TimedOut.
    let mut timed_out_tick = None;
    for tick in 601..=900 {
        let p = adapter.update_from_ram(&ram, tick);
        if p.outcome == Some(ClockDuckOutcome::TimedOut) {
            timed_out_tick = Some(tick);
            break;
        }
    }
    assert!(
        timed_out_tick.is_some_and(|t| (835..=845).contains(&t)),
        "standing still should stall ~240 ticks after stopping, got {timed_out_tick:?}"
    );
}

#[test]
fn tile_grid_polar_encoder_matches_box_encoder_on_smb_scene() {
    use super::polar::{
        MAX_TILE_GRID_ROWS, NesSelfState, SolidBox, TileGrid, encode_observation,
        encode_tile_grid_observation,
    };
    use engine_core::Vec2;

    // Build a realistic SMB1-like 32x13 tile grid: ground with pit, pipe, floating bricks.
    let mut solid_rows = [0_u32; MAX_TILE_GRID_ROWS];
    let mut boxes = Vec::new();
    for (r, row_bits) in solid_rows.iter_mut().take(13).enumerate() {
        for c in 0..32 {
            let is_solid = (r <= 1 && !(10..=11).contains(&c)) // ground with 2-tile pit
                || ((2..=4).contains(&r) && (14..=15).contains(&c)) // 3-tile tall pipe
                || (r == 5 && (6..=9).contains(&c)); // floating brick platform
            if is_solid {
                *row_bits |= 1_u32 << c;
                boxes.push(SolidBox {
                    min_x: c as f32 * 16.0,
                    min_y: r as f32 * 16.0,
                    max_x: (c + 1) as f32 * 16.0,
                    max_y: (r + 1) as f32 * 16.0,
                    vx: 0.0,
                    vy: 0.0,
                });
            }
        }
    }
    let grid = TileGrid {
        origin_x: 0.0,
        origin_y: 0.0,
        tile_size: 16.0,
        cols: 32,
        rows: 13,
        solid_rows,
    };
    let state = NesSelfState {
        origin: Vec2::new(88.0, 40.0),
        velocity: Vec2::new(90.0, 0.0),
        goal: Vec2::new(280.0, 40.0),
        goal_velocity: Vec2::ZERO,
        gravity: Vec2::new(0.0, -512.0),
        remaining_seconds: 50.0,
        health_fraction: 0.5,
        grounded: true,
        energy_fraction: 1.0,
        body_length: 16.0,
        width: 14.0,
        height: 16.0,
        top_speed: 150.0,
        jump_height: 68.0,
        can_run: true,
        can_dive: true,
        prev_controls: CreatureControls::default(),
    };

    let mut obs_box = CreatureObservation::default();
    let mut obs_grid = CreatureObservation::default();
    encode_observation(&state, &boxes, &[], &mut obs_box).unwrap();
    encode_tile_grid_observation(&state, &grid, &[], &mut obs_grid).unwrap();

    assert_eq!(obs_box.self_goal, obs_grid.self_goal);
    assert_eq!(obs_box.geometry.cells, obs_grid.geometry.cells);
    for (i, (rb, rg)) in obs_box
        .geometry
        .rays
        .iter()
        .zip(&obs_grid.geometry.rays)
        .enumerate()
    {
        assert_eq!(
            rb[0], rg[0],
            "ray {i} hit flag mismatch: box={rb:?} grid={rg:?}"
        );
        for k in 1..4 {
            assert!(
                (rb[k] - rg[k]).abs() < 1e-4,
                "ray {i} channel {k} mismatch: box={rb:?} grid={rg:?}"
            );
        }
    }
    for k in 0..6 {
        assert!(
            (obs_box.geometry.nearest[k] - obs_grid.geometry.nearest[k]).abs() < 1e-4,
            "nearest[{k}] mismatch: box={:?} grid={:?}",
            obs_box.geometry.nearest,
            obs_grid.geometry.nearest
        );
    }
}

#[test]
fn step_headless_followed_by_step_matches_full_video_state_and_pixels() {
    let case = NesFallingCase::seeded(19, NesFallingCoursePattern::FallingSurvive, false);
    let mut full =
        NesEpisode::new_falling(case, EpisodeDriver::External, VideoOutput::Enabled).unwrap();
    let mut fast =
        NesEpisode::new_falling(case, EpisodeDriver::External, VideoOutput::Enabled).unwrap();

    for tick in 0..60 {
        let ctrl = CreatureControls {
            move_milli: if (tick / 15) % 2 == 0 { 1000 } else { -1000 },
            jump: false,
            run: false,
            dive: false,
        };
        let p_full = full.step(ctrl);
        let p_fast = if tick + 1 == 60 {
            fast.step(ctrl)
        } else {
            fast.step_headless(ctrl)
        };
        assert_eq!(p_full, p_fast, "progress diverged at tick {tick}");
    }

    assert_eq!(
        full.machine().state_hash(),
        fast.machine().state_hash(),
        "headless intermediate steps must keep NES hardware state bit-identical"
    );
    let full_frame = full.native_video_frame().expect("full video framebuffer");
    let fast_frame = fast.native_video_frame().expect("fast video framebuffer");
    assert_eq!(full_frame.frame_id, fast_frame.frame_id);
    assert_eq!(
        full_frame.pixels, fast_frame.pixels,
        "final visual step after headless steps must produce identical pixels"
    );
}

#[test]
fn smb_encoder_ignores_stale_ring_buffer_columns_and_non_hazard_flags() {
    let mut ram = [0_u8; 0x800];
    // Mario standing at camera col 37 (cam_x = 37 * 16 = 592), world X = 640 (col 40).
    ram[0x000e] = 0x08;
    ram[0x001d] = 0x00;
    ram[0x006d] = (640 / 256) as u8;
    ram[0x0086] = (640 % 256) as u8;
    ram[0x00b5] = 1;
    ram[0x00ce] = 176;
    ram[0x071a] = (592 / 256) as u8;
    ram[0x071c] = (592 % 256) as u8;
    ram[0x075a] = 2;
    ram[0x0770] = 1;
    ram[0x0772] = 3;

    // Put a stale pipe at world col 28 (which aliases world col 60 = 37 + 23 in the 32-col ring).
    // Visible columns are 37..53, so col 60 is off-screen/stale and must NOT produce any solid hit.
    for row in 6..=10 {
        let page = (28 / 16) & 1;
        let col = 28 % 16;
        ram[0x0500 + page * (16 * 13) + row * 16 + col] = 0x12;
    }

    // Put end-of-level flagpole/castle flag management objects (0x31 in enemy slot 0, 0x30 in slot 5).
    ram[0x000f] = 1;
    ram[0x0016] = 0x31;
    ram[0x006e] = (720 / 256) as u8;
    ram[0x0087] = (720 % 256) as u8;
    ram[0x00b6] = 1;
    ram[0x00cf] = 176;

    ram[0x0014] = 1;
    ram[0x001b] = 0x30;
    ram[0x0073] = (720 / 256) as u8;
    ram[0x008c] = (720 % 256) as u8;
    ram[0x00bb] = 1;
    ram[0x00d4] = 144;

    let adapter = SmbAdapter::new(NesSmbCoursePattern::Smb1_1);
    let mut obs = CreatureObservation::default();
    adapter
        .encode_ram_into(&ram, 390, CreatureControls::default(), &mut obs)
        .unwrap();

    assert!(
        obs.geometry.rays.iter().all(|r| r[0] < 0.5),
        "stale ring-buffer pipe at aliased col 60 must not leak into future terrain"
    );
    assert!(
        obs.objects.iter().all(|r| r[0] < 0.5),
        "flagpole/castle management objects (0x30/0x31) must not emit hazards or power-ups"
    );

    // Observations must depend only on SMB1's real HUD clock (`$07F8..$07FA`),
    // never the trainer's per-tier visit timeout, so Tier 0 / Tier 1 / Tier 2 / live
    // produce bit-identical observations for the same game state.
    ram[0x07f8] = 3;
    ram[0x07f9] = 9;
    ram[0x07fa] = 5;
    let mut obs_t0 = CreatureObservation::default();
    let mut obs_t1 = CreatureObservation::default();
    let mut obs_t2 = CreatureObservation::default();
    SmbAdapter::new(NesSmbCoursePattern::Smb1_1)
        .encode_ram_into(&ram, 390, CreatureControls::default(), &mut obs_t0)
        .unwrap();
    SmbAdapter::new(NesSmbCoursePattern::Smb1_1Speed)
        .encode_ram_into(&ram, 390, CreatureControls::default(), &mut obs_t1)
        .unwrap();
    SmbAdapter::new(NesSmbCoursePattern::Smb1_2)
        .encode_ram_into(&ram, 390, CreatureControls::default(), &mut obs_t2)
        .unwrap();
    assert_eq!(obs_t0, obs_t1);
    assert_eq!(obs_t0, obs_t2);
}

#[test]
fn smb_bonus_room_reload_resets_stall_anchor_without_double_scoring() {
    let mut ram = [0_u8; 0x800];
    ram[0x000e] = 0x08;
    ram[0x00b5] = 1;
    ram[0x075a] = 2;
    ram[0x0770] = 1;
    ram[0x0772] = 3;

    let mut adapter = SmbAdapter::new(NesSmbCoursePattern::Smb1_1);
    // Walk Mario from X=40 to X=922 in World 1-1 overworld.
    for tick in 1..=200 {
        let x = 40 + tick * 4;
        ram[0x006d] = (x / 256) as u8;
        ram[0x0086] = (x % 256) as u8;
        let p = adapter.update_from_ram(&ram, tick as u64);
        assert_eq!(p.outcome, None);
    }
    let pre_pipe = adapter.update_from_ram(&ram, 201);

    // Pipe entry + room load transition: gameplay inactive, `$0760` stays unchanged!
    ram[0x000e] = 0x03;
    for tick in 202..=290 {
        assert_eq!(adapter.update_from_ram(&ram, tick).outcome, None);
    }

    // Bonus room gameplay resumes at X = 24 with `$0760` unchanged, and Mario walks right
    // steadily for >240 ticks (longer than stall_ticks).
    ram[0x000e] = 0x08;
    for step in 0..300_u64 {
        let x = 24 + (step / 2) as u32;
        ram[0x006d] = (x / 256) as u8;
        ram[0x0086] = (x % 256) as u8;
        let p = adapter.update_from_ram(&ram, 291 + step);
        assert_eq!(
            p.outcome, None,
            "forward movement inside bonus room must not falsely time out (step={step}, x={x})"
        );
        assert_eq!(
            p.crossings, pre_pipe.crossings,
            "bonus room movement must not double-score stage progress"
        );
    }
}

#[test]
fn smb_catalog_scan_preserves_registered_rom_and_override_replaces_stale_path() {
    let dir = tempfile::tempdir().unwrap();

    // Build two distinct valid NROM cartridges: synthetic 32K SMB1 vs 16K non-SMB.
    let mut smb_builder = NromBuilder::new_32k();
    smb_builder.write(0x8100, &[0x17, 0x12, 0x17, 0x1d, 0x0e, 0x17, 0x0d, 0x18]);
    let smb_path = dir.path().join("smb.nes");
    std::fs::write(&smb_path, smb_builder.build()).unwrap();
    let smb_img = smb::load_rom_path(&smb_path).unwrap();
    let smb_id = smb::format_rom_identity(smb_img.identity());

    let other_path = dir.path().join("other.nes");
    std::fs::write(&other_path, NromBuilder::new_16k().build()).unwrap();

    // Register synthetic SMB globally, then verify `TrainerConfig::validate()` on an
    // unrelated mismatched config does NOT clobber the global ROM slot.
    smb::register_rom_image(Arc::clone(&smb_img));
    let mut mismatched = TrainerConfig::nes_smb(Some(other_path.clone()));
    mismatched.rom_identity = Some(smb_id.clone());
    assert!(
        mismatched.validate().is_ok(),
        "structural validation must not mutate global ROM state or require disk ROMs"
    );
    let active = smb::resolve_rom().unwrap();
    assert_eq!(smb::format_rom_identity(active.identity()), smb_id);

    // Explicit override replaces a removed/broken saved_rom_path and verifies identity.
    let missing_saved = dir.path().join("deleted-symlink.nes");
    let resolved =
        smb::resolve_rom_for_run(Some(&smb_path), Some(&missing_saved), Some(&smb_id)).unwrap();
    assert_eq!(smb::format_rom_identity(resolved.identity()), smb_id);
    smb::clear_registered_rom();
}

#[test]
fn tile_grid_nearest_surface_matches_box_encoder_on_equidistant_floor_and_wall() {
    use super::polar::{
        MAX_TILE_GRID_ROWS, NesSelfState, SolidBox, TileGrid, encode_observation,
        encode_tile_grid_observation,
    };
    use engine_core::Vec2;

    // Floor along row 0 (Y 0..16), vertical wall at col 4 (X 64..80, rows 0..4).
    // Actor at (56, 24) is equidistant (8 px) from floor (56, 16) and wall (64, 24).
    let mut solid_rows = [0_u32; MAX_TILE_GRID_ROWS];
    let mut boxes = Vec::new();
    for (r, row_bits) in solid_rows.iter_mut().take(4).enumerate() {
        for c in 0..8 {
            if r == 0 || c == 4 {
                *row_bits |= 1_u32 << c;
                boxes.push(SolidBox {
                    min_x: c as f32 * 16.0,
                    min_y: r as f32 * 16.0,
                    max_x: (c + 1) as f32 * 16.0,
                    max_y: (r + 1) as f32 * 16.0,
                    vx: 0.0,
                    vy: 0.0,
                });
            }
        }
    }
    let grid = TileGrid {
        origin_x: 0.0,
        origin_y: 0.0,
        tile_size: 16.0,
        cols: 8,
        rows: 4,
        solid_rows,
    };
    let state = NesSelfState {
        origin: Vec2::new(56.0, 24.0),
        velocity: Vec2::ZERO,
        goal: Vec2::new(120.0, 24.0),
        goal_velocity: Vec2::ZERO,
        gravity: Vec2::new(0.0, -512.0),
        remaining_seconds: 50.0,
        health_fraction: 0.5,
        grounded: true,
        energy_fraction: 1.0,
        body_length: 16.0,
        width: 14.0,
        height: 16.0,
        top_speed: 150.0,
        jump_height: 68.0,
        can_run: true,
        can_dive: true,
        prev_controls: CreatureControls::default(),
    };
    let mut obs_box = CreatureObservation::default();
    let mut obs_grid = CreatureObservation::default();
    encode_observation(&state, &boxes, &[], &mut obs_box).unwrap();
    encode_tile_grid_observation(&state, &grid, &[], &mut obs_grid).unwrap();
    assert_eq!(
        obs_box.geometry.nearest, obs_grid.geometry.nearest,
        "equidistant floor and wall must select the exact same nearest surface"
    );
}

#[test]
fn nes_progress_percent_avoids_falling_double_count_and_scales_smb1_2() {
    use crate::remote::catalog::continuous_progress_percent_from_terms;

    // Falling 30s (6 stages/visit), 4 cases: 2 survive (2 exits, 12 stages, 2000 milli), 2 die at tick 0 -> 50%.
    let falling_pct = continuous_progress_percent_from_terms(
        CreatureTask::NesFalling,
        4,
        Some(0),
        &[CoursePattern::NesFalling(
            NesFallingCoursePattern::FallingSurvive,
        )],
        true,
        [2.0, 12.0, 0.0, 6.0, 2000.0, 3600.0],
        1.0,
    );
    assert!(
        (falling_pct - 50.0).abs() < 0.01,
        "2/4 surviving Falling visits must report 50%, got {falling_pct:.2}%"
    );

    // Falling 30s, 1 case, survived 10s (2 stages, 0 exits) -> 33.3% (not 92%).
    let falling_partial = continuous_progress_percent_from_terms(
        CreatureTask::NesFalling,
        1,
        Some(0),
        &[CoursePattern::NesFalling(
            NesFallingCoursePattern::FallingSurvive,
        )],
        true,
        [0.0, 2.0, 0.0, 3.0, 0.0, 600.0],
        0.92,
    );
    assert!(
        (falling_partial - 33.33).abs() < 0.2,
        "10s on 30s Falling tier must report ~33.3%, got {falling_partial:.2}%"
    );

    // SMB1-2 (two levels, ~12.5 checkpoints), 1 case reaching start of 1-2 (6.25 checkpoints, 0 exits) -> ~50%.
    let smb12_pct = continuous_progress_percent_from_terms(
        CreatureTask::NesSmb,
        1,
        Some(2),
        &[CoursePattern::NesSmb(NesSmbCoursePattern::Smb1_2)],
        true,
        [0.0, 6.0, 0.0, 0.0, 250.0, 1500.0],
        1.0,
    );
    assert!(
        (smb12_pct - 50.0).abs() < 0.5,
        "SMB1-2 reaching level 1-2 with 0 exits must report ~50%, got {smb12_pct:.2}%"
    );
}
